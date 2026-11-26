//! 连接器通过 stdin 接收 JSON 参数，向 ZORNU_OUTPUT_PATH 写入约定的产物。
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Seek},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use serde_json::Value;
use zeroize::Zeroizing;
use zornu_types::{AssetForm, AssetManifest, ConnectorReceipt, SafeRelPath};

use crate::{Result, WorkerError, runtime, scrubber::Scrubber, supervisor::collect};

struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub async fn call(
    package: &Path,
    asset: &AssetManifest,
    workspace: &Path,
    params: BTreeMap<String, Value>,
    output: &SafeRelPath,
    secrets: BTreeMap<String, Zeroizing<String>>,
) -> Result<ConnectorReceipt> {
    if asset.form != AssetForm::Connector {
        return Err(WorkerError::NotConnector);
    }
    let spec = asset.execution.as_ref().ok_or(WorkerError::NotConnector)?;
    let root = dunce::canonicalize(package)?;
    let entry = dunce::canonicalize(root.join(spec.entry.as_str()))?;
    if !entry.starts_with(&root) || !entry.is_file() {
        return Err(WorkerError::NotConnector);
    }
    let bytes = runtime::parameters(asset, params)?;
    let shell = runtime::command(&spec.driver, &entry)?;
    let timeout = spec
        .timeout_sec
        .map(|secs| Duration::from_secs(secs.into()));
    let output = output.clone();
    let workspace = workspace.to_owned();
    let stop = Arc::new(AtomicBool::new(false));
    let _on_drop = Cancel(Arc::clone(&stop));
    tokio::task::spawn_blocking(move || {
        let dest = Destination::open(&workspace, &output)?;
        let stage = tempfile::Builder::new()
            .prefix("zornu-connector-")
            .tempdir()?;
        let filename = stage.path().join(&dest.name);
        let scrubber = Arc::new(Scrubber::new(secrets.values().map(|s| s.as_str()))?);
        let mut shell = shell;
        runtime::clean_env(&mut shell);
        shell
            .current_dir(stage.path())
            .env("ZORNU_OUTPUT_PATH", &filename);
        for (name, value) in &secrets {
            shell.env(name, value.as_str());
        }
        let (stdout, stderr) = collect(shell, bytes, &scrubber, &stop, timeout)?;
        drop(secrets);
        let staged = Dir::open_ambient_dir(stage.path(), ambient_authority())?;
        let file = staged.open_with(
            &dest.name,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )?;
        if !file.metadata()?.is_file() {
            return Err(WorkerError::Workspace);
        }
        let mut file = file.into_std();
        if scrubber.contains_secret(&mut file)? {
            return Err(WorkerError::SecretInOutput);
        }
        file.rewind()?;
        if stop.load(Ordering::Acquire) {
            return Err(WorkerError::Cancelled);
        }
        dest.publish(&mut file, stage.path())?;
        Ok(ConnectorReceipt {
            output,
            stdout,
            stderr,
        })
    })
    .await
    .map_err(io::Error::other)?
}

struct Destination {
    parent: Dir,
    name: PathBuf,
}
impl Destination {
    fn open(workspace: &Path, output: &SafeRelPath) -> Result<Self> {
        if output.as_str().ends_with('/') {
            return Err(WorkerError::Workspace);
        }
        let path = Path::new(output.as_str());
        let name = PathBuf::from(path.file_name().ok_or(WorkerError::Workspace)?);
        let mut parent =
            Dir::open_ambient_dir(dunce::canonicalize(workspace)?, ambient_authority())?;
        for segment in path.parent().ok_or(WorkerError::Workspace)?.components() {
            let part = segment.as_os_str();
            match parent.create_dir(part) {
                Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err.into()),
                _ => {}
            }
            #[cfg(windows)]
            if cap_std::fs::MetadataExt::file_attributes(&parent.symlink_metadata(part)?) & 0x400
                != 0
            {
                return Err(WorkerError::Workspace);
            }
            parent = parent.open_dir_nofollow(part)?;
        }
        Ok(Self { parent, name })
    }

    fn publish(&self, source: &mut fs::File, stage: &Path) -> Result<()> {
        // 使用同一目标目录句柄完成无覆盖发布，阻断父目录换链。
        let temp = stage.file_name().expect("tempdir has a name");
        let mut out = self
            .parent
            .open_with(temp, OpenOptions::new().write(true).create_new(true))?;
        let result = (|| -> io::Result<()> {
            io::copy(source, &mut out)?;
            out.sync_all()?;
            drop(out);
            self.parent.hard_link(temp, &self.parent, &self.name)
        })();
        let cleanup = self.parent.remove_file(temp);
        result?;
        cleanup?;
        Ok(())
    }
}
