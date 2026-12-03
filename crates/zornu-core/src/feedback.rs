//! 阶段内批注编号、双图发布与结构化反馈。
use std::{io, path::Path};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use zornu_types::{
    CheckpointId, DeliverableItem, FeedbackAnchor, FeedbackNote, FeedbackStatus, ProjectEvent,
    SafeRelPath,
};

use crate::{
    checkout::project::{Workspace, create},
    indexer::{new_id, record},
    project_files::{make_dir, rename_new},
    store::{AssetStore, Result, StoreError, scan},
    tree,
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const SELECT_NOTE: &str = "SELECT f.id,f.project_id,f.checkpoint_id,f.item_id,f.seq_num,
    f.anchor_json,f.note,f.status,strftime('%Y-%m-%dT%H:%M:%SZ',f.created_at,'unixepoch'),
    f.raw_snapshot_rel,f.marked_snapshot_rel,p.workspace_dir FROM feedback_notes f
    JOIN projects p ON p.id=f.project_id";

fn read_note(row: &rusqlite::Row<'_>) -> Result<FeedbackNote> {
    let rel = |col| -> Result<Option<SafeRelPath>> {
        Ok(row
            .get::<_, Option<String>>(col)?
            .map(SafeRelPath::try_from)
            .transpose()?)
    };
    let raw = rel(9)?;
    let marked = rel(10)?;
    let root: String = row.get(11)?;
    let absolute = |path: &SafeRelPath| {
        Path::new(&root)
            .join(path.as_str())
            .to_string_lossy()
            .into_owned()
    };
    Ok(FeedbackNote {
        id: row.get(0)?,
        project_id: row.get(1)?,
        checkpoint_id: row.get::<_, String>(2)?.parse()?,
        item_id: row.get(3)?,
        seq_num: row.get(4)?,
        anchor: serde_json::from_str(&row.get::<_, String>(5)?)?,
        note: row.get(6)?,
        status: serde_json::from_value(row.get::<_, String>(7)?.into())?,
        created_at: row.get(8)?,
        raw_snapshot_path: raw.as_ref().map(absolute),
        marked_snapshot_path: marked.as_ref().map(absolute),
        raw_snapshot_rel: raw,
        marked_snapshot_rel: marked,
    })
}

struct Images {
    dir: Dir,
    id: String,
    seq: u32,
}

impl Images {
    fn paths(&self, kind: &str) -> (String, String) {
        (
            format!(".{}_{}.tmp", self.id, kind),
            format!("ann_{}_{kind}.png", self.seq),
        )
    }

    fn publish(&self, kind: &str, data: &[u8]) -> Result<()> {
        let (tmp, dest) = self.paths(kind);
        create(&self.dir, &tmp, data)?;
        // The journal commits before publishing either file. A reader sees a note only
        // when both renames and the SQLite insert have succeeded.
        rename_new(&self.dir, &tmp, &self.dir, &dest)?;
        Ok(())
    }

    fn discard(&self, kind: &str, expected: &str) -> Result<()> {
        let (tmp, dest) = self.paths(kind);
        match self.dir.remove_file(&tmp) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let mut file = match self.dir.open_with(
            &dest,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        ) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let actual = blake3::Hasher::new().update_reader(&mut file)?.finalize();
        if actual.to_hex().as_str() != expected {
            return Err(StoreError::ProjectConflict(
                "批注恢复时发现已有图片被外部修改",
            ));
        }
        drop(file);
        self.dir.remove_file(&dest)?;
        Ok(())
    }
}

pub(crate) fn recover(db: &mut Connection, work: &Workspace, project: &str) -> Result<()> {
    let intent = db
        .query_row(
            "SELECT checkpoint_id,seq_num,id,raw_hash,marked_hash
        FROM feedback_writes WHERE project_id=?1",
            [project],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, u32>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    if let Some((cp, seq, id, raw, marked)) = intent {
        let cp: CheckpointId = cp.parse()?;
        let parent = tree::child_dir(&work.control, "feedback")?;
        let images = Images {
            dir: tree::child_dir(&parent, cp.as_str())?,
            seq,
            id,
        };
        images.discard("raw", &raw)?;
        images.discard("marked", &marked)?;
        db.execute("DELETE FROM feedback_writes WHERE project_id=?1", [project])?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub struct NewFeedback<'a> {
    pub project: &'a str,
    pub checkpoint: &'a CheckpointId,
    pub item_id: &'a str,
    pub anchor: &'a FeedbackAnchor,
    pub note: &'a str,
    pub images: Option<(&'a [u8], &'a [u8])>,
    pub expected_seq: Option<u32>,
}

impl AssetStore {
    pub fn add_feedback(&mut self, input: NewFeedback<'_>) -> Result<FeedbackNote> {
        let NewFeedback {
            project,
            checkpoint: cp,
            item_id,
            anchor,
            note,
            images,
            expected_seq,
        } = input;
        if let Some((raw, marked)) = images
            && !(raw.starts_with(PNG) && marked.starts_with(PNG))
        {
            return Err(StoreError::InvalidFeedback("双图必须是 PNG"));
        }
        let anchor_json = serde_json::to_string(anchor)?;
        scan::check(anchor_json.as_bytes())?;
        scan::check(note.as_bytes())?;
        let root = self.project_by_id(project)?.workspace_dir;
        let (work, doc) = self.project(Path::new(&root))?;
        if doc.manifest.project_id != project {
            return Err(StoreError::ProjectConflict("项目目录已绑定另一项目 ID"));
        }
        let item = doc
            .manifest
            .checkpoints
            .iter()
            .find(|c| c.id == *cp)
            .and_then(|c| c.items.iter().find(|i| i.id() == item_id))
            .ok_or(StoreError::UnknownDeliverable)?;
        let matches_item = matches!(
            (item, anchor),
            (
                DeliverableItem::Image { .. } | DeliverableItem::Link { .. },
                FeedbackAnchor::Spatial2d {
                    video_frame: None,
                    ..
                }
            ) | (
                DeliverableItem::Video { .. },
                FeedbackAnchor::Spatial2d { .. } | FeedbackAnchor::VideoRange { .. }
            ) | (
                DeliverableItem::Audio { .. },
                FeedbackAnchor::AudioRange { .. }
            ) | (
                DeliverableItem::Model3d { .. },
                FeedbackAnchor::Surface3d { .. }
            )
        );
        if !matches_item {
            return Err(StoreError::InvalidFeedback("锚点与交付物媒体类型不匹配"));
        }
        recover(&mut self.db, &work, project)?;
        let seq: u32 = self.db.query_row(
            "SELECT coalesce(max(seq_num),0)+1 FROM feedback_notes
            WHERE project_id=?1 AND checkpoint_id=?2",
            params![project, cp.as_str()],
            |r| r.get(0),
        )?;
        if expected_seq.is_some_and(|expected| expected != seq) {
            return Err(StoreError::ProjectConflict(
                "批注序号已更新，请重新生成标注图后提交",
            ));
        }
        let id = new_id(&self.db, "ann")?;
        let pair = if let Some((raw, marked)) = images {
            let dir = make_dir(&make_dir(&work.control, "feedback")?, cp.as_str())?;
            let files = Images {
                dir,
                id: id.clone(),
                seq,
            };
            // A pre-existing user file must never become owned by our recovery journal.
            for kind in ["raw", "marked"] {
                let (_, dest) = files.paths(kind);
                match files.dir.symlink_metadata(&dest) {
                    Ok(_) => return Err(StoreError::ProjectConflict("批注图像目标已存在")),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
            self.db.execute("INSERT INTO feedback_writes(project_id,checkpoint_id,seq_num,id,raw_hash,marked_hash)
                VALUES (?1,?2,?3,?4,?5,?6)",params![project,cp.as_str(),seq,id,
                    blake3::hash(raw).to_hex().as_str(),blake3::hash(marked).to_hex().as_str()])?;
            if let Err(e) = files
                .publish("raw", raw)
                .and_then(|()| files.publish("marked", marked))
            {
                recover(&mut self.db, &work, project)?;
                return Err(e);
            }
            Some(format!(".zornu/feedback/{}/ann_{}", cp.as_str(), seq))
        } else {
            None
        };
        let saved = (|| -> Result<()> {
            let tx = self
                .db
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "INSERT INTO feedback_notes(id,project_id,checkpoint_id,item_id,seq_num,
                anchor_json,note,raw_snapshot_rel,marked_snapshot_rel,created_at)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8||'_raw.png',?8||'_marked.png',unixepoch())",
                params![
                    id,
                    project,
                    cp.as_str(),
                    item_id,
                    seq,
                    anchor_json,
                    note,
                    pair
                ],
            )?;
            tx.execute("DELETE FROM feedback_writes WHERE project_id=?1", [project])?;
            record(
                &tx,
                &ProjectEvent::FeedbackChanged {
                    project_id: project.to_owned(),
                    checkpoint_id: Some(cp.clone()),
                },
            )?;
            tx.commit()?;
            Ok(())
        })();
        if let Err(e) = saved {
            recover(&mut self.db, &work, project)?;
            return Err(e);
        }
        let mut stmt = self.db.prepare(&format!("{SELECT_NOTE} WHERE f.id=?1"))?;
        let mut rows = stmt.query([id])?;
        read_note(rows.next()?.expect("committed feedback row"))
    }

    pub fn pull_feedback(
        &mut self,
        project: &str,
        cp: Option<&CheckpointId>,
        mark_resolved: bool,
    ) -> Result<Vec<FeedbackNote>> {
        let id = cp.map(CheckpointId::as_str);
        let (workspace, pending): (String, bool) = self
            .db
            .query_row(
                "SELECT workspace_dir,dir_status='online' AND EXISTS
               (SELECT 1 FROM feedback_writes WHERE project_id=?1) FROM projects WHERE id=?1",
                [project],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(StoreError::UnknownProject)?;
        if pending {
            let (work, doc) = self.project(Path::new(&workspace))?;
            if doc.manifest.project_id != project {
                return Err(StoreError::ProjectConflict("项目目录已绑定另一项目 ID"));
            }
            recover(&mut self.db, &work, project)?;
        }
        let behavior = if mark_resolved {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        };
        let tx = self.db.transaction_with_behavior(behavior)?;
        if mark_resolved
            && tx.execute(
                "UPDATE feedback_notes SET status='resolved' WHERE project_id=?1
            AND (?2 IS NULL OR checkpoint_id=?2) AND status='open'",
                params![project, id],
            )? > 0
        {
            record(
                &tx,
                &ProjectEvent::FeedbackChanged {
                    project_id: project.to_owned(),
                    checkpoint_id: cp.cloned(),
                },
            )?;
        }
        let notes = {
            let mut stmt = tx.prepare(&format!(
                "{SELECT_NOTE} WHERE f.project_id=?1 AND
                (?2 IS NULL OR f.checkpoint_id=?2) ORDER BY f.checkpoint_id,f.seq_num"
            ))?;
            let mut rows = stmt.query(params![project, id])?;
            let mut notes = Vec::new();
            while let Some(row) = rows.next()? {
                notes.push(read_note(row)?);
            }
            notes
        };
        tx.commit()?;
        Ok(notes)
    }

    pub fn update_feedback_status(
        &mut self,
        project: &str,
        note_id: &str,
        status: FeedbackStatus,
    ) -> Result<FeedbackNote> {
        let status_str = match status {
            FeedbackStatus::Open => "open",
            FeedbackStatus::Resolved => "resolved",
        };
        let exists: Option<i32> = self
            .db
            .query_row("SELECT 1 FROM projects WHERE id=?1", [project], |r| {
                r.get(0)
            })
            .optional()?;
        if exists.is_none() {
            return Err(StoreError::UnknownProject);
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT checkpoint_id,status FROM feedback_notes WHERE project_id=?1 AND id=?2",
                params![project, note_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (cp_raw, current) = row.ok_or(StoreError::UnknownFeedback)?;
        let cp: CheckpointId = cp_raw.parse()?;
        if current != status_str {
            tx.execute(
                "UPDATE feedback_notes SET status=?1 WHERE project_id=?2 AND id=?3",
                params![status_str, project, note_id],
            )?;
            record(
                &tx,
                &ProjectEvent::FeedbackChanged {
                    project_id: project.to_owned(),
                    checkpoint_id: Some(cp),
                },
            )?;
        }
        let note = {
            let mut stmt =
                tx.prepare(&format!("{SELECT_NOTE} WHERE f.project_id=?1 AND f.id=?2"))?;
            let mut rows = stmt.query(params![project, note_id])?;
            read_note(rows.next()?.expect("updated feedback row"))?
        };
        tx.commit()?;
        Ok(note)
    }

    pub fn set_checkpoint_feedback_status(
        &mut self,
        project: &str,
        cp: &CheckpointId,
        status: FeedbackStatus,
    ) -> Result<Vec<FeedbackNote>> {
        let status_str = match status {
            FeedbackStatus::Open => "open",
            FeedbackStatus::Resolved => "resolved",
        };
        let (workspace, pending): (String, bool) = self
            .db
            .query_row(
                "SELECT workspace_dir,dir_status='online' AND EXISTS
               (SELECT 1 FROM feedback_writes WHERE project_id=?1) FROM projects WHERE id=?1",
                [project],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(StoreError::UnknownProject)?;
        if pending {
            let (work, doc) = self.project(Path::new(&workspace))?;
            if doc.manifest.project_id != project {
                return Err(StoreError::ProjectConflict("项目目录已绑定另一项目 ID"));
            }
            recover(&mut self.db, &work, project)?;
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if tx.execute(
            "UPDATE feedback_notes SET status=?1
            WHERE project_id=?2 AND checkpoint_id=?3 AND status!=?1",
            params![status_str, project, cp.as_str()],
        )? > 0
        {
            record(
                &tx,
                &ProjectEvent::FeedbackChanged {
                    project_id: project.to_owned(),
                    checkpoint_id: Some(cp.clone()),
                },
            )?;
        }
        let notes = {
            let mut stmt = tx.prepare(&format!(
                "{SELECT_NOTE} WHERE f.project_id=?1 AND f.checkpoint_id=?2 ORDER BY f.seq_num"
            ))?;
            let mut rows = stmt.query(params![project, cp.as_str()])?;
            let mut notes = Vec::new();
            while let Some(row) = rows.next()? {
                notes.push(read_note(row)?);
            }
            notes
        };
        tx.commit()?;
        Ok(notes)
    }

    pub fn delete_feedback(&mut self, project: &str, note_id: &str) -> Result<()> {
        let (workspace, online, pending): (String, bool, bool) = self
            .db
            .query_row(
                "SELECT workspace_dir,dir_status='online',EXISTS
               (SELECT 1 FROM feedback_writes WHERE project_id=?1) FROM projects WHERE id=?1",
                [project],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .ok_or(StoreError::UnknownProject)?;
        let target: Option<(String, u32, bool)> = self
            .db
            .query_row(
                "SELECT checkpoint_id,seq_num,
                raw_snapshot_rel IS NOT NULL OR marked_snapshot_rel IS NOT NULL
                FROM feedback_notes WHERE project_id=?1 AND id=?2",
                params![project, note_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (cp_raw, seq, has_images) = target.ok_or(StoreError::UnknownFeedback)?;
        let cp: CheckpointId = cp_raw.parse()?;
        if online && (pending || has_images) {
            let (work, doc) = self.project(Path::new(&workspace))?;
            if doc.manifest.project_id != project {
                return Err(StoreError::ProjectConflict("项目目录已绑定另一项目 ID"));
            }
            if pending {
                recover(&mut self.db, &work, project)?;
            }
            if has_images {
                remove_snapshot_pair(&work.control, &cp, seq)?;
            }
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let deleted = tx.execute(
            "DELETE FROM feedback_notes WHERE project_id=?1 AND id=?2",
            params![project, note_id],
        )?;
        if deleted == 0 {
            return Err(StoreError::UnknownFeedback);
        }
        record(
            &tx,
            &ProjectEvent::FeedbackChanged {
                project_id: project.to_owned(),
                checkpoint_id: Some(cp),
            },
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn remove_snapshot_pair(control: &Dir, cp: &CheckpointId, seq: u32) -> Result<()> {
    let feedback_dir = match tree::child_dir(control, "feedback") {
        Ok(dir) => dir,
        Err(StoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let cp_dir = match tree::child_dir(&feedback_dir, cp.as_str()) {
        Ok(dir) => dir,
        Err(StoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for kind in ["raw", "marked"] {
        let name = format!("ann_{seq}_{kind}.png");
        match cp_dir.symlink_metadata(&name) {
            Ok(meta) => {
                tree::plain(&meta)?;
                if !meta.is_file() {
                    return Err(StoreError::UnsafePath);
                }
                cp_dir.remove_file(&name)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(crate) fn purge_checkpoints_feedback(
    db: &mut Connection,
    control: &Dir,
    project: &str,
    cps: &[CheckpointId],
) -> Result<()> {
    if cps.is_empty() {
        return Ok(());
    }
    if let Ok(feedback_dir) = tree::child_dir(control, "feedback") {
        for cp in cps {
            if let Ok(cp_dir) = tree::child_dir(&feedback_dir, cp.as_str()) {
                for entry in cp_dir.entries()? {
                    let entry = entry?;
                    let meta = cp_dir.symlink_metadata(entry.file_name())?;
                    tree::plain(&meta)?;
                    if meta.is_file() {
                        cp_dir.remove_file(entry.file_name())?;
                    }
                }
                let _ = feedback_dir.remove_dir(cp.as_str());
            }
        }
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut removed_any = false;
    for cp in cps {
        let n = tx.execute(
            "DELETE FROM feedback_notes WHERE project_id=?1 AND checkpoint_id=?2",
            params![project, cp.as_str()],
        )?;
        removed_any |= n > 0;
        tx.execute(
            "UPDATE projects SET unread_checkpoint_id=NULL WHERE id=?1 AND unread_checkpoint_id=?2",
            params![project, cp.as_str()],
        )?;
    }
    if removed_any {
        record(
            &tx,
            &ProjectEvent::FeedbackChanged {
                project_id: project.to_owned(),
                checkpoint_id: None,
            },
        )?;
    }
    tx.commit()?;
    Ok(())
}
