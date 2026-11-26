use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::Value;
use zornu_types::{AssetUid, ProjectAsset, ProjectCopyStatus, ProjectManifest, SafeRelPath};

use crate::{
    store::{Result, StoreError, scan},
    tree,
};

const MANIFEST: &str = "zornu.json";
const CONTROL: &str = ".zornu";
mod publish;

fn target_key(path: &SafeRelPath) -> String {
    format!("{}/", path.as_str().trim_end_matches('/').to_lowercase())
}

pub(super) struct Document {
    before: String,
    raw: Value,
    pub manifest: ProjectManifest,
    changed: bool,
}

impl Document {
    pub fn pending(&self, uid: &AssetUid) -> Option<usize> {
        self.manifest.assets.iter().position(
            |item| matches!(item, ProjectAsset::Pending { uid: selected, .. } if selected == uid),
        )
    }

    pub fn owner(&self, uid: &AssetUid, dest: &SafeRelPath) -> Result<Option<(usize, &str)>> {
        let key = target_key(dest);
        for (i, asset) in self.manifest.assets.iter().enumerate() {
            if let ProjectAsset::Copied {
                uid: owner,
                copied_to,
                source_hash,
                ..
            } = asset
            {
                let other = target_key(copied_to);
                if owner == uid
                    && dest.as_str().trim_end_matches('/')
                        == copied_to.as_str().trim_end_matches('/')
                {
                    return Ok(Some((i, source_hash)));
                }
                if other.starts_with(&key) || key.starts_with(&other) {
                    return Err(StoreError::ProjectConflict(
                        "复制位置与已登记的项目副本重叠",
                    ));
                }
            }
        }
        Ok(None)
    }

    pub fn note(&self, index: Option<usize>, override_note: Option<&str>) -> Option<String> {
        override_note.map(str::to_owned).or_else(|| {
            index.and_then(|i| match &self.manifest.assets[i] {
                ProjectAsset::Pending { note, .. } | ProjectAsset::Copied { note, .. } => {
                    note.clone()
                }
            })
        })
    }

    pub fn set(&mut self, index: Option<usize>, asset: ProjectAsset) -> Result<()> {
        let rows = self.raw["assets"]
            .as_array_mut()
            .expect("parsed asset list");
        let value = serde_json::to_value(&asset)?;
        if let Some(i) = index {
            if self.manifest.assets[i] == asset {
                return Ok(());
            }
            rows[i]
                .as_object_mut()
                .expect("parsed asset")
                .extend(value.as_object().expect("asset object").clone());
            self.manifest.assets[i] = asset;
        } else {
            rows.push(value);
            self.manifest.assets.push(asset);
        }
        self.changed = true;
        Ok(())
    }

    pub fn remove(&mut self, i: usize) {
        self.manifest.assets.remove(i);
        self.raw["assets"]
            .as_array_mut()
            .expect("parsed asset list")
            .remove(i);
        self.changed = true;
    }

    fn encoded(&self) -> Result<String> {
        if !self.changed {
            return Ok(self.before.clone());
        }
        let mut text = serde_json::to_string_pretty(&self.raw)?;
        text.push('\n');
        scan::check(text.as_bytes())?;
        Ok(text)
    }
}

pub(super) struct CopyPlan<'a> {
    pub source: Dir,
    pub dest: &'a SafeRelPath,
    pub hash: &'a str,
    pub target: Target,
}

pub(super) enum Target {
    Vacant,
    Empty,
    Tracked,
}

pub(super) struct Workspace {
    dir: Dir,
    control: Dir,
    path: PathBuf,
    library: PathBuf,
    journal_path: PathBuf,
    _lock: fs::File,
}

fn exists(dir: &Dir, name: &str) -> Result<bool> {
    match dir.symlink_metadata(name) {
        Ok(meta) => {
            tree::plain(&meta)?;
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn make_dir(parent: &Dir, name: &str) -> Result<Dir> {
    match parent.create_dir(name) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    tree::child_dir(parent, name)
}

fn create(dir: &Dir, name: &str, data: &[u8]) -> Result<()> {
    let mut file = dir.open_with(name, OpenOptions::new().write(true).create_new(true))?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}

impl Workspace {
    pub fn open(path: &Path, store: &Path) -> Result<Self> {
        let dir = tree::ambient(path)?;
        let path = dunce::canonicalize(path)?;
        let library = store
            .parent()
            .expect("library contains store")
            .to_path_buf();
        if tree::within(&path, &library)? {
            return Err(StoreError::UnsafePath);
        }
        tree::plain(&dir.symlink_metadata(MANIFEST)?)?;
        let control = make_dir(&dir, CONTROL)?;
        exists(&control, "checkout.lock")?;
        let lock = control
            .open_with(
                "checkout.lock",
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .follow(FollowSymlinks::No),
            )?
            .into_std();
        lock.lock()?;
        let text = path.to_str().ok_or(StoreError::UnsafePath)?;
        let journal_path = store.join(format!(
            ".checkout-{}",
            blake3::hash(text.as_bytes()).to_hex()
        ));
        Ok(Self {
            dir,
            control,
            path,
            library,
            journal_path,
            _lock: lock,
        })
    }

    fn manifest_text(&self) -> Result<String> {
        tree::plain(&self.dir.symlink_metadata(MANIFEST)?)?;
        let mut text = String::new();
        self.dir
            .open_with(
                MANIFEST,
                OpenOptions::new().read(true).follow(FollowSymlinks::No),
            )?
            .take(crate::store::METADATA_LIMIT + 1)
            .read_to_string(&mut text)?;
        if text.len() as u64 > crate::store::METADATA_LIMIT {
            return Err(StoreError::Layout("项目清单超过 16 MiB"));
        }
        Ok(text)
    }

    pub fn read(&self) -> Result<Document> {
        let before = self.manifest_text()?;
        scan::check(before.as_bytes())?;
        let manifest: ProjectManifest = scan::metadata(before.as_bytes())?;
        let mut pending = HashSet::new();
        let mut paths = Vec::new();
        for asset in &manifest.assets {
            match asset {
                ProjectAsset::Pending { uid, .. } => {
                    if !pending.insert(uid) {
                        return Err(StoreError::ProjectConflict("待复制清单重复"));
                    }
                }
                ProjectAsset::Copied { copied_to, .. } => {
                    self.check_path(copied_to)?;
                    paths.push(target_key(copied_to));
                }
            }
        }
        paths.sort_unstable();
        if paths.windows(2).any(|pair| pair[1].starts_with(&pair[0])) {
            return Err(StoreError::ProjectConflict("项目清单中的复制位置重叠"));
        }
        let mut raw: Value = serde_json::from_str(&before)?;
        let object = raw.as_object_mut().expect("parsed project object");
        if let Some(mut old) = object.remove("used_assets") {
            for row in old.as_array_mut().expect("parsed legacy assets") {
                row["state"] = Value::from("copied");
            }
            object.insert("assets".to_owned(), old);
        }
        object
            .entry("assets")
            .or_insert_with(|| Value::Array(Vec::new()));
        Ok(Document {
            before,
            raw,
            manifest,
            changed: false,
        })
    }

    pub fn check_path(&self, dest: &SafeRelPath) -> Result<()> {
        let name = dest.as_str().trim_end_matches('/');
        let first = name.split('/').next().expect("safe path has a component");
        if first.eq_ignore_ascii_case(CONTROL)
            || first.eq_ignore_ascii_case(MANIFEST)
            || name.split('/').any(|p| p.eq_ignore_ascii_case(".git"))
        {
            return Err(StoreError::UnsafePath);
        }
        // The selected directory may be new. Resolve its deepest existing ancestor so
        // filesystem aliases (including NTFS casing) still identify an embedded library.
        if tree::within(&self.library, &self.path)? {
            let lib = fs::canonicalize(&self.library)?;
            let path = self.path.join(name);
            for ancestor in path.ancestors() {
                match fs::canonicalize(ancestor) {
                    Ok(real) => {
                        if real.starts_with(&lib) || (ancestor == path && lib.starts_with(real)) {
                            return Err(StoreError::UnsafePath);
                        }
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }

    fn parent<'a>(&self, dest: &'a SafeRelPath, create: bool) -> Result<(Dir, &'a str)> {
        self.check_path(dest)?;
        let mut parts = dest.as_str().trim_end_matches('/').split('/');
        let name = parts.next_back().expect("safe path has a component");
        let mut parent = self.dir.try_clone()?;
        for part in parts {
            parent = if create {
                make_dir(&parent, part)?
            } else {
                tree::child_dir(&parent, part)?
            };
        }
        Ok((parent, name))
    }

    pub fn copy_dir(&self, dest: &SafeRelPath) -> Result<Option<Dir>> {
        match self
            .parent(dest, false)
            .and_then(|(parent, name)| tree::child_dir(&parent, name))
        {
            Ok(dir) => Ok(Some(dir)),
            Err(StoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn statuses(&self, doc: &Document) -> Result<Vec<ProjectCopyStatus>> {
        let mut states = Vec::new();
        for asset in &doc.manifest.assets {
            if let ProjectAsset::Copied {
                uid,
                copied_to,
                source_hash,
                ..
            } = asset
            {
                let hash = self
                    .copy_dir(copied_to)?
                    .as_ref()
                    .map(tree::working_hash)
                    .transpose()?;
                states.push(super::status(uid, copied_to, source_hash, hash));
            }
        }
        Ok(states)
    }

    fn unchanged(&self, doc: &Document) -> Result<()> {
        if self.manifest_text()? != doc.before {
            return Err(StoreError::ProjectConflict(
                "zornu.json 已被其他编辑器修改，请重新读取",
            ));
        }
        Ok(())
    }

    pub fn sync(
        &self,
        db: &mut Connection,
        doc: &Document,
        states: &[ProjectCopyStatus],
    ) -> Result<()> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.unchanged(doc)?;
        self.index(&tx, doc, &doc.before, states)?;
        tx.commit()?;
        Ok(())
    }

    fn index(
        &self,
        tx: &Transaction<'_>,
        doc: &Document,
        text: &str,
        states: &[ProjectCopyStatus],
    ) -> Result<()> {
        let id = &doc.manifest.project_id;
        let workspace = self.path.to_str().expect("validated workspace path");
        if let Some(bound) = tx
            .query_row(
                "SELECT id FROM projects WHERE workspace_dir=?1",
                [workspace],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            && bound != *id
        {
            return Err(StoreError::ProjectConflict("项目目录已绑定另一项目 ID"));
        }
        let written = tx.execute(
            "INSERT INTO projects(id,name,project_type,workspace_dir,manifest_json,updated_at)
             VALUES (?1,?2->>'name',?2->>'project_type',?3,?2,unixepoch())
             ON CONFLICT(id) DO UPDATE SET name=excluded.name, project_type=excluded.project_type,
             manifest_json=excluded.manifest_json, dir_status='online', updated_at=excluded.updated_at
             WHERE projects.workspace_dir=excluded.workspace_dir",
            params![id, text, workspace],
        )?;
        if written == 0 {
            return Err(StoreError::ProjectConflict("项目 ID 已由另一目录使用"));
        }
        let assets = serde_json::to_string(&doc.manifest.assets)?;
        tx.execute(
            "DELETE FROM project_assets WHERE project_id=?1 AND NOT EXISTS (
            SELECT 1 FROM json_each(?2) a WHERE a.value->>'uid'=project_assets.asset_uid
            AND rtrim(coalesce(a.value->>'copied_to',''),'/')=project_assets.copied_to)",
            params![id, assets],
        )?;
        tx.execute("INSERT INTO project_assets(project_id,asset_uid,copied_to,state,source_hash,note,updated_at)
            SELECT ?1,value->>'uid',rtrim(coalesce(value->>'copied_to',''),'/'),value->>'state',value->>'source_hash',value->>'note',unixepoch()
            FROM json_each(?2) WHERE true ON CONFLICT(project_id,asset_uid,copied_to) DO UPDATE SET
            state=excluded.state,note=excluded.note,source_hash=excluded.source_hash,updated_at=excluded.updated_at,
            drift_status=CASE WHEN project_assets.source_hash IS excluded.source_hash THEN project_assets.drift_status END",
            params![id, assets])?;
        for state in states {
            tx.prepare_cached(
                "UPDATE project_assets SET drift_status=json_extract(?4,'$')
                WHERE project_id=?1 AND asset_uid=?2 AND copied_to=?3",
            )?
            .execute(params![
                id,
                state.uid.as_str(),
                state.copied_to.as_str().trim_end_matches('/'),
                serde_json::to_string(&state.drift_status)?
            ])?;
        }
        Ok(())
    }
}
