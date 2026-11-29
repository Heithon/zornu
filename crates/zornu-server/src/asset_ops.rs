//! 资产详情扩展操作：例图画廊聚合、主图切换、补充例图上传、文件管理器定位与封面解析。
use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
};

use axum::{
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use cap_std::{ambient_authority, fs::Dir};
use zornu_types::{
    AssetDetailInfo, AssetPreviewItem, AssetUid, DependencyLock, RevealReceipt, SafeRelPath,
    SystemPathTarget,
};

use crate::{
    error::{HttpError, HttpResult},
    media,
};

const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "svg", "gif", "bmp"];
const PRIORITY_NAMES: &[&str] = &[
    "cover.png",
    "cover.jpg",
    "cover.jpeg",
    "cover.webp",
    "thumbnail.png",
    "preview.png",
    "axis_sheet.png",
    "waveform.png",
];

fn is_image_ext(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| IMAGE_EXTS.iter().any(|ok| ext.eq_ignore_ascii_case(ok)))
}

fn encode_uri_seg(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for byte in seg.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

fn encode_rel_url(rel: &str) -> String {
    rel.split('/')
        .map(encode_uri_seg)
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn cover_dir(home: &Path, uid: &AssetUid) -> PathBuf {
    let (id, version) = uid.parts();
    home.join("covers").join(id).join(version)
}

pub(crate) fn cleanup_cover_dir(home: &Path, uid: &AssetUid) {
    let (id, _) = uid.parts();
    let dir = cover_dir(home, uid);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir(home.join("covers").join(id));
}

fn read_saved_primary(home: &Path, uid: &AssetUid) -> Option<String> {
    let raw = fs::read_to_string(cover_dir(home, uid).join("primary.txt")).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn sanitize_extra_filename(raw: &str) -> Result<String, HttpError> {
    let base = Path::new(raw)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("preview.png");
    let ext = Path::new(base)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|ext| IMAGE_EXTS.contains(&ext.as_str()))
        .ok_or_else(|| HttpError::bad("仅支持上传 png / jpg / webp / svg / gif / bmp 例图"))?;
    let stem = Path::new(base)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("preview");
    let mut clean = String::new();
    for ch in stem.chars().take(48) {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            clean.push(ch);
        } else if !clean.ends_with('_') {
            clean.push('_');
        }
    }
    let clean = clean.trim_matches('_');
    let prefix = if clean.is_empty() { "preview" } else { clean };
    Ok(format!("{prefix}.{ext}"))
}

fn verify_image_bytes(ext: &str, bytes: &[u8]) -> Result<(), HttpError> {
    if bytes.is_empty() {
        return Err(HttpError::bad("上传的例图文件为空"));
    }
    if bytes.len() > 24 * 1024 * 1024 {
        return Err(HttpError::bad("单张例图大小不能超过 24 MiB"));
    }
    let ok = match ext {
        "png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "jpg" | "jpeg" => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        "webp" => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        "gif" => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        "bmp" => bytes.starts_with(b"BM"),
        "svg" => {
            let head = std::str::from_utf8(&bytes[..bytes.len().min(512)]).unwrap_or("");
            head.contains("<svg") && !head.to_ascii_lowercase().contains("<script")
        }
        _ => false,
    };
    if !ok {
        return Err(HttpError::bad("图片文件头校验未通过或包含不安全脚本"));
    }
    Ok(())
}

fn walk_package_files(
    dir: &Dir,
    prefix: &str,
    sizes: &mut BTreeMap<String, u64>,
) -> io::Result<()> {
    for entry in dir.entries()? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let ft = entry.file_type()?;
        if ft.is_dir() {
            let sub = dir.open_dir(&name)?;
            walk_package_files(&sub, &rel, sizes)?;
        } else if ft.is_file() {
            sizes.insert(rel, entry.metadata()?.len());
        }
    }
    Ok(())
}

pub(crate) fn build_detail(
    home: &Path,
    uid: &AssetUid,
    asset_dir: &Path,
) -> Result<AssetDetailInfo, anyhow::Error> {
    let canonical = dunce::canonicalize(asset_dir)?;
    let cap = Dir::open_ambient_dir(&canonical, ambient_authority())?;
    let mut file_sizes = BTreeMap::new();
    walk_package_files(&cap, "", &mut file_sizes)?;

    let dependencies = match fs::read_to_string(canonical.join("dependencies.lock")) {
        Ok(raw) => serde_json::from_str::<DependencyLock>(&raw)
            .map(|d| d.assets)
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };

    let uid_enc = encode_uri_seg(uid.as_str());
    let mut candidates: Vec<(String, String, String, String)> = Vec::new();

    // 1. User-uploaded extra previews under <ZORNU_HOME>/covers/<id>/<ver>/extra/
    let extra_dir = cover_dir(home, uid).join("extra");
    if let Ok(rd) = fs::read_dir(&extra_dir) {
        let mut extra_names: Vec<String> = rd
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| is_image_ext(n))
            .collect();
        extra_names.sort();
        for name in extra_names {
            let key = format!("extra/{name}");
            let url = format!(
                "/api/assets/{uid_enc}/extra-previews/{}",
                encode_uri_seg(&name)
            );
            candidates.push((key, name, "extra".to_owned(), url));
        }
    }

    // 2. Package previews/* (priority order first, then alphabetical)
    let mut pkg_previews: Vec<String> = file_sizes
        .keys()
        .filter(|rel| rel.starts_with("previews/") && is_image_ext(rel))
        .cloned()
        .collect();
    pkg_previews.sort_by(|a, b| {
        let na = a.rsplit_once('/').map_or(a.as_str(), |(_, n)| n);
        let nb = b.rsplit_once('/').map_or(b.as_str(), |(_, n)| n);
        let pa = PRIORITY_NAMES
            .iter()
            .position(|want| want.eq_ignore_ascii_case(na))
            .unwrap_or(usize::MAX);
        let pb = PRIORITY_NAMES
            .iter()
            .position(|want| want.eq_ignore_ascii_case(nb))
            .unwrap_or(usize::MAX);
        (pa, a).cmp(&(pb, b))
    });
    for rel in pkg_previews {
        let label = rel.strip_prefix("previews/").unwrap_or(&rel).to_owned();
        let url = format!("/api/assets/{uid_enc}/files/{}", encode_rel_url(&rel));
        candidates.push((rel, label, "package".to_owned(), url));
    }

    // 3. Any image payloads inside files/*
    let mut file_images: Vec<String> = file_sizes
        .keys()
        .filter(|rel| rel.starts_with("files/") && is_image_ext(rel))
        .cloned()
        .collect();
    file_images.sort();
    for rel in file_images {
        let label = rel.strip_prefix("files/").unwrap_or(&rel).to_owned();
        let url = format!("/api/assets/{uid_enc}/files/{}", encode_rel_url(&rel));
        candidates.push((rel, label, "package".to_owned(), url));
    }

    let saved = read_saved_primary(home, uid);
    let primary_key = saved
        .filter(|want| candidates.iter().any(|(k, ..)| k == want))
        .or_else(|| {
            // Default to first package preview, then extra, then files/* image.
            candidates
                .iter()
                .find(|(k, ..)| k.starts_with("previews/"))
                .or_else(|| candidates.first())
                .map(|(k, ..)| k.clone())
        });

    let previews = candidates
        .into_iter()
        .map(|(key, label, source, url)| {
            let is_primary = primary_key.as_deref() == Some(key.as_str());
            AssetPreviewItem {
                key,
                label,
                source,
                url,
                is_primary,
            }
        })
        .collect();

    Ok(AssetDetailInfo {
        storage_dir: canonical.to_string_lossy().into_owned(),
        primary_key,
        previews,
        file_sizes,
        dependencies,
    })
}

/// 解析资产当前生效的封面物理根路径与安全相对路径，供 `/api/assets/{uid}/preview` 直接响应。
pub(crate) fn resolve_cover_target(
    home: &Path,
    uid: &AssetUid,
    asset_dir: &Path,
) -> io::Result<(String, SafeRelPath)> {
    if let Some(saved) = read_saved_primary(home, uid) {
        if let Some(extra_name) = saved.strip_prefix("extra/") {
            let extra_root = cover_dir(home, uid).join("extra");
            if let Ok(canon_root) = dunce::canonicalize(&extra_root)
                && let Ok(rel) = SafeRelPath::try_from(extra_name.to_owned())
                && canon_root.join(rel.as_str()).is_file()
            {
                return Ok((canon_root.to_string_lossy().into_owned(), rel));
            }
        } else if is_image_ext(&saved)
            && let Ok(canon_asset) = dunce::canonicalize(asset_dir)
            && let Ok(rel) = SafeRelPath::try_from(saved)
            && canon_asset.join(rel.as_str()).is_file()
        {
            return Ok((canon_asset.to_string_lossy().into_owned(), rel));
        }
    }
    if let Ok(rel) = media::primary_preview(asset_dir) {
        return Ok((asset_dir.to_string_lossy().into_owned(), rel));
    }
    // Fallback to any extra uploaded image or files/* image.
    if let Ok(detail) = build_detail(home, uid, asset_dir)
        && let Some(pk) = detail.primary_key
    {
        if let Some(extra_name) = pk.strip_prefix("extra/") {
            let extra_root = dunce::canonicalize(cover_dir(home, uid).join("extra"))?;
            let rel = SafeRelPath::try_from(extra_name.to_owned())
                .map_err(|_| io::Error::from(io::ErrorKind::NotFound))?;
            return Ok((extra_root.to_string_lossy().into_owned(), rel));
        }
        let rel =
            SafeRelPath::try_from(pk).map_err(|_| io::Error::from(io::ErrorKind::NotFound))?;
        return Ok((asset_dir.to_string_lossy().into_owned(), rel));
    }
    Err(io::Error::from(io::ErrorKind::NotFound))
}

pub(crate) async fn serve_extra_preview(
    home: &Path,
    uid: &AssetUid,
    name: &str,
    headers: &HeaderMap,
) -> Response {
    let extra_root = cover_dir(home, uid).join("extra");
    let Ok(canon_root) = dunce::canonicalize(&extra_root) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(rel) = SafeRelPath::try_from(name.to_owned()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if rel.as_str().contains('/') || !is_image_ext(rel.as_str()) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    media::response(canon_root.to_string_lossy().into_owned(), rel, headers).await
}

pub(crate) fn set_primary(
    home: &Path,
    uid: &AssetUid,
    asset_dir: &Path,
    key: &str,
) -> HttpResult<AssetDetailInfo> {
    let dir = cover_dir(home, uid);
    let primary_file = dir.join("primary.txt");
    let trimmed = key.trim();
    if trimmed.is_empty() {
        let _ = fs::remove_file(&primary_file);
        return Ok(build_detail(home, uid, asset_dir)?);
    }
    let current = build_detail(home, uid, asset_dir)?;
    if !current.previews.iter().any(|p| p.key == trimmed) {
        return Err(HttpError::bad("指定的例图不存在"));
    }
    fs::create_dir_all(&dir).map_err(anyhow::Error::from)?;
    fs::write(&primary_file, format!("{trimmed}\n")).map_err(anyhow::Error::from)?;
    Ok(build_detail(home, uid, asset_dir)?)
}

pub(crate) fn save_extra_preview(
    home: &Path,
    uid: &AssetUid,
    asset_dir: &Path,
    raw_name: &str,
    bytes: &[u8],
    make_primary: bool,
) -> HttpResult<AssetDetailInfo> {
    let clean_name = sanitize_extra_filename(raw_name)?;
    let ext = Path::new(&clean_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png");
    verify_image_bytes(&ext.to_ascii_lowercase(), bytes)?;

    let extra_dir = cover_dir(home, uid).join("extra");
    fs::create_dir_all(&extra_dir).map_err(anyhow::Error::from)?;

    let stem = Path::new(&clean_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("preview");
    let mut chosen = clean_name.clone();
    let mut seq = 2u32;
    while extra_dir.join(&chosen).exists() {
        chosen = format!("{stem}_{seq}.{ext}");
        seq += 1;
    }
    fs::write(extra_dir.join(&chosen), bytes).map_err(anyhow::Error::from)?;
    let key = format!("extra/{chosen}");
    if make_primary || read_saved_primary(home, uid).is_none() {
        let _ = fs::write(cover_dir(home, uid).join("primary.txt"), format!("{key}\n"));
    }
    Ok(build_detail(home, uid, asset_dir)?)
}

pub(crate) fn remove_extra_preview(
    home: &Path,
    uid: &AssetUid,
    asset_dir: &Path,
    name: &str,
) -> HttpResult<AssetDetailInfo> {
    let Ok(rel) = SafeRelPath::try_from(name.to_owned()) else {
        return Err(HttpError::bad("例图文件名无效"));
    };
    if rel.as_str().contains('/') {
        return Err(HttpError::bad("例图文件名无效"));
    }
    let target = cover_dir(home, uid).join("extra").join(rel.as_str());
    if !target.is_file() {
        return Err(HttpError(StatusCode::NOT_FOUND, "未找到该补充例图".into()));
    }
    fs::remove_file(&target).map_err(anyhow::Error::from)?;
    let key = format!("extra/{}", rel.as_str());
    if read_saved_primary(home, uid).as_deref() == Some(key.as_str()) {
        let _ = fs::remove_file(cover_dir(home, uid).join("primary.txt"));
    }
    Ok(build_detail(home, uid, asset_dir)?)
}

#[cfg(windows)]
fn current_windows_desktop_name() -> Option<String> {
    use std::ffi::c_void;
    use windows_sys::Win32::System::{
        StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME},
        Threading::GetCurrentThreadId,
    };
    let hdesk = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
    if hdesk.is_null() {
        return None;
    }
    let mut buf = [0u16; 256];
    let mut needed = 0u32;
    let ok = unsafe {
        GetUserObjectInformationW(
            hdesk,
            UOI_NAME,
            buf.as_mut_ptr().cast::<c_void>(),
            (buf.len() * std::mem::size_of::<u16>()) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

#[cfg(windows)]
fn shell_reveal_windows(dir: &Path, selected_file: Option<&Path>) -> Result<(), anyhow::Error> {
    use std::{
        ffi::OsStr,
        os::windows::ffi::OsStrExt,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    fn to_wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    let op = to_wide(OsStr::new("open"));
    let rc = if let Some(file) = selected_file {
        let explorer = env::var_os("SystemRoot")
            .map(|root| Path::new(&root).join("explorer.exe"))
            .unwrap_or_else(|| PathBuf::from("explorer.exe"));
        let exe_w = to_wide(explorer.as_os_str());
        let param_str = format!("/select,\"{}\"", file.display());
        let param_w = to_wide(OsStr::new(&param_str));
        unsafe {
            ShellExecuteW(
                null_mut(),
                op.as_ptr(),
                exe_w.as_ptr(),
                param_w.as_ptr(),
                null(),
                SW_SHOWNORMAL,
            )
        }
    } else {
        let dir_w = to_wide(dir.as_os_str());
        unsafe {
            ShellExecuteW(
                null_mut(),
                op.as_ptr(),
                dir_w.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        }
    };
    if (rc as isize) <= 32 {
        anyhow::bail!(
            "Windows ShellExecute 打开目录失败（状态码 {}）",
            rc as isize
        );
    }
    Ok(())
}

fn reveal_resolved_path(
    canonical_dir: &Path,
    selected_file: Option<&Path>,
) -> HttpResult<RevealReceipt> {
    let display_path = selected_file
        .unwrap_or(canonical_dir)
        .to_string_lossy()
        .into_owned();

    if env::var_os("ZORNU_NO_OPEN_EXPLORER").is_some_and(|v| v == "1") {
        return Ok(RevealReceipt {
            opened: true,
            path: display_path,
            reason: None,
        });
    }

    #[cfg(windows)]
    {
        if let Some(desk) = current_windows_desktop_name()
            && !desk.eq_ignore_ascii_case("Default")
        {
            return Ok(RevealReceipt {
                opened: false,
                path: display_path,
                reason: Some(format!(
                    "当前服务由隔离终端启动（虚拟桌面 {desk}），无法直接弹出资源管理器窗口"
                )),
            });
        }
        shell_reveal_windows(canonical_dir, selected_file)?;
    }
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let mut cmd = Command::new("open");
        if let Some(file) = selected_file {
            cmd.arg("-R").arg(file);
        } else {
            cmd.arg(canonical_dir);
        }
        cmd.spawn().map_err(anyhow::Error::from)?;
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        use std::process::Command;
        if env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
            return Ok(RevealReceipt {
                opened: false,
                path: display_path,
                reason: Some("当前服务未连接图形桌面会话（无 DISPLAY / WAYLAND_DISPLAY）".into()),
            });
        }
        let folder = selected_file
            .and_then(Path::parent)
            .unwrap_or(canonical_dir);
        Command::new("xdg-open")
            .arg(folder)
            .spawn()
            .map_err(anyhow::Error::from)?;
    }

    Ok(RevealReceipt {
        opened: true,
        path: display_path,
        reason: None,
    })
}

pub(crate) fn reveal_in_file_manager(
    asset_dir: &Path,
    rel_path: Option<&SafeRelPath>,
) -> HttpResult<RevealReceipt> {
    let canonical = dunce::canonicalize(asset_dir).map_err(anyhow::Error::from)?;
    let selected_file = if let Some(rel) = rel_path {
        let target = dunce::canonicalize(canonical.join(rel.as_str()))
            .map_err(|_| HttpError(StatusCode::NOT_FOUND, "包内找不到指定文件".into()))?;
        if !target.starts_with(&canonical) {
            return Err(HttpError(StatusCode::FORBIDDEN, "路径越界".into()));
        }
        Some(target)
    } else {
        None
    };
    reveal_resolved_path(&canonical, selected_file.as_deref())
}

pub(crate) fn reveal_system_target(
    home: &Path,
    target: SystemPathTarget,
) -> HttpResult<RevealReceipt> {
    match target {
        SystemPathTarget::DataHome => {
            fs::create_dir_all(home).map_err(anyhow::Error::from)?;
            let canonical = dunce::canonicalize(home).map_err(anyhow::Error::from)?;
            reveal_resolved_path(&canonical, None)
        }
        SystemPathTarget::BinaryLocation => {
            let exe = env::current_exe().map_err(anyhow::Error::from)?;
            let canonical_exe = dunce::canonicalize(&exe).unwrap_or(exe);
            let parent = canonical_exe
                .parent()
                .ok_or_else(|| HttpError::bad("无法解析程序所在目录"))?;
            let canonical_dir =
                dunce::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
            reveal_resolved_path(&canonical_dir, Some(&canonical_exe))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zornu_core::store::AssetStore;

    const PNG_A: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90wS\xde";
    const PNG_B: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x02\x00\x00\x00\x02\x08\x02\x00\x00\x00\xfd\xd4\x9as";

    #[test]
    fn manages_gallery_primary_cover_and_deletes_asset_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let pkg = tmp.path().join("pkg");
        fs::create_dir_all(pkg.join("previews")).unwrap();
        fs::create_dir_all(pkg.join("files")).unwrap();
        fs::write(pkg.join("previews/a_sheet.png"), PNG_A).unwrap();
        fs::write(pkg.join("previews/b_render.png"), PNG_B).unwrap();
        let payload = b"export const x = 1;\n";
        fs::write(pkg.join("files/index.js"), payload).unwrap();
        let digest = blake3::hash(payload).to_hex().to_string();
        fs::write(pkg.join("AGENT_GUIDE.md"), "# Guide\n").unwrap();
        fs::write(
            pkg.join("asset.json"),
            serde_json::json!({
                "id": "demo-kit",
                "version": "1.0.0",
                "name": "Demo Kit",
                "role": "controller",
                "form": "kit",
                "modality": "code",
                "category": "动作与表演",
                "tags": ["特性:模块化"],
                "summary": "Demo summary",
                "files": [{ "path": "files/index.js", "blake3": digest }]
            })
            .to_string(),
        )
        .unwrap();

        let mut store = AssetStore::open_in(&home).unwrap();
        let receipt = store.register(&pkg).unwrap();
        let uid = receipt.uid;
        let asset_dir = store.asset_directory(&uid).unwrap();

        let info = build_detail(&home, &uid, &asset_dir).unwrap();
        assert_eq!(info.previews.len(), 2);
        assert_eq!(info.primary_key.as_deref(), Some("previews/a_sheet.png"));

        let switched = set_primary(&home, &uid, &asset_dir, "previews/b_render.png").unwrap();
        assert_eq!(
            switched.primary_key.as_deref(),
            Some("previews/b_render.png")
        );

        let uploaded =
            save_extra_preview(&home, &uid, &asset_dir, "custom shot.png", PNG_A, true).unwrap();
        assert_eq!(uploaded.previews.len(), 3);
        assert_eq!(
            uploaded.primary_key.as_deref(),
            Some("extra/custom_shot.png")
        );

        let removed = remove_extra_preview(&home, &uid, &asset_dir, "custom_shot.png").unwrap();
        assert_eq!(removed.previews.len(), 2);

        let updated = store
            .update_asset(
                &uid,
                &zornu_types::AssetMetadataPatch {
                    name: Some("Updated Kit Name".into()),
                    summary: Some("Updated concise summary".into()),
                    guide: Some("# Updated Guide\n\nDetailed workflow steps.\n".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.name, "Updated Kit Name");
        assert_eq!(
            store.read_guide(&uid).unwrap(),
            "# Updated Guide\n\nDetailed workflow steps.\n"
        );
        let zip_out = tmp.path().join("exported.zornu.zip");
        store.export_archive(&uid, &zip_out).unwrap();
        assert!(zip_out.is_file());

        store.delete_asset(&uid).unwrap();
        cleanup_cover_dir(&home, &uid);
        assert!(store.asset_directory(&uid).is_err());
    }
}
