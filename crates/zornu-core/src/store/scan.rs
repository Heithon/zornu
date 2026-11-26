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

static ENV_EXPRESSION: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"\A(?:process\.env|import\.meta\.env|os\.environ)\.[A-Za-z_][A-Za-z0-9_]*\z")
});

static CALL_TARGET: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\A[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)+\z"));

fn is_likely_secret_assignment(quote: &[u8], value: &[u8], next_byte: Option<u8>) -> bool {
    // The connector manifest maps environment variable names to vault field names.
    if value.starts_with(b"ZORNU_CRED_")
        && value
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
    {
        return false;
    }
    if quote.is_empty()
        && (ENV_EXPRESSION.is_match(value)
            || (matches!(next_byte, Some(b'(' | b'[')) && CALL_TARGET.is_match(value)))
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

fn check_chunk(data: &[u8], end_of_input: bool) -> Result<()> {
    if SIGNATURE.is_match(data)
        || ASSIGNMENT.captures_iter(data).any(|c| {
            let value = c.get(2).expect("assignment captures its value");
            // A value at the buffer edge is still in the overlap and may be an incomplete expression.
            (end_of_input || value.end() < data.len())
                && is_likely_secret_assignment(
                    &c[1],
                    value.as_bytes(),
                    data.get(value.end()).copied(),
                )
        })
    {
        return Err(StoreError::Secret);
    }
    Ok(())
}

pub(crate) fn check(data: &[u8]) -> Result<()> {
    check_chunk(data, true)
}

/// Inspect decoded text as well as its spelling on disk. Deserialize the original into the
/// contract so duplicate fields cannot acquire different meanings in SQLite.
pub(crate) fn metadata<T: DeserializeOwned>(raw: &[u8]) -> Result<T> {
    if raw.contains(&b'\\') {
        let value: serde_json::Value = serde_json::from_slice(raw)?;
        check(&serde_json::to_vec(&value)?)?;
    }
    Ok(serde_json::from_slice(raw)?)
}

/// Inspect bytes before releasing them to staging, including credentials split across reads.
/// The ASCII assignment pattern also covers readable metadata inside binary media.
pub(super) fn copy(mut input: impl Read, mut output: impl Write) -> Result<blake3::Hash> {
    const OVERLAP: usize = 1024;
    let mut buffer = vec![0; 64 * 1024 + OVERLAP];
    let mut kept = 0;
    let mut hash = blake3::Hasher::new();
    loop {
        let read = input.read(&mut buffer[kept..])?;
        let len = kept + read;
        check_chunk(&buffer[..len], read == 0)?;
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
