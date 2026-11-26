use std::{io::Read, path::PathBuf};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::OpenOptions;
use rusqlite::OptionalExtension;
use zornu_types::{AssetManifest, AssetUid};

use super::{AssetStore, METADATA_LIMIT, Result, StoreError, indexed_hash, package_path, scan};
use crate::tree;

impl AssetStore {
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
