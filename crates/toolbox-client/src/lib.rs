//! Toolbox adapter: versioned local catalogs, SSE framing and replay fixtures.
pub mod compat;

use serde_json::Value;
use std::io::Read;
use std::time::Duration;

/// Feed arbitrary chunk bytes; emit every complete SSE data event.
pub fn parse_sse_chunk(buffer: &mut Vec<u8>, chunk: &[u8], mut on_event: impl FnMut(Value)) {
    let start = buffer.len().saturating_sub(2);
    buffer.extend_from_slice(chunk);
    let mut consumed = 0;
    // Scan only new bytes and a possible partial delimiter. Process complete
    // frames in place so a burst of N events moves the trailing bytes once.
    for i in start..buffer.len() {
        if buffer[i] != b'\n' {
            continue;
        }
        let line = &buffer[consumed..i];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if !line.is_empty() && !line.ends_with(b"\n") {
            continue;
        }
        let text = String::from_utf8_lossy(line);
        consumed = i + 1;
        for line in text.lines() {
            let line = line.trim_end_matches('\r').trim();
            if let Some(rest) = line.strip_prefix("data:") {
                if let Ok(v) = serde_json::from_str::<Value>(rest.trim()) {
                    on_event(v);
                }
            }
        }
    }
    buffer.drain(..consumed);
}

pub fn load_jsonl(path: &str) -> std::io::Result<Vec<Value>> {
    let s = std::fs::read_to_string(path)?;
    Ok(s.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .collect())
}

pub struct Client {
    base: String,
    agent: ureq::Agent,
}

impl Client {
    pub fn new(base: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(3600))
            .build();
        Self {
            base: base.trim_end_matches('/').to_string(),
            agent,
        }
    }

    pub fn stream(&self) -> Result<Box<dyn Read + Send>, String> {
        let url = format!("{}/api/stream", self.base);
        let resp = self.agent.get(&url).call().map_err(|e| e.to_string())?;
        Ok(resp.into_reader())
    }

    pub fn base(&self) -> &str {
        &self.base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_crlf_and_lf_frames_survive_every_split() {
        let raw =
            ": 用户\r\n\r\ndata: {\"text\":\"示例\"}\r\n\r\ndata: 2\n\ndata: 3\r\n\ndata: 4\n";
        let bytes = raw.as_bytes();
        for split in 0..=bytes.len() {
            let mut buf = Vec::new();
            let mut observed = Vec::new();
            for chunk in [&bytes[..split], &bytes[split..]] {
                parse_sse_chunk(&mut buf, chunk, |v| observed.push(v));
            }
            assert_eq!(
                observed,
                serde_json::json!([{"text":"示例"},2,3])
                    .as_array()
                    .unwrap()
                    .as_slice()
            );
            assert_eq!(buf, b"data: 4\n");
        }
    }

    #[test]
    fn sse_partial_chunks_are_parsed_immediately() {
        let mut buf = Vec::new();
        let mut seen = Vec::new();
        let text = b"data: {\"kind\":\"dice_reveal\",\"event\":{\"x\":1}}\n\ndata: {\"kind\":\"dice_settle\"}\n\n";
        parse_sse_chunk(&mut buf, &text[..7], |v| seen.push(v));
        assert!(seen.is_empty());
        let split = text.windows(2).position(|w| w == b"\n\n").unwrap() + 2;
        parse_sse_chunk(&mut buf, &text[7..split], |v| seen.push(v));
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["kind"], "dice_reveal");
        parse_sse_chunk(&mut buf, &text[split..], |v| seen.push(v));
        assert_eq!(seen.len(), 2);
    }
}
