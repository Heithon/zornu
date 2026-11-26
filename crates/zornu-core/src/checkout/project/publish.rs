use std::{
    fs,
    io::{self, Write},
};

use cap_std::fs::Dir;
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use zornu_types::{ProjectCopyStatus, SafeRelPath};

use super::{CopyPlan, Document, MANIFEST, Target, Workspace, create, exists};
use crate::{
    store::{Result, StoreError},
    tree,
};

// Only the library owns the intent. Project files cannot nominate a directory for rollback.
#[derive(Serialize, Deserialize)]
struct Intent {
    stage: String,
    copy: Option<(SafeRelPath, String)>,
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
        match to.symlink_metadata(new) {
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        from.rename(old, to, new)
    }
}

#[cfg(windows)]
fn unlink_entry(dir: &Dir, name: &std::ffi::OsStr) -> io::Result<()> {
    use std::{mem::size_of, os::windows::io::AsRawHandle};

    use cap_std::fs::{OpenOptions, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
        FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO_EX,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FileDispositionInfoEx,
        SetFileInformationByHandle,
    };

    let handle = dir.open_with(
        name,
        OpenOptions::new()
            .access_mode(DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT),
    )?;
    let info = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    let ok = unsafe {
        SetFileInformationByHandle(
            handle.as_raw_handle(),
            FileDispositionInfoEx,
            (&raw const info).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn remove_staged_tree(root: &Dir, name: &str) -> io::Result<()> {
    use std::ffi::OsStr;

    use cap_fs_ext::DirExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    let top = root.symlink_metadata(name)?;
    if cap_std::fs::MetadataExt::file_attributes(&top) & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || !top.is_dir()
    {
        return unlink_entry(root, OsStr::new(name));
    }
    let mut stack = vec![root.open_dir_nofollow(name)?];
    let mut dirs = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in dir.entries()? {
            let child = entry?.file_name();
            let meta = dir.symlink_metadata(&child)?;
            if cap_std::fs::MetadataExt::file_attributes(&meta) & FILE_ATTRIBUTE_REPARSE_POINT == 0
                && meta.is_dir()
            {
                let sub = dir.open_dir_nofollow(&child)?;
                dirs.push((dir.try_clone()?, child));
                stack.push(sub);
            } else {
                unlink_entry(&dir, &child)?;
            }
        }
    }
    while let Some((parent, child)) = dirs.pop() {
        unlink_entry(&parent, &child)?;
    }
    unlink_entry(root, OsStr::new(name))
}

impl Workspace {
    fn begin(&self, plan: Option<&CopyPlan<'_>>) -> Result<(Intent, Dir)> {
        let mut marker = tempfile::Builder::new()
            .prefix("checkout-")
            .tempfile_in(self.journal_path.parent().expect("journal in store"))?;
        let name = marker
            .path()
            .file_name()
            .expect("temporary name")
            .to_str()
            .expect("ASCII temporary name");
        let intent = Intent {
            stage: name.to_owned(),
            copy: plan.map(|p| (p.dest.clone(), p.hash.to_owned())),
        };
        serde_json::to_writer(&mut marker, &intent)?;
        marker.flush()?;
        marker.as_file().sync_all()?;
        let name = intent.stage.as_str();
        #[cfg(unix)]
        {
            use cap_std::fs::{DirBuilder, DirBuilderExt};
            self.control
                .create_dir_with(name, DirBuilder::new().mode(0o700))?;
        }
        #[cfg(not(unix))]
        self.control.create_dir(name)?;
        let stage = tree::child_dir(&self.control, name)?;
        if let Err(e) = marker.persist_noclobber(&self.journal_path) {
            self.control.remove_dir(&intent.stage)?;
            return Err(e.error.into());
        }
        Ok((intent, stage))
    }

    fn finish(&self, intent: &Intent) -> Result<()> {
        let name = intent.stage.as_str();
        let done = format!("{name}.done");
        if exists(&self.control, name)? {
            rename_new(&self.control, name, &self.control, &done)?;
        }
        if exists(&self.control, &done)? {
            #[cfg(windows)]
            remove_staged_tree(&self.control, &done)?;
            #[cfg(not(windows))]
            self.control.remove_dir_all(&done)?;
        }
        fs::remove_file(&self.journal_path)?;
        Ok(())
    }

    pub(crate) fn recover(&self, db: &mut Connection) -> Result<()> {
        let journal = match fs::File::open(&self.journal_path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        let intent: Intent = serde_json::from_reader(journal)?;
        let name = intent.stage.as_str();
        if !name
            .strip_prefix("checkout-")
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err(StoreError::Layout("复制事务的临时目录名无效"));
        }
        if exists(&self.control, name)? {
            let stage = tree::child_dir(&self.control, name)?;
            if exists(&stage, "ready")? {
                if !exists(&stage, "next")? {
                    // The manifest rename committed the disk state. Rebuild the derived index.
                    let doc = self.read()?;
                    self.sync(db, &doc, &self.statuses(&doc)?)?;
                } else if let Some((dest, hash)) = &intent.copy {
                    if !exists(&stage, "copy")?
                        && let Some(current) = self.copy_dir(dest)?
                    {
                        if tree::working_hash(&current)? != *hash {
                            return Err(StoreError::ProjectConflict(
                                "复制中断后目标又被修改，请先移开该目录以保留新改动，再重试",
                            ));
                        }
                        drop(current);
                        let (parent, leaf) = self.parent(dest, false)?;
                        rename_new(&parent, leaf, &stage, "copy")?;
                    }
                    if exists(&stage, "old")? {
                        let (parent, leaf) = self.parent(dest, true)?;
                        rename_new(&stage, "old", &parent, leaf)?;
                    }
                }
            }
        }
        self.finish(&intent)
    }

    pub(crate) fn save(
        &self,
        db: &mut Connection,
        doc: &Document,
        plan: Option<&CopyPlan<'_>>,
        states: &[ProjectCopyStatus],
    ) -> Result<()> {
        if plan.is_none() && !doc.changed {
            return self.sync(db, doc, states);
        }
        let text = doc.encoded()?;
        if text.len() as u64 > crate::store::METADATA_LIMIT {
            return Err(StoreError::Layout("项目清单超过 16 MiB"));
        }
        let (intent, stage) = self.begin(plan)?;
        let publish = (|| -> Result<()> {
            if let Some(p) = plan {
                stage.create_dir("copy")?;
                let copy = tree::child_dir(&stage, "copy")?;
                tree::copy_to(&p.source, &copy)?;
                if tree::working_hash(&copy)? != p.hash {
                    return Err(StoreError::ProjectConflict("资产库目录与索引摘要不符"));
                }
            }
            create(&stage, "next", text.as_bytes())?;
            // Retain the original manifest's access mode on replacement.
            stage.set_permissions("next", self.dir.metadata(MANIFEST)?.permissions())?;
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            self.index(&tx, doc, &text, states)?;
            self.unchanged(doc)?;
            create(&stage, "ready", b"")?;
            if let Some(p) = plan {
                let (parent, leaf) = self.parent(p.dest, true)?;
                match p.target {
                    Target::Vacant => {}
                    Target::Empty | Target::Tracked => {
                        drop(tree::child_dir(&parent, leaf)?);
                        rename_new(&parent, leaf, &stage, "old")?;
                        let old = tree::child_dir(&stage, "old")?;
                        if matches!(p.target, Target::Empty)
                            && old.entries()?.next().transpose()?.is_some()
                        {
                            return Err(StoreError::ProjectConflict(
                                "复制期间目标目录出现了项目文件",
                            ));
                        }
                    }
                }
                rename_new(&stage, "copy", &parent, leaf)?;
            }
            self.unchanged(doc)?;
            stage.rename("next", &self.dir, MANIFEST)?;
            tx.commit()?;
            Ok(())
        })();
        drop(stage);
        match publish {
            Ok(()) => self.finish(&intent),
            Err(e) => {
                self.recover(db)?;
                Err(e)
            }
        }
    }
}
