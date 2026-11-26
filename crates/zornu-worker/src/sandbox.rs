//! 连接器通过 stdin 接收 JSON 参数，向 ZORNU_OUTPUT_PATH 写入约定的产物。
use std::{
    collections::BTreeMap,
    io::{self, Seek},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use serde_json::Value;
use zeroize::Zeroizing;
use zornu_core::{project_files::ProjectOutput, store::StoreError};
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
    let home = zornu_core::db::data_home().map_err(io::Error::other)?;
    call_in(&home, package, asset, workspace, params, output, secrets).await
}

/// 调用连接器，并保护当前工作台使用的资产库目录。
pub async fn call_in(
    home: &Path,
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
    let home = home.to_owned();
    let stop = Arc::new(AtomicBool::new(false));
    let _on_drop = Cancel(Arc::clone(&stop));
    tokio::task::spawn_blocking(move || {
        let dest = ProjectOutput::open(&workspace, &home, &output).map_err(|e| match e {
            StoreError::UnsafePath => WorkerError::Workspace,
            StoreError::Io(io) => WorkerError::Io(io),
            other => WorkerError::Io(io::Error::other(other)),
        })?;
        let stage = tempfile::Builder::new()
            .prefix("zornu-connector-")
            .tempdir()?;
        let filename = stage.path().join(dest.name());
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
            dest.name(),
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
        dest.publish(&mut file)?;
        Ok(ConnectorReceipt {
            output,
            stdout,
            stderr,
        })
    })
    .await
    .map_err(io::Error::other)?
}
