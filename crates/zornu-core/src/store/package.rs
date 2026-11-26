use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use cap_std::{ambient_authority, fs::Dir};
use zornu_types::{
    AssetForm, AssetManifest, AssetUid, DependencyLock, PackageReceipt, SafeRelPath,
};

use super::{Result, StoreError, scan};

pub(super) struct Tree {
    pub path: PathBuf,
    // Relative paths use '/' and include empty directories. None denotes a directory.
    pub entries: BTreeMap<String, Option<blake3::Hash>>,
    portable_names: HashSet<String>,
}

impl Tree {
    pub fn new(path: PathBuf) -> Result<Self> {
        fs::create_dir(&path)?;
        Ok(Self {
            path,
            entries: BTreeMap::new(),
            portable_names: HashSet::new(),
        })
    }

    pub fn directory(&mut self, name: &str) -> Result<()> {
        if self.entries.get(name) == Some(&None) {
            return Ok(());
        }
        for end in name
            .match_indices('/')
            .map(|(i, _)| i)
            .chain(std::iter::once(name.len()))
        {
            let prefix = &name[..end];
            if self.entries.get(prefix) != Some(&None) {
                if !self.portable_names.insert(prefix.to_lowercase()) {
                    return Err(StoreError::Layout("包内路径重名"));
                }
                fs::create_dir(self.path.join(prefix))?;
                self.entries.insert(prefix.to_owned(), None);
            }
        }
        Ok(())
    }

    pub fn file(&mut self, name: &str, input: impl Read, executable: bool) -> Result<()> {
        if let Some((parent, _)) = name.rsplit_once('/') {
            self.directory(parent)?;
        }
        if !self.portable_names.insert(name.to_lowercase()) {
            return Err(StoreError::Layout("包内路径重名"));
        }
        let output = fs::File::create_new(self.path.join(name))?;
        let hash = scan::copy(input, &output)?;
        #[cfg(unix)]
        if executable {
            use std::os::unix::fs::PermissionsExt;
            output.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        #[cfg(not(unix))]
        let _ = executable;
        self.entries.insert(name.to_owned(), Some(hash));
        Ok(())
    }

    fn digest(&self) -> String {
        let mut hash = blake3::Hasher::new_derive_key("ZORNU package tree v1");
        for (name, entry) in &self.entries {
            hash.update(&[u8::from(entry.is_some())]);
            hash.update(&(name.len() as u64).to_le_bytes());
            hash.update(name.as_bytes());
            if let Some(digest) = entry {
                hash.update(digest.as_bytes());
            }
        }
        hash.finalize().to_hex().to_string()
    }
}

enum Entry {
    Directory,
    File(cap_std::fs::File, bool),
}

/// Each source is opened relative to its directory handle, beneath the selected root.
fn walk(source: &Path, mut visit: impl FnMut(&str, Entry) -> Result<()>) -> Result<()> {
    super::plain_directory(source)?;
    let base = Dir::open_ambient_dir(source, ambient_authority())?;
    let mut pending = vec![(base, String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for child in dir.entries()? {
            let child = child?;
            let name = child
                .file_name()
                .into_string()
                .map_err(|_| StoreError::UnsafePath)?;
            scan::check(name.as_bytes())?;
            let rel: SafeRelPath = format!("{prefix}{name}").parse()?;
            let rel = rel.as_str();
            // A literal backslash in a Unix filename is not a portable directory separator.
            if name.contains('\\') {
                return Err(StoreError::UnsafePath);
            }
            let meta = dir.symlink_metadata(&name)?;
            #[cfg(windows)]
            if cap_std::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
                return Err(StoreError::UnsafePath);
            }
            if meta.is_dir() {
                visit(rel, Entry::Directory)?;
                pending.push((dir.open_dir(&name)?, format!("{rel}/")));
            } else if meta.is_file() {
                #[cfg(unix)]
                let executable = cap_std::fs::MetadataExt::mode(&meta) & 0o111 != 0;
                #[cfg(not(unix))]
                let executable = false;
                visit(rel, Entry::File(dir.open(&name)?, executable))?;
            } else {
                return Err(StoreError::UnsafePath);
            }
        }
    }
    Ok(())
}

pub(super) fn snapshot(source: &Path, output: PathBuf) -> Result<Tree> {
    let mut tree = Tree::new(output)?;
    walk(source, |rel, entry| match entry {
        Entry::Directory => tree.directory(rel),
        Entry::File(input, executable) => tree.file(rel, input, executable),
    })?;
    Ok(tree)
}

pub(super) fn check_installed(source: &Path, package: &Package) -> Result<()> {
    let mut count = 0;
    walk(source, |rel, entry| {
        let digest = match entry {
            Entry::Directory => None,
            Entry::File(file, _) => Some(blake3::Hasher::new().update_reader(file)?.finalize()),
        };
        if package.tree.entries.get(rel) != Some(&digest) {
            return Err(StoreError::ContentConflict(package.receipt.uid.clone()));
        }
        count += 1;
        Ok(())
    })?;
    if count != package.tree.entries.len() {
        return Err(StoreError::ContentConflict(package.receipt.uid.clone()));
    }
    Ok(())
}

pub(super) struct Package {
    pub tree: Tree,
    pub manifest: AssetManifest,
    pub raw: String,
    pub lock: DependencyLock,
    pub receipt: PackageReceipt,
}

impl Package {
    pub fn verify(tree: Tree) -> Result<Self> {
        let entries = &tree.entries;
        if !matches!(entries.get("asset.json"), Some(Some(_)))
            || !matches!(entries.get("AGENT_GUIDE.md"), Some(Some(_)))
            || entries.get("previews") != Some(&None)
        {
            return Err(StoreError::Layout(
                "需要 asset.json、AGENT_GUIDE.md 文件及 previews/ 目录",
            ));
        }
        let raw = super::metadata_text(&tree.path.join("asset.json"))?;
        let manifest: AssetManifest = scan::metadata(raw.as_bytes())?;
        let mut declared = HashSet::new();
        for f in &manifest.files {
            let name = f.path.as_str();
            if !name.starts_with("files/") {
                return Err(StoreError::Layout("清单 files 条目必须位于 files/ 目录内"));
            }
            if !declared.insert(name) {
                return Err(StoreError::Layout("清单重复声明了同一文件"));
            }
            let actual = entries.get(name).and_then(Option::as_ref);
            if actual.is_none() || blake3::Hash::from_hex(&f.blake3).ok().as_ref() != actual {
                return Err(StoreError::FileHash(name.to_owned()));
            }
        }
        for (path, kind) in entries {
            let allowed = match kind {
                Some(_) => {
                    matches!(
                        path.as_str(),
                        "asset.json" | "AGENT_GUIDE.md" | "dependencies.lock"
                    ) || path.starts_with("previews/")
                        || (path.starts_with("files/") && declared.contains(path.as_str()))
                }
                None => {
                    matches!(path.as_str(), "previews" | "files")
                        || path.starts_with("previews/")
                        || path.starts_with("files/")
                }
            };
            if !allowed {
                return Err(StoreError::Layout(if path.starts_with("files/") {
                    "files/ 中有未登记摘要的文件"
                } else {
                    "资产包包含标准结构外的未授权文件或目录"
                }));
            }
        }
        if matches!(
            manifest.form,
            AssetForm::Solid | AssetForm::Kit | AssetForm::Connector
        ) && declared.is_empty()
        {
            return Err(StoreError::Layout("成品、组件包或连接器需要声明载荷文件"));
        }
        if let Some(exec) = &manifest.execution
            && !matches!(entries.get(exec.entry.as_str()), Some(Some(_)))
        {
            return Err(StoreError::Layout("清单指定的执行入口文件缺失"));
        }
        let lock = if entries.contains_key("dependencies.lock") {
            scan::metadata(super::metadata_text(&tree.path.join("dependencies.lock"))?.as_bytes())?
        } else {
            DependencyLock::default()
        };
        let receipt = PackageReceipt {
            uid: format!("{}@{}", manifest.id, manifest.version).parse()?,
            content_hash: tree.digest(),
        };
        Ok(Self {
            tree,
            manifest,
            raw,
            lock,
            receipt,
        })
    }

    pub fn dependencies(&self) -> impl Iterator<Item = &AssetUid> {
        self.manifest.parent_uid.iter().chain(&self.lock.assets)
    }
}
