//! 已注册项目、清单快照与阶段更新。写入和 checkout 共用项目锁及发布事务。
mod watcher;
pub use watcher::ProjectWatcher;

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use zornu_types::{
    Checkpoint, CheckpointId, DEFAULT_TIMELINE_ID, DEFAULT_TIMELINE_NAME, DeliverableItem,
    ProjectEntry, ProjectEvent, ProjectManifest, ProjectSnapshot, ProjectTimeline, ProjectType,
};

use crate::{
    checkout::project::Workspace,
    store::{AssetStore, Result, StoreError},
};

/// SQLite 提供 48 位毫秒时间与 80 位随机数，按 ULID 的 Crockford 字母表编码。
pub(crate) fn new_id(db: &Connection, prefix: &str) -> Result<String> {
    let (millis, random): (i64, Vec<u8>) = db.query_row(
        "SELECT cast(unixepoch('subsec') * 1000 AS integer), randomblob(10)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut value = random
        .into_iter()
        .fold(millis as u128, |v, b| v << 8 | u128::from(b));
    let mut encoded = [b'0'; 26];
    for slot in encoded.iter_mut().rev() {
        *slot = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[(value & 31) as usize];
        value >>= 5;
    }
    Ok(format!(
        "{prefix}_{}",
        std::str::from_utf8(&encoded).expect("ASCII ULID")
    ))
}

pub(crate) fn record(tx: &Transaction<'_>, event: &ProjectEvent) -> Result<()> {
    tx.execute(
        "INSERT INTO project_events(event) VALUES (?1)",
        [serde_json::to_string(event)?],
    )?;
    let seq = tx.last_insert_rowid();
    if seq % 256 == 0 {
        tx.execute("DELETE FROM project_events WHERE seq<=?1", [seq - 4096])?;
    }
    Ok(())
}

pub(crate) fn head_changed(
    tx: &Transaction<'_>,
    manifest: &ProjectManifest,
    previous: Option<(String, Option<String>, bool)>,
) -> Result<()> {
    let id = &manifest.project_id;
    let head = manifest.checkpoints.first();
    let event = match (previous, head) {
        (Some((_, old_head, _)), Some(head)) if old_head.as_deref() != Some(head.id.as_str()) => {
            tx.execute(
                "UPDATE projects SET unread_checkpoint_id=?2 WHERE id=?1",
                params![id, head.id.as_str()],
            )?;
            let tl_id = head
                .timeline_id
                .as_deref()
                .unwrap_or(DEFAULT_TIMELINE_ID)
                .to_owned();
            let tl_name = manifest
                .timelines
                .iter()
                .find(|t| t.id == tl_id)
                .map(|t| t.name.clone())
                .unwrap_or_else(|| DEFAULT_TIMELINE_NAME.to_owned());
            ProjectEvent::CheckpointPushed {
                project_id: id.clone(),
                checkpoint_id: head.id.clone(),
                timeline_id: Some(tl_id),
                timeline_name: Some(tl_name),
                code: head.code.clone(),
                title: head.title.clone(),
            }
        }
        (Some((_, Some(_), _)), None) => {
            tx.execute(
                "UPDATE projects SET unread_checkpoint_id=NULL WHERE id=?1",
                [id],
            )?;
            ProjectEvent::ProjectUpdated {
                project_id: id.clone(),
            }
        }
        (None, _) | (Some((_, _, true)), _) => ProjectEvent::ProjectUpdated {
            project_id: id.clone(),
        },
        (Some((_, _, false)), _) => return Ok(()),
    };
    record(tx, &event)
}

const SNAPSHOT: &str = "SELECT p.manifest_json, p.workspace_dir,p.dir_status,
    p.unread_checkpoint_id,(SELECT json_group_array(json_object(
        'uid',a.asset_uid,'copied_to',a.copied_to,'source_hash',a.source_hash,
        'working_hash',a.working_hash,'drift_status',a.drift_status))
        FROM project_assets a WHERE a.project_id=p.id AND a.drift_status IS NOT NULL)
    FROM projects p";
type SnapshotRow = (String, String, String, Option<String>, String);

fn snapshot_row(r: &Row<'_>) -> rusqlite::Result<SnapshotRow> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
}
fn snapshot(
    (manifest, workspace_dir, status, unread, assets): SnapshotRow,
) -> Result<ProjectSnapshot> {
    Ok(ProjectSnapshot {
        manifest: serde_json::from_str(&manifest)?,
        workspace_dir,
        dir_status: serde_json::from_value(status.into())?,
        unread_checkpoint_id: unread.map(CheckpointId::try_from).transpose()?,
        asset_statuses: serde_json::from_str(&assets)?,
    })
}

impl AssetStore {
    pub fn list_projects(&self) -> Result<Vec<ProjectSnapshot>> {
        let mut stmt = self
            .db
            .prepare(&format!("{SNAPSHOT} ORDER BY p.updated_at DESC,p.id"))?;
        stmt.query_map([], snapshot_row)?
            .map(|row| snapshot(row?))
            .collect()
    }

    pub fn project_by_id(&self, id: &str) -> Result<ProjectSnapshot> {
        let row = self
            .db
            .query_row(&format!("{SNAPSHOT} WHERE p.id=?1"), [id], snapshot_row)
            .optional()?
            .ok_or(StoreError::UnknownProject)?;
        snapshot(row)
    }

    pub fn project_by_dir(&self, path: &Path) -> Result<ProjectSnapshot> {
        let root = match dunce::canonicalize(path) {
            Ok(root) => root,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::path::absolute(path)?,
            Err(e) => return Err(e.into()),
        };
        let row = self
            .db
            .query_row(
                &format!("{SNAPSHOT} WHERE p.workspace_dir=?1"),
                [root.to_str().ok_or(StoreError::UnsafePath)?],
                snapshot_row,
            )
            .optional()?
            .ok_or(StoreError::UnknownProject)?;
        snapshot(row)
    }

    pub fn index_project(
        &mut self,
        path: &Path,
        name: Option<&str>,
        kind: Option<ProjectType>,
    ) -> Result<ProjectSnapshot> {
        let work = match Workspace::register(path, &self.root, &self.db, name, kind) {
            Ok(work) => work,
            Err(StoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut saved = self.project_by_dir(path)?;
                self.mark_missing(&saved.manifest.project_id)?;
                saved.dir_status = zornu_types::DirectoryStatus::Missing;
                return Ok(saved);
            }
            Err(e) => return Err(e),
        };
        work.recover(&mut self.db)?;
        let doc = work.read()?;
        work.sync(&mut self.db, &doc, &work.statuses(&doc)?)?;
        crate::feedback::recover(&mut self.db, &work, &doc.manifest.project_id)?;
        self.project_by_id(&doc.manifest.project_id)
    }

    pub fn push_checkpoint(
        &mut self,
        path: &Path,
        title: &str,
        summary: &str,
        items: Vec<DeliverableItem>,
        entries: Option<Vec<ProjectEntry>>,
    ) -> Result<Checkpoint> {
        let (cp, _) = self.push_checkpoint_in(path, None, title, summary, items, entries)?;
        Ok(cp)
    }

    pub fn push_checkpoint_in(
        &mut self,
        path: &Path,
        timeline: Option<&str>,
        title: &str,
        summary: &str,
        items: Vec<DeliverableItem>,
        entries: Option<Vec<ProjectEntry>>,
    ) -> Result<(Checkpoint, ProjectTimeline)> {
        let (work, mut doc) = self.project(path)?;
        let (target_tl, cp_timeline_id) = match timeline.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => {
                doc.ensure_legacy_main_timeline()?;
                if doc.manifest.timelines.is_empty()
                    && (raw == DEFAULT_TIMELINE_ID || raw == DEFAULT_TIMELINE_NAME)
                {
                    let main_tl = ProjectTimeline {
                        id: DEFAULT_TIMELINE_ID.to_owned(),
                        name: DEFAULT_TIMELINE_NAME.to_owned(),
                        archived: false,
                    };
                    doc.manifest.timelines.push(main_tl.clone());
                    doc.sync_timelines()?;
                    (main_tl, Some(DEFAULT_TIMELINE_ID.to_owned()))
                } else if let Some(existing) = doc
                    .manifest
                    .timelines
                    .iter_mut()
                    .find(|t| t.id == raw || t.name.eq_ignore_ascii_case(raw))
                {
                    if existing.archived {
                        existing.archived = false;
                    }
                    let matched = existing.clone();
                    doc.sync_timelines()?;
                    (matched.clone(), Some(matched.id))
                } else {
                    let created = ProjectTimeline {
                        id: new_id(&self.db, "tl")?,
                        name: raw.to_owned(),
                        archived: false,
                    };
                    doc.manifest.timelines.push(created.clone());
                    doc.sync_timelines()?;
                    (created.clone(), Some(created.id))
                }
            }
            None => {
                if doc.manifest.timelines.is_empty() {
                    (
                        ProjectTimeline {
                            id: DEFAULT_TIMELINE_ID.to_owned(),
                            name: DEFAULT_TIMELINE_NAME.to_owned(),
                            archived: false,
                        },
                        None,
                    )
                } else {
                    let latest_active = doc
                        .manifest
                        .checkpoints
                        .first()
                        .map(|c| c.timeline_id.as_deref().unwrap_or(DEFAULT_TIMELINE_ID))
                        .and_then(|tid| {
                            doc.manifest
                                .timelines
                                .iter()
                                .find(|t| t.id == tid && !t.archived)
                        })
                        .cloned();
                    let chosen = latest_active
                        .or_else(|| doc.manifest.timelines.iter().find(|t| !t.archived).cloned());
                    if let Some(tl) = chosen {
                        let id = tl.id.clone();
                        (tl, Some(id))
                    } else {
                        let created = ProjectTimeline {
                            id: new_id(&self.db, "tl")?,
                            name: DEFAULT_TIMELINE_NAME.to_owned(),
                            archived: false,
                        };
                        doc.manifest.timelines.push(created.clone());
                        doc.sync_timelines()?;
                        (created.clone(), Some(created.id))
                    }
                }
            }
        };

        // Per-timeline independent #01 numbering; legacy historical numbers on "main" are preserved.
        let in_target = |c: &Checkpoint| {
            c.timeline_id.as_deref().unwrap_or(DEFAULT_TIMELINE_ID) == target_tl.id
        };
        let tl_count = doc
            .manifest
            .checkpoints
            .iter()
            .filter(|c| in_target(c))
            .count() as u64;
        let count = doc
            .manifest
            .checkpoints
            .iter()
            .filter(|c| in_target(c))
            .filter_map(|c| {
                c.code
                    .as_deref()
                    .and_then(|s| s.strip_prefix('#'))
                    .or_else(|| c.id.as_str().strip_prefix("cp_"))
                    .and_then(|s| s.parse::<u64>().ok())
            })
            .fold(tl_count, u64::max)
            .checked_add(1)
            .ok_or(StoreError::ProjectConflict("阶段编号超出上限"))?;

        let cp = Checkpoint {
            id: new_id(&self.db, "cp")?.parse()?,
            timeline_id: cp_timeline_id,
            code: Some(format!("#{count:02}")),
            title: title.to_owned(),
            summary: summary.to_owned(),
            created_at: self.db.query_row(
                "SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')",
                [],
                |r| r.get(0),
            )?,
            starred: false,
            items,
        };
        doc.prepend_checkpoint(cp, entries)?;
        work.save(&mut self.db, &doc, None, &[])?;
        Ok((doc.manifest.checkpoints.remove(0), target_tl))
    }

    pub fn create_timeline(&mut self, path: &Path, name: &str) -> Result<ProjectTimeline> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(StoreError::Layout("时间线名称不能为空"));
        }
        let (work, mut doc) = self.project(path)?;
        doc.ensure_legacy_main_timeline()?;
        if doc
            .manifest
            .timelines
            .iter()
            .any(|t| t.name.eq_ignore_ascii_case(trimmed))
        {
            return Err(StoreError::ProjectConflict("已存在同名时间线"));
        }
        let created = ProjectTimeline {
            id: new_id(&self.db, "tl")?,
            name: trimmed.to_owned(),
            archived: false,
        };
        doc.manifest.timelines.push(created.clone());
        doc.sync_timelines()?;
        work.save(&mut self.db, &doc, None, &[])?;
        Ok(created)
    }

    pub fn update_timeline(
        &mut self,
        path: &Path,
        timeline_id: &str,
        name: Option<&str>,
        archived: Option<bool>,
    ) -> Result<ProjectTimeline> {
        let (work, mut doc) = self.project(path)?;
        if timeline_id == DEFAULT_TIMELINE_ID
            && !doc
                .manifest
                .timelines
                .iter()
                .any(|t| t.id == DEFAULT_TIMELINE_ID)
        {
            doc.manifest.timelines.insert(
                0,
                ProjectTimeline {
                    id: DEFAULT_TIMELINE_ID.to_owned(),
                    name: DEFAULT_TIMELINE_NAME.to_owned(),
                    archived: false,
                },
            );
        }
        let idx = doc
            .manifest
            .timelines
            .iter()
            .position(|t| t.id == timeline_id)
            .ok_or(StoreError::UnknownDeliverable)?;
        if let Some(raw_name) = name {
            let trimmed = raw_name.trim();
            if trimmed.is_empty() {
                return Err(StoreError::Layout("时间线名称不能为空"));
            }
            if doc
                .manifest
                .timelines
                .iter()
                .enumerate()
                .any(|(i, t)| i != idx && t.name.eq_ignore_ascii_case(trimmed))
            {
                return Err(StoreError::ProjectConflict("已存在同名时间线"));
            }
            doc.manifest.timelines[idx].name = trimmed.to_owned();
        }
        if let Some(arch) = archived {
            doc.manifest.timelines[idx].archived = arch;
        }
        let updated = doc.manifest.timelines[idx].clone();
        doc.sync_timelines()?;
        work.save(&mut self.db, &doc, None, &[])?;
        Ok(updated)
    }

    pub fn delete_timeline(&mut self, path: &Path, timeline_id: &str) -> Result<()> {
        let (work, mut doc) = self.project(path)?;
        doc.ensure_legacy_main_timeline()?;
        let idx = doc
            .manifest
            .timelines
            .iter()
            .position(|t| t.id == timeline_id)
            .ok_or(StoreError::UnknownDeliverable)?;
        let removed_cps: Vec<CheckpointId> = doc
            .manifest
            .checkpoints
            .iter()
            .filter(|c| c.timeline_id.as_deref().unwrap_or(DEFAULT_TIMELINE_ID) == timeline_id)
            .map(|c| c.id.clone())
            .collect();
        doc.manifest.timelines.remove(idx);
        doc.manifest
            .checkpoints
            .retain(|c| c.timeline_id.as_deref().unwrap_or(DEFAULT_TIMELINE_ID) != timeline_id);
        doc.sync_timelines()?;
        doc.sync_checkpoints()?;
        crate::feedback::recover(&mut self.db, &work, &doc.manifest.project_id)?;
        work.save(&mut self.db, &doc, None, &[])?;
        crate::feedback::purge_checkpoints_feedback(
            &mut self.db,
            &work.control,
            &doc.manifest.project_id,
            &removed_cps,
        )?;
        Ok(())
    }

    /// 切入旧节点时保留其后收到的更新。
    pub fn mark_project_read(&mut self, id: &str, checkpoint: &CheckpointId) -> Result<()> {
        let tx = self.db.transaction()?;
        if tx.execute(
            "UPDATE projects SET unread_checkpoint_id=NULL WHERE id=?1 AND unread_checkpoint_id=?2",
            params![id, checkpoint.as_str()],
        )? > 0
        {
            record(
                &tx,
                &ProjectEvent::ProjectUpdated {
                    project_id: id.to_owned(),
                },
            )?;
        } else if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1)",
            [id],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(StoreError::UnknownProject);
        }
        tx.commit()?;
        Ok(())
    }

    pub(super) fn mark_missing(&mut self, id: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        if tx.execute(
            "UPDATE projects SET dir_status='missing' WHERE id=?1 AND dir_status='online'",
            [id],
        )? > 0
        {
            record(
                &tx,
                &ProjectEvent::ProjectUpdated {
                    project_id: id.to_owned(),
                },
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
