//! 工作台原始文件拖放标准化向导：内存扫描脱敏、多文件配套入库、四视图缓存重绘与凭据服务复用保护。
use std::{
    collections::{BTreeMap, HashSet},
    env,
    ffi::OsStr,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path as AxumPath, State},
    http::{StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;
use zornu_core::{db, vault::Vault};
use zornu_types::{
    AssetFile, AssetForm, AssetManifest, AssetRole, Auth, Category, ControlledTag,
    CredentialDefinition, Driver, Execution, HostSlot, Modality, OnboardCommitRequest, OnboardKind,
    OnboardProbeReport, OnboardReorientRequest, PackageReceipt, SafeRelPath, SecretFinding,
    SpatialProfile, TagMerge,
};

use crate::{
    AppState,
    error::{HttpError, HttpResult},
    events::require_ui,
};

const PROBE_3D: &str = include_str!("../../../skills/zornu-onboarder/probes/probe_3d_blender.py");
const PROBE_MEDIA: &str = include_str!("../../../skills/zornu-onboarder/probes/probe_media.py");
const PROBE_CODE: &str = include_str!("../../../skills/zornu-onboarder/probes/inspect_code_ast.py");

const REORIENT_PY: &str = r#"
import importlib.util, json, math, pathlib, sys
spec = importlib.util.spec_from_file_location("p3d", sys.argv[1])
p3d = importlib.util.module_from_spec(spec)
spec.loader.exec_module(p3d)
cache = json.loads(pathlib.Path(sys.argv[2]).read_text(encoding="utf-8"))
out = pathlib.Path(sys.argv[3])
up_axis, forward_axis, quarters = sys.argv[4], sys.argv[5], int(sys.argv[6]) % 4
verts = [(float(v[0]), float(v[1]), float(v[2])) for v in cache.get("verts", [])]
tris = [(int(t[0]), int(t[1]), int(t[2])) for t in cache.get("tris", [])]
ang = quarters * (math.pi * 0.5)
ca, sa = round(math.cos(ang), 6), round(math.sin(ang), 6)
z_up = up_axis.endswith("Z")
if quarters:
    verts = [
        (v[0] * ca - v[1] * sa, v[0] * sa + v[1] * ca, v[2]) if z_up
        else (v[0] * ca + v[2] * sa, v[1], -v[0] * sa + v[2] * ca)
        for v in verts
    ]
if verts:
    xs, ys, zs = [v[0] for v in verts], [v[1] for v in verts], [v[2] for v in verts]
    bmin = [round(min(xs), 6), round(min(ys), 6), round(min(zs), 6)]
    bmax = [round(max(xs), 6), round(max(ys), 6), round(max(zs), 6)]
else:
    bmin, bmax = [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]
up_idx = 2 if z_up else 1
ground = round(-bmin[up_idx], 6) or 0.0
p3d.render_axis_sheet(out, verts, tris, bmin, bmax, up_axis)
sp = dict(cache.get("spatial_profile") or {})
sp["unit_scale"] = float(sp.get("unit_scale", 1.0))
sp["up_axis"] = up_axis
sp["forward_axis"] = forward_axis
sp["ground_offset"] = ground
print(json.dumps(sp, ensure_ascii=False))
"#;

#[derive(Serialize, Deserialize)]
struct SessionMeta {
    file_name: String,
    #[serde(default)]
    companion_files: Vec<String>,
    kind: OnboardKind,
    suggested_auth: Option<Auth>,
    suggested_driver: Option<Driver>,
}

struct SessionGuard {
    dir: PathBuf,
    keep: bool,
}

impl SessionGuard {
    fn new(dir: PathBuf) -> Self {
        Self { dir, keep: false }
    }

    fn disarm(&mut self) {
        self.keep = true;
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

pub(crate) fn router() -> Router<AppState> {
    let protected = Router::new()
        .route(
            "/api/onboarding/probe",
            post(probe).layer(DefaultBodyLimit::max(256 * 1024 * 1024)),
        )
        .route("/api/onboarding/{session}/reorient", post(reorient))
        .route("/api/onboarding/{session}/commit", post(commit))
        .route("/api/onboarding/{session}", delete(abort_session))
        .route_layer(middleware::from_fn(require_ui));
    Router::new()
        .route("/api/onboarding/{session}/preview", get(preview))
        .merge(protected)
}

fn valid_session(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn session_dir(home: &Path, id: &str) -> HttpResult<PathBuf> {
    if !valid_session(id) {
        return Err(HttpError::bad("无效的导入会话标识"));
    }
    Ok(home.join("tmp").join("onboard").join(id))
}

pub(crate) fn cleanup_stale(home: &Path, max_age: Duration) {
    let base = home.join("tmp").join("onboard");
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let remove = if max_age.is_zero() {
            true
        } else {
            entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age > max_age)
        };
        if remove {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn sanitize_filename(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("asset.bin");
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'..='\x1F' => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned.trim_matches([' ', '.']);
    if trimmed.is_empty() {
        "asset.bin".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn slug_id(stem: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "imported-asset".to_owned()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn file_ext_lower(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn classify_ext(ext: &str) -> Option<(OnboardKind, u8)> {
    match ext {
        "glb" | "gltf" | "obj" | "fbx" | "blend" => Some((OnboardKind::Model3d, 0)),
        "py" | "js" | "mjs" | "cjs" | "ts" | "tsx" => Some((OnboardKind::Code, 1)),
        "mp4" | "mov" | "webm" | "mkv" | "wav" | "mp3" | "flac" | "ogg" | "m4a" | "aac" => {
            Some((OnboardKind::Media, 2))
        }
        "png" | "jpg" | "jpeg" | "webp" | "bmp" => Some((OnboardKind::Media, 3)),
        "md" | "txt" | "json" | "toml" | "yaml" | "yml" => Some((OnboardKind::Doc, 4)),
        _ => None,
    }
}

fn is_companion_ext(ext: &str) -> bool {
    matches!(
        ext,
        "bin" | "mtl" | "glsl" | "wgsl" | "vert" | "frag" | "ktx2" | "dds" | "hdr" | "exr"
    ) || classify_ext(ext).is_some()
}

fn needs_memory_sanitization(ext: &str) -> bool {
    matches!(
        ext,
        "py" | "js"
            | "mjs"
            | "cjs"
            | "ts"
            | "tsx"
            | "md"
            | "txt"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "sh"
            | "ps1"
    )
}

fn fallback_driver(ext: &str) -> Option<Driver> {
    match ext {
        "py" => Some(Driver::UvScript),
        "js" | "mjs" | "cjs" | "ts" | "tsx" => Some(Driver::NodeScript),
        _ => None,
    }
}

fn ensure_probe_scripts(home: &Path) -> io::Result<PathBuf> {
    let dir = home.join("tmp").join("probes");
    fs::create_dir_all(&dir)?;
    for (name, body) in [
        ("probe_3d_blender.py", PROBE_3D),
        ("probe_media.py", PROBE_MEDIA),
        ("inspect_code_ast.py", PROBE_CODE),
        ("reorient_3d.py", REORIENT_PY),
    ] {
        let target = dir.join(name);
        let same = fs::read_to_string(&target).is_ok_and(|cur| cur == body);
        if !same {
            fs::write(&target, body)?;
        }
    }
    Ok(dir)
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    for dir in env::split_paths(&paths).filter(|p| p.is_absolute()) {
        #[cfg(windows)]
        let candidates = [format!("{name}.exe"), format!("{name}.cmd")];
        #[cfg(not(windows))]
        let candidates = [name.to_owned()];
        for c in candidates {
            let full = dir.join(c);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

fn spawn_quiet(
    bin: &Path,
    args: &[&OsStr],
    stdin_bytes: Option<&[u8]>,
) -> Option<std::process::Output> {
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if stdin_bytes.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut child = cmd.spawn().ok()?;
    if let Some(payload) = stdin_bytes {
        let mut handle = child.stdin.take()?;
        let _ = handle.write_all(payload);
    }
    child.wait_with_output().ok()
}

fn run_python_script(
    script: &Path,
    tail: &[&OsStr],
    stdin_bytes: Option<&[u8]>,
) -> Result<Value, String> {
    let mut last_err = String::from("未找到可用的 uv 或 Python 3.11+ 运行时");
    if let Some(uv) = find_in_path("uv") {
        let mut args: Vec<&OsStr> = vec![
            OsStr::new("run"),
            OsStr::new("--no-project"),
            OsStr::new("--script"),
            script.as_os_str(),
        ];
        args.extend_from_slice(tail);
        if let Some(out) = spawn_quiet(&uv, &args, stdin_bytes) {
            if out.status.success()
                && let Ok(val) = serde_json::from_slice::<Value>(&out.stdout)
            {
                return Ok(val);
            }
            last_err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        }
    }
    for py in ["python3", "python"] {
        let Some(bin) = find_in_path(py) else {
            continue;
        };
        let mut args = vec![script.as_os_str()];
        args.extend_from_slice(tail);
        if let Some(out) = spawn_quiet(&bin, &args, stdin_bytes) {
            if out.status.success()
                && let Ok(val) = serde_json::from_slice::<Value>(&out.stdout)
            {
                return Ok(val);
            }
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            if !stderr.is_empty() {
                last_err = stderr;
            }
        }
    }
    Err(last_err)
}

fn replacement_expr(ext: &str, env_name: &str, variable: &str) -> String {
    let is_bearer = variable.eq_ignore_ascii_case("bearer_token");
    if ext == "py" {
        if is_bearer {
            format!("f\"Bearer {{os.environ['{env_name}']}}\"")
        } else {
            format!("os.environ[\"{env_name}\"]")
        }
    } else if matches!(ext, "js" | "mjs" | "cjs" | "ts" | "tsx") {
        if is_bearer {
            format!("`Bearer ${{process.env.{env_name}}}`")
        } else {
            format!("process.env.{env_name}")
        }
    } else {
        format!("\"{env_name}\"")
    }
}

fn resolve_suggested_tags(
    candidates: &[&str],
    known: &[ControlledTag],
    aliases: &BTreeMap<String, ControlledTag>,
) -> (Vec<ControlledTag>, Vec<TagMerge>) {
    let mut tags = Vec::new();
    let mut merges = Vec::new();
    for &raw in candidates {
        if let Some(canonical) = aliases.get(raw) {
            if !tags.contains(canonical) {
                tags.push(canonical.clone());
            }
            merges.push(TagMerge {
                alias: raw.to_owned(),
                canonical: canonical.clone(),
            });
        } else if let Ok(tag) = ControlledTag::try_from(raw.to_owned())
            && (known.contains(&tag) || !tags.contains(&tag))
            && !tags.contains(&tag)
        {
            tags.push(tag);
        }
    }
    (tags, merges)
}

struct Parsed3d {
    spatial_profile: Option<SpatialProfile>,
    vertex_count: Option<u32>,
    triangle_count: Option<u32>,
    bone_count: Option<u32>,
    summary: String,
    tags: Vec<ControlledTag>,
    merged_tags: Vec<TagMerge>,
}

fn parse_3d_fields(
    spec: &Value,
    stem_low: &str,
    known: &[ControlledTag],
    aliases: &BTreeMap<String, ControlledTag>,
) -> Parsed3d {
    let spatial_profile: Option<SpatialProfile> = spec
        .get("spatial_profile")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok());
    let vertex_count = spec
        .get("vertex_count")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    let triangle_count = spec
        .get("triangle_count")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    let bone_count = spec
        .get("bone_count")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    let mut raw_tags = Vec::new();
    if stem_low.contains("car") || stem_low.contains("sedan") || stem_low.contains("vehicle") {
        raw_tags.push("题材:日常跑车");
    } else if stem_low.contains("robot")
        || stem_low.contains("mech")
        || stem_low.contains("courier")
    {
        raw_tags.push("题材:工业机械");
    }
    if bone_count.unwrap_or(0) > 0 {
        raw_tags.push("特性:已绑骨骼");
    }
    if triangle_count.is_some_and(|t| t > 0 && t <= 20_000) {
        raw_tags.push("特性:低面数游戏可用");
    }
    let (tags, merged_tags) = resolve_suggested_tags(&raw_tags, known, aliases);
    let summary = format!(
        "3D 模型资产（{} 面{}，贴地偏移 {}m）",
        triangle_count.unwrap_or(0),
        if bone_count.unwrap_or(0) > 0 {
            format!("，{} 骨骼", bone_count.unwrap_or(0))
        } else {
            String::new()
        },
        spatial_profile.as_ref().map_or(0.0, |p| p.ground_offset)
    );
    Parsed3d {
        spatial_profile,
        vertex_count,
        triangle_count,
        bone_count,
        summary,
        tags,
        merged_tags,
    }
}

fn extract_findings(spec: &Value) -> Vec<SecretFinding> {
    spec.get("secret_findings")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let file = item.get("file")?.as_str()?.to_owned();
                    let ext = file_ext_lower(&file);
                    let variable = item.get("variable")?.as_str()?.to_owned();
                    let suggested_env = item.get("suggested_env")?.as_str()?.to_owned();
                    Some(SecretFinding {
                        file,
                        line: u32::try_from(item.get("line")?.as_u64()?).ok()?,
                        replacement: replacement_expr(&ext, &suggested_env, &variable),
                        variable,
                        field_name: item.get("field_name")?.as_str()?.to_owned(),
                        suggested_env,
                        redacted_preview: item.get("redacted_preview")?.as_str()?.to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_code_fields(
    spec: &Value,
    ext: &str,
) -> (Vec<SecretFinding>, Option<Auth>, Option<Driver>) {
    let findings = extract_findings(spec);
    let suggested_auth = spec.get("suggested_auth").and_then(|v| {
        if v.is_null() {
            return None;
        }
        let provider = v.get("provider")?.as_str()?.to_owned();
        let env_map: BTreeMap<String, String> =
            serde_json::from_value(v.get("env_map")?.clone()).ok()?;
        Some(Auth { provider, env_map })
    });
    let driver = spec
        .get("modules")
        .and_then(Value::as_array)
        .and_then(|m| m.first())
        .and_then(|m| m.get("suggested_driver"))
        .and_then(|d| serde_json::from_value::<Driver>(d.clone()).ok())
        .or_else(|| fallback_driver(ext));
    (findings, suggested_auth, driver)
}

type UploadedFile = (String, Zeroizing<Vec<u8>>);

async fn read_uploaded_files(mut form: Multipart) -> HttpResult<Vec<UploadedFile>> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    while let Some(field) = form
        .next_field()
        .await
        .map_err(|e| HttpError(e.status(), e.body_text()))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let name = sanitize_filename(field.file_name().unwrap_or("asset.bin"));
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(HttpError::bad(&format!("上传文件存在同名冲突：{name}")));
        }
        let data = field
            .bytes()
            .await
            .map_err(|e| HttpError(e.status(), e.body_text()))?;
        if data.is_empty() {
            return Err(HttpError::bad(&format!("上传文件不能为空：{name}")));
        }
        files.push((name, Zeroizing::new(data.into())));
    }
    if files.is_empty() {
        return Err(HttpError::bad("缺少上传文件字段 file"));
    }
    Ok(files)
}

fn select_primary_file(files: &[UploadedFile]) -> HttpResult<(usize, OnboardKind)> {
    let mut best: Option<(usize, OnboardKind, u8)> = None;
    for (idx, (name, _)) in files.iter().enumerate() {
        let ext = file_ext_lower(name);
        if !is_companion_ext(&ext) {
            return Err(HttpError::bad(&format!(
                "暂不支持该原始文件扩展名（{name}），请拖入 3D/音视频/图像/代码/文档或分享包"
            )));
        }
        if let Some((kind, rank)) = classify_ext(&ext)
            && best.is_none_or(|(_, _, prev_rank)| rank < prev_rank)
        {
            best = Some((idx, kind, rank));
        }
    }
    best.map(|(idx, kind, _)| (idx, kind)).ok_or_else(|| {
        HttpError::bad("未找到主资产文件（例如拖入 .bin 缓冲文件时请一并拖入对应的 .gltf 主文件）")
    })
}

/// 将上传文件写入会话载荷区：所有脚本/配置/文本均通过内存 stdin 扫描并直接落盘脱敏版本，严禁明文密钥落盘。
fn stage_session_files(
    probes: &Path,
    payload_dir: &Path,
    files: &[UploadedFile],
    primary_idx: usize,
) -> HttpResult<(Option<Value>, Vec<SecretFinding>)> {
    fs::create_dir_all(payload_dir).map_err(anyhow::Error::from)?;
    let inspector = probes.join("inspect_code_ast.py");
    let mut primary_code_spec = None;
    let mut extra_findings = Vec::new();
    for (idx, (name, bytes)) in files.iter().enumerate() {
        let ext = file_ext_lower(name);
        let dest = payload_dir.join(name);
        if needs_memory_sanitization(&ext) {
            let spec = run_python_script(
                &inspector,
                &[
                    OsStr::new("--stdin-name"),
                    OsStr::new(name),
                    OsStr::new("--strip-to"),
                    dest.as_os_str(),
                ],
                Some(bytes.as_slice()),
            )
            .map_err(|e| HttpError::bad(&e))?;
            if idx == primary_idx {
                primary_code_spec = Some(spec);
            } else {
                extra_findings.extend(extract_findings(&spec));
            }
        } else {
            fs::write(&dest, bytes.as_slice()).map_err(anyhow::Error::from)?;
        }
    }
    Ok((primary_code_spec, extra_findings))
}

fn new_session_id() -> HttpResult<String> {
    let mut rnd = [0u8; 16];
    getrandom::fill(&mut rnd).map_err(|_| HttpError::bad("随机数生成失败"))?;
    let mut hex = String::with_capacity(32);
    for byte in rnd {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(hex)
}

fn probe_media_fields(
    probes: &Path,
    primary_staged: &Path,
    preview_path: &Path,
    file_name: &str,
) -> HttpResult<(Modality, Category, String)> {
    let spec = run_python_script(
        &probes.join("probe_media.py"),
        &[
            primary_staged.as_os_str(),
            OsStr::new("--preview"),
            preview_path.as_os_str(),
        ],
        None,
    )
    .map_err(|e| HttpError::bad(&e))?;
    let (modality, category) = match spec.get("modality").and_then(Value::as_str) {
        Some("audio") => (Modality::Audio, Category::Sound),
        Some("video") => (Modality::Video, Category::Visuals),
        _ => (Modality::Image2d, Category::Environment),
    };
    let dur = spec.get("duration_sec").and_then(Value::as_f64);
    let fps = spec.get("fps").and_then(Value::as_f64);
    let summary = match (modality, dur, fps) {
        (Modality::Video, Some(d), Some(f)) => format!("视频素材（{d:.2}s · {f} fps）"),
        (Modality::Audio, Some(d), _) => format!("音频素材（{d:.2}s）"),
        _ => format!("{file_name} 媒体素材包"),
    };
    Ok((modality, category, summary))
}

fn read_doc_headline(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let line = text
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .find(|l| !l.is_empty())?;
    Some(line.chars().take(80).collect())
}

fn build_probe_report(
    home: &Path,
    session_id: String,
    files: &[UploadedFile],
) -> Result<OnboardProbeReport, HttpError> {
    let (primary_idx, kind) = select_primary_file(files)?;
    let file_name = files[primary_idx].0.clone();
    let ext = file_ext_lower(&file_name);
    let companion_files: Vec<String> = files
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != primary_idx)
        .map(|(_, (n, _))| n.clone())
        .collect();
    let total_bytes: u64 = files.iter().map(|(_, b)| b.len() as u64).sum();

    cleanup_stale(home, Duration::from_secs(900));
    let onboard_base = home.join("tmp").join("onboard");
    fs::create_dir_all(&onboard_base).map_err(anyhow::Error::from)?;
    let root = onboard_base.join(&session_id);
    let mut guard = SessionGuard::new(root.clone());

    let probes = ensure_probe_scripts(home).map_err(anyhow::Error::from)?;
    let payload_dir = root.join("payload");
    let preview_path = root.join("stage").join("previews").join("preview.png");
    let mesh_cache = root.join("stage").join("mesh_cache.json");
    fs::create_dir_all(preview_path.parent().expect("preview parent"))
        .map_err(anyhow::Error::from)?;

    let (primary_code_spec, extra_findings) =
        stage_session_files(&probes, &payload_dir, files, primary_idx)?;
    let primary_staged = payload_dir.join(&file_name);

    let conn = db::open_in(home).map_err(anyhow::Error::from)?;
    let known_tags = db::list_tags(&conn, None, false).map_err(anyhow::Error::from)?;
    let tag_aliases = db::list_tag_aliases(&conn).map_err(anyhow::Error::from)?;

    let stem = Path::new(&file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("asset");
    let stem_low = stem.to_ascii_lowercase();
    let suggested_id = slug_id(stem);
    let suggested_name = stem.replace(['_', '-'], " ");

    let mut role = AssetRole::Material;
    let mut form = AssetForm::Solid;
    let modality;
    let category;
    let mut summary = format!("{file_name} 自包含资产包");
    let mut tags = Vec::new();
    let mut merged_tags = Vec::new();
    let mut spatial_profile = None;
    let mut vertex_count = None;
    let mut triangle_count = None;
    let mut bone_count = None;
    let mut secret_findings = extra_findings;
    let mut suggested_auth = None;
    let mut suggested_driver = None;

    match kind {
        OnboardKind::Model3d => {
            modality = Modality::Model3d;
            category = Category::Characters;
            let spec = run_python_script(
                &probes.join("probe_3d_blender.py"),
                &[
                    primary_staged.as_os_str(),
                    OsStr::new("--preview"),
                    preview_path.as_os_str(),
                    OsStr::new("--dump-mesh"),
                    mesh_cache.as_os_str(),
                ],
                None,
            )
            .map_err(|e| HttpError::bad(&e))?;
            let parsed = parse_3d_fields(&spec, &stem_low, &known_tags, &tag_aliases);
            spatial_profile = parsed.spatial_profile;
            vertex_count = parsed.vertex_count;
            triangle_count = parsed.triangle_count;
            bone_count = parsed.bone_count;
            summary = parsed.summary;
            tags = parsed.tags;
            merged_tags = parsed.merged_tags;
        }
        OnboardKind::Media => {
            let (m, c, s) =
                probe_media_fields(&probes, &primary_staged, &preview_path, &file_name)?;
            modality = m;
            category = c;
            summary = s;
        }
        OnboardKind::Code => {
            modality = Modality::Code;
            let spec = primary_code_spec.ok_or_else(|| HttpError::bad("源码静态分析结果缺失"))?;
            let (mut primary_findings, auth, driver) = parse_code_fields(&spec, &ext);
            primary_findings.extend(secret_findings);
            secret_findings = primary_findings;
            suggested_auth = auth;
            suggested_driver = driver;
            if !secret_findings.is_empty() {
                role = AssetRole::Generator;
                form = AssetForm::Connector;
                category = Category::Sound;
                summary = format!("经密钥剥离封装的隔离连接器脚本 ({file_name})");
            } else {
                role = AssetRole::Controller;
                form = AssetForm::Kit;
                category = Category::Motion;
                summary = format!("可复用代码组件包 ({file_name})");
            }
        }
        OnboardKind::Doc => {
            role = AssetRole::Skill;
            form = AssetForm::Blueprint;
            modality = Modality::Doc;
            category = Category::Visuals;
            if let Some(spec) = &primary_code_spec {
                secret_findings.splice(0..0, extract_findings(spec));
            }
            if let Some(headline) = read_doc_headline(&primary_staged) {
                summary = headline;
            }
        }
    }

    let meta = SessionMeta {
        file_name: file_name.clone(),
        companion_files: companion_files.clone(),
        kind,
        suggested_auth: suggested_auth.clone(),
        suggested_driver,
    };
    fs::write(
        root.join("session.json"),
        serde_json::to_vec(&meta).map_err(anyhow::Error::from)?,
    )
    .map_err(anyhow::Error::from)?;
    guard.disarm();

    let preview_url = preview_path
        .is_file()
        .then(|| format!("/api/onboarding/{session_id}/preview"));

    Ok(OnboardProbeReport {
        session_id,
        file_name,
        companion_files,
        size_bytes: total_bytes,
        kind,
        suggested_id,
        suggested_name,
        role,
        form,
        modality,
        category,
        summary,
        tags,
        merged_tags,
        tag_aliases,
        preview_url,
        spatial_profile,
        vertex_count,
        triangle_count,
        bone_count,
        secret_findings,
        suggested_auth,
        suggested_driver,
    })
}

async fn probe(State(state): State<AppState>, form: Multipart) -> HttpResult<impl IntoResponse> {
    let files = read_uploaded_files(form).await?;
    let session_id = new_session_id()?;
    let home = state.home().to_owned();
    let report = tokio::task::spawn_blocking(move || build_probe_report(&home, session_id, &files))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(Json(report))
}

async fn abort_session(
    State(state): State<AppState>,
    AxumPath(session): AxumPath<String>,
) -> HttpResult<StatusCode> {
    let root = session_dir(state.home(), &session)?;
    let _ = tokio::task::spawn_blocking(move || fs::remove_dir_all(root)).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn preview(
    State(state): State<AppState>,
    AxumPath(session): AxumPath<String>,
) -> HttpResult<Response> {
    let root = session_dir(state.home(), &session)?;
    let path = root.join("stage").join("previews").join("preview.png");
    let data = tokio::task::spawn_blocking(move || fs::read(path))
        .await
        .map_err(anyhow::Error::from)?;
    let Ok(bytes) = data else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        bytes,
    )
        .into_response())
}

async fn reorient(
    State(state): State<AppState>,
    AxumPath(session): AxumPath<String>,
    Json(req): Json<OnboardReorientRequest>,
) -> HttpResult<impl IntoResponse> {
    if !matches!(req.up_axis.as_str(), "+Y" | "+Z")
        || !matches!(
            req.forward_axis.as_str(),
            "+Z" | "-Z" | "+X" | "-X" | "+Y" | "-Y"
        )
    {
        return Err(HttpError::bad("不支持的坐标轴方向"));
    }
    let root = session_dir(state.home(), &session)?;
    let home = state.home().to_owned();
    let profile = tokio::task::spawn_blocking(move || -> HttpResult<SpatialProfile> {
        let meta_bytes = fs::read(root.join("session.json"))
            .map_err(|_| HttpError(StatusCode::NOT_FOUND, "导入会话不存在或已过期".into()))?;
        let meta: SessionMeta = serde_json::from_slice(&meta_bytes).map_err(anyhow::Error::from)?;
        if meta.kind != OnboardKind::Model3d {
            return Err(HttpError::bad("仅 3D 模型支持四视图轴向重绘"));
        }
        let mesh_cache = root.join("stage").join("mesh_cache.json");
        if !mesh_cache.is_file() {
            return Err(HttpError::bad("3D 网格缓存缺失，请重新拖入模型"));
        }
        let probes = ensure_probe_scripts(&home).map_err(anyhow::Error::from)?;
        let out_png = root.join("stage").join("previews").join("preview.png");
        let quarters = req.yaw_quarters.to_string();
        let val = run_python_script(
            &probes.join("reorient_3d.py"),
            &[
                probes.join("probe_3d_blender.py").as_os_str(),
                mesh_cache.as_os_str(),
                out_png.as_os_str(),
                OsStr::new(&req.up_axis),
                OsStr::new(&req.forward_axis),
                OsStr::new(&quarters),
            ],
            None,
        )
        .map_err(|e| HttpError::bad(&e))?;
        let sp: SpatialProfile = serde_json::from_value(val).map_err(anyhow::Error::from)?;
        Ok(sp)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(profile))
}

fn build_guide(req: &OnboardCommitRequest, meta: &SessionMeta, primary_staged: &Path) -> String {
    if meta.kind == OnboardKind::Doc
        && meta.companion_files.is_empty()
        && let Ok(text) = fs::read_to_string(primary_staged)
        && !text.trim().is_empty()
    {
        return text;
    }
    let mut lines = vec![
        format!("# {}", req.name),
        String::new(),
        req.summary.clone(),
        String::new(),
    ];
    if let Some(sp) = &req.spatial_profile {
        lines.push(format!(
            "- 空间坐标系：`{}` 向上，`{}` 正面，单位比例 `{}`，贴地补偿 `{}`m。",
            sp.up_axis, sp.forward_axis, sp.unit_scale, sp.ground_offset
        ));
        if let Some(slots) = &sp.host_slots {
            let names: Vec<_> = slots
                .iter()
                .map(|(k, v)| match v {
                    HostSlot::Node(n) => format!("{k}={n}"),
                    HostSlot::Nodes(ns) => format!("{k}={}", ns.join("/")),
                })
                .collect();
            if !names.is_empty() {
                lines.push(format!("- 标准骨骼槽位：`{}`。", names.join(", ")));
            }
        }
    }
    if req.form == AssetForm::Connector {
        lines.push("- 调用方式：通过 `zornu_connector_call` 在隔离目录注入系统密钥环境变量并输出至 `ZORNU_OUTPUT_PATH`。".to_owned());
    }
    lines.push(String::new());
    lines.join("\n")
}

fn desired_connector_auth(meta: &SessionMeta, req: &OnboardCommitRequest) -> Option<Auth> {
    if req.form != AssetForm::Connector {
        return None;
    }
    let provider = req
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .or_else(|| meta.suggested_auth.as_ref().map(|a| a.provider.clone()));
    if let Some(custom_map) = req.env_field_map.as_ref().filter(|m| !m.is_empty()) {
        return Some(Auth {
            provider: provider.unwrap_or_else(|| "external-api".to_owned()),
            env_map: custom_map.clone(),
        });
    }
    let base = meta.suggested_auth.as_ref()?;
    Some(Auth {
        provider: provider.unwrap_or_else(|| base.provider.clone()),
        env_map: base.env_map.clone(),
    })
}

/// 优先无损复用同名凭据服务（保留其原有字段、握手配置与已验证状态）；字段冲突时拒绝隐式覆盖。
fn reconcile_provider(vault: &Vault, auth: &Auth, req: &OnboardCommitRequest) -> HttpResult<()> {
    let needed: Vec<String> = auth.env_map.keys().cloned().collect();
    if needed.is_empty() {
        return Ok(());
    }
    let existing = vault
        .providers()
        .map_err(anyhow::Error::from)?
        .into_iter()
        .find(|(d, _)| d.provider == auth.provider);

    let Some((prev, _)) = existing else {
        let display = req
            .provider_display_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{} 服务密钥", auth.provider));
        vault
            .define(&CredentialDefinition {
                provider: auth.provider.clone(),
                display_name: display,
                fields: needed,
                handshake: None,
            })
            .map_err(anyhow::Error::from)?;
        return Ok(());
    };

    let all_covered = needed.iter().all(|f| prev.fields.contains(f));
    if all_covered {
        return Ok(());
    }
    if !req.overwrite_provider {
        return Err(HttpError(
            StatusCode::CONFLICT,
            format!(
                "凭据服务「{}」已存在（现有字段：{}），与当前脚本所需字段（{}）冲突；请选择复用现有字段、改用新服务 ID 或确认覆盖原服务配置",
                auth.provider,
                prev.fields.join(", "),
                needed.join(", ")
            ),
        ));
    }
    let mut merged = prev.fields;
    for f in needed {
        if !merged.contains(&f) {
            merged.push(f);
        }
    }
    let handshake = prev.handshake.filter(|h| merged.contains(&h.field));
    let display = req
        .provider_display_name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(prev.display_name);
    vault
        .define(&CredentialDefinition {
            provider: auth.provider.clone(),
            display_name: display,
            fields: merged,
            handshake,
        })
        .map_err(anyhow::Error::from)?;
    Ok(())
}

fn stage_payload_files(
    meta: &SessionMeta,
    req: &OnboardCommitRequest,
    payload_dir: &Path,
    pkg_dir: &Path,
) -> HttpResult<(Vec<AssetFile>, Option<Auth>, Option<Execution>)> {
    let ext = file_ext_lower(&meta.file_name);
    if meta.kind == OnboardKind::Doc
        && req.form == AssetForm::Blueprint
        && meta.companion_files.is_empty()
        && ext == "md"
    {
        return Ok((Vec::new(), None, None));
    }

    let execution = if req.form == AssetForm::Connector {
        let driver = meta
            .suggested_driver
            .or_else(|| fallback_driver(&ext))
            .ok_or_else(|| {
                HttpError::bad("连接器（connector）形态需要 Python 或 JS/TS 脚本作为可执行入口")
            })?;
        Some(Execution {
            driver,
            entry: SafeRelPath::try_from(format!("files/{}", meta.file_name))
                .map_err(anyhow::Error::from)?,
            timeout_sec: Some(120),
        })
    } else {
        None
    };

    let files_dir = pkg_dir.join("files");
    fs::create_dir_all(&files_dir).map_err(anyhow::Error::from)?;
    let mut all_names = Vec::with_capacity(1 + meta.companion_files.len());
    all_names.push(meta.file_name.as_str());
    for comp in &meta.companion_files {
        all_names.push(comp.as_str());
    }

    let mut manifest_files = Vec::with_capacity(all_names.len());
    for name in all_names {
        let src = payload_dir.join(name);
        let dst = files_dir.join(name);
        fs::copy(&src, &dst).map_err(anyhow::Error::from)?;
        let mut hasher = blake3::Hasher::new();
        let mut reader = fs::File::open(&dst).map_err(anyhow::Error::from)?;
        io::copy(&mut reader, &mut hasher).map_err(anyhow::Error::from)?;
        manifest_files.push(AssetFile {
            path: SafeRelPath::try_from(format!("files/{name}")).map_err(anyhow::Error::from)?,
            blake3: hasher.finalize().to_hex().to_string(),
        });
    }

    let auth = desired_connector_auth(meta, req);
    Ok((manifest_files, auth, execution))
}

fn verify_provider_no_conflict(vault: &Vault, auth_cfg: &Auth) -> HttpResult<()> {
    let needed: Vec<&String> = auth_cfg.env_map.keys().collect();
    if let Some((prev, _)) = vault
        .providers()
        .map_err(anyhow::Error::from)?
        .into_iter()
        .find(|(d, _)| d.provider == auth_cfg.provider)
        && needed.iter().any(|f| !prev.fields.contains(f))
    {
        return Err(HttpError(
            StatusCode::CONFLICT,
            format!(
                "凭据服务「{}」已存在（现有字段：{}），与当前脚本所需字段（{}）冲突；请选择复用现有字段、改用新服务 ID 或确认覆盖原服务配置",
                auth_cfg.provider,
                prev.fields.join(", "),
                needed
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));
    }
    Ok(())
}

async fn commit(
    State(state): State<AppState>,
    AxumPath(session): AxumPath<String>,
    Json(req): Json<OnboardCommitRequest>,
) -> HttpResult<impl IntoResponse> {
    let root = session_dir(state.home(), &session)?;
    let session_root = root.clone();
    let vault_state = state.clone();
    let (pkg_dir, pending_auth, req_snapshot) = tokio::task::spawn_blocking(
        move || -> HttpResult<(PathBuf, Option<Auth>, OnboardCommitRequest)> {
            let meta_bytes = fs::read(root.join("session.json"))
                .map_err(|_| HttpError(StatusCode::NOT_FOUND, "导入会话不存在或已过期".into()))?;
            let meta: SessionMeta =
                serde_json::from_slice(&meta_bytes).map_err(anyhow::Error::from)?;
            let payload_dir = root.join("payload");
            let primary_staged = payload_dir.join(&meta.file_name);
            let pkg = root.join("pkg");
            if pkg.exists() {
                fs::remove_dir_all(&pkg).map_err(anyhow::Error::from)?;
            }
            let previews_dir = pkg.join("previews");
            fs::create_dir_all(&previews_dir).map_err(anyhow::Error::from)?;
            let staged_preview = root.join("stage").join("previews").join("preview.png");
            if staged_preview.is_file() {
                let target_name = match (meta.kind, req.modality) {
                    (OnboardKind::Model3d, _) => "axis_sheet.png",
                    (_, Modality::Audio) => "waveform.png",
                    _ => "preview.png",
                };
                fs::copy(&staged_preview, previews_dir.join(target_name))
                    .map_err(anyhow::Error::from)?;
            }

            let (files, auth, execution) = stage_payload_files(&meta, &req, &payload_dir, &pkg)?;
            if let Some(auth_cfg) = &auth
                && !req.overwrite_provider
            {
                verify_provider_no_conflict(&vault_state.inner.vault, auth_cfg)?;
            }

            let guide = build_guide(&req, &meta, &primary_staged);
            fs::write(pkg.join("AGENT_GUIDE.md"), guide).map_err(anyhow::Error::from)?;

            let manifest = AssetManifest {
                schema: Some("https://zornu.local/schemas/asset.schema.json".to_owned()),
                id: req.id.clone(),
                version: req.version.clone(),
                name: req.name.clone(),
                role: req.role,
                form: req.form,
                modality: req.modality,
                category: req.category,
                tags: req.tags.clone(),
                summary: req.summary.clone(),
                parent_uid: None,
                spatial_profile: req.spatial_profile.clone(),
                requirements: None,
                auth: auth.clone(),
                params: None,
                execution,
                files,
            };
            let mut manifest_file =
                fs::File::create(pkg.join("asset.json")).map_err(anyhow::Error::from)?;
            serde_json::to_writer_pretty(&mut manifest_file, &manifest)
                .map_err(anyhow::Error::from)?;
            manifest_file
                .write_all(b"\n")
                .map_err(anyhow::Error::from)?;
            Ok((pkg, auth, req))
        },
    )
    .await
    .map_err(anyhow::Error::from)??;

    let receipt: PackageReceipt = state
        .with_store(move |store| store.register(&pkg_dir))
        .await?;

    if let Some(auth_cfg) = pending_auth {
        let vault_after = state.clone();
        tokio::task::spawn_blocking(move || {
            reconcile_provider(&vault_after.inner.vault, &auth_cfg, &req_snapshot)
        })
        .await
        .map_err(anyhow::Error::from)??;
    }

    let _ = tokio::task::spawn_blocking(move || fs::remove_dir_all(session_root)).await;
    Ok((StatusCode::CREATED, Json(receipt)))
}
