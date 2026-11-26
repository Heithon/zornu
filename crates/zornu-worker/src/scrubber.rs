use std::io::{self, Read, Write};

use aho_corasick::{AhoCorasick, MatchKind};
use zeroize::Zeroizing;

/// 未确定的尾部保留至下一块，保证跨 stdout/stderr 单个管道缓冲边界的密钥也被过滤。
pub(crate) struct Scrubber {
    patterns: Option<AhoCorasick>,
}

impl Scrubber {
    pub(crate) fn new<'a>(values: impl Iterator<Item = &'a str>) -> io::Result<Self> {
        let values: Vec<_> = values.filter(|value| !value.is_empty()).collect();
        if values.is_empty() {
            return Ok(Self { patterns: None });
        }
        let patterns = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(values)
            .map_err(io::Error::other)?;
        Ok(Self {
            patterns: Some(patterns),
        })
    }

    pub(crate) fn filtered(&self, mut input: impl Read) -> io::Result<String> {
        let mut output = Log(Vec::new());
        let mut tail = Zeroizing::new(Vec::new());
        let mut chunk = Zeroizing::new([0u8; 8192]);
        loop {
            let size = input.read(&mut *chunk)?;
            if let Some(patterns) = &self.patterns {
                tail.extend_from_slice(&chunk[..size]);
                let ready = if size == 0 {
                    tail.len()
                } else {
                    tail.len().saturating_sub(patterns.max_pattern_len() - 1)
                };
                let mut at = 0;
                for found in patterns
                    .find_iter(&tail[..])
                    .take_while(|found| found.start() < ready)
                {
                    output.write_all(&tail[at..found.start()])?;
                    output.write_all(b"[REDACTED]")?;
                    at = found.end();
                }
                if at < ready {
                    output.write_all(&tail[at..ready])?;
                }
                tail.drain(..ready.max(at));
            } else {
                output.write_all(&chunk[..size])?;
            }
            if size == 0 {
                return Ok(String::from_utf8_lossy(&output.0).into_owned());
            }
        }
    }

    pub(crate) fn contains_secret(&self, reader: impl Read) -> io::Result<bool> {
        let Some(patterns) = &self.patterns else {
            return Ok(false);
        };
        // aho-corasick 的流式匹配只支持 Standard。重用原匹配器并保留最多一个模式宽度。
        let mut input = reader;
        let mut buffer = Zeroizing::new(Vec::new());
        let mut chunk = Zeroizing::new([0u8; 8192]);
        loop {
            let n = input.read(&mut *chunk)?;
            if n == 0 {
                return Ok(false);
            }
            buffer.extend_from_slice(&chunk[..n]);
            if patterns.is_match(&buffer[..]) {
                return Ok(true);
            }
            let consumed = buffer.len().saturating_sub(patterns.max_pattern_len() - 1);
            buffer.drain(..consumed);
        }
    }
}

struct Log(Vec<u8>);
impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // 已满时继续排空管道，使外部进程始终能够正常结束。
        let len = bytes
            .len()
            .min((64usize * 1024).saturating_sub(self.0.len()));
        self.0.extend_from_slice(&bytes[..len]);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
