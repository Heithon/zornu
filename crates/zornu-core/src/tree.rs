use std::{
    collections::BTreeMap,
    io::{self, Seek},
    path::Path,
};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, File, Metadata, OpenOptions},
};
use zornu_types::SafeRelPath;

use crate::store::{Result, StoreError};

pub(crate) fn plain(meta: &Metadata) -> Result<()> {
    #[cfg(windows)]
    if cap_std::fs::MetadataExt::file_attributes(meta) & 0x400 != 0 {
        return Err(StoreError::UnsafePath);
    }
    if !meta.is_dir() && !meta.is_file() {
        return Err(StoreError::UnsafePath);
    }
    Ok(())
}

pub(crate) fn child_dir(parent: &Dir, name: &str) -> Result<Dir> {
    plain(&parent.symlink_metadata(name)?)?;
    Ok(parent.open_dir_nofollow(name)?)
}

pub(crate) fn ambient(path: &Path) -> Result<Dir> {
    crate::store::plain_directory(path)?;
    Ok(Dir::open_ambient_dir(path, ambient_authority())?)
}

pub(crate) enum Entry {
    Directory,
    File(File, bool),
}

impl Entry {
    pub(crate) fn content_hash(self) -> io::Result<Option<blake3::Hash>> {
        match self {
            Self::Directory => Ok(None),
            Self::File(file, _) => Ok(Some(blake3::Hasher::new().update_reader(file)?.finalize())),
        }
    }
}

pub(crate) fn walk(base: &Dir, mut visit: impl FnMut(&str, Entry) -> Result<()>) -> Result<()> {
    let mut pending = vec![(base.try_clone()?, String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for child in dir.entries()? {
            let name = child?
                .file_name()
                .into_string()
                .map_err(|_| StoreError::UnsafePath)?;
            if name.contains('\\') {
                return Err(StoreError::UnsafePath);
            }
            let rel: SafeRelPath = format!("{prefix}{name}").parse()?;
            let rel = rel.as_str();
            let meta = dir.symlink_metadata(&name)?;
            plain(&meta)?;
            if meta.is_dir() {
                visit(rel, Entry::Directory)?;
                pending.push((dir.open_dir_nofollow(&name)?, format!("{rel}/")));
            } else {
                let f = dir.open_with(
                    &name,
                    OpenOptions::new().read(true).follow(FollowSymlinks::No),
                )?;
                #[cfg(unix)]
                let executable = cap_std::fs::MetadataExt::mode(&meta) & 0o111 != 0;
                #[cfg(not(unix))]
                let executable = false;
                visit(rel, Entry::File(f, executable))?;
            }
        }
    }
    Ok(())
}

pub(crate) fn digest(entries: &BTreeMap<String, Option<blake3::Hash>>) -> String {
    let mut hash = blake3::Hasher::new_derive_key("ZORNU package tree v1");
    for (name, entry) in entries {
        hash.update(&[u8::from(entry.is_some())]);
        hash.update(&(name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        if let Some(digest) = entry {
            hash.update(digest.as_bytes());
        }
    }
    hash.finalize().to_hex().to_string()
}

pub(crate) fn working_hash(dir: &Dir) -> Result<String> {
    let mut entries = BTreeMap::new();
    walk(dir, |name, entry| {
        entries.insert(name.to_owned(), entry.content_hash()?);
        Ok(())
    })?;
    Ok(digest(&entries))
}

/// Clone from the already opened source. A cross-volume or unsupported clone falls back to copying.
pub(crate) fn copy_to(source: &Dir, dest: &Dir) -> Result<()> {
    walk(source, |name, entry| {
        match entry {
            Entry::Directory => dest.create_dir(name)?,
            Entry::File(file, executable) => {
                let mut src = file.into_std();
                match reflink_copy::reflink_file_to_dir(&src, dest, name) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(e.into()),
                    Err(_) => {
                        let mut output =
                            dest.open_with(name, OpenOptions::new().write(true).create_new(true))?;
                        src.rewind()?;
                        io::copy(&mut src, &mut output)?;
                    }
                }
                #[cfg(unix)]
                {
                    use cap_std::fs::{Permissions, PermissionsExt};
                    let mode = if executable { 0o755 } else { 0o644 };
                    dest.set_permissions(name, Permissions::from_mode(mode))?;
                }
                #[cfg(windows)]
                {
                    let _ = executable;
                    let mut permissions = dest.metadata(name)?.permissions();
                    if permissions.readonly() {
                        permissions.set_readonly(false);
                        dest.set_permissions(name, permissions)?;
                    }
                }
            }
        }
        Ok(())
    })
}
