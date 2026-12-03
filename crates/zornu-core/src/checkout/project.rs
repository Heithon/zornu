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
use zornu_types::{
    AssetUid, Checkpoint, DEFAULT_TIMELINE_ID, DEFAULT_TIMELINE_NAME, ProjectAsset,
    ProjectCopyStatus, ProjectEntry, ProjectManifest, ProjectTimeline, ProjectType, SafeRelPath,
};

use crate::{
    project_files::{self, CONTROL, MANIFEST, make_dir, rename_new},
    store::{Result, StoreError, scan},
    tree,
};

mod publish;

fn target_key(path: &SafeRelPath) -> String {
    format!("{}/", path.as_str().trim_end_matches('/').to_lowercase())
}

pub(crate) struct Document {
    before: String,
    raw: Value,
    pub manifest: ProjectManifest,
    changed: bool,
}

fn unique_items(items: &[zornu_types::DeliverableItem]) -> Result<()> {
    let mut ids = HashSet::new();
    if items
        .iter()
        .any(|i| i.id().is_empty() || !ids.insert(i.id()))
    {
        return Err(StoreError::ProjectConflict("阶段交付物需要唯一且非空的 ID"));
    }
    Ok(())
}

impl Document {
    pub(crate) fn prepend_checkpoint(
        &mut self,
        cp: Checkpoint,
        entries: Option<Vec<ProjectEntry>>,
    ) -> Result<()> {
        unique_items(&cp.items)?;
        let object = self.raw.as_object_mut().expect("parsed project object");
        object
            .entry("checkpoints")
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .expect("parsed checkpoints")
            .insert(0, serde_json::to_value(&cp)?);
        self.manifest.checkpoints.insert(0, cp);
        if let Some(entries) = entries {
            let rows = object
                .entry("entries")
                .or_insert_with(|| Value::Array(Vec::new()))
                .as_array_mut()
                .expect("parsed entries");
            for entry in entries {
                let raw = serde_json::to_value(&entry)?;
                if let Some(i) = rows.iter().position(|old| old["id"] == raw["id"]) {
                    if rows[i]["kind"] == raw["kind"] {
                        rows[i]
                            .as_object_mut()
                            .expect("parsed entry")
                            .extend(raw.as_object().expect("entry object").clone());
                    } else {
                        rows[i] = raw;
                    }
                    self.manifest.entries[i] = entry;
                } else {
                    rows.push(raw);
                    self.manifest.entries.push(entry);
                }
            }
        }
        self.changed = true;
        Ok(())
    }

    pub(crate) fn sync_timelines(&mut self) -> Result<()> {
        let object = self.raw.as_object_mut().expect("parsed project object");
        if self.manifest.timelines.is_empty() {
            object.remove("timelines");
        } else {
            object.insert(
                "timelines".to_owned(),
                serde_json::to_value(&self.manifest.timelines)?,
            );
        }
        self.changed = true;
        Ok(())
    }

    pub(crate) fn sync_checkpoints(&mut self) -> Result<()> {
        let object = self.raw.as_object_mut().expect("parsed project object");
        object.insert(
            "checkpoints".to_owned(),
            serde_json::to_value(&self.manifest.checkpoints)?,
        );
        self.changed = true;
        Ok(())
    }

    pub(crate) fn ensure_legacy_main_timeline(&mut self) -> Result<()> {
        let has_main_cp = self.manifest.checkpoints.iter().any(|c| {
            c.timeline_id.as_deref().unwrap_or(DEFAULT_TIMELINE_ID) == DEFAULT_TIMELINE_ID
        });
        if has_main_cp
            && !self
                .manifest
                .timelines
                .iter()
                .any(|t| t.id == DEFAULT_TIMELINE_ID)
        {
            self.manifest.timelines.insert(
                0,
                ProjectTimeline {
                    id: DEFAULT_TIMELINE_ID.to_owned(),
                    name: DEFAULT_TIMELINE_NAME.to_owned(),
                    archived: false,
                },
            );
            self.sync_timelines()?;
        }
        Ok(())
    }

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

pub(crate) struct CopyPlan<'a> {
    pub source: Dir,
    pub dest: &'a SafeRelPath,
    pub hash: &'a str,
    pub target: Target,
}

pub(crate) enum Target {
    Vacant,
    Empty,
    Tracked,
}

pub(crate) struct Workspace {
    dir: Dir,
    pub(crate) control: Dir,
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

pub(crate) fn create(dir: &Dir, name: &str, data: &[u8]) -> Result<()> {
    let mut file = dir.open_with(name, OpenOptions::new().write(true).create_new(true))?;
    file.write_all(data)?;
    file.sync_all()?;
    Ok(())
}

impl Workspace {
    pub fn open(path: &Path, store: &Path) -> Result<Self> {
        Self::open_inner(path, store, false)
    }

    fn open_inner(path: &Path, store: &Path, initialize: bool) -> Result<Self> {
        let dir = tree::ambient(path)?;
        let path = dunce::canonicalize(path)?;
        let library = store
            .parent()
            .expect("library contains store")
            .to_path_buf();
        if tree::within(&path, &library)? {
            return Err(StoreError::UnsafePath);
        }
        if !initialize {
            Self::open_manifest(&dir)?;
        }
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

    pub(crate) fn register(
        path: &Path,
        store: &Path,
        db: &Connection,
        name: Option<&str>,
        kind: Option<ProjectType>,
    ) -> Result<Self> {
        let work = Self::open_inner(path, store, true)?;
        if !exists(&work.dir, MANIFEST)? {
            let bound: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE workspace_dir=?1)",
                [work.path.to_str().expect("validated workspace path")],
                |row| row.get(0),
            )?;
            if bound {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "已登记项目的 zornu.json 缺失",
                )
                .into());
            }
            let project_name = name
                .or_else(|| work.path.file_name()?.to_str())
                .ok_or(StoreError::Layout("初始化项目需要名称"))?;
            let manifest = ProjectManifest {
                schema: Some("https://zornu.local/schemas/zornu.schema.json".into()),
                project_id: crate::indexer::new_id(db, "proj")?,
                name: project_name.to_owned(),
                project_type: kind.unwrap_or(ProjectType::Hybrid),
                summary: String::new(),
                assets: vec![],
                entries: vec![],
                timelines: vec![],
                checkpoints: vec![],
            };
            let data = serde_json::to_vec_pretty(&manifest)?;
            scan::check(&data)?;
            let tmp = format!("init-{}.tmp", manifest.project_id);
            create(&work.control, &tmp, &data)?;
            match rename_new(&work.control, &tmp, &work.dir, MANIFEST) {
                Ok(()) => {}
                Err(e) => {
                    work.control.remove_file(&tmp)?;
                    if e.kind() != io::ErrorKind::AlreadyExists {
                        return Err(e.into());
                    }
                }
            }
        }
        Ok(work)
    }

    fn open_manifest(dir: &Dir) -> Result<cap_std::fs::File> {
        let mut opts = OpenOptions::new();
        opts.read(true).follow(FollowSymlinks::No);
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        {
            use cap_std::fs::OpenOptionsExt;
            // An external edit may swap a FIFO into place immediately before this open.
            opts.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
        }
        let file = dir.open_with(MANIFEST, &opts)?;
        let metadata = file.metadata()?;
        tree::plain(&metadata)?;
        if !metadata.is_file() {
            return Err(StoreError::UnsafePath);
        }
        Ok(file)
    }

    fn manifest_text(&self) -> Result<String> {
        let mut text = String::new();
        Self::open_manifest(&self.dir)?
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
        let mut timeline_ids = HashSet::new();
        let mut timeline_names = HashSet::new();
        for tl in &manifest.timelines {
            if tl.name.trim().is_empty() {
                return Err(StoreError::Layout("时间线名称不能为空"));
            }
            if !timeline_ids.insert(tl.id.to_lowercase()) {
                return Err(StoreError::ProjectConflict("时间线 ID 重复"));
            }
            if !timeline_names.insert(tl.name.trim().to_lowercase()) {
                return Err(StoreError::ProjectConflict("时间线名称重复"));
            }
        }
        let mut checkpoints = HashSet::new();
        for cp in &manifest.checkpoints {
            if !checkpoints.insert(cp.id.as_str().to_lowercase()) {
                return Err(StoreError::ProjectConflict("阶段 ID 对应的批注目录重复"));
            }
            unique_items(&cp.items)?;
        }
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
        project_files::check_write_path(&self.path, &self.library, dest)
    }

    fn parent<'a>(&self, dest: &'a SafeRelPath, create: bool) -> Result<(Dir, &'a str)> {
        self.check_path(dest)?;
        project_files::parent(&self.dir, dest, create)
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
        let previous = tx
            .query_row(
                "SELECT id, manifest_json->>'$.checkpoints[0].id',
                    manifest_json<>?2 OR dir_status<>'online' FROM projects WHERE workspace_dir=?1",
                params![workspace, text],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, bool>(2)?,
                    ))
                },
            )
            .optional()?;
        if previous.as_ref().is_some_and(|(bound, _, _)| bound != id) {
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
        crate::indexer::head_changed(tx, &doc.manifest, previous)?;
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
            drift_status=CASE WHEN project_assets.source_hash IS excluded.source_hash THEN project_assets.drift_status END,
            working_hash=CASE WHEN project_assets.source_hash IS excluded.source_hash THEN project_assets.working_hash END",
            params![id, assets])?;
        for state in states {
            tx.prepare_cached(
                "UPDATE project_assets SET drift_status=json_extract(?4,'$'),working_hash=?5
                WHERE project_id=?1 AND asset_uid=?2 AND copied_to=?3",
            )?
            .execute(params![
                id,
                state.uid.as_str(),
                state.copied_to.as_str().trim_end_matches('/'),
                serde_json::to_string(&state.drift_status)?,
                state.working_hash.as_deref()
            ])?;
        }
        Ok(())
    }
}
