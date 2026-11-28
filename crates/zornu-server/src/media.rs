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

const MAX_FRAME_PTS: usize = 500_000;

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

fn round6(val: f64) -> f64 {
    (val * 1_000_000.0).round() / 1_000_000.0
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

fn parse_mvhd_scale(payload: &[u8]) -> Option<u32> {
    let version = *payload.first()?;
    let bytes = if version == 1 {
        payload.get(20..24)?
    } else {
        payload.get(12..16)?
    };
    let scale = u32::from_be_bytes(bytes.try_into().ok()?);
    (scale > 0).then_some(scale)
}

#[derive(Clone, Copy)]
struct ElstEntry {
    segment_dur: u64,
    media_time: i64,
}

fn parse_elst(payload: &[u8]) -> Option<Vec<ElstEntry>> {
    if payload.len() < 8 {
        return None;
    }
    let version = payload[0];
    let count = u32::from_be_bytes(payload[4..8].try_into().ok()?) as usize;
    let stride = if version == 1 { 20usize } else { 12usize };
    let body = payload.get(8..8 + count.checked_mul(stride)?)?;
    let mut out = Vec::with_capacity(count.min(64));
    for chunk in body.chunks_exact(stride) {
        let (segment_dur, media_time) = if version == 1 {
            (
                u64::from_be_bytes(chunk[0..8].try_into().ok()?),
                i64::from_be_bytes(chunk[8..16].try_into().ok()?),
            )
        } else {
            (
                u64::from(u32::from_be_bytes(chunk[0..4].try_into().ok()?)),
                i64::from(i32::from_be_bytes(chunk[4..8].try_into().ok()?)),
            )
        };
        out.push(ElstEntry {
            segment_dur,
            media_time,
        });
    }
    (!out.is_empty()).then_some(out)
}

fn parse_edts(edts: &[u8]) -> Option<Vec<ElstEntry>> {
    for (kind, body) in child_boxes(edts) {
        if &kind == b"elst"
            && let Some(entries) = parse_elst(body)
        {
            return Some(entries);
        }
    }
    None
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

fn parse_stts_runs(payload: &[u8]) -> Option<Vec<(u32, u32)>> {
    if payload.len() < 8 {
        return None;
    }
    let count = u32::from_be_bytes(payload[4..8].try_into().ok()?) as usize;
    let body = payload.get(8..8 + count.checked_mul(8)?)?;
    let mut runs = Vec::with_capacity(count.min(4096));
    for chunk in body.chunks_exact(8) {
        let n = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let dt = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        runs.push((n, dt));
    }
    Some(runs)
}

fn parse_ctts_runs(payload: &[u8]) -> Option<Vec<(u32, i64)>> {
    if payload.len() < 8 {
        return None;
    }
    let version = payload[0];
    let count = u32::from_be_bytes(payload[4..8].try_into().ok()?) as usize;
    let body = payload.get(8..8 + count.checked_mul(8)?)?;
    let mut runs = Vec::with_capacity(count.min(4096));
    for chunk in body.chunks_exact(8) {
        let n = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        let raw = [chunk[4], chunk[5], chunk[6], chunk[7]];
        let off = if version == 1 {
            i64::from(i32::from_be_bytes(raw))
        } else {
            i64::from(u32::from_be_bytes(raw))
        };
        runs.push((n, off));
    }
    Some(runs)
}

struct Mp4Timeline {
    presented_samples: u64,
    duration_sec: Option<f64>,
    frame_pts: Vec<f64>,
}

fn apply_elst_to_pts(
    pts_ticks: &[i64],
    track_scale: u32,
    movie_scale: u32,
    edits: &[ElstEntry],
) -> Mp4Timeline {
    let inv_track = 1.0 / f64::from(track_scale);
    let mut cursor_sec = 0.0f64;
    let mut frame_pts = Vec::with_capacity(pts_ticks.len());
    for edit in edits {
        let seg_sec = (edit.segment_dur > 0 && movie_scale > 0)
            .then(|| (edit.segment_dur as f64) / f64::from(movie_scale));
        if edit.media_time < 0 {
            if let Some(delay) = seg_sec {
                cursor_sec += delay;
            }
            continue;
        }
        let end_tick = seg_sec.map(|s| (edit.media_time as f64) + s * f64::from(track_scale));
        for &t in pts_ticks {
            if t >= edit.media_time && end_tick.is_none_or(|end| (t as f64) < end - 1e-3) {
                let rel = ((t - edit.media_time) as f64) * inv_track;
                frame_pts.push(round6((cursor_sec + rel).max(0.0)));
            }
        }
        if let Some(len) = seg_sec {
            cursor_sec += len;
        }
    }
    let count = frame_pts.len() as u64;
    let dur = (cursor_sec > 0.0).then(|| round4(cursor_sec));
    Mp4Timeline {
        presented_samples: count,
        duration_sec: dur,
        frame_pts,
    }
}

fn build_mp4_timeline(
    scale: u32,
    mdhd_dur: u64,
    movie_scale: Option<u32>,
    stts: &[(u32, u32)],
    ctts: Option<&[(u32, i64)]>,
    edits: Option<&[ElstEntry]>,
) -> Mp4Timeline {
    let mut samples = 0u64;
    let mut stts_ticks = 0u64;
    for &(n, dt) in stts {
        samples = samples.saturating_add(u64::from(n));
        stts_ticks = stts_ticks.saturating_add(u64::from(n).saturating_mul(u64::from(dt)));
    }
    let raw_ticks = if stts_ticks > 0 { stts_ticks } else { mdhd_dur };
    let fallback_dur =
        (scale > 0 && raw_ticks > 0).then(|| round4(raw_ticks as f64 / f64::from(scale)));
    if scale == 0 || samples == 0 || samples > MAX_FRAME_PTS as u64 {
        return Mp4Timeline {
            presented_samples: samples,
            duration_sec: fallback_dur,
            frame_pts: Vec::new(),
        };
    }
    let mut pts_ticks = Vec::with_capacity(samples as usize);
    let mut ctts_iter = ctts
        .unwrap_or(&[])
        .iter()
        .flat_map(|&(n, off)| std::iter::repeat_n(off, n as usize));
    let mut dts = 0i64;
    for &(n, dt) in stts {
        for _ in 0..n {
            let cts = ctts_iter.next().unwrap_or(0);
            pts_ticks.push(dts.saturating_add(cts));
            dts = dts.saturating_add(i64::from(dt));
        }
    }
    pts_ticks.sort_unstable();

    if let Some(elst) = edits.filter(|e| !e.is_empty()) {
        let m_scale = movie_scale.unwrap_or(scale);
        let edited = apply_elst_to_pts(&pts_ticks, scale, m_scale, elst);
        if edited.presented_samples > 0 {
            return Mp4Timeline {
                presented_samples: edited.presented_samples,
                duration_sec: edited.duration_sec.or(fallback_dur),
                frame_pts: edited.frame_pts,
            };
        }
    }

    let origin = pts_ticks.first().copied().unwrap_or(0);
    let inv = 1.0 / f64::from(scale);
    let frame_pts = pts_ticks
        .into_iter()
        .map(|t| round6((t.saturating_sub(origin).max(0) as f64) * inv))
        .collect();
    Mp4Timeline {
        presented_samples: samples,
        duration_sec: fallback_dur,
        frame_pts,
    }
}

struct StblTimings {
    stts: Option<Vec<(u32, u32)>>,
    ctts: Option<Vec<(u32, i64)>>,
}

fn parse_stbl_timings(stbl: &[u8]) -> StblTimings {
    let mut stts = None;
    let mut ctts = None;
    for (sk, sb) in child_boxes(stbl) {
        if &sk == b"stts" {
            stts = parse_stts_runs(sb);
        } else if &sk == b"ctts" {
            ctts = parse_ctts_runs(sb);
        }
    }
    StblTimings { stts, ctts }
}

fn parse_trak(trak: &[u8], movie_scale: Option<u32>) -> Option<MediaProbe> {
    let mut dims = None;
    let mut mdia_slice = None;
    let mut edits = None;
    for (kind, body) in child_boxes(trak) {
        if &kind == b"tkhd" {
            dims = parse_tkhd(body);
        } else if &kind == b"edts" {
            edits = parse_edts(body);
        } else if &kind == b"mdia" {
            mdia_slice = Some(body);
        }
    }
    let mdia = mdia_slice?;
    let mut is_video = false;
    let mut scale_dur = None;
    let mut stts_runs = None;
    let mut ctts_runs = None;
    for (kind, body) in child_boxes(mdia) {
        if &kind == b"hdlr" && body.len() >= 12 {
            is_video = &body[8..12] == b"vide";
        } else if &kind == b"mdhd" {
            scale_dur = parse_mdhd(body);
        } else if &kind == b"minf" {
            for (mk, mb) in child_boxes(body) {
                if &mk == b"stbl" {
                    let timings = parse_stbl_timings(mb);
                    stts_runs = timings.stts;
                    ctts_runs = timings.ctts;
                }
            }
        }
    }
    if !is_video {
        return None;
    }
    let (scale, mdhd_dur) = scale_dur.unwrap_or((0, 0));
    let timeline = build_mp4_timeline(
        scale,
        mdhd_dur,
        movie_scale,
        stts_runs.as_deref().unwrap_or(&[]),
        ctts_runs.as_deref(),
        edits.as_deref(),
    );
    let fps = match (timeline.presented_samples, timeline.duration_sec) {
        (n, Some(dur)) if n > 0 && dur > 0.0 => Some(round4((n as f64) / dur)),
        _ => None,
    };
    Some(MediaProbe {
        fps,
        duration_sec: timeline.duration_sec,
        width: dims.map(|d| d.0),
        height: dims.map(|d| d.1),
        frame_pts: timeline.frame_pts,
    })
}

pub(crate) fn probe_mp4_reader(file: &mut std::fs::File) -> Option<MediaProbe> {
    const MAX_MOOV: u64 = 64 * 1024 * 1024;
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
            let boxes = child_boxes(&moov);
            let movie_scale = boxes
                .iter()
                .find(|(k, _)| k == b"mvhd")
                .and_then(|(_, b)| parse_mvhd_scale(b));
            for (tk, tbody) in boxes {
                if &tk == b"trak"
                    && let Some(found) = parse_trak(tbody, movie_scale)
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

fn ebml_vint_id(buf: &[u8]) -> Option<(u32, usize)> {
    let first = *buf.first()?;
    let width = (first.leading_zeros() as usize) + 1;
    if width > 4 || buf.len() < width {
        return None;
    }
    let mut val = 0u32;
    for &b in &buf[..width] {
        val = (val << 8) | u32::from(b);
    }
    Some((val, width))
}

fn ebml_vint_size(buf: &[u8]) -> Option<(Option<usize>, usize)> {
    let first = *buf.first()?;
    let width = (first.leading_zeros() as usize) + 1;
    if width > 8 || buf.len() < width {
        return None;
    }
    let mask = if width == 8 {
        0u8
    } else {
        (1u8 << (8 - width)) - 1
    };
    let mut val = u64::from(first & mask);
    let mut all_ones = (first & mask) == mask;
    for &b in &buf[1..width] {
        val = (val << 8) | u64::from(b);
        all_ones &= b == 0xFF;
    }
    if all_ones {
        Some((None, width))
    } else {
        usize::try_from(val).ok().map(|v| (Some(v), width))
    }
}

fn read_ebml_hdr_from_file(file: &mut std::fs::File, limit: u64) -> Option<(u32, u64, u64)> {
    let start = file.stream_position().ok()?;
    if start >= limit {
        return None;
    }
    let mut b0 = [0u8; 1];
    file.read_exact(&mut b0).ok()?;
    let id_w = (b0[0].leading_zeros() as usize) + 1;
    if id_w > 4 || start + (id_w as u64) > limit {
        return None;
    }
    let mut id = u32::from(b0[0]);
    if id_w > 1 {
        let mut rest = [0u8; 3];
        file.read_exact(&mut rest[..id_w - 1]).ok()?;
        for &b in &rest[..id_w - 1] {
            id = (id << 8) | u32::from(b);
        }
    }

    let mut s0 = [0u8; 1];
    file.read_exact(&mut s0).ok()?;
    let sz_w = (s0[0].leading_zeros() as usize) + 1;
    let body_pos = start + (id_w as u64) + (sz_w as u64);
    if sz_w > 8 || body_pos > limit {
        return None;
    }
    let mask = if sz_w == 8 {
        0u8
    } else {
        (1u8 << (8 - sz_w)) - 1
    };
    let mut sz = u64::from(s0[0] & mask);
    let mut all_ones = (s0[0] & mask) == mask;
    if sz_w > 1 {
        let mut srest = [0u8; 7];
        file.read_exact(&mut srest[..sz_w - 1]).ok()?;
        for &b in &srest[..sz_w - 1] {
            sz = (sz << 8) | u64::from(b);
            all_ones &= b == 0xFF;
        }
    }
    let body_len = if all_ones {
        limit - body_pos
    } else {
        sz.min(limit - body_pos)
    };
    Some((id, body_pos, body_len))
}

fn next_ebml_elem(buf: &[u8]) -> Option<(u32, &[u8], &[u8])> {
    let (id, id_w) = ebml_vint_id(buf)?;
    let (sz_opt, sz_w) = ebml_vint_size(&buf[id_w..])?;
    let hdr = id_w + sz_w;
    let avail = buf.len().checked_sub(hdr)?;
    let body_len = sz_opt.unwrap_or(avail).min(avail);
    Some((id, &buf[hdr..hdr + body_len], &buf[hdr + body_len..]))
}

fn ebml_uint(body: &[u8]) -> Option<u64> {
    if body.is_empty() || body.len() > 8 {
        return None;
    }
    let mut val = 0u64;
    for &b in body {
        val = (val << 8) | u64::from(b);
    }
    Some(val)
}

fn ebml_float(body: &[u8]) -> Option<f64> {
    match body.len() {
        4 => Some(f64::from(f32::from_be_bytes(body.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(body.try_into().ok()?)),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct EbmlTrackMeta {
    track_num: u64,
    default_dur_ns: Option<u64>,
    width: Option<u32>,
    height: Option<u32>,
}

fn parse_ebml_video_dims(mut vbuf: &[u8]) -> (Option<u32>, Option<u32>) {
    let mut width = None;
    let mut height = None;
    while let Some((vid, vbody, rest)) = next_ebml_elem(vbuf) {
        vbuf = rest;
        if vid == 0xB0 {
            width = ebml_uint(vbody).and_then(|v| u32::try_from(v).ok());
        } else if vid == 0xBA {
            height = ebml_uint(vbody).and_then(|v| u32::try_from(v).ok());
        }
    }
    (width, height)
}

fn parse_ebml_track_entry(mut buf: &[u8]) -> Option<EbmlTrackMeta> {
    let mut track_num = None;
    let mut is_video = false;
    let mut default_dur_ns = None;
    let mut dims = (None, None);
    while let Some((id, body, rest)) = next_ebml_elem(buf) {
        buf = rest;
        match id {
            0xD7 => track_num = ebml_uint(body),
            0x83 => is_video = ebml_uint(body) == Some(1),
            0x23E383 => default_dur_ns = ebml_uint(body).filter(|&d| d > 0),
            0xE0 => dims = parse_ebml_video_dims(body),
            _ => {}
        }
    }
    is_video.then_some(EbmlTrackMeta {
        track_num: track_num?,
        default_dur_ns,
        width: dims.0,
        height: dims.1,
    })
}

fn find_ebml_video_track(mut buf: &[u8]) -> Option<EbmlTrackMeta> {
    while let Some((tid, tbody, rest)) = next_ebml_elem(buf) {
        buf = rest;
        if tid == 0xAE
            && let Some(found) = parse_ebml_track_entry(tbody)
        {
            return Some(found);
        }
    }
    None
}

fn parse_ebml_block_rel_tc(block: &[u8], target_track: u64) -> Option<i16> {
    let (raw_vint, w) = ebml_vint_size(block)?;
    let track_num = raw_vint? as u64;
    if track_num != target_track || block.len() < w + 2 {
        return None;
    }
    Some(i16::from_be_bytes([block[w], block[w + 1]]))
}

fn parse_ebml_block_group(mut gbuf: &[u8], video_track: u64) -> Option<i16> {
    while let Some((gid, gbody, rest)) = next_ebml_elem(gbuf) {
        gbuf = rest;
        if gid == 0xA1 {
            return parse_ebml_block_rel_tc(gbody, video_track);
        }
    }
    None
}

struct EbmlFrames {
    ticks: Vec<i64>,
    total_count: u64,
    overflowed: bool,
}

impl EbmlFrames {
    fn record(&mut self, tick: i64) {
        self.total_count = self.total_count.saturating_add(1);
        if !self.overflowed {
            if self.ticks.len() < MAX_FRAME_PTS {
                self.ticks.push(tick);
            } else {
                self.overflowed = true;
                self.ticks.clear();
            }
        }
    }
}

fn parse_ebml_cluster(mut buf: &[u8], video_track: u64, frames: &mut EbmlFrames) {
    let mut cluster_tc = 0i64;
    while let Some((id, body, rest)) = next_ebml_elem(buf) {
        buf = rest;
        match id {
            0xE7 => {
                if let Some(tc) = ebml_uint(body) {
                    cluster_tc = tc as i64;
                }
            }
            0xA3 => {
                if let Some(rel) = parse_ebml_block_rel_tc(body, video_track) {
                    frames.record(cluster_tc.saturating_add(i64::from(rel)));
                }
            }
            0xA0 => {
                if let Some(rel) = parse_ebml_block_group(body, video_track) {
                    frames.record(cluster_tc.saturating_add(i64::from(rel)));
                }
            }
            _ => {}
        }
    }
}

fn parse_ebml_info(mut buf: &[u8]) -> (u64, Option<f64>) {
    let mut scale_ns = 1_000_000u64;
    let mut dur_ticks = None;
    while let Some((id, body, rest)) = next_ebml_elem(buf) {
        buf = rest;
        if id == 0x2AD7B1 {
            if let Some(s) = ebml_uint(body).filter(|&v| v > 0) {
                scale_ns = s;
            }
        } else if id == 0x4489 {
            dur_ticks = ebml_float(body).filter(|d| d.is_finite() && *d > 0.0);
        }
    }
    (scale_ns, dur_ticks)
}

fn finalize_ebml_probe(
    tr: EbmlTrackMeta,
    scale_ns: u64,
    dur_ticks: Option<f64>,
    mut frames: EbmlFrames,
) -> MediaProbe {
    let tick_sec = (scale_ns as f64) / 1_000_000_000.0;
    let default_step = tr.default_dur_ns.map(|ns| (ns as f64) / 1_000_000_000.0);

    let frame_pts: Vec<f64> = if frames.overflowed {
        Vec::new()
    } else {
        frames.ticks.sort_unstable();
        frames.ticks.dedup();
        let origin = frames.ticks.first().copied().unwrap_or(0).min(0);
        frames
            .ticks
            .iter()
            .map(|&t| round6(((t - origin).max(0) as f64) * tick_sec))
            .collect()
    };

    let inferred_tail = if frame_pts.len() >= 2 {
        let last = frame_pts[frame_pts.len() - 1];
        let avg_gap = (last - frame_pts[0]) / ((frame_pts.len() - 1) as f64);
        Some(last + default_step.unwrap_or(avg_gap))
    } else {
        frame_pts
            .last()
            .copied()
            .and_then(|last| default_step.map(|d| last + d))
    };
    let duration_sec = dur_ticks
        .map(|d| d * tick_sec)
        .or(inferred_tail)
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(round4);
    let sample_count = if frames.overflowed {
        frames.total_count as usize
    } else {
        frame_pts.len()
    };
    let fps = match (sample_count, duration_sec, default_step) {
        (n, Some(dur), _) if n > 0 && dur > 0.0 => Some(round4((n as f64) / dur)),
        (_, _, Some(step)) if step > 0.0 => Some(round4(1.0 / step)),
        _ => None,
    };
    MediaProbe {
        fps,
        duration_sec,
        width: tr.width,
        height: tr.height,
        frame_pts,
    }
}

/// 流式解析 WebM / Matroska 容器：不受文件总大小限制，超出帧表上限时平滑回退到帧率而非截断帧表。
pub(crate) fn probe_ebml_reader(file: &mut std::fs::File) -> Option<MediaProbe> {
    const MAX_ATOM_BYTES: u64 = 32 * 1024 * 1024;
    let total_len = file.metadata().ok()?.len();
    if total_len < 16 {
        return None;
    }
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).ok()?;
    if magic != [0x1A, 0x45, 0xDF, 0xA3] {
        return None;
    }
    file.seek(SeekFrom::Start(0)).ok()?;

    let mut seg_bounds: Option<(u64, u64)> = None;
    while let Some((id, body_pos, body_len)) = read_ebml_hdr_from_file(file, total_len) {
        if id == 0x1853_8067 {
            seg_bounds = Some((body_pos, body_pos.saturating_add(body_len).min(total_len)));
            break;
        }
        file.seek(SeekFrom::Start(body_pos.saturating_add(body_len)))
            .ok()?;
    }

    let (seg_start, seg_end) = seg_bounds?;
    file.seek(SeekFrom::Start(seg_start)).ok()?;

    let mut scale_ns = 1_000_000u64;
    let mut dur_ticks = None;
    let mut track: Option<EbmlTrackMeta> = None;
    let mut frames = EbmlFrames {
        ticks: Vec::new(),
        total_count: 0,
        overflowed: false,
    };
    let mut scratch = Vec::new();

    while let Some((id, body_pos, body_len)) = read_ebml_hdr_from_file(file, seg_end) {
        let next_pos = body_pos.saturating_add(body_len).min(seg_end);
        let want_read =
            matches!(id, 0x1549_A966 | 0x1654_AE6B | 0x1F43_B675) && body_len <= MAX_ATOM_BYTES;
        if want_read && let Ok(n) = usize::try_from(body_len) {
            scratch.resize(n, 0);
            if file.read_exact(&mut scratch).is_err() {
                break;
            }
            match id {
                0x1549_A966 => {
                    let (s, d) = parse_ebml_info(&scratch);
                    scale_ns = s;
                    dur_ticks = d;
                }
                0x1654_AE6B if track.is_none() => {
                    track = find_ebml_video_track(&scratch);
                }
                0x1F43_B675 => {
                    if let Some(tr) = track {
                        parse_ebml_cluster(&scratch, tr.track_num, &mut frames);
                    }
                }
                _ => {}
            }
        }
        if file.seek(SeekFrom::Start(next_pos)).is_err() {
            break;
        }
    }

    Some(finalize_ebml_probe(track?, scale_ns, dur_ticks, frames))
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

fn parse_ffprobe_packets(parsed: &Value) -> Vec<f64> {
    let Some(packets) = parsed.get("packets").and_then(Value::as_array) else {
        return Vec::new();
    };
    if packets.len() > MAX_FRAME_PTS {
        return Vec::new();
    }
    let mut pts: Vec<f64> = packets
        .iter()
        .filter_map(|p| p.get("pts_time").and_then(Value::as_str))
        .filter_map(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .collect();
    pts.sort_by(|a, b| a.total_cmp(b));
    let origin = pts.first().copied().unwrap_or(0.0).min(0.0);
    let mut out: Vec<f64> = Vec::with_capacity(pts.len());
    for raw in pts {
        let shifted = round6((raw - origin).max(0.0));
        if out.last().is_none_or(|prev| (shifted - *prev).abs() > 1e-6) {
            out.push(shifted);
        }
    }
    out
}

fn probe_with_ffprobe(target: &Path) -> Option<MediaProbe> {
    let bin = find_ffprobe()?;
    let mut cmd = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let limit_arg = format!("%+#{}", MAX_FRAME_PTS + 2);
    let out = cmd
        .args([
            "-v",
            "error",
            "-read_intervals",
            &limit_arg,
            "-select_streams",
            "v:0",
            "-show_entries",
            "packet=pts_time:stream=width,height,avg_frame_rate,r_frame_rate,duration:format=duration",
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
    let frame_pts = parse_ffprobe_packets(&parsed);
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
    let fps = parse_rate(stream.get("avg_frame_rate").and_then(Value::as_str))
        .or_else(|| parse_rate(stream.get("r_frame_rate").and_then(Value::as_str)))
        .or_else(|| {
            let dur = duration_sec?;
            (!frame_pts.is_empty() && dur > 0.0).then(|| round4((frame_pts.len() as f64) / dur))
        });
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
        frame_pts,
    })
}

/// 在项目目录围栏内读取媒体文件的真实帧率、时长与逐帧时间戳（优先原生 MP4/MOV/WebM 解析，回退 ffprobe）。
pub(crate) fn probe_video_meta(workspace: &Path, rel: &SafeRelPath) -> io::Result<MediaProbe> {
    let mut file = open_media(workspace, rel)?;
    if let Some(found) = probe_mp4_reader(&mut file)
        && (found.fps.is_some() || !found.frame_pts.is_empty())
    {
        return Ok(found);
    }
    if let Some(found) = probe_ebml_reader(&mut file)
        && (found.fps.is_some() || !found.frame_pts.is_empty())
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
