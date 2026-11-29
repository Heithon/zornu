use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::OpenOptions;
use rusqlite::{OptionalExtension, TransactionBehavior};
use zornu_types::{AssetManifest, AssetUid};

use super::{
    AssetStore, METADATA_LIMIT, Result, StoreError, existing_directory, indexed_hash, package_path,
    scan,
};
use crate::tree;

impl AssetStore {
    /// 从本机资产库永久移除指定版本资产，清理待复制挂单、FTS 索引与存储目录（项目内已物理复制的副本保留不变）。
    pub fn delete_asset(&mut self, uid: &AssetUid) -> Result<()> {
        if indexed_hash(&self.db, uid)?.is_none() {
            return Err(StoreError::MissingAsset(uid.clone()));
        }
        let pending_dirs: Vec<String> = {
            let mut stmt = self.db.prepare(
                "SELECT DISTINCT p.workspace_dir
                 FROM project_assets a
                 JOIN projects p ON p.id = a.project_id
                 WHERE a.asset_uid = ?1 AND a.state = 'pending'",
            )?;
            stmt.query_map([uid.as_str()], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for dir in pending_dirs {
            let _ = self.unstage_asset(Path::new(&dir), uid);
        }

        let _lock = self.lock()?;
        let (id, version) = uid.parts();
        let parent = self.root.join(id);
        let target = parent.join(version);
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if indexed_hash(&tx, uid)?.is_none() {
            return Err(StoreError::MissingAsset(uid.clone()));
        }
        tx.execute(
            "DELETE FROM project_assets WHERE asset_uid = ?1 AND state = 'pending'",
            [uid.as_str()],
        )?;
        tx.execute("DELETE FROM assets WHERE uid = ?1", [uid.as_str()])?;
        if existing_directory(&target)? {
            fs::remove_dir_all(&target)?;
            match fs::remove_dir(&parent) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {}
                Err(e) => return Err(e.into()),
            }
        }
        tx.commit()?;
        Ok(())
    }
    /// Resolve an installed asset by exact UID, including its case-sensitive version.
    pub fn asset_directory(&self, uid: &AssetUid) -> Result<PathBuf> {
        if indexed_hash(&self.db, uid)?.is_none() {
            return Err(StoreError::MissingAsset(uid.clone()));
        }
        let path = package_path(&self.root, uid)?;
        super::plain_directory(&path)?;
        Ok(path)
    }

    pub fn inspect_asset(&self, uid: &AssetUid) -> Result<AssetManifest> {
        Ok(serde_json::from_str(&self.asset_manifest_text(uid)?)?)
    }

    /// L1 retains the registered JSON, including fields added by asset producers.
    pub fn asset_manifest_text(&self, uid: &AssetUid) -> Result<String> {
        self.db
            .query_row(
                "SELECT manifest_json FROM assets WHERE uid = ?",
                [uid.as_str()],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::MissingAsset(uid.clone()))
    }

    pub fn read_guide(&self, uid: &AssetUid) -> Result<String> {
        let (id, version) = uid.parts();
        if indexed_hash(&self.db, uid)?.is_none() {
            return Err(StoreError::MissingAsset(uid.clone()));
        }
        let dir = tree::child_dir(&tree::child_dir(&tree::ambient(&self.root)?, id)?, version)?;
        let name = "AGENT_GUIDE.md";
        tree::plain(&dir.symlink_metadata(name)?)?;
        let mut guide = String::new();
        dir.open_with(
            name,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )?
        .take(METADATA_LIMIT + 1)
        .read_to_string(&mut guide)?;
        if guide.len() as u64 > METADATA_LIMIT {
            return Err(StoreError::Layout("使用指南超过 16 MiB"));
        }
        scan::check(guide.as_bytes())?;
        Ok(guide)
    }
}
