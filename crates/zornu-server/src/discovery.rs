use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Record {
    port: u16,
    instance: String,
}

pub const INSTANCE_HEADER: &str = "x-zornu-instance";

#[derive(Debug, PartialEq, Eq)]
pub struct LocalEndpoint {
    pub address: SocketAddr,
    pub instance: String,
}

pub(crate) struct Instance {
    _lock: File,
    record: PathBuf,
    pub(crate) id: String,
}

impl Instance {
    pub(crate) fn register(home: &Path, address: SocketAddr) -> Result<Self> {
        ensure!(
            address.ip() == Ipv4Addr::LOCALHOST,
            "工作台须绑定到 127.0.0.1"
        );
        fs::create_dir_all(home)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(home.join("server.lock"))?;
        lock.try_lock().context("该 ZORNU_HOME 已有工作台服务")?;
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!("无法生成本机实例标识"))?;
        let id = format!("{:032x}", u128::from_le_bytes(random));
        let record = home.join("server.json");
        let mut temp = tempfile::NamedTempFile::new_in(home)?;
        serde_json::to_writer(
            &mut temp,
            &Record {
                port: address.port(),
                instance: id.clone(),
            },
        )?;
        temp.flush()?;
        temp.persist(&record)?;
        Ok(Self {
            _lock: lock,
            record,
            id,
        })
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // The lock is still held, so this record cannot belong to a newer server.
        if let Err(error) = fs::remove_file(&self.record)
            && error.kind() != ErrorKind::NotFound
        {
            eprintln!("清理本机服务记录失败：{error}");
        }
    }
}

fn server_holds_lock(home: &Path) -> std::io::Result<bool> {
    let lock = match File::options()
        .read(true)
        .write(true)
        .open(home.join("server.lock"))
    {
        Ok(lock) => lock,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    match lock.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(err)) => Err(err),
    }
}

/// Find the loopback server for this home, including ephemeral serve ports.
pub async fn local_endpoint(home: &Path) -> Result<Option<LocalEndpoint>> {
    if !server_holds_lock(home)? {
        return Ok(None);
    }
    let data = match tokio::fs::read(home.join("server.json")).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let record: Record = serde_json::from_slice(&data).context("本机服务记录无效")?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, record.port));
    let url = format!("http://{address}/api/health");
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(1))
        .build()?;
    match client.get(url).send().await {
        Ok(response)
            if response.status().is_success()
                && response
                    .headers()
                    .get(INSTANCE_HEADER)
                    .and_then(|h| h.to_str().ok())
                    == Some(record.instance.as_str()) =>
        {
            Ok(Some(LocalEndpoint {
                address,
                instance: record.instance,
            }))
        }
        Ok(_) => Ok(None),
        Err(error) if error.is_connect() || !server_holds_lock(home)? => Ok(None),
        Err(error) => Err(anyhow::Error::new(error).context("无法核实本机工作台状态")),
    }
}
