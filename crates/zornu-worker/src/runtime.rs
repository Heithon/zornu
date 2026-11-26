use semver::Version;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env,
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
use zornu_types::{AssetManifest, Driver};

use crate::{Result, WorkerError, scrubber::Scrubber, supervisor::collect};

/// 仅检查宿主 PATH 中固定的运行时；清单内名称或命令不会进入进程创建入口。
pub fn probe() -> Result<BTreeMap<String, Version>> {
    let dir = tempfile::tempdir()?;
    let scrubber = Arc::new(Scrubber::new(std::iter::empty())?);
    let mut versions = BTreeMap::new();
    for (tool, argument) in [
        ("uv", "--version"),
        ("node", "--version"),
        ("blender", "--version"),
        ("ffmpeg", "-version"),
        ("ffprobe", "-version"),
        ("pnpm", "--version"),
    ] {
        let Some(binary) = executable(tool) else {
            continue;
        };
        let mut cmd = Command::new(binary);
        clean_env(&mut cmd);
        cmd.current_dir(dir.path())
            .arg(argument)
            .env("COREPACK_ENABLE_NETWORK", "0");
        let (out, _) = collect(
            cmd,
            Vec::new(),
            &scrubber,
            &AtomicBool::new(false),
            Some(Duration::from_secs(8)),
        )?;
        if let Some(version) = parse_version(tool, &out) {
            versions.insert(tool.to_owned(), version);
        }
    }
    Ok(versions)
}

fn parse_version(tool: &str, text: &str) -> Option<Version> {
    let mut words = text.lines().next()?.split_whitespace();
    let raw = match tool {
        "ffmpeg" | "ffprobe" => words.nth(2)?,
        "blender" | "uv" => words.nth(1)?,
        _ => words.next()?,
    }
    .trim_start_matches('v');
    if let Ok(version) = Version::parse(raw) {
        return Some(version);
    }
    let core = raw
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .next()?;
    if core.contains('.') && core.matches('.').count() == 1 {
        Version::parse(&format!("{core}.0")).ok()
    } else {
        Version::parse(core).ok()
    }
}

fn executable(name: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    for dir in env::split_paths(&paths).filter(|path| path.is_absolute()) {
        #[cfg(windows)]
        let candidates = [format!("{name}.exe"), format!("{name}.cmd")];
        #[cfg(unix)]
        let candidates = [name.to_owned()];
        for filename in candidates {
            let candidate = dir.join(filename);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub(crate) fn parameters(
    asset: &AssetManifest,
    mut supplied: BTreeMap<String, Value>,
) -> Result<Vec<u8>> {
    let mut params = BTreeMap::new();
    for (name, spec) in asset.params.iter().flatten() {
        let value = supplied
            .remove(name)
            .unwrap_or_else(|| spec.default.clone());
        let valid = match spec.kind.as_str() {
            "int" | "integer" => value.is_i64() || value.is_u64(),
            "float" | "number" => value.is_number(),
            "string" | "str" => value.is_string(),
            "bool" | "boolean" => value.is_boolean(),
            _ => false,
        };
        if !valid
            || value.as_f64().is_some_and(|n| {
                spec.min.is_some_and(|min| n < min) || spec.max.is_some_and(|max| n > max)
            })
        {
            return Err(WorkerError::Parameters);
        }
        params.insert(name, value);
    }
    if !supplied.is_empty() {
        return Err(WorkerError::Parameters);
    }
    Ok(serde_json::to_vec(&params)?)
}

pub(crate) fn command(driver: &Driver, entry: &Path) -> Result<Command> {
    let installed = |name| {
        executable(name)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("未找到运行时 {name}")))
    };
    Ok(match driver {
        Driver::UvScript => {
            let mut cmd = Command::new(installed("uv")?);
            cmd.args(["run", "--no-project", "--script"]).arg(entry);
            cmd
        }
        Driver::BlenderPython => {
            let mut cmd = Command::new(installed("blender")?);
            cmd.args(["--background", "--python"]).arg(entry);
            cmd
        }
        Driver::NodeScript => {
            let mut cmd = Command::new(installed("node")?);
            cmd.arg(entry);
            cmd
        }
        Driver::Binary => Command::new(entry),
    })
}

pub(crate) fn clean_env(command: &mut Command) {
    command.env_clear();
    for key in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "PATHEXT",
        "COMSPEC",
        "TMP",
        "TEMP",
        "TMPDIR",
        "LANG",
        "LC_ALL",
    ] {
        if let Some(value) = env::var_os(key) {
            command.env(OsStr::new(key), value);
        }
    }
}
