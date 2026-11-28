//! Minimal Server-Sent Events parser for graph / MCP / ship streams.

use std::io::{BufRead, BufReader, Read};

use anyhow::Result;

#[derive(Debug, Clone)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

/// Blocking SSE consumer over a readable stream (reqwest response bytes).
pub fn consume_sse_blocking<R: Read, F>(reader: R, mut on_event: F) -> Result<()>
where
    F: FnMut(SseEvent) -> bool,
{
    let mut buffered = BufReader::new(reader);
    let mut event = String::from("message");
    let mut data_lines: Vec<String> = Vec::new();
    let mut line = String::new();

    loop {
        line.clear();
        let n = buffered.read_line(&mut line)?;
        if n == 0 {
            if !data_lines.is_empty() {
                let ev = SseEvent {
                    event: std::mem::replace(&mut event, "message".into()),
                    data: data_lines.join("\n"),
                };
                data_lines.clear();
                if !on_event(ev) {
                    break;
                }
            }
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            if !data_lines.is_empty() {
                let ev = SseEvent {
                    event: std::mem::replace(&mut event, "message".into()),
                    data: data_lines.join("\n"),
                };
                data_lines.clear();
                if !on_event(ev) {
                    return Ok(());
                }
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("event:") {
            event = rest.trim().to_string();
        } else if let Some(rest) = trimmed.strip_prefix("data:") {
            // Only one space after the colon belongs to the syntax.
            data_lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(raw: &str) -> Vec<SseEvent> {
        let mut out = Vec::new();
        consume_sse_blocking(raw.as_bytes(), |ev| {
            out.push(ev);
            true
        })
        .unwrap();
        out
    }

    #[test]
    fn multi_line_data_with_crlf_line_ends() {
        let got = events("event: graph\r\ndata: one\r\ndata: two\r\n\r\ndata: tail");
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].event, "graph");
        assert_eq!(got[0].data, "one\ntwo");
        assert_eq!(got[1].event, "message");
        assert_eq!(got[1].data, "tail");
    }

    /// Only the one space after `data:` belongs to the syntax.
    #[test]
    fn only_one_leading_space_is_removed() {
        let got = events("data:  indented\ndata:tight\n\n");
        assert_eq!(got[0].data, " indented\ntight");
    }

    #[test]
    fn returning_false_stops_the_stream() {
        let mut seen = 0;
        consume_sse_blocking("data: a\n\ndata: b\n\n".as_bytes(), |_| {
            seen += 1;
            false
        })
        .unwrap();
        assert_eq!(seen, 1);
    }
}
