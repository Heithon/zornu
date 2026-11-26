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
        r"(?:-----BEGIN (?:[A-Z0-9 ]{1,32} )?PRIVATE KEY-----|\b(?:sk-(?:proj-|ant-)?[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9]{24,}|github_pat_[A-Za-z0-9_]{24,}|(?:AKIA|ASIA)[A-Z0-9]{16}|xox[baprs]-[A-Za-z0-9-]{16,}))",
    )
});
static ASSIGNMENT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?i)(?:\b|_)(?:key|(?:api|access)[_-]?key|(?:client[_-]?|app[_-]?|api[_-]?)?secret(?:[_-]?(?:key|access[_-]?key))?|(?:access[_-]?|auth[_-]?|refresh[_-]?)?token|password|authorization)["']?[ \t]{0,40}[:=][ \t]{0,40}["']?(?:bearer[ \t]{1,40})?([A-Za-z0-9+/_.=~-]{16,256})"#,
    )
});

pub(super) fn check(data: &[u8]) -> Result<()> {
    if SIGNATURE.is_match(data)
        || ASSIGNMENT.captures_iter(data).any(|c| {
            let value = &c[1];
            // The connector manifest maps environment variable names to vault field names.
            if value.starts_with(b"ZORNU_CRED_")
                && value
                    .iter()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_')
            {
                return false;
            }
            if value.starts_with(b"process.env.") || value.starts_with(b"os.environ") {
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
        })
    {
        return Err(StoreError::Secret);
    }
    Ok(())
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
pub(super) fn copy(mut input: impl Read, mut output: impl Write) -> Result<blake3::Hash> {
    const OVERLAP: usize = 1024;
    let mut buffer = vec![0; 64 * 1024 + OVERLAP];
    let mut kept = 0;
    let mut hash = blake3::Hasher::new();
    loop {
        let read = input.read(&mut buffer[kept..])?;
        let len = kept + read;
        check(&buffer[..len])?;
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
