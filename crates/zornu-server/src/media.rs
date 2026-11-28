use std::{
    env,
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
};

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use cap_std::{ambient_authority, fs::Dir};
use futures_util::stream;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use zornu_types::{MediaProbe, SafeRelPath};

const PRIORITY_PREVIEWS: &[&str] = &[
    "cover.png",
    "cover.jpg",
    "cover.jpeg",
    "cover.webp",
    "thumbnail.png",
    "preview.png",
    "axis_sheet.png",
    "waveform.png",
];

const PREVIEW_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "svg"];

pub(crate) fn open_media(workspace: &Path, rel: &SafeRelPath) -> io::Result<std::fs::File> {
    // Use the registered, canonical root as a capability during the final open.
    let canonical = dunce::canonicalize(workspace)?;
    if canonical != workspace {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let directory = Dir::open_ambient_dir(&canonical, ambient_authority())?;
    let target = dunce::canonicalize(canonical.join(rel.as_str()))?;
    let within = target
        .strip_prefix(&canonical)
        .map_err(|_| io::Error::from(ErrorKind::PermissionDenied))?;
    let file = directory.open(within)?;
    if !file.metadata()?.is_file() {
        return Err(ErrorKind::NotFound.into());
    }
    Ok(file.into_std())
}

/// 在资产包 `previews/` 目录内定位首选封面图，供网格、列表与检视器直接展示。
pub(crate) fn primary_preview(asset_dir: &Path) -> io::Result<SafeRelPath> {
    let canonical = dunce::canonicalize(asset_dir)?;
    if canonical != asset_dir {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let previews = canonical.join("previews");
    let previews_canon = dunce::canonicalize(&previews)?;
    if !previews_canon.starts_with(&canonical) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let dir = Dir::open_ambient_dir(&previews_canon, ambient_authority())?;
    let mut files = Vec::new();
    for entry in dir.entries()? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        if let Ok(name) = entry.file_name().into_string() {
            files.push(name);
        }
    }
    files.sort();
    let chosen = PRIORITY_PREVIEWS
        .iter()
        .find_map(|want| files.iter().find(|have| have.eq_ignore_ascii_case(want)))
        .or_else(|| {
            files.iter().find(|name| {
                Path::new(name.as_str())
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| PREVIEW_EXTS.iter().any(|ok| ext.eq_ignore_ascii_case(ok)))
            })
        })
        .ok_or_else(|| io::Error::from(ErrorKind::NotFound))?;
    SafeRelPath::try_from(format!("previews/{chosen}"))
        .map_err(|_| io::Error::from(ErrorKind::NotFound))
}

fn round4(val: f64) -> f64 {
    (val * 10_000.0).round() / 10_000.0
}

fn child_boxes(buf: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= buf.len() {
        let size32 = u32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]);
        let kind = [buf[pos + 4], buf[pos + 5], buf[pos + 6], buf[pos + 7]];
        let (hdr, total) = match size32 {
            0 => (8usize, buf.len() - pos),
            1 if pos + 16 <= buf.len() => {
                let mut raw = [0u8; 8];
                raw.copy_from_slice(&buf[pos + 8..pos + 16]);
                let Ok(large) = usize::try_from(u64::from_be_bytes(raw)) else {
                    break;
                };
                (16usize, large)
            }
            n if n >= 8 => (8usize, n as usize),
            _ => break,
        };
        if total < hdr || pos + total > buf.len() {
            break;
        }
        out.push((kind, &buf[pos + hdr..pos + total]));
        pos += total;
    }
    out
}

fn parse_tkhd(payload: &[u8]) -> Option<(u32, u32)> {
    let version = *payload.first()?;
    let offset = if version == 1 { 88 } else { 76 };
    if payload.len() < offset + 8 {
        return None;
    }
    let w = u32::from_be_bytes(payload[offset..offset + 4].try_into().ok()?) >> 16;
    let h = u32::from_be_bytes(payload[offset + 4..offset + 8].try_into().ok()?) >> 16;
    (w > 0 && h > 0).then_some((w, h))
}

fn parse_mdhd(payload: &[u8]) -> Option<(u32, u64)> {
    let version = *payload.first()?;
    if version == 1 && payload.len() >= 32 {
        let scale = u32::from_be_bytes(payload[20..24].try_into().ok()?);
        let dur = u64::from_be_bytes(payload[24..32].try_into().ok()?);
        Some((scale, dur))
    } else if version == 0 && payload.len() >= 20 {
        let scale = u32::from_be_bytes(payload[12..16].try_into().ok()?);
        let dur = u64::from(u32::from_be_bytes(payload[16..20].try_into().ok()?));
        Some((scale, dur))
    } else {
        None
    }
}

fn parse_stts(payload: &[u8]) -> Option<(u64, u64)> {
    if payload.len() < 8 {
        return None;
    }
    let count = u32::from_be_bytes(payload[4..8].try_into().ok()?) as usize;
    let body = payload.get(8..8 + count.checked_mul(8)?)?;
    let mut samples = 0u64;
    let mut ticks = 0u64;
    for chunk in body.chunks_exact(8) {
        let n = u64::from(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        let dt = u64::from(u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        samples = samples.saturating_add(n);
        ticks = ticks.saturating_add(n.saturating_mul(dt));
    }
    Some((samples, ticks))
}

fn parse_trak(trak: &[u8]) -> Option<MediaProbe> {
    let mut dims = None;
    let mut mdia_slice = None;
    for (kind, body) in child_boxes(trak) {
        if &kind == b"tkhd" {
            dims = parse_tkhd(body);
        } else if &kind == b"mdia" {
            mdia_slice = Some(body);
        }
    }
    let mdia = mdia_slice?;
    let mut is_video = false;
    let mut scale_dur = None;
    let mut stts_totals = None;
    for (kind, body) in child_boxes(mdia) {
        if &kind == b"hdlr" && body.len() >= 12 {
            is_video = &body[8..12] == b"vide";
        } else if &kind == b"mdhd" {
            scale_dur = parse_mdhd(body);
        } else if &kind == b"minf" {
            for (mk, mb) in child_boxes(body) {
                if &mk == b"stbl" {
                    for (sk, sb) in child_boxes(mb) {
                        if &sk == b"stts" {
                            stts_totals = parse_stts(sb);
                        }
                    }
                }
            }
        }
    }
    if !is_video {
        return None;
    }
    let (scale, mdhd_dur) = scale_dur.unwrap_or((0, 0));
    let (samples, stts_ticks) = stts_totals.unwrap_or((0, 0));
    let ticks = if stts_ticks > 0 { stts_ticks } else { mdhd_dur };
    let fps = (scale > 0 && samples > 0 && ticks > 0)
        .then(|| round4((samples as f64 * f64::from(scale)) / ticks as f64));
    let duration_sec = (scale > 0 && ticks > 0).then(|| round4(ticks as f64 / f64::from(scale)));
    Some(MediaProbe {
        fps,
        duration_sec,
        width: dims.map(|d| d.0),
        height: dims.map(|d| d.1),
    })
}

pub(crate) fn probe_mp4_reader(file: &mut std::fs::File) -> Option<MediaProbe> {
    const MAX_MOOV: u64 = 32 * 1024 * 1024;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut pos = 0u64;
    while pos + 8 <= len {
        file.seek(SeekFrom::Start(pos)).ok()?;
        let mut hdr = [0u8; 8];
        file.read_exact(&mut hdr).ok()?;
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let kind = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let (head_len, box_len) = match size32 {
            0 => (8u64, len - pos),
            1 => {
                let mut large = [0u8; 8];
                file.read_exact(&mut large).ok()?;
                (16u64, u64::from_be_bytes(large))
            }
            n if n >= 8 => (8u64, u64::from(n)),
            _ => return None,
        };
        if box_len < head_len || pos.saturating_add(box_len) > len {
            return None;
        }
        if &kind == b"moov" {
            let payload_len = box_len - head_len;
            if payload_len > MAX_MOOV {
                return None;
            }
            let mut moov = vec![0u8; payload_len as usize];
            file.read_exact(&mut moov).ok()?;
            for (tk, tbody) in child_boxes(&moov) {
                if &tk == b"trak"
                    && let Some(found) = parse_trak(tbody)
                {
                    return Some(found);
                }
            }
            return None;
        }
        pos += box_len;
    }
    None
}

fn find_ffprobe() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("ZORNU_FFPROBE") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }
    let paths = env::var_os("PATH")?;
    for dir in env::split_paths(&paths).filter(|p| p.is_absolute()) {
        #[cfg(windows)]
        let names = ["ffprobe.exe", "ffprobe.cmd"];
        #[cfg(not(windows))]
        let names = ["ffprobe"];
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn parse_rate(raw: Option<&str>) -> Option<f64> {
    let text = raw?.trim();
    if text.is_empty() || text == "0/0" || text == "N/A" {
        return None;
    }
    let val = if let Some((n, d)) = text.split_once('/') {
        let num: f64 = n.parse().ok()?;
        let den: f64 = d.parse().ok()?;
        if den <= 0.0 {
            return None;
        }
        num / den
    } else {
        text.parse::<f64>().ok()?
    };
    (val.is_finite() && val > 0.0).then(|| round4(val))
}

fn probe_with_ffprobe(target: &Path) -> Option<MediaProbe> {
    let bin = find_ffprobe()?;
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,avg_frame_rate,r_frame_rate,duration:format=duration",
            "-of",
            "json",
        ])
        .arg(target)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let parsed: Value = serde_json::from_slice(&out.stdout).ok()?;
    let stream = parsed.get("streams")?.as_array()?.first()?;
    let fps = parse_rate(stream.get("avg_frame_rate").and_then(Value::as_str))
        .or_else(|| parse_rate(stream.get("r_frame_rate").and_then(Value::as_str)));
    let duration_sec = stream
        .get("duration")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            parsed
                .get("format")
                .and_then(|f| f.get("duration"))
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<f64>().ok())
        })
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(round4);
    Some(MediaProbe {
        fps,
        duration_sec,
        width: stream
            .get("width")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok()),
        height: stream
            .get("height")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok()),
    })
}

/// 在项目目录围栏内读取媒体文件的真实帧率与时长（优先原生 MP4/MOV 解析，回退 ffprobe）。
pub(crate) fn probe_video_meta(workspace: &Path, rel: &SafeRelPath) -> io::Result<MediaProbe> {
    let mut file = open_media(workspace, rel)?;
    if let Some(found) = probe_mp4_reader(&mut file)
        && found.fps.is_some()
    {
        return Ok(found);
    }
    let canonical = dunce::canonicalize(workspace)?;
    let target = dunce::canonicalize(canonical.join(rel.as_str()))?;
    if !target.starts_with(&canonical) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(probe_with_ffprobe(&target).unwrap_or_default())
}

fn byte_range(value: &str, length: u64) -> Option<(u64, u64)> {
    let (first, last) = value.strip_prefix("bytes=")?.split_once('-')?;
    let end = length.checked_sub(1)?;
    if first.is_empty() {
        let suffix = last.parse::<u64>().ok()?;
        return (suffix > 0).then(|| (length.saturating_sub(suffix), end));
    }
    let first = first.parse::<u64>().ok()?;
    let last = if last.is_empty() {
        end
    } else {
        last.parse::<u64>().ok()?.min(end)
    };
    (first <= last).then_some((first, last))
}

pub(crate) fn io_response(error: &io::Error) -> Response {
    match error.kind() {
        ErrorKind::NotFound | ErrorKind::NotADirectory => StatusCode::NOT_FOUND,
        ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
    .into_response()
}

pub(crate) async fn response(workspace: String, rel: SafeRelPath, headers: &HeaderMap) -> Response {
    let mime = mime_guess::from_path(rel.as_str()).first_or_octet_stream();
    let opened = tokio::task::spawn_blocking(move || {
        let file = open_media(Path::new(&workspace), &rel)?;
        let length = file.metadata()?.len();
        Ok::<_, io::Error>((file, length))
    })
    .await;
    let (file, length) = match opened {
        Ok(Ok(opened)) => opened,
        Ok(Err(error)) => return io_response(&error),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let mut response = Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        // Project HTML and SVG share the HTTP origin with the trusted local controls.
        .header(
            header::CONTENT_SECURITY_POLICY,
            "sandbox; default-src 'none'",
        );
    let mut file = tokio::fs::File::from_std(file);
    let count = if let Some(range) = headers.get(header::RANGE) {
        let Some((first, last)) = range.to_str().ok().and_then(|s| byte_range(s, length)) else {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{length}"))],
            )
                .into_response();
        };
        if let Err(error) = file.seek(SeekFrom::Start(first)).await {
            return io_response(&error);
        }
        response = response.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {first}-{last}/{length}"),
        );
        last - first + 1
    } else {
        length
    };
    response
        .header(header::CONTENT_LENGTH, count)
        .body(file_body(file, count, ()))
        .expect("known HTTP headers and a numeric byte length")
}

/// Keep the temporary archive directory alive until completion or a client disconnect.
pub(crate) fn file_body(file: tokio::fs::File, count: u64, keep: impl Send + 'static) -> Body {
    let body = stream::try_unfold(
        (file, count, keep),
        |(mut file, remaining, keep)| async move {
            if remaining == 0 {
                return Ok(None);
            }
            let mut bytes = vec![0; remaining.min(64 * 1024) as usize];
            let n = file.read(&mut bytes).await?;
            if n == 0 {
                return Err(io::Error::from(ErrorKind::UnexpectedEof));
            }
            bytes.truncate(n);
            Ok(Some((
                Bytes::from(bytes),
                (file, remaining - n as u64, keep),
            )))
        },
    );
    Body::from_stream(body)
}
