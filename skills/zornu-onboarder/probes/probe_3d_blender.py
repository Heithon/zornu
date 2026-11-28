#!/usr/bin/env -S uv run --no-project --script
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Extract 3D spatial specs, bone hierarchy, animation durations, and render a 2x2 axis sheet.

Supports both execution modes:
  1. uv run --no-project --script skills/zornu-onboarder/probes/probe_3d_blender.py <model> --preview <out.png>
  2. blender --background --factory-startup --python skills/zornu-onboarder/probes/probe_3d_blender.py -- <model> --preview <out.png>

Stdout emits deterministic JSON only; diagnostics go to stderr.
"""

from __future__ import annotations

import argparse
import base64
import json
import math
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import urllib.parse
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


# --- Minimal 5x7 uppercase bitmap font & software 2x2 PNG renderer ---
_FONT: dict[str, tuple[int, ...]] = {
    "A": (0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11),
    "B": (0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E),
    "C": (0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E),
    "D": (0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E),
    "E": (0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F),
    "F": (0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10),
    "G": (0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F),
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
    "X": (0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11),
    "Y": (0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04),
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
    "+": (0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00),
    "-": (0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00),
    ".": (0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C),
    ":": (0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00),
    "/": (0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10),
    " ": (0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00),
}


class Canvas:
    def __init__(self, width: int, height: int, bg: tuple[int, int, int]) -> None:
        self.w = width
        self.h = height
        self.buf = bytearray(bytes(bg) * (width * height))

    def set_px(self, x: int, y: int, color: tuple[int, int, int]) -> None:
        if 0 <= x < self.w and 0 <= y < self.h:
            idx = (y * self.w + x) * 3
            self.buf[idx : idx + 3] = bytes(color)

    def line(
        self,
        x0: int,
        y0: int,
        x1: int,
        y1: int,
        color: tuple[int, int, int],
        clip: tuple[int, int, int, int] | None = None,
    ) -> None:
        dx = abs(x1 - x0)
        sx = 1 if x0 < x1 else -1
        dy = -abs(y1 - y0)
        sy = 1 if y0 < y1 else -1
        err = dx + dy
        steps = 0
        limit = max(self.w, self.h) * 4
        while steps < limit:
            if clip is None or (clip[0] <= x0 < clip[2] and clip[1] <= y0 < clip[3]):
                self.set_px(x0, y0, color)
            if x0 == x1 and y0 == y1:
                break
            e2 = 2 * err
            if e2 >= dy:
                err += dy
                x0 += sx
            if e2 <= dx:
                err += dx
                y0 += sy
            steps += 1

    def arrow(
        self,
        x0: int,
        y0: int,
        x1: int,
        y1: int,
        color: tuple[int, int, int],
        clip: tuple[int, int, int, int],
    ) -> None:
        self.line(x0, y0, x1, y1, color, clip)
        ang = math.atan2(y1 - y0, x1 - x0)
        for delta in (2.6, -2.6):
            hx = int(round(x1 + 7 * math.cos(ang + delta)))
            hy = int(round(y1 + 7 * math.sin(ang + delta)))
            self.line(x1, y1, hx, hy, color, clip)

    def fill_tri(
        self,
        p0: tuple[int, int],
        p1: tuple[int, int],
        p2: tuple[int, int],
        color: tuple[int, int, int],
        clip: tuple[int, int, int, int],
    ) -> None:
        min_x = max(clip[0], min(p0[0], p1[0], p2[0]))
        max_x = min(clip[2] - 1, max(p0[0], p1[0], p2[0]))
        min_y = max(clip[1], min(p0[1], p1[1], p2[1]))
        max_y = min(clip[3] - 1, max(p0[1], p1[1], p2[1]))
        if min_x > max_x or min_y > max_y:
            return
        denom = (p1[1] - p2[1]) * (p0[0] - p2[0]) + (p2[0] - p1[0]) * (p0[1] - p2[1])
        if denom == 0:
            return
        row_bytes = bytes(color)
        for y in range(min_y, max_y + 1):
            for x in range(min_x, max_x + 1):
                w0 = (p1[1] - p2[1]) * (x - p2[0]) + (p2[0] - p1[0]) * (y - p2[1])
                w1 = (p2[1] - p0[1]) * (x - p2[0]) + (p0[0] - p2[0]) * (y - p2[1])
                w2 = denom - w0 - w1
                if (denom > 0 and w0 >= 0 and w1 >= 0 and w2 >= 0) or (
                    denom < 0 and w0 <= 0 and w1 <= 0 and w2 <= 0
                ):
                    idx = (y * self.w + x) * 3
                    self.buf[idx : idx + 3] = row_bytes

    def text(self, x: int, y: int, label: str, color: tuple[int, int, int], scale: int = 2) -> None:
        cx = x
        for ch in label.upper():
            glyph = _FONT.get(ch, _FONT[" "])
            for row_idx, bits in enumerate(glyph):
                for col_idx in range(5):
                    if bits & (1 << (4 - col_idx)):
                        for sy in range(scale):
                            for sx in range(scale):
                                self.set_px(cx + col_idx * scale + sx, y + row_idx * scale + sy, color)
            cx += 6 * scale

    def save_png(self, path: Path) -> None:
        path.parent.mkdir(parents=True, exist_ok=True)
        stride = self.w * 3
        raw = bytearray()
        for y in range(self.h):
            raw.append(0)
            raw.extend(self.buf[y * stride : (y + 1) * stride])

        def chunk(tag: bytes, payload: bytes) -> bytes:
            crc = zlib.crc32(tag + payload) & 0xFFFFFFFF
            return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", crc)

        ihdr = struct.pack(">IIBBBBB", self.w, self.h, 8, 2, 0, 0, 0)
        png = (
            b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", ihdr)
            + chunk(b"IDAT", zlib.compress(bytes(raw), level=6))
            + chunk(b"IEND", b"")
        )
        fd, tmp_name = tempfile.mkstemp(prefix=".axis_", suffix=".png", dir=str(path.parent))
        try:
            with os.fdopen(fd, "wb") as fh:
                fh.write(png)
                fh.flush()
                os.fsync(fh.fileno())
            os.replace(tmp_name, path)
        except Exception:
            if os.path.exists(tmp_name):
                os.unlink(tmp_name)
            raise


def _grid_step(extent: float) -> float:
    if extent <= 0:
        return 1.0
    raw = extent / 5.0
    mag = 10 ** math.floor(math.log10(raw))
    for mult in (1.0, 2.0, 5.0, 10.0):
        if mult * mag >= raw:
            return mult * mag
    return 1.0


def render_axis_sheet(
    out_path: Path,
    vertices: list[tuple[float, float, float]],
    triangles: list[tuple[int, int, int]],
    bbox_min: list[float],
    bbox_max: list[float],
    up_axis: str,
) -> None:
    panel = 480
    canvas = Canvas(panel * 2, panel * 2, (20, 21, 26))
    border = (48, 52, 64)
    canvas.line(panel, 0, panel, panel * 2 - 1, border)
    canvas.line(0, panel, panel * 2 - 1, panel, border)

    # Subsample triangles deterministically for dense meshes to keep rendering sub-second.
    max_tris = 8000
    if len(triangles) > max_tris:
        stride = max(1, len(triangles) // max_tris)
        draw_tris = triangles[::stride]
    else:
        draw_tris = triangles

    cx = 0.5 * (bbox_min[0] + bbox_max[0])
    cy = 0.5 * (bbox_min[1] + bbox_max[1])
    cz = 0.5 * (bbox_min[2] + bbox_max[2])
    span = max(
        bbox_max[0] - bbox_min[0],
        bbox_max[1] - bbox_min[1],
        bbox_max[2] - bbox_min[2],
        0.5,
    )
    half = max(span * 0.72, 0.6)
    step = _grid_step(half * 2.0)
    scale = (panel * 0.40) / half

    col_x = (224, 82, 86)
    col_y = (63, 163, 114)
    col_z = (75, 131, 195)
    grid_col = (34, 37, 46)
    ground_col = (72, 78, 96)

    z_up = up_axis.endswith("Z")

    def proj_front(v: tuple[float, float, float]) -> tuple[float, float, float]:
        return (v[0] - cx, (v[2] - cz) if z_up else (v[1] - cy), (-v[1] if z_up else v[2]))

    def proj_right(v: tuple[float, float, float]) -> tuple[float, float, float]:
        return ((v[1] - cy) if z_up else (cz - v[2]), (v[2] - cz) if z_up else (v[1] - cy), v[0])

    def proj_top(v: tuple[float, float, float]) -> tuple[float, float, float]:
        return (v[0] - cx, (v[1] - cy) if z_up else (cz - v[2]), (v[2] if z_up else v[1]))

    def proj_iso(v: tuple[float, float, float]) -> tuple[float, float, float]:
        dx, dy, dz = v[0] - cx, v[1] - cy, v[2] - cz
        if z_up:
            ux = (dx - dy) * 0.7071
            uy = dz - (dx + dy) * 0.3536
            uz = (dx + dy) * 0.6124 + dz * 0.5
        else:
            ux = (dx - dz) * 0.7071
            uy = dy - (dx + dz) * 0.3536
            uz = (dx + dz) * 0.6124 + dy * 0.5
        return (ux, uy, uz)

    views = [
        ("FRONT", (0, 0, panel, panel), proj_front),
        ("RIGHT", (panel, 0, panel * 2, panel), proj_right),
        ("TOP", (0, panel, panel, panel * 2), proj_top),
        ("ISO 3/4", (panel, panel, panel * 2, panel * 2), proj_iso),
    ]

    for title, clip, projector in views:
        ox = (clip[0] + clip[2]) // 2
        oy = (clip[1] + clip[3]) // 2

        if title != "ISO 3/4":
            ticks = int(math.ceil(half / step)) + 1
            for k in range(-ticks, ticks + 1):
                g = k * step
                px = int(round(ox + g * scale))
                py = int(round(oy - g * scale))
                canvas.line(px, clip[1] + 28, px, clip[3] - 12, grid_col, clip)
                canvas.line(clip[0] + 12, py, clip[2] - 12, py, grid_col, clip)
            # Highlight world origin ground line (y=0 or z=0)
            if title in ("FRONT", "RIGHT"):
                g0_u, g0_v, _ = projector((0.0, 0.0, 0.0))
                gy = int(round(oy - g0_v * scale))
                canvas.line(clip[0] + 8, gy, clip[2] - 8, gy, ground_col, clip)

        # Render depth-sorted shaded triangles + crisp silhouette wireframe
        projected = [projector(v) for v in vertices]
        screen = [(int(round(ox + u * scale)), int(round(oy - v * scale)), d) for u, v, d in projected]
        ordered: list[tuple[float, int, int, int]] = []
        for i0, i1, i2 in draw_tris:
            if i0 < len(screen) and i1 < len(screen) and i2 < len(screen):
                z_avg = (screen[i0][2] + screen[i1][2] + screen[i2][2]) / 3.0
                ordered.append((z_avg, i0, i1, i2))
        ordered.sort(key=lambda item: item[0])

        for _, i0, i1, i2 in ordered:
            v0, v1, v2 = vertices[i0], vertices[i1], vertices[i2]
            ux, uy, uz = v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]
            vx, vy, vz = v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]
            nx = uy * vz - uz * vy
            ny = uz * vx - ux * vz
            nz = ux * vy - uy * vx
            nlen = math.sqrt(nx * nx + ny * ny + nz * nz) or 1.0
            shade = abs(nx * 0.45 + ny * 0.65 + nz * 0.61) / nlen
            lum = int(88 + 98 * min(1.0, max(0.0, shade)))
            fill = (lum, lum + 3, lum + 8)
            s0 = (screen[i0][0], screen[i0][1])
            s1 = (screen[i1][0], screen[i1][1])
            s2 = (screen[i2][0], screen[i2][1])
            canvas.fill_tri(s0, s1, s2, fill, clip)
            edge = (max(40, lum - 30), max(42, lum - 28), max(48, lum - 22))
            canvas.line(s0[0], s0[1], s1[0], s1[1], edge, clip)
            canvas.line(s1[0], s1[1], s2[0], s2[1], edge, clip)
            canvas.line(s2[0], s2[1], s0[0], s0[1], edge, clip)

        # Draw bounding box corners
        corners = [
            (bbox_min[0], bbox_min[1], bbox_min[2]),
            (bbox_max[0], bbox_min[1], bbox_min[2]),
            (bbox_max[0], bbox_max[1], bbox_min[2]),
            (bbox_min[0], bbox_max[1], bbox_min[2]),
            (bbox_min[0], bbox_min[1], bbox_max[2]),
            (bbox_max[0], bbox_min[1], bbox_max[2]),
            (bbox_max[0], bbox_max[1], bbox_max[2]),
            (bbox_min[0], bbox_max[1], bbox_max[2]),
        ]
        c_scr = []
        for c in corners:
            cu, cv, _ = projector(c)
            c_scr.append((int(round(ox + cu * scale)), int(round(oy - cv * scale))))
        bbox_edges = (
            (0, 1), (1, 2), (2, 3), (3, 0),
            (4, 5), (5, 6), (6, 7), (7, 4),
            (0, 4), (1, 5), (2, 6), (3, 7),
        )
        for a, b in bbox_edges:
            canvas.line(c_scr[a][0], c_scr[a][1], c_scr[b][0], c_scr[b][1], (115, 92, 68), clip)

        # Draw +/-X, +/-Y, +/-Z colored world-origin axes & labels
        axis_len = half * 0.55
        o_u, o_v, _ = projector((0.0, 0.0, 0.0))
        o_px = (int(round(ox + o_u * scale)), int(round(oy - o_v * scale)))
        for label, vec, color in (
            ("+X", (axis_len, 0.0, 0.0), col_x),
            ("-X", (-axis_len * 0.45, 0.0, 0.0), (120, 52, 55)),
            ("+Y", (0.0, axis_len, 0.0), col_y),
            ("-Y", (0.0, -axis_len * 0.45, 0.0), (42, 95, 68)),
            ("+Z", (0.0, 0.0, axis_len), col_z),
            ("-Z", (0.0, 0.0, -axis_len * 0.45), (48, 76, 112)),
        ):
            au, av, _ = projector(vec)
            end_px = (int(round(ox + au * scale)), int(round(oy - av * scale)))
            if abs(end_px[0] - o_px[0]) + abs(end_px[1] - o_px[1]) >= 8:
                if label.startswith("+"):
                    canvas.arrow(o_px[0], o_px[1], end_px[0], end_px[1], color, clip)
                    lx = min(clip[2] - 28, max(clip[0] + 6, end_px[0] + 4))
                    ly = min(clip[3] - 18, max(clip[1] + 24, end_px[1] - 6))
                    canvas.text(lx, ly, label, color, scale=2)
                else:
                    canvas.line(o_px[0], o_px[1], end_px[0], end_px[1], color, clip)

        canvas.text(clip[0] + 12, clip[1] + 10, title, (226, 229, 236), scale=2)
        canvas.text(clip[2] - 138, clip[1] + 12, f"GRID:{step:.2g}M", (142, 148, 164), scale=1)

    dims = (
        f"SIZE X:{bbox_max[0] - bbox_min[0]:.2f}M "
        f"Y:{bbox_max[1] - bbox_min[1]:.2f}M "
        f"Z:{bbox_max[2] - bbox_min[2]:.2f}M"
    )
    canvas.text(12, panel * 2 - 16, dims, (186, 192, 204), scale=1)
    canvas.save_png(out_path)


# --- Bone slot heuristics ---
def _infer_host_slots(bones: list[str]) -> dict[str, str] | None:
    slots: dict[str, str] = {}
    patterns = (
        ("root", ("root", "pelvis", "hips", "cog")),
        ("head", ("head", "neck_end", "skull")),
        ("hand_l", ("hand.l", "hand_l", "lefthand", "l_hand")),
        ("hand_r", ("hand.r", "hand_r", "righthand", "r_hand")),
        ("foot_l", ("foot.l", "foot_l", "leftfoot", "l_foot")),
        ("foot_r", ("foot.r", "foot_r", "rightfoot", "r_foot")),
    )
    for slot_name, keys in patterns:
        for bone in bones:
            low = bone.lower()
            if any(low == k or low.endswith(k) for k in keys):
                slots[slot_name] = bone
                break
    return slots or None


# --- glTF 2.0 (.glb / .gltf) & Wavefront .obj native geometry extractor ---
def _mat4_mul(a: list[float], b: list[float]) -> list[float]:
    # Column-major 4x4 matrices (glTF convention)
    out = [0.0] * 16
    for col in range(4):
        for row in range(4):
            out[col * 4 + row] = sum(a[k * 4 + row] * b[col * 4 + k] for k in range(4))
    return out


def _trs_mat4(node: dict[str, Any]) -> list[float]:
    if "matrix" in node and len(node["matrix"]) == 16:
        return [float(v) for v in node["matrix"]]
    tx, ty, tz = (float(v) for v in node.get("translation", (0.0, 0.0, 0.0)))
    qx, qy, qz, qw = (float(v) for v in node.get("rotation", (0.0, 0.0, 0.0, 1.0)))
    sx, sy, sz = (float(v) for v in node.get("scale", (1.0, 1.0, 1.0)))
    xx, yy, zz = qx * qx, qy * qy, qz * qz
    xy, xz, yz = qx * qy, qx * qz, qy * qz
    wx, wy, wz = qw * qx, qw * qy, qw * qz
    return [
        (1.0 - 2.0 * (yy + zz)) * sx, (2.0 * (xy + wz)) * sx, (2.0 * (xz - wy)) * sx, 0.0,
        (2.0 * (xy - wz)) * sy, (1.0 - 2.0 * (xx + zz)) * sy, (2.0 * (yz + wx)) * sy, 0.0,
        (2.0 * (xz + wy)) * sz, (2.0 * (yz - wx)) * sz, (1.0 - 2.0 * (xx + yy)) * sz, 0.0,
        tx, ty, tz, 1.0,
    ]


def _transform_pt(m: list[float], p: tuple[float, float, float]) -> tuple[float, float, float]:
    x, y, z = p
    return (
        m[0] * x + m[4] * y + m[8] * z + m[12],
        m[1] * x + m[5] * y + m[9] * z + m[13],
        m[2] * x + m[6] * y + m[10] * z + m[14],
    )


def _load_gltf(path: Path) -> tuple[dict[str, Any], list[bytes]]:
    raw = path.read_bytes()
    if path.suffix.lower() == ".glb" or raw[:4] == b"glTF":
        if len(raw) < 20:
            raise ValueError("Truncated GLB header")
        magic, version, total_len = struct.unpack_from("<III", raw, 0)
        if magic != 0x46546C67 or version != 2:
            raise ValueError(f"Unsupported GLB header (version={version})")
        pos = 12
        doc: dict[str, Any] | None = None
        bin_chunk = b""
        while pos + 8 <= min(len(raw), total_len):
            clen, ctype = struct.unpack_from("<II", raw, pos)
            pos += 8
            cdata = raw[pos : pos + clen]
            pos += clen
            if ctype == 0x4E4F534A and doc is None:
                doc = json.loads(cdata.decode("utf-8"))
            elif ctype == 0x004E4942 and not bin_chunk:
                bin_chunk = cdata
        if doc is None:
            raise ValueError("GLB missing JSON chunk")
        buffers: list[bytes] = []
        base_dir = path.parent.resolve()
        for idx, buf_def in enumerate(doc.get("buffers", [])):
            uri = buf_def.get("uri")
            if uri is None and idx == 0:
                buffers.append(bin_chunk)
            elif isinstance(uri, str) and uri.startswith("data:"):
                _, encoded = uri.split(",", 1)
                buffers.append(base64.b64decode(encoded))
            elif isinstance(uri, str):
                rel = urllib.parse.unquote(uri)
                target = (base_dir / rel).resolve()
                if not target.is_relative_to(base_dir):
                    raise ValueError(f"External buffer URI escapes model directory: {uri}")
                buffers.append(target.read_bytes())
            else:
                buffers.append(b"")
        return doc, buffers

    doc = json.loads(raw.decode("utf-8"))
    base_dir = path.parent.resolve()
    buffers = []
    for buf_def in doc.get("buffers", []):
        uri = buf_def.get("uri", "")
        if uri.startswith("data:"):
            _, encoded = uri.split(",", 1)
            buffers.append(base64.b64decode(encoded))
        else:
            rel = urllib.parse.unquote(uri)
            target = (base_dir / rel).resolve()
            if not target.is_relative_to(base_dir):
                raise ValueError(f"External buffer URI escapes model directory: {uri}")
            buffers.append(target.read_bytes())
    return doc, buffers


def _read_accessor(doc: dict[str, Any], buffers: list[bytes], idx: int) -> list[Any]:
    acc = doc["accessors"][idx]
    count = int(acc["count"])
    ctype = int(acc["componentType"])
    atype = acc["type"]
    num_comp = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[atype]
    fmt_char, comp_size = {
        5120: ("b", 1),
        5121: ("B", 1),
        5122: ("h", 2),
        5123: ("H", 2),
        5125: ("I", 4),
        5126: ("f", 4),
    }[ctype]
    elem_size = num_comp * comp_size
    if "bufferView" not in acc:
        return [(0,) * num_comp if num_comp > 1 else 0 for _ in range(count)]
    bv = doc["bufferViews"][int(acc["bufferView"])]
    buf = buffers[int(bv.get("buffer", 0))]
    offset = int(bv.get("byteOffset", 0)) + int(acc.get("byteOffset", 0))
    stride = int(bv.get("byteStride", elem_size))
    fmt = f"<{num_comp}{fmt_char}"
    out: list[Any] = []
    for i in range(count):
        vals = struct.unpack_from(fmt, buf, offset + i * stride)
        out.append(vals[0] if num_comp == 1 else vals)
    return out


def _probe_gltf_native(path: Path) -> tuple[dict[str, Any], list[tuple[float, float, float]], list[tuple[int, int, int]]]:
    doc, buffers = _load_gltf(path)
    nodes = doc.get("nodes", [])
    meshes_def = doc.get("meshes", [])
    scenes = doc.get("scenes", [])
    if scenes:
        scene_idx = int(doc.get("scene", 0))
        roots = [int(i) for i in scenes[scene_idx].get("nodes", [])]
    else:
        referenced = {int(c) for n in nodes for c in n.get("children", [])}
        roots = [i for i in range(len(nodes)) if i not in referenced]

    identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
    world_mats: dict[int, list[float]] = {}
    parent_of: dict[int, int] = {}

    stack = [(r, identity) for r in reversed(roots)]
    while stack:
        nidx, parent_m = stack.pop()
        if nidx in world_mats or nidx >= len(nodes):
            continue
        node = nodes[nidx]
        wm = _mat4_mul(parent_m, _trs_mat4(node))
        world_mats[nidx] = wm
        for child_idx in reversed(node.get("children", [])):
            c = int(child_idx)
            parent_of[c] = nidx
            stack.append((c, wm))

    all_verts: list[tuple[float, float, float]] = []
    all_tris: list[tuple[int, int, int]] = []
    mesh_names: list[str] = []

    mesh_instances = [(nidx, int(nodes[nidx]["mesh"])) for nidx in world_mats if "mesh" in nodes[nidx]]
    if not mesh_instances:
        mesh_instances = [(-1, midx) for midx in range(len(meshes_def))]

    for nidx, midx in mesh_instances:
        if midx >= len(meshes_def):
            continue
        mdef = meshes_def[midx]
        mname = mdef.get("name") or (nodes[nidx].get("name") if nidx >= 0 else None) or f"mesh_{midx}"
        if mname not in mesh_names:
            mesh_names.append(mname)
        wm = world_mats.get(nidx, identity)
        for prim in mdef.get("primitives", []):
            mode = int(prim.get("mode", 4))
            attrs = prim.get("attributes", {})
            if "POSITION" not in attrs:
                continue
            local_pts = _read_accessor(doc, buffers, int(attrs["POSITION"]))
            base_v = len(all_verts)
            for pt in local_pts:
                all_verts.append(_transform_pt(wm, (float(pt[0]), float(pt[1]), float(pt[2]))))
            if "indices" in prim:
                idxs = [int(x) for x in _read_accessor(doc, buffers, int(prim["indices"]))]
            else:
                idxs = list(range(len(local_pts)))
            if mode == 4:  # TRIANGLES
                for i in range(0, len(idxs) - 2, 3):
                    all_tris.append((base_v + idxs[i], base_v + idxs[i + 1], base_v + idxs[i + 2]))
            elif mode == 5:  # TRIANGLE_STRIP
                for i in range(len(idxs) - 2):
                    a, b, c = idxs[i], idxs[i + 1], idxs[i + 2]
                    all_tris.append((base_v + a, base_v + b, base_v + c) if i % 2 == 0 else (base_v + b, base_v + a, base_v + c))
            elif mode == 6:  # TRIANGLE_FAN
                for i in range(1, len(idxs) - 1):
                    all_tris.append((base_v + idxs[0], base_v + idxs[i], base_v + idxs[i + 1]))

    bones: list[dict[str, Any]] = []
    seen_joints: set[int] = set()
    for skin in doc.get("skins", []):
        joint_set = {int(j) for j in skin.get("joints", [])}
        for j in skin.get("joints", []):
            jidx = int(j)
            if jidx in seen_joints or jidx >= len(nodes):
                continue
            seen_joints.add(jidx)
            jname = nodes[jidx].get("name") or f"joint_{jidx}"
            pidx = parent_of.get(jidx)
            pname = (nodes[pidx].get("name") or f"joint_{pidx}") if pidx in joint_set else None
            bones.append({"name": jname, "parent": pname})

    animations: list[dict[str, Any]] = []
    for aidx, anim in enumerate(doc.get("animations", [])):
        aname = anim.get("name") or f"anim_{aidx}"
        t_min: float | None = None
        t_max: float | None = None
        for sampler in anim.get("samplers", []):
            in_idx = int(sampler["input"])
            acc = doc["accessors"][in_idx]
            if "min" in acc and "max" in acc and acc["min"] and acc["max"]:
                lo, hi = float(acc["min"][0]), float(acc["max"][0])
            else:
                times = [float(t) for t in _read_accessor(doc, buffers, in_idx)]
                if not times:
                    continue
                lo, hi = min(times), max(times)
            t_min = lo if t_min is None else min(t_min, lo)
            t_max = hi if t_max is None else max(t_max, hi)
        dur = round(max(0.0, (t_max or 0.0) - min(0.0, t_min or 0.0)), 4)
        animations.append({"name": aname, "duration_sec": dur})

    materials = [m.get("name") or f"material_{i}" for i, m in enumerate(doc.get("materials", []))]
    spec = _summarize_geometry(
        engine="native_gltf",
        vertices=all_verts,
        triangles=all_tris,
        face_count=len(all_tris),
        meshes=mesh_names,
        materials=materials,
        bones=bones,
        animations=animations,
        unit_scale=1.0,
        up_axis="+Y",
        forward_axis="+Z",
    )
    return spec, all_verts, all_tris


def _probe_obj_native(path: Path) -> tuple[dict[str, Any], list[tuple[float, float, float]], list[tuple[int, int, int]]]:
    verts: list[tuple[float, float, float]] = []
    tris: list[tuple[int, int, int]] = []
    faces = 0
    meshes: list[str] = []
    materials: list[str] = []
    current = path.stem
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        s = line.strip()
        if not s or s.startswith("#"):
            continue
        parts = s.split()
        head = parts[0]
        if head in ("o", "g") and len(parts) > 1:
            current = parts[1]
            if current not in meshes:
                meshes.append(current)
        elif head == "usemtl" and len(parts) > 1:
            if parts[1] not in materials:
                materials.append(parts[1])
        elif head == "v" and len(parts) >= 4:
            verts.append((float(parts[1]), float(parts[2]), float(parts[3])))
        elif head == "f" and len(parts) >= 4:
            if not meshes:
                meshes.append(current)
            idxs = []
            for tok in parts[1:]:
                vi = int(tok.split("/")[0])
                idxs.append(vi - 1 if vi > 0 else len(verts) + vi)
            faces += 1
            for i in range(1, len(idxs) - 1):
                tris.append((idxs[0], idxs[i], idxs[i + 1]))
    spec = _summarize_geometry(
        engine="native_obj",
        vertices=verts,
        triangles=tris,
        face_count=faces,
        meshes=meshes,
        materials=materials,
        bones=[],
        animations=[],
        unit_scale=1.0,
        up_axis="+Y",
        forward_axis="+Z",
    )
    return spec, verts, tris


def _probe_with_bpy(path: Path) -> tuple[dict[str, Any], list[tuple[float, float, float]], list[tuple[int, int, int]]]:
    import bpy  # type: ignore[import-not-found]

    ext = path.suffix.lower()
    if ext == ".blend":
        bpy.ops.wm.open_mainfile(filepath=str(path))
    else:
        bpy.ops.wm.read_factory_settings(use_empty=True)
        if ext in (".glb", ".gltf"):
            bpy.ops.import_scene.gltf(filepath=str(path))
        elif ext == ".fbx":
            bpy.ops.import_scene.fbx(filepath=str(path))
        elif ext == ".obj":
            bpy.ops.wm.obj_import(filepath=str(path))
        else:
            raise ValueError(f"Unsupported 3D format: {ext}")

    depsgraph = bpy.context.evaluated_depsgraph_get()
    verts: list[tuple[float, float, float]] = []
    tris: list[tuple[int, int, int]] = []
    face_count = 0
    meshes: list[str] = []
    materials_set: list[str] = []
    bones: list[dict[str, Any]] = []

    for obj in bpy.context.scene.objects:
        if obj.type == "MESH":
            if obj.name not in meshes:
                meshes.append(obj.name)
            eval_obj = obj.evaluated_get(depsgraph)
            mesh = eval_obj.to_mesh()
            try:
                mesh.calc_loop_triangles()
                wm = eval_obj.matrix_world
                base = len(verts)
                for v in mesh.vertices:
                    co = wm @ v.co
                    verts.append((float(co.x), float(co.y), float(co.z)))
                face_count += len(mesh.polygons)
                for tri in mesh.loop_triangles:
                    tris.append((base + tri.vertices[0], base + tri.vertices[1], base + tri.vertices[2]))
                for mat in mesh.materials:
                    if mat and mat.name not in materials_set:
                        materials_set.append(mat.name)
            finally:
                eval_obj.to_mesh_clear()
        elif obj.type == "ARMATURE" and obj.data:
            for bone in obj.data.bones:
                bones.append({"name": bone.name, "parent": bone.parent.name if bone.parent else None})

    fps = float(bpy.context.scene.render.fps) / float(bpy.context.scene.render.fps_base or 1.0)
    animations: list[dict[str, Any]] = []
    for action in bpy.data.actions:
        fr_start, fr_end = action.frame_range
        dur = round(max(0.0, float(fr_end - fr_start)) / (fps or 24.0), 4)
        animations.append({"name": action.name, "duration_sec": dur})

    unit_scale = float(bpy.context.scene.unit_settings.scale_length or 1.0)
    spec = _summarize_geometry(
        engine="blender_bpy",
        vertices=verts,
        triangles=tris,
        face_count=face_count,
        meshes=meshes,
        materials=materials_set,
        bones=bones,
        animations=animations,
        unit_scale=round(unit_scale, 6),
        up_axis="+Z",
        forward_axis="-Y",
    )
    return spec, verts, tris


def _summarize_geometry(
    *,
    engine: str,
    vertices: list[tuple[float, float, float]],
    triangles: list[tuple[int, int, int]],
    face_count: int,
    meshes: list[str],
    materials: list[str],
    bones: list[dict[str, Any]],
    animations: list[dict[str, Any]],
    unit_scale: float,
    up_axis: str,
    forward_axis: str,
) -> dict[str, Any]:
    if vertices:
        xs = [v[0] for v in vertices]
        ys = [v[1] for v in vertices]
        zs = [v[2] for v in vertices]
        bmin = [round(min(xs), 6), round(min(ys), 6), round(min(zs), 6)]
        bmax = [round(max(xs), 6), round(max(ys), 6), round(max(zs), 6)]
    else:
        bmin = [0.0, 0.0, 0.0]
        bmax = [0.0, 0.0, 0.0]
    size = [round(bmax[i] - bmin[i], 6) for i in range(3)]
    center = [round(0.5 * (bmin[i] + bmax[i]), 6) for i in range(3)]
    up_idx = 2 if up_axis.endswith("Z") else 1
    ground_offset = round(-bmin[up_idx], 6)
    if ground_offset == 0.0:
        ground_offset = 0.0
    bone_names = [b["name"] for b in bones]
    max_anim = max((a["duration_sec"] for a in animations), default=0.0)
    return {
        "engine": engine,
        "vertex_count": len(vertices),
        "triangle_count": len(triangles),
        "face_count": face_count,
        "meshes": meshes,
        "materials": materials,
        "bone_count": len(bones),
        "bones": bones,
        "animation_count": len(animations),
        "animation_duration_sec": max_anim,
        "animations": animations,
        "bbox": {
            "min": bmin,
            "max": bmax,
            "size": size,
            "center": center,
        },
        "origin_offset": [
            round(-center[0], 6),
            round(-bmin[1], 6) if up_idx == 1 else round(-center[1], 6),
            round(-bmin[2], 6) if up_idx == 2 else round(-center[2], 6),
        ],
        "spatial_profile": {
            "unit_scale": unit_scale,
            "up_axis": up_axis,
            "forward_axis": forward_axis,
            "ground_offset": ground_offset,
            "host_slots": _infer_host_slots(bone_names),
        },
    }


def _write_mesh_cache(
    cache_path: Path,
    spatial_profile: dict[str, Any],
    vertices: list[tuple[float, float, float]],
    triangles: list[tuple[int, int, int]],
) -> None:
    max_tris = 12000
    sampled_tris = triangles[:: max(1, len(triangles) // max_tris)] if len(triangles) > max_tris else triangles
    keep: set[int] = set()
    for a, b, c in sampled_tris:
        keep.add(a)
        keep.add(b)
        keep.add(c)
    if vertices:
        for axis in (0, 1, 2):
            keep.add(min(range(len(vertices)), key=lambda i: vertices[i][axis]))
            keep.add(max(range(len(vertices)), key=lambda i: vertices[i][axis]))
    ordered = sorted(i for i in keep if 0 <= i < len(vertices))
    remap = {old: new for new, old in enumerate(ordered)}
    compact_verts = [[round(vertices[i][0], 6), round(vertices[i][1], 6), round(vertices[i][2], 6)] for i in ordered]
    compact_tris = [
        [remap[a], remap[b], remap[c]]
        for a, b, c in sampled_tris
        if a in remap and b in remap and c in remap
    ]
    cache_path.parent.mkdir(parents=True, exist_ok=True)
    body = json.dumps(
        {"spatial_profile": spatial_profile, "verts": compact_verts, "tris": compact_tris},
        ensure_ascii=False,
    ).encode("utf-8")
    fd, tmp_name = tempfile.mkstemp(prefix=".mesh_", suffix=".json", dir=str(cache_path.parent))
    try:
        with os.fdopen(fd, "wb") as fh:
            fh.write(body)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_name, cache_path)
    except Exception:
        if os.path.exists(tmp_name):
            os.unlink(tmp_name)
        raise


def _parse_cli(argv: list[str]) -> argparse.Namespace:
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    parser = argparse.ArgumentParser(description="ZORNU 3D spatial & bone probe")
    parser.add_argument("input", type=Path, help="Path to .glb, .gltf, .obj, .fbx, or .blend")
    parser.add_argument("--preview", type=Path, default=None, help="Output path for 2x2 axis_sheet.png")
    parser.add_argument("--dump-mesh", type=Path, default=None, help="Output path for cached geometry JSON")
    parser.add_argument("--blender", type=str, default=None, help="Explicit Blender executable path")
    parser.add_argument("--no-blender", action="store_true", help="Force built-in parser for .glb/.gltf/.obj")
    return parser.parse_args(argv)


def main() -> int:
    args = _parse_cli(sys.argv[1:])
    model_path = args.input.resolve()
    if not model_path.is_file():
        print(f"3D 源文件不存在：{args.input}", file=sys.stderr)
        return 1

    ext = model_path.suffix.lower()
    in_blender = "bpy" in sys.modules
    if not in_blender:
        try:
            import bpy as _bpy  # type: ignore[import-not-found]  # noqa: F401
            in_blender = True
        except ImportError:
            in_blender = False

    if not in_blender and not args.no_blender:
        blender_bin = args.blender or os.environ.get("ZORNU_BLENDER") or shutil.which("blender")
        if blender_bin and Path(blender_bin).exists():
            cmd = [
                blender_bin,
                "--background",
                "--factory-startup",
                "--python",
                str(Path(__file__).resolve()),
                "--",
                str(model_path),
            ]
            if args.preview is not None:
                cmd.extend(["--preview", str(args.preview.resolve())])
            if args.dump_mesh is not None:
                cmd.extend(["--dump-mesh", str(args.dump_mesh.resolve())])
            proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
            if proc.returncode != 0:
                sys.stderr.write(proc.stderr or "Blender 无头解析失败\n")
                return proc.returncode
            # Blender may print startup lines before our JSON object; forward the trailing JSON line.
            for line in reversed(proc.stdout.splitlines()):
                s = line.strip()
                if s.startswith("{") and s.endswith("}"):
                    print(s)
                    return 0
            sys.stderr.write("Blender 未返回有效的规格 JSON\n")
            return 1

    try:
        if in_blender:
            spec, verts, tris = _probe_with_bpy(model_path)
        elif ext in (".glb", ".gltf"):
            spec, verts, tris = _probe_gltf_native(model_path)
        elif ext == ".obj":
            spec, verts, tris = _probe_obj_native(model_path)
        elif ext in (".blend", ".fbx"):
            print(
                f"{ext} 格式需要本机安装无头 blender（加入 PATH 或通过 --blender 指定）",
                file=sys.stderr,
            )
            return 2
        else:
            print(f"不支持的 3D 文件格式：{ext}", file=sys.stderr)
            return 2

        digest, size_bytes = blake3_file(model_path)
        if args.dump_mesh is not None:
            mesh_target = args.dump_mesh.resolve()
            if mesh_target == model_path:
                print("网格缓存路径不能覆盖原始模型文件", file=sys.stderr)
                return 1
            _write_mesh_cache(mesh_target, spec["spatial_profile"], verts, tris)
        preview_out: str | None = None
        if args.preview is not None:
            preview_target = args.preview.resolve()
            if preview_target == model_path:
                print("预览输出路径不能覆盖原始模型文件", file=sys.stderr)
                return 1
            render_axis_sheet(
                preview_target,
                verts,
                tris,
                spec["bbox"]["min"],
                spec["bbox"]["max"],
                spec["spatial_profile"]["up_axis"],
            )
            preview_out = preview_target.as_posix()

        payload = {
            "file": model_path.name,
            "format": ext.lstrip("."),
            "modality": "3d",
            "size_bytes": size_bytes,
            "blake3": digest,
            "preview_path": preview_out,
            **spec,
        }
        print(json.dumps(payload, ensure_ascii=False))
        return 0
    except Exception as exc:  # noqa: BLE001
        print(f"3D 规格提取失败：{exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
