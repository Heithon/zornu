//! 项目副本和连接器产物的目标目录及原子发布。
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use cap_std::fs::{Dir, OpenOptions};
use zornu_types::SafeRelPath;

use crate::{
    store::{Result, StoreError},
    tree,
};

pub(crate) const MANIFEST: &str = "zornu.json";
pub(crate) const CONTROL: &str = ".zornu";

pub(crate) fn make_dir(parent: &Dir, name: &str) -> Result<Dir> {
    match parent.create_dir(name) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    tree::child_dir(parent, name)
}

// Resolve existing components (including NTFS short names), preserving a not-yet-created suffix.
fn physical_path(path: &Path) -> io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    for ancestor in path.ancestors() {
        match fs::canonicalize(ancestor) {
            Ok(real) => {
                return Ok(real.join(path.strip_prefix(ancestor).expect("ancestor of path")));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

fn reserved(path: &Path) -> bool {
    let mut names = path.iter();
    names
        .next()
        .is_some_and(|n| n.eq_ignore_ascii_case(CONTROL) || n.eq_ignore_ascii_case(MANIFEST))
        || path.iter().any(|n| n.eq_ignore_ascii_case(".git"))
}

pub(crate) fn check_write_path(
    workspace: &Path,
    library: &Path,
    output: &SafeRelPath,
) -> Result<()> {
    let rel = Path::new(output.as_str().trim_end_matches('/'));
    if reserved(rel) {
        return Err(StoreError::UnsafePath);
    }
    let root = fs::canonicalize(workspace)?;
    let library = physical_path(library)?;
    let dest = physical_path(&root.join(rel))?;
    let actual = dest
        .strip_prefix(&root)
        .map_err(|_| StoreError::UnsafePath)?;
    if reserved(actual) || dest.starts_with(&library) || library.starts_with(&dest) {
        return Err(StoreError::UnsafePath);
    }
    Ok(())
}

pub(crate) fn parent<'a>(
    root: &Dir,
    output: &'a SafeRelPath,
    create: bool,
) -> Result<(Dir, &'a str)> {
    let mut parts = output.as_str().trim_end_matches('/').split('/');
    let name = parts.next_back().expect("safe path has a component");
    let mut dir = root.try_clone()?;
    for part in parts {
        dir = if create {
            make_dir(&dir, part)?
        } else {
            tree::child_dir(&dir, part)?
        };
    }
    Ok((dir, name))
}

/// 指定项目内尚未占用的输出文件。持有父目录句柄直到提交结束。
pub struct ProjectOutput {
    parent: Dir,
    name: String,
}

impl ProjectOutput {
    pub fn open(workspace: &Path, library: &Path, output: &SafeRelPath) -> Result<Self> {
        if output.as_str().ends_with('/') {
            return Err(StoreError::UnsafePath);
        }
        let root = tree::ambient(workspace)?;
        check_write_path(workspace, library, output)?;
        let (parent, name) = parent(&root, output, true)?;
        match parent.symlink_metadata(name) {
            Ok(_) => {
                let error = io::Error::new(io::ErrorKind::AlreadyExists, "连接器输出已存在");
                return Err(error.into());
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        Ok(Self {
            parent,
            name: name.to_owned(),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// 在同一目录先写入完整文件，再以无覆盖重命名发布。
    pub fn publish(&self, source: &mut impl Read) -> io::Result<()> {
        // An 8.3 name cannot acquire a second, user-addressable NTFS short alias.
        let random = getrandom::u64().map_err(|e| io::Error::other(e.to_string()))?;
        let temp = format!("{:08x}.{:03x}", random as u32, (random >> 32) & 0xfff);
        if self.name.eq_ignore_ascii_case(&temp) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let mut out = self
            .parent
            .open_with(&temp, OpenOptions::new().write(true).create_new(true))?;
        let written = io::copy(source, &mut out).and_then(|_| out.sync_all());
        drop(out);
        if let Err(error) =
            written.and_then(|()| rename_new(&self.parent, &temp, &self.parent, &self.name))
        {
            self.parent.remove_file(&temp)?;
            return Err(error);
        }
        Ok(())
    }
}

pub(crate) fn rename_new(from: &Dir, old: &str, to: &Dir, new: &str) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{RenameFlags, renameat_with};
        Ok(renameat_with(from, old, to, new, RenameFlags::NOREPLACE)?)
    }
    #[cfg(windows)]
    {
        use std::{
            iter,
            os::windows::{ffi::OsStrExt, io::AsRawHandle},
        };
        use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, MoveFileExW};

        // cap-std keeps these parent directory handles open without share-delete.
        // MoveFileEx with flags=0 atomically rejects both existing files and directories.
        fn child(dir: &Dir, name: &str) -> io::Result<Vec<u16>> {
            let handle = dir.as_raw_handle();
            let need = unsafe { GetFinalPathNameByHandleW(handle, std::ptr::null_mut(), 0, 0) };
            if need == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut path = vec![0u16; need as usize];
            let n = unsafe { GetFinalPathNameByHandleW(handle, path.as_mut_ptr(), need, 0) };
            if n == 0 {
                return Err(io::Error::last_os_error());
            }
            if n >= need {
                return Err(io::ErrorKind::InvalidData.into());
            }
            path.truncate(n as usize);
            if !path.ends_with(&[u16::from(b'\\')]) {
                path.push(u16::from(b'\\'));
            }
            path.extend(
                std::ffi::OsStr::new(name)
                    .encode_wide()
                    .chain(iter::once(0)),
            );
            Ok(path)
        }
        let old_name = child(from, old)?;
        let new_name = child(to, new)?;
        if unsafe { MoveFileExW(old_name.as_ptr(), new_name.as_ptr(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_vendor = "apple",
        windows
    )))]
    {
        let _ = (from, old, to, new);
        Err(io::ErrorKind::Unsupported.into())
    }
}
