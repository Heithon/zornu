//! 自包含资产包的验证、不可变存储和跨库分享。
mod archive;
mod inspect;
mod package;
pub(crate) mod scan;

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use thiserror::Error;
use zornu_types::{AssetUid, BoundaryError, PackageReceipt, SafeRelPath};

use crate::db;
use package::{Package, check_installed, snapshot};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Db(#[from] db::DbError),
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(transparent)]
    Archive(#[from] zip::result::ZipError),
    #[error(transparent)]
    Boundary(#[from] BoundaryError),
    #[error("无效的 JSON 清单（行 {line}，列 {column}）")]
    Json { line: usize, column: usize },
    #[error("资产包包含越界路径、链接或非普通文件")]
    UnsafePath,
    #[error("资产包结构无效：{0}")]
    Layout(&'static str),
    #[error("文件缺失或 BLAKE3 摘要不符：{0}")]
    FileHash(String),
    #[error("资产包包含疑似明文凭据")]
    Secret,
    #[error("资产 {0} 的目录与预期内容不一致")]
    ContentConflict(AssetUid),
    #[error("库中找不到资产 {0}")]
    MissingAsset(AssetUid),
    #[error("项目资产操作冲突：{0}")]
    ProjectConflict(&'static str),
    #[error("找不到已登记的项目")]
    UnknownProject,
    #[error("找不到指定的阶段节点或交付物")]
    UnknownDeliverable,
    #[error("找不到指定的批注")]
    UnknownFeedback,
    #[error("无效的批注：{0}")]
    InvalidFeedback(&'static str),
    #[error("项目监听失败：{0}")]
    Watch(#[from] notify_debouncer_mini::notify::Error),
    #[error("目标 {0:?} 的项目副本已修改，请显式确认覆盖")]
    LocalChanges(SafeRelPath),
}

impl From<serde_json::Error> for StoreError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json {
            line: value.line(),
            column: value.column(),
        }
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

pub(crate) fn indexed_hash(db: &Connection, uid: &AssetUid) -> rusqlite::Result<Option<String>> {
    db.prepare_cached("SELECT content_hash FROM assets WHERE uid=?")?
        .query_row([uid.as_str()], |r| r.get(0))
        .optional()
}

pub(crate) const METADATA_LIMIT: u64 = 16 << 20;

fn metadata_text(path: &Path) -> Result<String> {
    let mut text = String::new();
    fs::File::open(path)?
        .take(METADATA_LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > METADATA_LIMIT {
        return Err(StoreError::Layout("元数据文件超过 16 MiB"));
    }
    Ok(text)
}

pub(crate) fn plain_directory(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
        return Err(StoreError::UnsafePath);
    }
    if !meta.is_dir() {
        return Err(StoreError::UnsafePath);
    }
    Ok(())
}

fn existing_directory(path: &Path) -> Result<bool> {
    match plain_directory(path) {
        Ok(()) => Ok(true),
        Err(StoreError::Io(e)) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn package_path(root: &Path, uid: &AssetUid) -> Result<PathBuf> {
    let (id, version) = uid.parts();
    let parent = root.join(id);
    existing_directory(&parent)?;
    Ok(parent.join(version))
}

pub struct AssetStore {
    pub(crate) root: PathBuf,
    pub(crate) db: Connection,
}

impl AssetStore {
    pub fn open() -> Result<Self> {
        Self::open_in(&db::data_home()?)
    }

    pub fn open_in(home: &Path) -> Result<Self> {
        let db = db::open_in(home)?;
        let root = home.join("store");
        fs::create_dir_all(&root)?;
        plain_directory(&root)?;
        let store = Self {
            root: dunce::canonicalize(&root)?,
            db,
        };
        if existing_directory(&store.root.join(".staging"))? {
            let _lock = store.lock()?;
            recover(&store.db, &store.root)?;
        }
        Ok(store)
    }

    fn lock(&self) -> Result<fs::File> {
        let f = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join(".write.lock"))?;
        f.lock()?;
        Ok(f)
    }

    fn staged<T>(
        &mut self,
        op: impl FnOnce(&mut Connection, &Path, &Path) -> Result<T>,
    ) -> Result<T> {
        let _lock = self.lock()?;
        recover(&self.db, &self.root)?;
        let stage = self.root.join(".staging");
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(&stage)?;
        #[cfg(not(unix))]
        fs::create_dir(&stage)?;
        let result = op(&mut self.db, &self.root, &stage);
        recover(&self.db, &self.root)?;
        result
    }

    pub fn register(&mut self, source: &Path) -> Result<PackageReceipt> {
        if crate::tree::within(&self.root, source)? {
            return Err(StoreError::UnsafePath);
        }
        self.staged(|db, root, stage| {
            let package = Package::verify(snapshot(source, stage.join("input"))?)?;
            publish(db, root, stage, std::slice::from_ref(&package))?;
            Ok(package.receipt)
        })
    }
}

// The intent is durable before the first rename. SQLite commit decides whether published
// directories survive an interrupted import. Staging is private to the process holding the lock.
fn recover(db: &Connection, root: &Path) -> Result<()> {
    let stage = root.join(".staging");
    if !existing_directory(&stage)? {
        return Ok(());
    }
    let intent = stage.join("publish.json");
    if intent.try_exists()? {
        let moves: Vec<(SafeRelPath, AssetUid)> = serde_json::from_reader(fs::File::open(intent)?)?;
        for (source, uid) in moves {
            if stage.join(source.as_str()).try_exists()? {
                continue;
            }
            let target = package_path(root, &uid)?;
            // A journal entry may name a committed directory with different casing.
            let (id, version) = uid.parts();
            let committed: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM assets WHERE id=? COLLATE NOCASE AND version=? COLLATE NOCASE)",
                [id, version],
                |r| r.get(0),
            )?;
            if !committed && existing_directory(&target)? {
                fs::remove_dir_all(&target)?;
                match fs::remove_dir(target.parent().expect("asset version has a parent")) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
    fs::remove_dir_all(stage)?;
    Ok(())
}

fn publish(db: &mut Connection, root: &Path, stage: &Path, packages: &[Package]) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut pending = Vec::new();
    for p in packages {
        let target = package_path(root, &p.receipt.uid)?;
        if existing_directory(&target)? {
            check_installed(&target, p)?;
        } else {
            pending.push((p, target));
        }
        db::index_manifest(&tx, &p.manifest, &p.raw, &p.receipt.content_hash)?;
    }
    let mut intent = fs::File::create_new(stage.join("publish.tmp"))?;
    serde_json::to_writer(
        &mut intent,
        &pending
            .iter()
            .map(|(p, _)| {
                (
                    p.tree.path.strip_prefix(stage).expect("package is staged"),
                    &p.receipt.uid,
                )
            })
            .collect::<Vec<_>>(),
    )?;
    intent.flush()?;
    intent.sync_all()?;
    drop(intent);
    fs::rename(stage.join("publish.tmp"), stage.join("publish.json"))?;
    for (p, target) in pending {
        fs::create_dir_all(target.parent().expect("asset version has a parent"))?;
        // Two UIDs can designate the same filesystem path on a case-insensitive volume.
        if existing_directory(&target)? {
            return Err(StoreError::ContentConflict(p.receipt.uid.clone()));
        }
        fs::rename(&p.tree.path, target)?;
    }
    tx.commit()?;
    Ok(())
}
