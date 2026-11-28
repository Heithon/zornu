//! 从发行工作流的精确资产和 SHA256SUMS 校验更新。
use std::{
    fs,
    io::{self, Cursor, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use reqwest::{Client, Url};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::Mutex;
use zornu_types::{UpdateState, UpdateStatus};

const RELEASE: &str = "https://api.github.com/repos/Heithon/zornu/releases/latest";
const TTL: u64 = 12 * 60 * 60;
const META_LIMIT: u64 = 2 * 1024 * 1024;
const BINARY_LIMIT: u64 = 64 * 1024 * 1024;

type Result<T> = std::result::Result<T, UpdateError>;
#[derive(Debug, Error)]
pub enum UpdateError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("已有进程在应用更新")]
    Busy,
    #[error("读取更新配置失败：{0}")]
    Config(#[from] toml::de::Error),
    #[error("发行元数据无效：{0}")]
    Json(#[from] serde_json::Error),
    #[error("获取发行包失败：{0}")]
    Network(#[from] reqwest::Error),
    #[error("发行版本号无效：{0}")]
    Version(#[from] semver::Error),
    #[error("平台或发行包格式不受支持")]
    Platform,
    #[error("发行包不完整或内容超过上限")]
    Package,
    #[error("发行包 SHA-256 校验失败")]
    Checksum,
    #[error("无效的 ZIP 文件：{0}")]
    Zip(#[from] zip::result::ZipError),
}

#[derive(Deserialize)]
struct Settings {
    check_updates: Option<bool>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

#[derive(Serialize, Deserialize)]
struct Cache {
    checked_at: u64,
    latest: String,
}

pub struct Updater {
    home: PathBuf,
    source: Url,
    current: Version,
    client: Client,
    // Serialize installs and checks. A running service keeps its applied receipt until restart.
    pending_restart: Mutex<Option<UpdateStatus>>,
}

impl Updater {
    pub fn new(home: &Path) -> Result<Self> {
        Self::with_source(home, Url::parse(RELEASE).expect("static releases URL"))
    }

    fn with_source(home: &Path, source: Url) -> Result<Self> {
        let client = Client::builder()
            .user_agent(concat!("ZORNU/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(30))
            .https_only(source.as_str() == RELEASE)
            .build()?;
        Ok(Self {
            home: home.to_owned(),
            source,
            client,
            current: Version::parse(env!("CARGO_PKG_VERSION"))?,
            pending_restart: Mutex::new(None),
        })
    }

    pub async fn check(&self, automatic: bool) -> Result<UpdateStatus> {
        self.check_inner(automatic, true).await
    }

    /// 忽略本地 12 小时缓存，实时请求远端 Release 元数据并刷新缓存。
    pub async fn refresh(&self) -> Result<UpdateStatus> {
        self.check_inner(false, false).await
    }

    async fn check_inner(&self, automatic: bool, allow_cache: bool) -> Result<UpdateStatus> {
        let pending = self.pending_restart.lock().await;
        if let Some(applied) = pending.as_ref() {
            return Ok(applied.clone());
        }
        if automatic && !self.enabled()? {
            return Ok(self.status(UpdateState::Disabled, None));
        }
        if allow_cache && let Some(cache) = self.cache()? {
            let now = now()?;
            if cache.checked_at <= now && now - cache.checked_at < TTL {
                return self.version_status(&cache.latest);
            }
        }
        let release = match self.latest().await {
            Err(UpdateError::Network(_)) => return Ok(self.status(UpdateState::Offline, None)),
            other => other?,
        };
        let version = release
            .tag_name
            .strip_prefix('v')
            .ok_or(UpdateError::Package)?;
        let status = self.version_status(version)?;
        fs::create_dir_all(&self.home)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.home)?;
        serde_json::to_writer(
            &mut temp,
            &Cache {
                checked_at: now()?,
                latest: version.to_owned(),
            },
        )?;
        temp.flush()?;
        temp.persist(self.home.join("update_cache.json"))
            .map_err(|err| err.error)?;
        Ok(status)
    }

    pub async fn apply(&self) -> Result<UpdateStatus> {
        let mut pending = self.pending_restart.lock().await;
        if let Some(applied) = pending.as_ref() {
            return Ok(applied.clone());
        }
        fs::create_dir_all(&self.home)?;
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.home.join("update.lock"))?;
        lock.try_lock().map_err(|err| match err {
            fs::TryLockError::WouldBlock => UpdateError::Busy,
            fs::TryLockError::Error(err) => UpdateError::Io(err),
        })?;
        // 更新操作重新读取可信发行端点。缓存只用于版本提示。
        let release = self.latest().await?;
        let version = release
            .tag_name
            .strip_prefix('v')
            .ok_or(UpdateError::Package)?;
        let mut status = self.version_status(version)?;
        if status.state != UpdateState::Available {
            return Ok(status);
        }
        let target = package_name(std::env::consts::OS, std::env::consts::ARCH)?;
        let archive_url = self.asset(&release, target)?;
        let sums_url = self.asset(&release, "SHA256SUMS.txt")?;
        let sums = self.get(sums_url, META_LIMIT).await?;
        let archive = self.get(archive_url, BINARY_LIMIT).await?;
        verify_checksum(&sums, target, &archive)?;
        let dir = tempfile::tempdir()?;
        let filename = if target.ends_with(".zip") {
            "zornu.exe"
        } else {
            "zornu"
        };
        let extracted = dir.path().join(filename);
        let mut file = fs::File::create_new(&extracted)?;
        extract(target, &archive, &mut file)?;
        file.sync_all()?;
        drop(file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&extracted, fs::Permissions::from_mode(0o755))?;
        }
        self_replace::self_replace(extracted)?;
        status.state = UpdateState::Applied;
        *pending = Some(status.clone());
        Ok(status)
    }

    fn enabled(&self) -> Result<bool> {
        match fs::read_to_string(self.home.join("config.toml")) {
            Ok(raw) => Ok(toml::from_str::<Settings>(&raw)?.check_updates != Some(false)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(err) => Err(err.into()),
        }
    }

    fn cache(&self) -> Result<Option<Cache>> {
        match fs::read(self.home.join("update_cache.json")) {
            Ok(raw) => Ok(Some(serde_json::from_slice(&raw)?)),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    fn version_status(&self, version: &str) -> Result<UpdateStatus> {
        let latest = Version::parse(version)?;
        let state = if latest > self.current {
            UpdateState::Available
        } else {
            UpdateState::Current
        };
        Ok(self.status(state, Some(latest.to_string())))
    }

    fn status(&self, state: UpdateState, latest: Option<String>) -> UpdateStatus {
        UpdateStatus {
            state,
            current: self.current.to_string(),
            latest,
        }
    }

    async fn latest(&self) -> Result<Release> {
        let bytes = self.get(self.source.clone(), META_LIMIT).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn asset(&self, release: &Release, name: &str) -> Result<Url> {
        let mut matches = release.assets.iter().filter(|a| a.name == name);
        let asset = matches.next().ok_or(UpdateError::Package)?;
        if matches.next().is_some() {
            return Err(UpdateError::Package);
        }
        let url = Url::parse(&asset.browser_download_url).map_err(|_| UpdateError::Package)?;
        let official = self.source.as_str() == RELEASE;
        let expected = format!(
            "/Heithon/zornu/releases/download/{}/{}",
            release.tag_name, name
        );
        if (official
            && !(url.scheme() == "https"
                && url.host_str() == Some("github.com")
                && url.path() == expected))
            || (!official && url.origin() != self.source.origin())
        {
            return Err(UpdateError::Package);
        }
        Ok(url)
    }

    async fn get(&self, url: Url, limit: u64) -> Result<Vec<u8>> {
        let mut response = self.client.get(url).send().await?.error_for_status()?;
        if response.content_length().is_some_and(|len| len > limit) {
            return Err(UpdateError::Package);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if (bytes.len() + chunk.len()) as u64 > limit {
                return Err(UpdateError::Package);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

fn now() -> io::Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs())
}

fn package_name(os: &str, arch: &str) -> Result<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Ok("zornu-x86_64-pc-windows-msvc.zip"),
        ("macos", "aarch64") => Ok("zornu-aarch64-apple-darwin.tar.gz"),
        ("macos", "x86_64") => Ok("zornu-x86_64-apple-darwin.tar.gz"),
        ("linux", "x86_64") => Ok("zornu-x86_64-unknown-linux-gnu.tar.gz"),
        _ => Err(UpdateError::Platform),
    }
}

fn verify_checksum(sums: &[u8], target: &str, bytes: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(sums).map_err(|_| UpdateError::Checksum)?;
    let mut matching = text.lines().filter_map(|line| {
        let (hash, name) = line.split_once(' ')?;
        (name.trim_start().trim_start_matches('*') == target).then_some(hash)
    });
    let expected = matching.next().ok_or(UpdateError::Checksum)?;
    let digest: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if matching.next().is_some() || !expected.eq_ignore_ascii_case(&digest) {
        return Err(UpdateError::Checksum);
    }
    Ok(())
}

fn extract(name: &str, bytes: &[u8], output: &mut fs::File) -> Result<()> {
    if name.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
        if zip.len() != 1 {
            return Err(UpdateError::Package);
        }
        let file = zip.by_index(0)?;
        if file.name()? != "zornu.exe" || !file.is_file() || file.is_symlink() {
            return Err(UpdateError::Package);
        }
        return copy_binary(file, output);
    }
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut items = tar.entries()?;
    {
        let file = items.next().ok_or(UpdateError::Package)??;
        if file.path()?.as_ref() != Path::new("zornu") || !file.header().entry_type().is_file() {
            return Err(UpdateError::Package);
        }
        copy_binary(file, output)?;
    }
    if items.next().transpose()?.is_some() {
        return Err(UpdateError::Package);
    }
    Ok(())
}

fn copy_binary(reader: impl Read, output: &mut fs::File) -> Result<()> {
    let size = io::copy(&mut reader.take(BINARY_LIMIT + 1), output)?;
    if size == 0 || size > BINARY_LIMIT {
        return Err(UpdateError::Package);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
