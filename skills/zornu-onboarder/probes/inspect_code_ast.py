#!/usr/bin/env -S uv run --no-project --script
# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Inspect Python/JS/TS code via AST & static rules: extract entry params, dependencies,
external path hazards, BLAKE3 file digests, and line-numbered credential findings.

Never echoes plaintext secrets to stdout. Supports non-destructive --strip-to <dest>
to write a sanitized copy replacing hardcoded credentials with ZORNU_CRED_* env lookups.

Usage:
  uv run --no-project --script skills/zornu-onboarder/probes/inspect_code_ast.py <file_or_dir> [--strip-to <dest>] [--provider <name>]
"""

from __future__ import annotations

import argparse
import ast
import json
import math
import os
import re
import shutil
import struct
import sys
import tempfile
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


def blake3_bytes(data: bytes) -> tuple[str, int]:
    size = len(data)
    if size == 0:
        words = _compress(_IV, b"\x00" * 64, 0, 0, 1 | 2 | 8)[:8]
        return struct.pack("<8I", *words).hex(), 0
    stack: list[tuple[int, ...]] = []
    chunk_idx = 0
    pos = 0
    while pos + 1024 < size:
        chunk = data[pos : pos + 1024]
        cv, blk, blen, flags = _chunk_output(chunk, chunk_idx)
        new_cv = tuple(_compress(cv, blk, chunk_idx, blen, flags)[:8])
        total_chunks = chunk_idx + 1
        while total_chunks & 1 == 0:
            new_cv = _parent_cv(stack.pop(), new_cv)
            total_chunks >>= 1
        stack.append(new_cv)
        pos += 1024
        chunk_idx += 1
    last = data[pos:]
    cv, blk, blen, flags = _chunk_output(last, chunk_idx)
    if not stack:
        words = _compress(cv, blk, chunk_idx, blen, flags | 8)[:8]
        return struct.pack("<8I", *words).hex(), size
    right = tuple(_compress(cv, blk, chunk_idx, blen, flags)[:8])
    while len(stack) > 1:
        right = _parent_cv(stack.pop(), right)
    left = stack.pop()
    words = _compress(_IV, struct.pack("<16I", *left, *right), 0, 64, 4 | 8)[:8]
    return struct.pack("<8I", *words).hex(), size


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


# --- Aligned with crates/zornu-core/src/store/scan.rs ---
_PEM_RE = re.compile(
    r"-----BEGIN (?:[A-Z0-9 ]{1,32} )?PRIVATE KEY-----[\s\S]*?-----END (?:[A-Z0-9 ]{1,32} )?PRIVATE KEY-----"
)
_SIGNATURE_RE = re.compile(
    r"\b(?:"
    r"sk-(?:proj-|ant-)?[A-Za-z0-9_-]{12,}"
    r"|gh[pousr]_[A-Za-z0-9]{24,}"
    r"|github_pat_[A-Za-z0-9_]{24,}"
    r"|(?:AKIA|ASIA)[A-Z0-9]{16}"
    r"|xox[baprs]-[A-Za-z0-9-]{16,}"
    r"|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}"
    r")"
)
_ASSIGNMENT_RE = re.compile(
    r"""(?i)(?:^|[^A-Za-z0-9])("""
    r"""(?:[A-Za-z0-9]+[_-])?(?:api|access|secret|private|auth|client|service|master|signing|openai|elevenlabs|suno|stripe|aws)[_-]?key"""
    r"""|(?:[A-Za-z0-9]+[_-])?(?:client[_-]?|app[_-]?|api[_-]?|auth[_-]?|jwt[_-]?)?secret(?:[_-]?(?:key|access[_-]?key))?"""
    r"""|(?:(?:[A-Za-z0-9]+[_-])?(?:access|auth|refresh|api|service|client|bearer|session|secret|bot|private|github|gitlab|slack|hf|npm)[_-]?token|token)"""
    r"""|(?:[A-Za-z0-9]+[_-])?(?:password|passwd)|authorization"""
    r""")(["']?)[ \t]{0,40}[:=][ \t]{0,40}(["']?)((?:bearer[ \t]{1,40})?[A-Za-z0-9+/_.=~&-]{16,256})\3"""
)
_ENV_EXPR_RE = re.compile(r"\A(?:process\.env|import\.meta\.env|os\.environ)\.[A-Za-z_][A-Za-z0-9_]*\Z")
_CALL_TARGET_RE = re.compile(r"\A[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)+\Z")
_HOST_PATH_RE = re.compile(
    r"""(?:[A-Za-z]:[\\/][^\s"'`]+|/(?:Users|home|root|etc|var/folders)/[^\s"'`]+|(?:\.\.[\\/]){2,})"""
)

_NODE_BUILTINS = {
    "assert", "buffer", "child_process", "cluster", "console", "constants", "crypto",
    "dgram", "diagnostics_channel", "dns", "domain", "events", "fs", "http", "http2",
    "https", "inspector", "module", "net", "os", "path", "perf_hooks", "process",
    "punycode", "querystring", "readline", "repl", "stream", "string_decoder", "timers",
    "tls", "trace_events", "tty", "url", "util", "v8", "vm", "wasi", "worker_threads", "zlib",
}


def shannon_entropy(text: str) -> float:
    raw = text.encode("utf-8", errors="ignore")
    if not raw:
        return 0.0
    counts: dict[int, int] = {}
    for b in raw:
        counts[b] = counts.get(b, 0) + 1
    total = float(len(raw))
    return sum(-(n / total) * math.log2(n / total) for n in counts.values())


def _normalize_field_and_env(var_name: str) -> tuple[str, str]:
    cleaned = re.sub(r"[^A-Za-z0-9_]+", "_", var_name).strip("_")
    if not cleaned or cleaned[0].isdigit():
        cleaned = f"api_key_{cleaned}" if cleaned else "api_key"
    field = cleaned.lower()
    upper = cleaned.upper()
    env_name = upper if upper.startswith("ZORNU_CRED_") else f"ZORNU_CRED_{upper}"
    return field, env_name


def _infer_provider(findings: list[dict[str, Any]], explicit: str | None) -> str:
    if explicit:
        return re.sub(r"[^a-z0-9_-]+", "-", explicit.lower()).strip("-") or "external-api"
    joined = " ".join(f["variable"].lower() for f in findings)
    for known in ("openai", "elevenlabs", "suno", "anthropic", "replicate", "stability", "fal", "meshy", "tripo", "stripe", "github"):
        if known in joined:
            return known
    for f in findings:
        if f.get("signature_hint"):
            return str(f["signature_hint"])
    return "external-api"


def _line_col(text: str, offset: int) -> tuple[int, int]:
    line = text.count("\n", 0, offset) + 1
    last_nl = text.rfind("\n", 0, offset)
    col = (offset - last_nl) if last_nl >= 0 else (offset + 1)
    return line, col


class _SecretSpan:
    def __init__(
        self,
        start: int,
        end: int,
        replace_start: int,
        replace_end: int,
        line: int,
        end_line: int,
        col: int,
        kind: str,
        variable: str,
        entropy: float,
        length: int,
        signature_hint: str | None = None,
    ) -> None:
        self.start = start
        self.end = end
        self.replace_start = replace_start
        self.replace_end = replace_end
        self.line = line
        self.end_line = end_line
        self.col = col
        self.kind = kind
        self.variable = variable
        self.entropy = entropy
        self.length = length
        self.signature_hint = signature_hint


def _scan_secrets_in_text(text: str) -> list[_SecretSpan]:
    spans: list[_SecretSpan] = []

    def overlaps(a: int, b: int) -> bool:
        return any(not (b <= s.start or a >= s.end) for s in spans)

    # 1. Assignment matches first (preserves variable name & surrounding quotes for clean stripping)
    for m in _ASSIGNMENT_RE.finditer(text):
        var_name = m.group(1)
        quote = m.group(3)
        raw_val = m.group(4)
        val_core = re.sub(r"(?i)^bearer[ \t]+", "", raw_val)
        next_ch = text[m.end(4) : m.end(4) + 1]
        if val_core.startswith("ZORNU_CRED_") and re.fullmatch(r"[A-Z0-9_]+", val_core):
            continue
        if not quote and (
            _ENV_EXPR_RE.match(val_core)
            or (next_ch in ("(", "[") and _CALL_TARGET_RE.match(val_core))
        ):
            continue
        ent = shannon_entropy(val_core)
        is_sig = bool(_SIGNATURE_RE.search(val_core))
        if not is_sig and ent < 3.5:
            continue
        rep_start = m.start(3) if quote else m.start(4)
        rep_end = (m.end(4) + len(quote)) if quote else m.end(4)
        line, col = _line_col(text, m.start(1))
        end_line, _ = _line_col(text, rep_end)
        hint = None
        if val_core.startswith("sk-ant-"):
            hint = "anthropic"
        elif val_core.startswith("sk-"):
            hint = "openai"
        spans.append(
            _SecretSpan(
                start=m.start(1),
                end=rep_end,
                replace_start=rep_start,
                replace_end=rep_end,
                line=line,
                end_line=end_line,
                col=col,
                kind="signature" if is_sig else "high_entropy_assignment",
                variable=var_name,
                entropy=round(ent, 3),
                length=len(val_core),
                signature_hint=hint,
            )
        )

    # 2. Standalone PEM blocks
    for m in _PEM_RE.finditer(text):
        if overlaps(m.start(), m.end()):
            continue
        rep_start = m.start()
        rep_end = m.end()
        if rep_start > 0 and text[rep_start - 1] in ("'", '"') and rep_end < len(text) and text[rep_end] == text[rep_start - 1]:
            rep_start -= 1
            rep_end += 1
        line, col = _line_col(text, m.start())
        end_line, _ = _line_col(text, m.end())
        spans.append(
            _SecretSpan(
                start=rep_start,
                end=rep_end,
                replace_start=rep_start,
                replace_end=rep_end,
                line=line,
                end_line=end_line,
                col=col,
                kind="signature",
                variable="private_key",
                entropy=round(shannon_entropy(m.group(0)), 3),
                length=len(m.group(0)),
            )
        )

    # 3. Standalone token signatures (e.g. passed inline to client("sk-...") or headers)
    for m in _SIGNATURE_RE.finditer(text):
        if overlaps(m.start(), m.end()):
            continue
        tok = m.group(0)
        rep_start = m.start()
        rep_end = m.end()
        # Expand to enclosing string literal if token is the entire literal or Bearer header
        q_left = text.rfind('"', max(0, rep_start - 16), rep_start + 1)
        s_left = text.rfind("'", max(0, rep_start - 16), rep_start + 1)
        left = max(q_left, s_left)
        is_bearer = False
        if left >= 0:
            q_ch = text[left]
            prefix = text[left + 1 : rep_start]
            if rep_end < len(text) and text[rep_end] == q_ch:
                if prefix == "":
                    rep_start = left
                    rep_end = rep_end + 1
                elif prefix.lower() == "bearer ":
                    is_bearer = True
                    rep_start = left
                    rep_end = rep_end + 1
        line, col = _line_col(text, m.start())
        end_line, _ = _line_col(text, m.end())
        hint = "anthropic" if tok.startswith("sk-ant-") else ("openai" if tok.startswith("sk-") else None)
        var = "bearer_token" if is_bearer else "api_key"
        spans.append(
            _SecretSpan(
                start=rep_start,
                end=rep_end,
                replace_start=rep_start,
                replace_end=rep_end,
                line=line,
                end_line=end_line,
                col=col,
                kind="signature",
                variable=var,
                entropy=round(shannon_entropy(tok), 3),
                length=len(tok),
                signature_hint=hint,
            )
        )

    spans.sort(key=lambda s: (s.line, s.col))
    return spans


def _parse_pep723(text: str) -> dict[str, Any] | None:
    lines = text.splitlines()
    in_block = False
    toml_lines: list[str] = []
    for line in lines[:80]:
        s = line.strip()
        if s == "# /// script":
            in_block = True
            continue
        if in_block:
            if s == "# ///":
                break
            if s.startswith("#"):
                toml_lines.append(s[1:].lstrip())
            else:
                break
    if not toml_lines:
        return None
    try:
        import tomllib

        data = tomllib.loads("\n".join(toml_lines))
        return {
            "requires_python": data.get("requires-python"),
            "dependencies": data.get("dependencies", []),
        }
    except Exception:
        return {"raw": "\n".join(toml_lines)}


def _inspect_python(text: str, rel_file: str) -> dict[str, Any]:
    pep723 = _parse_pep723(text)
    tree = ast.parse(text, filename=rel_file)
    stdlib_names = getattr(sys, "stdlib_module_names", set())

    stdlib_imports: set[str] = set()
    external_imports: set[str] = set()
    relative_imports: set[str] = set()
    entry_functions: list[dict[str, Any]] = []
    argparse_flags: list[dict[str, Any]] = []
    env_vars_read: set[str] = set()
    has_main_guard = False
    reads_stdin_json = False
    uses_output_env = "ZORNU_OUTPUT_PATH" in text

    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and not node.name.startswith("_"):
            params = []
            defaults_offset = len(node.args.args) - len(node.args.defaults)
            for idx, arg in enumerate(node.args.args):
                if arg.arg in ("self", "cls"):
                    continue
                ann = ast.unparse(arg.annotation) if arg.annotation else None
                default_val = None
                if idx >= defaults_offset:
                    dnode = node.args.defaults[idx - defaults_offset]
                    try:
                        default_val = ast.literal_eval(dnode)
                    except Exception:
                        default_val = ast.unparse(dnode)
                params.append({"name": arg.arg, "type": ann, "default": default_val})
            entry_functions.append(
                {
                    "name": node.name,
                    "line": node.lineno,
                    "async": isinstance(node, ast.AsyncFunctionDef),
                    "parameters": params,
                }
            )
        elif isinstance(node, ast.If):
            cond = ast.unparse(node.test)
            if "__name__" in cond and "__main__" in cond:
                has_main_guard = True

    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                top = alias.name.split(".")[0]
                if top in stdlib_names:
                    stdlib_imports.add(top)
                else:
                    external_imports.add(top)
        elif isinstance(node, ast.ImportFrom):
            if node.level and node.level > 0:
                relative_imports.add("." * node.level + (node.module or ""))
            elif node.module:
                top = node.module.split(".")[0]
                if top in stdlib_names:
                    stdlib_imports.add(top)
                else:
                    external_imports.add(top)
        elif isinstance(node, ast.Call):
            func_s = ast.unparse(node.func)
            if func_s.endswith("add_argument") and node.args:
                first = node.args[0]
                if isinstance(first, ast.Constant) and isinstance(first.value, str):
                    kw = {k.arg: ast.unparse(k.value) for k in node.keywords if k.arg}
                    argparse_flags.append({"flag": first.value, "options": kw, "line": node.lineno})
            elif func_s in ("os.getenv", "os.environ.get") and node.args:
                first = node.args[0]
                if isinstance(first, ast.Constant) and isinstance(first.value, str):
                    env_vars_read.add(first.value)
            elif func_s in ("json.load", "json.loads") and "stdin" in ast.unparse(node):
                reads_stdin_json = True
        elif isinstance(node, ast.Subscript):
            val_s = ast.unparse(node.value)
            if val_s == "os.environ" and isinstance(node.slice, ast.Constant) and isinstance(node.slice.value, str):
                env_vars_read.add(node.slice.value)

    driver = "blender_python" if ({"bpy", "bmesh", "mathutils"} & external_imports) else "uv_script"
    return {
        "language": "python",
        "suggested_driver": driver,
        "pep723": pep723,
        "stdlib_imports": sorted(stdlib_imports),
        "external_imports": sorted(external_imports),
        "relative_imports": sorted(relative_imports),
        "entry_functions": entry_functions,
        "argparse_flags": argparse_flags,
        "has_main_guard": has_main_guard,
        "reads_stdin_json": reads_stdin_json,
        "uses_zornu_output_path": uses_output_env,
        "env_vars_read": sorted(env_vars_read),
    }


def _inspect_js_ts(text: str, ext: str) -> dict[str, Any]:
    imports_found: set[str] = set()
    for m in re.finditer(
        r"""(?:import\s+(?:[^"']+?\s+from\s+)?|export\s+[^"']+?\s+from\s+|require\s*\(\s*)["']([^"']+)["']""",
        text,
    ):
        imports_found.add(m.group(1))

    builtins: set[str] = set()
    externals: set[str] = set()
    relatives: set[str] = set()
    for spec in imports_found:
        if spec.startswith((".", "/")):
            relatives.add(spec)
        elif spec.startswith("node:") or spec.split("/")[0] in _NODE_BUILTINS:
            builtins.add(spec)
        else:
            pkg = "/".join(spec.split("/")[:2]) if spec.startswith("@") else spec.split("/")[0]
            externals.add(pkg)

    exports = sorted(
        set(
            re.findall(
                r"\bexport\s+(?:default\s+)?(?:async\s+)?(?:function|class|const|let)\s+([A-Za-z_$][A-Za-z0-9_$]*)",
                text,
            )
        )
    )
    env_vars = sorted(
        set(re.findall(r"\b(?:process\.env|import\.meta\.env)\.([A-Za-z_][A-Za-z0-9_]*)", text))
    )
    return {
        "language": "typescript" if ext in (".ts", ".tsx") else "javascript",
        "suggested_driver": "node_script",
        "builtin_imports": sorted(builtins),
        "external_imports": sorted(externals),
        "relative_imports": sorted(relatives),
        "exports": exports,
        "uses_zornu_output_path": "ZORNU_OUTPUT_PATH" in text,
        "env_vars_read": env_vars,
    }


def _scan_path_hazards(text: str, rel_file: str) -> list[dict[str, Any]]:
    hazards: list[dict[str, Any]] = []
    for m in _HOST_PATH_RE.finditer(text):
        snippet = m.group(0)
        line, col = _line_col(text, m.start())
        hazards.append(
            {
                "file": rel_file,
                "line": line,
                "column": col,
                "path_literal": snippet[:120],
            }
        )
    return hazards


def _strip_secrets_from_source(text: str, spans: list[_SecretSpan], ext: str) -> str:
    if not spans:
        return text
    is_py = ext == ".py"
    is_js = ext in (".js", ".mjs", ".cjs", ".ts", ".tsx")
    out = text
    for sp in sorted(spans, key=lambda s: s.replace_start, reverse=True):
        _, env_name = _normalize_field_and_env(sp.variable)
        is_bearer = sp.variable == "bearer_token"
        if is_py:
            expr = (
                f'f"Bearer {{os.environ[\'{env_name}\']}}"'
                if is_bearer
                else f'os.environ["{env_name}"]'
            )
        elif is_js:
            expr = (
                f"`Bearer ${{process.env.{env_name}}}`"
                if is_bearer
                else f"process.env.{env_name}"
            )
        else:
            expr = f'"{env_name}"'
        out = out[: sp.replace_start] + expr + out[sp.replace_end :]

    if is_py and "os.environ[" in out and not re.search(r"(?m)^\s*import\s+os\b", out):
        lines = out.splitlines(keepends=True)
        insert_at = 0
        # Insert after shebang, PEP 723 block, module docstring, and __future__ imports
        in_pep = False
        for idx, ln in enumerate(lines):
            s = ln.strip()
            if idx == 0 and s.startswith("#!"):
                insert_at = idx + 1
                continue
            if s == "# /// script":
                in_pep = True
                insert_at = idx + 1
                continue
            if in_pep:
                insert_at = idx + 1
                if s == "# ///":
                    in_pep = False
                continue
            if s.startswith("from __future__ import"):
                insert_at = idx + 1
                continue
            if not s or s.startswith("#"):
                continue
            break
        lines.insert(insert_at, "import os\n")
        out = "".join(lines)
    return out


def _atomic_write_bytes(target: Path, data: bytes) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=".strip_", dir=str(target.parent))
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


_SKIP_DIRS = {".git", ".zornu", "node_modules", "__pycache__", ".venv", "venv", "target", "dist"}
_TEXT_EXTS = {
    ".py", ".js", ".mjs", ".cjs", ".ts", ".tsx", ".json", ".toml",
    ".yaml", ".yml", ".md", ".txt", ".glsl", ".wgsl", ".vert", ".frag", ".sh", ".ps1",
}


def main() -> int:
    parser = argparse.ArgumentParser(description="ZORNU AST & credential stripping inspector")
    parser.add_argument("input", nargs="?", type=Path, default=None, help="Source file or directory to inspect")
    parser.add_argument(
        "--stdin-name",
        type=str,
        default=None,
        help="Read single file content from stdin using this virtual filename (avoids writing raw secrets to disk)",
    )
    parser.add_argument(
        "--strip-to",
        type=Path,
        default=None,
        help="Optional output file/directory for secret-stripped staged copy (never mutates input)",
    )
    parser.add_argument("--provider", type=str, default=None, help="Explicit credential provider ID")
    args = parser.parse_args()

    stdin_mode = args.stdin_name is not None
    src: Path | None = None
    if not stdin_mode:
        if args.input is None:
            print("必须指定待扫描源码路径或 --stdin-name", file=sys.stderr)
            return 1
        src = args.input.resolve()
        if not src.exists():
            print(f"待扫描源码路径不存在：{args.input}", file=sys.stderr)
            return 1

    strip_dest: Path | None = None
    if args.strip_to is not None:
        strip_dest = args.strip_to.resolve()
        if src is not None and (strip_dest == src or strip_dest.is_relative_to(src)):
            print("--strip-to 目标路径不能覆盖或位于原始输入路径内", file=sys.stderr)
            return 1

    try:
        mem_targets: list[tuple[Path | None, str, bytes | None]] = []
        if stdin_mode:
            clean_name = args.stdin_name.replace("\\", "/").strip("/") or "script.py"
            mem_targets.append((None, clean_name, sys.stdin.buffer.read()))
        elif src is not None and src.is_file():
            mem_targets.append((src, src.name, None))
        elif src is not None:
            for root_dir, dirs, files in os.walk(src):
                dirs[:] = sorted(d for d in dirs if d not in _SKIP_DIRS)
                for fn in sorted(files):
                    fp = Path(root_dir) / fn
                    rel = fp.relative_to(src).as_posix()
                    mem_targets.append((fp, rel, None))

        files_manifest: list[dict[str, Any]] = []
        modules: list[dict[str, Any]] = []
        secret_findings: list[dict[str, Any]] = []
        path_hazards: list[dict[str, Any]] = []
        stripped_files: list[dict[str, Any]] = []
        single_file = stdin_mode or (src is not None and src.is_file())

        for fp, rel, mem_bytes in mem_targets:
            if mem_bytes is not None:
                raw_bytes = mem_bytes
                digest, sz = blake3_bytes(raw_bytes)
            else:
                assert fp is not None
                digest, sz = blake3_file(fp)
                raw_bytes = fp.read_bytes()
            files_manifest.append({"file": rel, "size_bytes": sz, "blake3": digest})

            ext = Path(rel).suffix.lower()
            is_text = ext in _TEXT_EXTS or b"\x00" not in raw_bytes[:4096]
            spans: list[_SecretSpan] = []
            text = ""
            if is_text:
                text = raw_bytes.decode("utf-8", errors="replace")
                spans = _scan_secrets_in_text(text)
                for sp in spans:
                    field, env_name = _normalize_field_and_env(sp.variable)
                    secret_findings.append(
                        {
                            "file": rel,
                            "line": sp.line,
                            "end_line": sp.end_line,
                            "column": sp.col,
                            "kind": sp.kind,
                            "variable": sp.variable,
                            "field_name": field,
                            "suggested_env": env_name,
                            "entropy": sp.entropy,
                            "length": sp.length,
                            "redacted_preview": f"[REDACTED len={sp.length}]",
                            **({"signature_hint": sp.signature_hint} if sp.signature_hint else {}),
                        }
                    )
                path_hazards.extend(_scan_path_hazards(text, rel))

                if ext == ".py":
                    try:
                        mod_info = _inspect_python(text, rel)
                    except SyntaxError as syn_exc:
                        mod_info = {
                            "language": "python",
                            "syntax_error": f"line {syn_exc.lineno}: {syn_exc.msg}",
                        }
                    modules.append({"file": rel, **mod_info})
                elif ext in (".js", ".mjs", ".cjs", ".ts", ".tsx"):
                    modules.append({"file": rel, **_inspect_js_ts(text, ext)})

            if strip_dest is not None:
                out_fp = strip_dest if single_file else (strip_dest / rel)
                if is_text and spans:
                    sanitized = _strip_secrets_from_source(text, spans, ext)
                    _atomic_write_bytes(out_fp, sanitized.encode("utf-8"))
                elif fp is not None:
                    out_fp.parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(fp, out_fp)
                else:
                    _atomic_write_bytes(out_fp, raw_bytes)
                s_digest, s_sz = blake3_file(out_fp)
                stripped_files.append(
                    {
                        "file": out_fp.name if single_file else rel,
                        "size_bytes": s_sz,
                        "blake3": s_digest,
                        "stripped_count": len(spans),
                    }
                )

        suggested_auth: dict[str, Any] | None = None
        if secret_findings:
            env_map: dict[str, str] = {}
            fields: list[str] = []
            for f in secret_findings:
                fld = f["field_name"]
                env_n = f["suggested_env"]
                # Avoid mapping two distinct fields to the same env var or vice versa
                if fld not in env_map and env_n not in env_map.values():
                    env_map[fld] = env_n
                    fields.append(fld)
            provider = _infer_provider(secret_findings, args.provider)
            # Clean signature_hint helper key from public findings
            for f in secret_findings:
                f.pop("signature_hint", None)
            suggested_auth = {
                "provider": provider,
                "fields": fields,
                "env_map": env_map,
            }

        target_name = (args.stdin_name.replace("\\", "/").strip("/") or "script.py") if stdin_mode else (src.name if src is not None else "")
        payload: dict[str, Any] = {
            "target": target_name,
            "is_directory": bool(src is not None and src.is_dir()),
            "clean_of_secrets": len(secret_findings) == 0,
            "clean_of_path_hazards": len(path_hazards) == 0,
            "files": files_manifest,
            "modules": modules,
            "secret_findings": secret_findings,
            "suggested_auth": suggested_auth,
            "path_hazards": path_hazards,
        }
        if strip_dest is not None:
            payload["stripped_to"] = strip_dest.as_posix()
            payload["stripped_files"] = stripped_files

        print(json.dumps(payload, ensure_ascii=False))
        return 0
    except Exception as exc:  # noqa: BLE001
        print(f"源码静态扫描失败：{exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
