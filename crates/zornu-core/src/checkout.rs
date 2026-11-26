//! 项目选片、物理复制及本地修改对账。
pub(crate) mod project;

use std::path::Path;

use zornu_types::{AssetUid, DriftStatus, ProjectAsset, ProjectCopyStatus, SafeRelPath};

use crate::{
    store::{AssetStore, Result, StoreError, indexed_hash},
    tree,
};
use project::{CopyPlan, Document, Target, Workspace};

impl AssetStore {
    pub(crate) fn project(&mut self, path: &Path) -> Result<(Workspace, Document)> {
        let work = Workspace::open(path, &self.root)?;
        work.recover(&mut self.db)?;
        let doc = work.read()?;
        Ok((work, doc))
    }

    /// 同一资产只保留一条待复制记录。未指定的新备注沿用已有备注。
    pub fn stage_asset(
        &mut self,
        project: &Path,
        uid: &AssetUid,
        note: Option<&str>,
    ) -> Result<()> {
        if indexed_hash(&self.db, uid)?.is_none() {
            return Err(StoreError::MissingAsset(uid.clone()));
        }
        let (work, mut doc) = self.project(project)?;
        let index = doc.pending(uid);
        let note = doc.note(index, note);
        doc.set(
            index,
            ProjectAsset::Pending {
                uid: uid.clone(),
                note,
            },
        )?;
        work.save(&mut self.db, &doc, None, &[])
    }

    /// 移除待复制记录。项目里已有的副本继续由项目持有。
    pub fn unstage_asset(&mut self, project: &Path, uid: &AssetUid) -> Result<()> {
        let (work, mut doc) = self.project(project)?;
        if let Some(index) = doc.pending(uid) {
            doc.remove(index);
        }
        work.save(&mut self.db, &doc, None, &[])
    }

    /// 将完整包复制到指定位置；force_overwrite 只适用于该资产已登记的副本。
    pub fn checkout_asset(
        &mut self,
        project: &Path,
        uid: &AssetUid,
        dest: &SafeRelPath,
        note: Option<&str>,
        force_overwrite: bool,
    ) -> Result<String> {
        let (work, mut doc) = self.project(project)?;
        let hash =
            indexed_hash(&self.db, uid)?.ok_or_else(|| StoreError::MissingAsset(uid.clone()))?;
        let (id, version) = uid.parts();
        let source = tree::child_dir(&tree::child_dir(&tree::ambient(&self.root)?, id)?, version)?;
        let owner = doc.owner(uid, dest)?;
        let action = match (work.copy_dir(dest)?, owner) {
            (None, _) => Some(Target::Vacant),
            (Some(dir), None) => {
                if dir.entries()?.next().transpose()?.is_some() {
                    return Err(StoreError::ProjectConflict("目标目录已有项目文件"));
                }
                Some(Target::Empty)
            }
            (Some(dir), Some((_, recorded))) => {
                let working = tree::working_hash(&dir)?;
                if working != recorded && !force_overwrite {
                    work.sync(
                        &mut self.db,
                        &doc,
                        &[status(uid, dest, recorded, Some(working))],
                    )?;
                    return Err(StoreError::LocalChanges(dest.clone()));
                }
                if working != hash && !force_overwrite {
                    return Err(StoreError::ProjectConflict(
                        "登记的源摘要与当前库版本不符，请确认覆盖",
                    ));
                }
                (working != hash).then_some(Target::Tracked)
            }
        };
        let current = owner.map(|(index, _)| index);
        let pending = doc.pending(uid);
        let note = note
            .map(str::to_owned)
            .or_else(|| doc.note(pending, None))
            .or_else(|| doc.note(current, None));
        doc.set(
            current.or(pending),
            ProjectAsset::Copied {
                uid: uid.clone(),
                copied_to: dest.clone(),
                source_hash: hash.clone(),
                note,
            },
        )?;
        if let (Some(_), Some(i)) = (current, pending) {
            doc.remove(i);
        }
        let plan = action.map(|target| CopyPlan {
            source,
            dest,
            hash: &hash,
            target,
        });
        let clean = status(uid, dest, &hash, Some(hash.clone()));
        work.save(&mut self.db, &doc, plan.as_ref(), &[clean])?;
        Ok(hash)
    }

    /// 重新读取手工编辑的工程清单并按副本现状刷新 SQLite 索引。
    pub fn refresh_project_assets(&mut self, project: &Path) -> Result<Vec<ProjectCopyStatus>> {
        let (work, doc) = self.project(project)?;
        let states = work.statuses(&doc)?;
        work.sync(&mut self.db, &doc, &states)?;
        Ok(states)
    }
}

fn status(
    uid: &AssetUid,
    dest: &SafeRelPath,
    source: &str,
    working: Option<String>,
) -> ProjectCopyStatus {
    let drift_status = match working.as_deref() {
        None => DriftStatus::Missing,
        Some(h) if h == source => DriftStatus::Clean,
        Some(_) => DriftStatus::Modified,
    };
    ProjectCopyStatus {
        uid: uid.clone(),
        copied_to: dest.clone(),
        source_hash: source.to_owned(),
        working_hash: working,
        drift_status,
    }
}
