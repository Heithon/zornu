use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::OpenOptions;
use rusqlite::{OptionalExtension, TransactionBehavior};
use serde_json::Value;
use tempfile::NamedTempFile;
use zornu_types::{AssetManifest, AssetMetadataPatch, AssetUid};

use super::{
    AssetStore, METADATA_LIMIT, Result, StoreError, existing_directory, indexed_hash, package_path,
    scan,
};
use crate::{db, tree};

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

    /// 快速更新已入库资产的展示名称、简介、分类、角色、受控标签或 `AGENT_GUIDE.md` 文档，并原子重算包聚合哈希与全文索引。
    pub fn update_asset(
        &mut self,
        uid: &AssetUid,
        patch: &AssetMetadataPatch,
    ) -> Result<AssetManifest> {
        let _lock = self.lock()?;
        let (search_id, current_raw): (i64, String) = self
            .db
            .query_row(
                "SELECT search_id, manifest_json FROM assets WHERE uid = ?1",
                [uid.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::MissingAsset(uid.clone()))?;

        let package_dir = package_path(&self.root, uid)?;
        super::plain_directory(&package_dir)?;

        let manifest_changed = patch.name.is_some()
            || patch.summary.is_some()
            || patch.role.is_some()
            || patch.category.is_some()
            || patch.tags.is_some();

        let (next_raw, next_manifest) = if manifest_changed {
            let mut doc: Value = serde_json::from_str(&current_raw)?;
            let Some(map) = doc.as_object_mut() else {
                return Err(StoreError::Layout("资产清单根节点必须为 JSON 对象"));
            };
            if let Some(name) = &patch.name {
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    return Err(StoreError::Layout("资产名称不能为空"));
                }
                map.insert("name".into(), Value::String(trimmed.to_owned()));
            }
            if let Some(summary) = &patch.summary {
                let trimmed = summary.trim();
                if trimmed.is_empty() {
                    return Err(StoreError::Layout("资产简介不能为空"));
                }
                map.insert("summary".into(), Value::String(trimmed.to_owned()));
            }
            if let Some(role) = &patch.role {
                map.insert("role".into(), serde_json::to_value(role)?);
            }
            if let Some(category) = &patch.category {
                map.insert("category".into(), serde_json::to_value(category)?);
            }
            if let Some(tags) = &patch.tags {
                let mut dedup = Vec::with_capacity(tags.len());
                for tag in tags {
                    if !dedup.contains(tag) {
                        dedup.push(tag.clone());
                    }
                }
                map.insert("tags".into(), serde_json::to_value(dedup)?);
            }
            let formatted = format!("{}\n", serde_json::to_string_pretty(&doc)?);
            let parsed: AssetManifest = scan::metadata(formatted.as_bytes())?;
            let (id, ver) = uid.parts();
            if parsed.id != id || parsed.version != ver {
                return Err(StoreError::Layout("禁止通过快速编辑修改资产 ID 或版本号"));
            }
            if parsed.form == zornu_types::AssetForm::Connector && parsed.execution.is_none() {
                return Err(StoreError::Layout("连接器必须声明执行入口"));
            }
            (formatted, parsed)
        } else {
            let parsed: AssetManifest = serde_json::from_str(&current_raw)?;
            (current_raw, parsed)
        };

        if let Some(guide) = &patch.guide {
            if guide.len() as u64 > METADATA_LIMIT {
                return Err(StoreError::Layout("使用指南超过 16 MiB"));
            }
            scan::check(guide.as_bytes())?;
        }

        if !manifest_changed && patch.guide.is_none() {
            return Ok(next_manifest);
        }

        let manifest_path = package_dir.join("asset.json");
        let guide_path = package_dir.join("AGENT_GUIDE.md");
        let prev_manifest = fs::read(&manifest_path)?;
        let prev_guide = fs::read(&guide_path)?;

        let write_atomic = |target: &Path, data: &[u8]| -> Result<()> {
            let mut tmp = NamedTempFile::new_in(&self.root)?;
            tmp.write_all(data)?;
            tmp.flush()?;
            tmp.persist(target).map_err(|e| e.error)?;
            Ok(())
        };

        let apply_res = (|| -> Result<()> {
            if manifest_changed {
                write_atomic(&manifest_path, next_raw.as_bytes())?;
            }
            if let Some(guide) = &patch.guide {
                write_atomic(&guide_path, guide.as_bytes())?;
            }
            let new_hash = tree::working_hash(&tree::ambient(&package_dir)?)?;
            let tx = self
                .db
                .transaction_with_behavior(TransactionBehavior::Immediate)?;
            db::update_indexed_manifest(&tx, search_id, &next_manifest, &next_raw, &new_hash)?;
            tx.commit()?;
            Ok(())
        })();

        if let Err(err) = apply_res {
            let _ = fs::write(&manifest_path, prev_manifest);
            let _ = fs::write(&guide_path, prev_guide);
            return Err(err);
        }

        Ok(next_manifest)
    }
}
