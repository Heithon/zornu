#!/usr/bin/env -S uv run --no-project --script
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Extract video/audio/image specs, integrated loudness (LUFS), BLAKE3, and preview/waveform PNG.

Usage:
  uv run --no-project --script skills/zornu-onboarder/probes/probe_media.py <media_or_seq_dir> [--preview <out.png>]

Stdout emits deterministic JSON only; diagnostics go to stderr.
"""

from __future__ import annotations

import argparse
import array
import json
import math
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import wave
import zlib
from pathlib import Path
from typing import Any

# --- Pure-Python official BLAKE3 (256-bit) for exact manifest file digests ---
_IV = (
    0x6A09E667,
    0xBB67AE85,
    0x3C6EF372,
    0xA54FF53A,
    0x510E527F,
    0x9B05688C,
    0x1F83D9AB,
    0x5BE0CD19,
)
_PERM = (2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8)


def _rotr32(x: int, n: int) -> int:
    return ((x >> n) | (x << (32 - n))) & 0xFFFFFFFF


def _g(s: list[int], a: int, b: int, c: int, d: int, mx: int, my: int) -> None:
    s[a] = (s[a] + s[b] + mx) & 0xFFFFFFFF
    s[d] = _rotr32(s[d] ^ s[a], 16)
    s[c] = (s[c] + s[d]) & 0xFFFFFFFF
    s[b] = _rotr32(s[b] ^ s[c], 12)
    s[a] = (s[a] + s[b] + my) & 0xFFFFFFFF
    s[d] = _rotr32(s[d] ^ s[a], 8)
    s[c] = (s[c] + s[d]) & 0xFFFFFFFF
    s[b] = _rotr32(s[b] ^ s[c], 7)


def _compress(cv: tuple[int, ...], block: bytes, counter: int, block_len: int, flags: int) -> list[int]:
    m = list(struct.unpack("<16I", block))
    s = [
        cv[0], cv[1], cv[2], cv[3], cv[4], cv[5], cv[6], cv[7],
        _IV[0], _IV[1], _IV[2], _IV[3],
        counter & 0xFFFFFFFF, (counter >> 32) & 0xFFFFFFFF,
        block_len, flags,
    ]
    for r in range(7):
        _g(s, 0, 4, 8, 12, m[0], m[1])
        _g(s, 1, 5, 9, 13, m[2], m[3])
        _g(s, 2, 6, 10, 14, m[4], m[5])
        _g(s, 3, 7, 11, 15, m[6], m[7])
        _g(s, 0, 5, 10, 15, m[8], m[9])
        _g(s, 1, 6, 11, 12, m[10], m[11])
        _g(s, 2, 7, 8, 13, m[12], m[13])
        _g(s, 3, 4, 9, 14, m[14], m[15])
        if r < 6:
            m = [m[i] for i in _PERM]
    for i in range(8):
        s[i] ^= s[i + 8]
        s[i + 8] ^= cv[i]
    return s


def _chunk_output(chunk: bytes, counter: int) -> tuple[tuple[int, ...], bytes, int, int]:
    cv: tuple[int, ...] = _IV
    if not chunk:
        return cv, b"\x00" * 64, 0, 1 | 2
    pos = 0
    total = len(chunk)
    while total - pos > 64:
        flags = 1 if pos == 0 else 0
        cv = tuple(_compress(cv, chunk[pos : pos + 64], counter, 64, flags)[:8])
        pos += 64
    rem = chunk[pos:]
    flags = (1 if pos == 0 else 0) | 2
    return cv, rem.ljust(64, b"\x00"), len(rem), flags


def _parent_cv(left: tuple[int, ...], right: tuple[int, ...]) -> tuple[int, ...]:
    block = struct.pack("<16I", *left, *right)
    return tuple(_compress(_IV, block, 0, 64, 4)[:8])


def blake3_file(path: Path) -> tuple[str, int]:
    stack: list[tuple[int, ...]] = []
    chunk_idx = 0
    size = 0
    with path.open("rb") as fh:
        prev = fh.read(1024)
        size += len(prev)
        if not prev:
            words = _compress(_IV, b"\x00" * 64, 0, 0, 1 | 2 | 8)[:8]
            return struct.pack("<8I", *words).hex(), 0
        while True:
            nxt = fh.read(1024)
            size += len(nxt)
            if not nxt:
                break
            cv, blk, blen, flags = _chunk_output(prev, chunk_idx)
            new_cv = tuple(_compress(cv, blk, chunk_idx, blen, flags)[:8])
            total_chunks = chunk_idx + 1
            while total_chunks & 1 == 0:
                new_cv = _parent_cv(stack.pop(), new_cv)
                total_chunks >>= 1
            stack.append(new_cv)
            prev = nxt
            chunk_idx += 1
    cv, blk, blen, flags = _chunk_output(prev, chunk_idx)
    if not stack:
        words = _compress(cv, blk, chunk_idx, blen, flags | 8)[:8]
        return struct.pack("<8I", *words).hex(), size
    right = tuple(_compress(cv, blk, chunk_idx, blen, flags)[:8])
    while len(stack) > 1:
        right = _parent_cv(stack.pop(), right)
    left = stack.pop()
    words = _compress(_IV, struct.pack("<16I", *left, *right), 0, 64, 4 | 8)[:8]
    return struct.pack("<8I", *words).hex(), size


# --- Minimal bitmap font & waveform / thumbnail PNG writer ---
_FONT: dict[str, tuple[int, ...]] = {
    "A": (0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11),
    "B": (0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E),
    "C": (0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E),
    "D": (0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E),
    "E": (0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F),
    "F": (0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10),
    "H": (0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11),
    "I": (0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E),
    "K": (0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11),
    "L": (0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F),
    "M": (0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11),
    "N": (0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11),
    "O": (0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E),
    "P": (0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10),
    "R": (0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11),
    "S": (0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E),
    "T": (0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04),
    "U": (0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E),
    "V": (0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04),
    "W": (0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11),
    "Z": (0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F),
    "0": (0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E),
    "1": (0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E),
    "2": (0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F),
    "3": (0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E),
    "4": (0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02),
    "5": (0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E),
    "6": (0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E),
    "7": (0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08),
    "8": (0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E),
    "9": (0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C),
    "-": (0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00),
    ".": (0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C),
    ":": (0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00),
    " ": (0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00),
}


def _atomic_write_bytes(target: Path, data: bytes) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=".media_", suffix=".png", dir=str(target.parent))
    try:
        with os.fdopen(fd, "wb") as fh:
            fh.write(data)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_name, target)
    except Exception:
        if os.path.exists(tmp_name):
            os.unlink(tmp_name)
        raise


def _encode_rgb_png(width: int, height: int, buf: bytearray) -> bytes:
    stride = width * 3
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        raw.extend(buf[y * stride : (y + 1) * stride])

    def chunk(tag: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(tag + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), level=6))
        + chunk(b"IEND", b"")
    )


def _draw_text(
    buf: bytearray,
    width: int,
    height: int,
    x: int,
    y: int,
    text: str,
    color: tuple[int, int, int],
    scale: int = 2,
) -> None:
    cx = x
    px = bytes(color)
    for ch in text.upper():
        glyph = _FONT.get(ch, _FONT[" "])
        for row_idx, bits in enumerate(glyph):
            for col_idx in range(5):
                if bits & (1 << (4 - col_idx)):
                    for sy in range(scale):
                        for sx in range(scale):
                            xx = cx + col_idx * scale + sx
                            yy = y + row_idx * scale + sy
                            if 0 <= xx < width and 0 <= yy < height:
                                idx = (yy * width + xx) * 3
                                buf[idx : idx + 3] = px
        cx += 6 * scale


def render_waveform_png(
    out_path: Path,
    samples_i16: array.array[int],
    duration_sec: float,
    sample_rate: int,
    channels: int,
    lufs: float | None,
) -> None:
    width, height = 960, 320
    buf = bytearray(bytes((24, 25, 30)) * (width * height))
    pad_l, pad_r, pad_t, pad_b = 24, 24, 38, 34
    plot_w = width - pad_l - pad_r
    plot_h = height - pad_t - pad_b
    mid_y = pad_t + plot_h // 2

    # Grid & zero axis
    grid = bytes((38, 41, 50))
    zero = bytes((68, 74, 88))
    for gy in (pad_t, pad_t + plot_h // 4, pad_t + (plot_h * 3) // 4, pad_t + plot_h - 1):
        for x in range(pad_l, width - pad_r):
            idx = (gy * width + x) * 3
            buf[idx : idx + 3] = grid
    for x in range(pad_l, width - pad_r):
        idx = (mid_y * width + x) * 3
        buf[idx : idx + 3] = zero

    total = len(samples_i16)
    peak_color = bytes((184, 59, 68))
    rms_color = bytes((228, 122, 128))
    if total > 0:
        half_h = (plot_h // 2) - 4
        for col in range(plot_w):
            i0 = (col * total) // plot_w
            i1 = max(i0 + 1, ((col + 1) * total) // plot_w)
            seg = samples_i16[i0:i1]
            if not seg:
                continue
            pk = max(abs(min(seg)), abs(max(seg))) / 32768.0
            sq = sum(float(v) * float(v) for v in seg) / len(seg)
            rms = math.sqrt(sq) / 32768.0
            pk_px = max(1, int(round(min(1.0, pk) * half_h)))
            rms_px = max(1, int(round(min(1.0, rms) * half_h)))
            x = pad_l + col
            for y in range(mid_y - pk_px, mid_y + pk_px + 1):
                idx = (y * width + x) * 3
                buf[idx : idx + 3] = peak_color
            for y in range(mid_y - rms_px, mid_y + rms_px + 1):
                idx = (y * width + x) * 3
                buf[idx : idx + 3] = rms_color

    header = f"WAVEFORM  {duration_sec:.2f}S  {sample_rate}HZ  {channels}CH"
    if lufs is not None:
        header += f"  {lufs:.1f} LUFS"
    _draw_text(buf, width, height, pad_l, 12, header, (226, 229, 236), scale=2)
    _draw_text(buf, width, height, pad_l, height - 22, "0.0S", (142, 148, 164), scale=1)
    _draw_text(
        buf,
        width,
        height,
        width - pad_r - 56,
        height - 22,
        f"{duration_sec:.2f}S",
        (142, 148, 164),
        scale=1,
    )
    _atomic_write_bytes(out_path, _encode_rgb_png(width, height, buf))


# --- Binary image header fallback (PNG / JPEG / WebP) ---
def _probe_image_header(path: Path) -> tuple[int, int, str] | None:
    with path.open("rb") as fh:
        head = fh.read(64)
    if len(head) >= 24 and head[:8] == b"\x89PNG\r\n\x1a\n" and head[12:16] == b"IHDR":
        w, h = struct.unpack(">II", head[16:24])
        return int(w), int(h), "png"
    if len(head) >= 30 and head[:4] == b"RIFF" and head[8:12] == b"WEBP":
        chunk = head[12:16]
        if chunk == b"VP8 " and len(head) >= 30:
            w, h = struct.unpack("<HH", head[26:30])
            return w & 0x3FFF, h & 0x3FFF, "webp"
        if chunk == b"VP8L" and len(head) >= 25:
            bits = struct.unpack("<I", head[21:25])[0]
            return (bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1, "webp"
        if chunk == b"VP8X" and len(head) >= 30:
            w = int.from_bytes(head[24:27], "little") + 1
            h = int.from_bytes(head[27:30], "little") + 1
            return w, h, "webp"
    if len(head) >= 4 and head[:2] == b"\xff\xd8":
        with path.open("rb") as fh:
            fh.seek(2)
            while True:
                b = fh.read(1)
                if not b:
                    break
                if b != b"\xff":
                    continue
                while b == b"\xff":
                    b = fh.read(1)
                if not b:
                    break
                marker = b[0]
                if marker in (0xD8, 0xD9) or 0xD0 <= marker <= 0xD7:
                    continue
                seg_len_b = fh.read(2)
                if len(seg_len_b) < 2:
                    break
                seg_len = struct.unpack(">H", seg_len_b)[0]
                if marker in (0xC0, 0xC1, 0xC2, 0xC3, 0xC5, 0xC6, 0xC7, 0xC9, 0xCA, 0xCB, 0xCD, 0xCE, 0xCF):
                    sof = fh.read(5)
                    if len(sof) == 5:
                        _, h, w = struct.unpack(">BHH", sof)
                        return int(w), int(h), "jpeg"
                    break
                fh.seek(max(0, seg_len - 2), os.SEEK_CUR)
    return None


def _parse_rate(rate: str | None) -> float | None:
    if not rate or rate in ("0/0", "N/A"):
        return None
    if "/" in rate:
        num_s, den_s = rate.split("/", 1)
        num, den = float(num_s), float(den_s)
        if den == 0:
            return None
        return round(num / den, 4)
    val = float(rate)
    return round(val, 4) if val > 0 else None


def _measure_ebur128(ffmpeg_bin: str, media_path: Path) -> dict[str, float | None]:
    proc = subprocess.run(
        [
            ffmpeg_bin,
            "-nostdin",
            "-nostats",
            "-hide_banner",
            "-i",
            str(media_path),
            "-vn",
            "-af",
            "ebur128=peak=true",
            "-f",
            "null",
            "-",
        ],
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    text = proc.stderr or ""
    # Parse trailing Summary block from ffmpeg ebur128 filter
    idx = text.rfind("Summary:")
    tail = text[idx:] if idx >= 0 else text
    i_matches = re.findall(r"\bI:\s*(-?\d+(?:\.\d+)?)\s*LUFS", tail)
    lra_matches = re.findall(r"\bLRA:\s*(-?\d+(?:\.\d+)?)\s*LU\b", tail)
    pk_matches = re.findall(r"\bPeak:\s*(-?\d+(?:\.\d+)?)\s*dBFS", tail)
    return {
        "integrated_lufs": float(i_matches[-1]) if i_matches else None,
        "loudness_range_lu": float(lra_matches[-1]) if lra_matches else None,
        "true_peak_dbfs": float(pk_matches[-1]) if pk_matches else None,
    }


def _decode_pcm_i16(media_path: Path, ffmpeg_bin: str | None) -> tuple[array.array[int], int, int, float]:
    if ffmpeg_bin:
        proc = subprocess.run(
            [
                ffmpeg_bin,
                "-nostdin",
                "-v",
                "error",
                "-i",
                str(media_path),
                "-vn",
                "-ac",
                "1",
                "-ar",
                "4000",
                "-f",
                "s16le",
                "-",
            ],
            capture_output=True,
            check=False,
        )
        if proc.returncode == 0 and proc.stdout:
            usable = len(proc.stdout) - (len(proc.stdout) % 2)
            samples = array.array("h")
            samples.frombytes(proc.stdout[:usable])
            if sys.byteorder != "little":
                samples.byteswap()
            return samples, 4000, 1, len(samples) / 4000.0

    if media_path.suffix.lower() == ".wav":
        with wave.open(str(media_path), "rb") as wf:
            nch = wf.getnchannels()
            sr = wf.getframerate()
            sw = wf.getsampwidth()
            nframes = wf.getnframes()
            raw = wf.readframes(nframes)
        samples = array.array("h")
        if sw == 2:
            usable = len(raw) - (len(raw) % 2)
            raw_i16 = array.array("h")
            raw_i16.frombytes(raw[:usable])
            if sys.byteorder != "little":
                raw_i16.byteswap()
            if nch > 1:
                samples.extend(raw_i16[0::nch])
            else:
                samples = raw_i16
        elif sw == 1:
            step = max(1, nch)
            for b in raw[0::step]:
                samples.append((b - 128) * 256)
        elif sw == 3:
            frame_stride = 3 * max(1, nch)
            for off in range(0, len(raw) - 2, frame_stride):
                val = int.from_bytes(raw[off : off + 3], "little", signed=True)
                samples.append(val >> 8)
        elif sw == 4:
            frame_stride = 4 * max(1, nch)
            for off in range(0, len(raw) - 3, frame_stride):
                val = int.from_bytes(raw[off : off + 4], "little", signed=True)
                samples.append(val >> 16)
        dur = (nframes / float(sr)) if sr > 0 else 0.0
        return samples, sr, nch, dur

    return array.array("h"), 0, 0, 0.0


def _render_frame_preview(
    media_path: Path,
    out_path: Path,
    ffmpeg_bin: str | None,
    seek_sec: float,
) -> bool:
    if ffmpeg_bin:
        out_path.parent.mkdir(parents=True, exist_ok=True)
        fd, tmp_name = tempfile.mkstemp(prefix=".frame_", suffix=".png", dir=str(out_path.parent))
        os.close(fd)
        try:
            cmd = [ffmpeg_bin, "-nostdin", "-y", "-v", "error"]
            if seek_sec > 0.01:
                cmd.extend(["-ss", f"{seek_sec:.3f}"])
            cmd.extend(
                [
                    "-i",
                    str(media_path),
                    "-frames:v",
                    "1",
                    "-vf",
                    "scale='min(960,iw)':-2",
                    tmp_name,
                ]
            )
            proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
            if proc.returncode == 0 and os.path.getsize(tmp_name) > 0:
                os.replace(tmp_name, out_path)
                return True
        finally:
            if os.path.exists(tmp_name):
                os.unlink(tmp_name)

    if media_path.suffix.lower() == ".png":
        _atomic_write_bytes(out_path, media_path.read_bytes())
        return True
    return False


_IMAGE_EXTS = {".png", ".jpg", ".jpeg", ".webp", ".bmp", ".tga", ".exr", ".tif", ".tiff"}
_AUDIO_EXTS = {".wav", ".mp3", ".flac", ".ogg", ".m4a", ".aac", ".opus", ".aiff"}


def _probe_image_sequence(seq_dir: Path, preview: Path | None, ffmpeg_bin: str | None) -> dict[str, Any]:
    frames = sorted(
        p for p in seq_dir.iterdir() if p.is_file() and p.suffix.lower() in _IMAGE_EXTS
    )
    if not frames:
        raise ValueError(f"目录 {seq_dir} 中未找到图像序列帧")

    hdr = _probe_image_header(frames[0])
    width, height, codec = hdr if hdr else (None, None, frames[0].suffix.lstrip(".").lower())
    files_manifest = []
    total_bytes = 0
    for f in frames:
        digest, sz = blake3_file(f)
        total_bytes += sz
        files_manifest.append({"file": f.name, "size_bytes": sz, "blake3": digest})

    preview_out: str | None = None
    if preview is not None:
        mid_frame = frames[len(frames) // 2]
        if _render_frame_preview(mid_frame, preview.resolve(), ffmpeg_bin, 0.0):
            preview_out = preview.resolve().as_posix()

    return {
        "file": seq_dir.name,
        "is_sequence": True,
        "frame_count": len(frames),
        "modality": "2d",
        "format": codec,
        "width": width,
        "height": height,
        "total_size_bytes": total_bytes,
        "frames": files_manifest,
        "preview_path": preview_out,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="ZORNU media & loudness probe")
    parser.add_argument("input", type=Path, help="Path to video/audio/image file or image sequence directory")
    parser.add_argument("--preview", type=Path, default=None, help="Output path for frame or waveform PNG")
    parser.add_argument("--no-loudness", action="store_true", help="Skip full-stream EBU R128 loudness pass")
    args = parser.parse_args()

    target = args.input.resolve()
    if not target.exists():
        print(f"媒体文件或目录不存在：{args.input}", file=sys.stderr)
        return 1

    ffprobe_bin = os.environ.get("ZORNU_FFPROBE") or shutil.which("ffprobe")
    ffmpeg_bin = os.environ.get("ZORNU_FFMPEG") or shutil.which("ffmpeg")

    try:
        if target.is_dir():
            payload = _probe_image_sequence(target, args.preview, ffmpeg_bin)
            print(json.dumps(payload, ensure_ascii=False))
            return 0

        if args.preview is not None and args.preview.resolve() == target:
            print("预览输出路径不能覆盖原始媒体文件", file=sys.stderr)
            return 1

        digest, size_bytes = blake3_file(target)
        ext = target.suffix.lower()

        width: int | None = None
        height: int | None = None
        fps: float | None = None
        duration_sec: float | None = None
        sample_rate: int | None = None
        channels: int | None = None
        video_codec: str | None = None
        audio_codec: str | None = None
        pix_fmt: str | None = None
        container_fmt: str = ext.lstrip(".")
        has_video = False
        has_audio = False

        if ffprobe_bin:
            proc = subprocess.run(
                [
                    ffprobe_bin,
                    "-v",
                    "error",
                    "-print_format",
                    "json",
                    "-show_format",
                    "-show_streams",
                    str(target),
                ],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                check=False,
            )
            if proc.returncode == 0 and proc.stdout.strip():
                info = json.loads(proc.stdout)
                fmt = info.get("format", {})
                container_fmt = fmt.get("format_name") or container_fmt
                if fmt.get("duration") not in (None, "N/A"):
                    duration_sec = round(float(fmt["duration"]), 4)
                for stream in info.get("streams", []):
                    stype = stream.get("codec_type")
                    if stype == "video" and not has_video:
                        # Ignore embedded album cover if audio already primary and disposition attached_pic
                        if stream.get("disposition", {}).get("attached_pic") == 1 and ext in _AUDIO_EXTS:
                            continue
                        has_video = True
                        video_codec = stream.get("codec_name")
                        pix_fmt = stream.get("pix_fmt")
                        width = int(stream["width"]) if "width" in stream else None
                        height = int(stream["height"]) if "height" in stream else None
                        fps = _parse_rate(stream.get("avg_frame_rate")) or _parse_rate(stream.get("r_frame_rate"))
                        if duration_sec is None and stream.get("duration") not in (None, "N/A"):
                            duration_sec = round(float(stream["duration"]), 4)
                    elif stype == "audio" and not has_audio:
                        has_audio = True
                        audio_codec = stream.get("codec_name")
                        if stream.get("sample_rate"):
                            sample_rate = int(stream["sample_rate"])
                        if stream.get("channels"):
                            channels = int(stream["channels"])
                        if duration_sec is None and stream.get("duration") not in (None, "N/A"):
                            duration_sec = round(float(stream["duration"]), 4)

        # Fallback for environments without ffprobe
        if not has_video and not has_audio:
            hdr = _probe_image_header(target)
            if hdr is not None:
                width, height, video_codec = hdr
                has_video = True
            elif ext == ".wav":
                with wave.open(str(target), "rb") as wf:
                    channels = wf.getnchannels()
                    sample_rate = wf.getframerate()
                    nframes = wf.getnframes()
                    duration_sec = round(nframes / float(sample_rate), 4) if sample_rate else 0.0
                    audio_codec = f"pcm_s{wf.getsampwidth() * 8}le"
                    has_audio = True
            else:
                print(
                    f"无法解析媒体文件 {target.name}（请确认文件有效或安装 ffprobe）",
                    file=sys.stderr,
                )
                return 2

        if ext in _IMAGE_EXTS:
            modality = "2d"
            fps = None
            duration_sec = None
        elif has_video:
            modality = "video"
        else:
            modality = "audio"

        loudness: dict[str, float | None] | None = None
        if has_audio and not args.no_loudness:
            if ffmpeg_bin:
                loudness = _measure_ebur128(ffmpeg_bin, target)
            elif ext == ".wav":
                samples, _, _, _ = _decode_pcm_i16(target, None)
                if samples:
                    sq = sum(float(v) * float(v) for v in samples) / len(samples)
                    rms = math.sqrt(sq) / 32768.0
                    pk = max(abs(min(samples)), abs(max(samples))) / 32768.0
                    loudness = {
                        "integrated_lufs": round(20.0 * math.log10(max(rms, 1e-6)) - 0.691, 2),
                        "loudness_range_lu": None,
                        "true_peak_dbfs": round(20.0 * math.log10(max(pk, 1e-6)), 2),
                    }

        preview_out: str | None = None
        if args.preview is not None:
            preview_target = args.preview.resolve()
            if modality == "audio":
                samples, dec_sr, dec_ch, dec_dur = _decode_pcm_i16(target, ffmpeg_bin)
                render_waveform_png(
                    preview_target,
                    samples,
                    duration_sec if duration_sec is not None else dec_dur,
                    sample_rate or dec_sr,
                    channels or dec_ch or 1,
                    loudness["integrated_lufs"] if loudness else None,
                )
                preview_out = preview_target.as_posix()
            else:
                seek = 0.0
                if modality == "video" and duration_sec and duration_sec > 0.2:
                    seek = min(duration_sec * 0.25, max(0.0, duration_sec - 0.05))
                if _render_frame_preview(target, preview_target, ffmpeg_bin, seek):
                    preview_out = preview_target.as_posix()

        payload = {
            "file": target.name,
            "format": container_fmt,
            "modality": modality,
            "size_bytes": size_bytes,
            "blake3": digest,
            "width": width,
            "height": height,
            "fps": fps,
            "duration_sec": duration_sec,
            "sample_rate": sample_rate,
            "channels": channels,
            "video_codec": video_codec,
            "audio_codec": audio_codec,
            "pix_fmt": pix_fmt,
            "loudness": loudness,
            "preview_path": preview_out,
        }
        print(json.dumps(payload, ensure_ascii=False))
        return 0
    except Exception as exc:  # noqa: BLE001
        print(f"媒体规格提取失败：{exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
