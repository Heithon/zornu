use std::{
    io::{Read, Write},
    sync::LazyLock,
};

use regex::bytes::{Regex, RegexBuilder};
use serde::de::DeserializeOwned;

use super::{Result, StoreError};

fn pattern(source: &str) -> Regex {
    RegexBuilder::new(source)
        .unicode(false)
        .build()
        .expect("valid built-in credential pattern")
}

static SIGNATURE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?:-----BEGIN (?:[A-Z0-9 ]{1,32} )?PRIVATE KEY-----|\b(?:sk-(?:proj-|ant-)?[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9]{24,}|github_pat_[A-Za-z0-9_]{24,}|(?:AKIA|ASIA)[A-Z0-9]{16}|xox[baprs]-[A-Za-z0-9-]{16,}|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}))",
    )
});

static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?i)(?:^|[^A-Za-z0-9])(?:(?:[A-Za-z0-9]+[_-])?(?:api|access|secret|private|auth|client|service|master|signing|openai|elevenlabs|suno|stripe|aws)[_-]?key|(?:[A-Za-z0-9]+[_-])?(?:client[_-]?|app[_-]?|api[_-]?|auth[_-]?|jwt[_-]?)?secret(?:[_-]?(?:key|access[_-]?key))?|(?:(?:[A-Za-z0-9]+[_-])?(?:access|auth|refresh|api|service|client|bearer|session|secret|bot|private|github|gitlab|slack|hf|npm)[_-]?token|token)|(?:[A-Za-z0-9]+[_-])?(?:password|passwd)|authorization)["']?[ \t]{0,40}[:=][ \t]{0,40}(["']?)(?:bearer[ \t]{1,40})?([A-Za-z0-9+/_.=~&-]{16,256})"#,
    )
});

fn is_likely_secret_assignment(quote: &[u8], value: &[u8]) -> bool {
    // The connector manifest maps environment variable names to vault field names.
    if value.starts_with(b"ZORNU_CRED_")
        && value
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
    {
        return false;
    }
    // Unquoted dotted chains are code expressions such as process.env.X or import.meta.env.X.
    if quote.is_empty() && value.contains(&b'.') {
        return false;
    }
    // Relative asset/module paths with extensions (e.g. renders/cp04/out.mp4) are not credentials.
    if value.contains(&b'/') && (value.contains(&b'.') || value.ends_with(b"/")) {
        return false;
    }
    if value.len() < 32
        && !value
            .iter()
            .any(|b| b.is_ascii_digit() || matches!(b, b'+' | b'='))
    {
        return false;
    }
    let mut counts = [0u16; 128];
    for &byte in value {
        counts[usize::from(byte)] += 1;
    }
    let entropy: f64 = counts
        .iter()
        .filter(|&&n| n != 0)
        .map(|&n| {
            let p = f64::from(n) / value.len() as f64;
            -p * p.log2()
        })
        .sum();
    entropy >= 3.5
}

fn check_chunk(data: &[u8], check_assignments: bool) -> Result<()> {
    if SIGNATURE.is_match(data)
        || (check_assignments
            && ASSIGNMENT
                .captures_iter(data)
                .any(|c| is_likely_secret_assignment(&c[1], &c[2])))
    {
        return Err(StoreError::Secret);
    }
    Ok(())
}

pub(super) fn check(data: &[u8]) -> Result<()> {
    check_chunk(data, !data.contains(&0))
}

/// Inspect decoded text as well as its spelling on disk. Deserialize the original into the
/// contract so duplicate fields cannot acquire different meanings in SQLite.
pub(super) fn metadata<T: DeserializeOwned>(raw: &[u8]) -> Result<T> {
    if raw.contains(&b'\\') {
        let value: serde_json::Value = serde_json::from_slice(raw)?;
        check(&serde_json::to_vec(&value)?)?;
    }
    Ok(serde_json::from_slice(raw)?)
}

/// Inspect bytes before releasing them to staging, including credentials split across reads.
/// Binary media streams (containing NUL bytes) still run exact prefix/PEM signature checks
/// while skipping heuristic key-value assignment matching.
pub(super) fn copy(mut input: impl Read, mut output: impl Write) -> Result<blake3::Hash> {
    const OVERLAP: usize = 1024;
    let mut buffer = vec![0; 64 * 1024 + OVERLAP];
    let mut kept = 0;
    let mut is_binary = false;
    let mut hash = blake3::Hasher::new();
    loop {
        let read = input.read(&mut buffer[kept..])?;
        let len = kept + read;
        if !is_binary && buffer[..len].contains(&0) {
            is_binary = true;
        }
        check_chunk(&buffer[..len], !is_binary)?;
        let emit = if read == 0 {
            len
        } else {
            len.saturating_sub(OVERLAP)
        };
        output.write_all(&buffer[..emit])?;
        hash.update(&buffer[..emit]);
        if read == 0 {
            break;
        }
        buffer.copy_within(emit..len, 0);
        kept = len - emit;
    }
    Ok(hash.finalize())
}
