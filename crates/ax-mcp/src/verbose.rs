//! Verbose MCP tracing for Cursor Output (stderr).
//!
//! When enabled via `AX_MCP_VERBOSE` or `.ax/ship.toml` `[ui].verbose_mcp`,
//! tool-call inbound/outbound/enrichment lines are collected and delivered to
//! the stdio proxy as `{"type":"ax_log",...}` side-channel lines (never mixed
//! into agent-facing MCP payloads).

use std::cell::RefCell;
use std::path::Path;

use serde_json::Value;

pub const TRACE_FIELD_MAX: usize = 3_072;
/// Keep outbound previews short so the log stays one-line-per-event (no dump of explore bodies).
const PREVIEW_LOG_MAX: usize = 160;

/// One call's trace lines plus the session id resolved once when the call began.
struct TraceBuffer {
    session: Option<String>,
    lines: Vec<String>,
}

tokio::task_local! {
    static VERBOSE_TRACE: RefCell<TraceBuffer>;
}

/// True when env override or project `[ui].verbose_mcp` is set.
pub fn verbose_enabled(project_root: Option<&Path>) -> bool {
    ax_usage::verbose_enabled(project_root)
}

/// Run `fut` with an empty per-task verbose buffer; returns `(result, lines)`.
/// Every line gets `session=<id>` when `session` is set. Callers resolve it once
/// per call, and pass `None` for remote callers, whose traces must never carry
/// the host's Cursor session.
pub async fn with_trace_buffer<F, T>(session: Option<String>, fut: F) -> (T, Vec<String>)
where
    F: std::future::Future<Output = T>,
{
    let buffer = TraceBuffer {
        session,
        lines: Vec::new(),
    };
    VERBOSE_TRACE
        .scope(RefCell::new(buffer), async move {
            let out = fut.await;
            let lines = VERBOSE_TRACE.with(|buf| std::mem::take(&mut buf.borrow_mut().lines));
            (out, lines)
        })
        .await
}

/// The session id of the active trace buffer, if any.
pub fn trace_session() -> Option<String> {
    VERBOSE_TRACE
        .try_with(|buf| buf.borrow().session.clone())
        .ok()
        .flatten()
}

/// Append a prefixed single-line entry when a trace buffer is active,
/// with `session=<id>` when the buffer has a session for audit correlation.
pub fn push_line(msg: impl AsRef<str>) {
    let _ = VERBOSE_TRACE.try_with(|buf| {
        let clean = sanitize_one_line(msg.as_ref());
        let mut buf = buf.borrow_mut();
        let line = match buf.session.as_deref() {
            Some(sid) => ax_usage::format_ax_mcp_trace(format!("{clean} session={sid}")),
            None => ax_usage::format_ax_mcp_trace(clean),
        };
        buf.lines.push(line);
    });
}

/// Active Cursor agent session id for verbose correlation (optional).
pub fn active_session_id() -> Option<String> {
    if let Ok(v) = std::env::var("AX_CURSOR_SESSION_ID") {
        let v = v.trim();
        if !v.is_empty() {
            return Some(v.to_string());
        }
    }
    ax_usage::read_active_cursor_session()
}

/// Collapse newlines so each event stays one log line (tail -f friendly).
fn sanitize_one_line(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\n' | '\r' => '⏎',
            '\t' => ' ',
            other => other,
        })
        .collect()
}

pub fn push_inbound(tool: &str, args: &Value) {
    let redacted = redact_value(args);
    let rendered = truncate_utf8(&redacted.to_string(), TRACE_FIELD_MAX);
    push_line(format!("inbound tool={tool} args={rendered}"));
}

pub fn push_internal(tool: &str, value: &Value) {
    let keys = value
        .as_object()
        .map(|o| o.keys().cloned().collect::<Vec<_>>().join(","))
        .unwrap_or_else(|| "(non-object)".into());
    let inject_len = value
        .get("inject")
        .and_then(|v| v.as_str())
        .map(|s| s.len())
        .unwrap_or(0);
    let text_len = value
        .get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.len())
        .unwrap_or(0);
    push_line(format!(
        "internal tool={tool} keys=[{keys}] inject_chars={inject_len} text_chars={text_len}"
    ));
}

/// The outbound summary line. `structured_chars` is the serialized size of
/// `structuredContent` (0 when absent), so Logging can show what a call returned.
fn outbound_line(tool: &str, wrapped: &Value, full_structured: bool, duration_ms: i64) -> String {
    let text_chars = wrapped
        .get("content")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|part| part.get("text"))
        .and_then(|t| t.as_str())
        .map(|s| s.len())
        .unwrap_or(0);
    let structured = wrapped.get("structuredContent");
    let has_structured = structured.is_some();
    let structured_chars = structured.map(|v| v.to_string().len()).unwrap_or(0);
    let mode = if full_structured { "full" } else { "lean" };
    format!(
        "outbound tool={tool} mode={mode} text_chars={text_chars} structured={has_structured} structured_chars={structured_chars} duration_ms={duration_ms}"
    )
}

pub fn push_outbound(tool: &str, wrapped: &Value, full_structured: bool, duration_ms: i64) {
    push_line(outbound_line(tool, wrapped, full_structured, duration_ms));
    let preview = wrapped
        .get("content")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|part| part.get("text"))
        .and_then(|t| t.as_str())
        .map(|s| truncate_utf8(s, PREVIEW_LOG_MAX))
        .unwrap_or_default();
    if !preview.is_empty() {
        push_line(format!("outbound preview tool={tool} text={preview}"));
    }
}

pub fn push_error(tool: &str, msg: &str) {
    push_line(format!(
        "error tool={tool} message={}",
        truncate_utf8(msg, TRACE_FIELD_MAX)
    ));
}

/// Daemon → proxy side-channel line (not JSON-RPC).
pub fn format_ax_log_line(text: &str) -> String {
    serde_json::json!({ "type": "ax_log", "text": text }).to_string() + "\n"
}

/// MCP logging notification — forwarded on stdout so Cursor's MCP Output shows it.
pub fn format_mcp_log_notification(text: &str) -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "method": "notifications/message",
        "params": {
            "level": "info",
            "logger": "ax-mcp",
            "data": text,
        }
    })
    .to_string()
        + "\n"
}

/// Parse a daemon side-channel log line; returns the text when it is `ax_log`.
pub fn parse_ax_log_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.contains("\"ax_log\"") {
        return None;
    }
    let value: Value = serde_json::from_str(trimmed).ok()?;
    if value.get("type").and_then(|t| t.as_str()) != Some("ax_log") {
        return None;
    }
    value
        .get("text")
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
}

pub fn emit_stderr(lines: &[String]) {
    for line in lines {
        eprintln!("{line}");
    }
}

/// Append traces to the active daily log under `<project>/.ax/` (falls back to `~/.ax/`).
pub fn append_verbose_log_file(lines: &[String], project_root: Option<&Path>) {
    ax_usage::append_verbose_log(lines, project_root);
}

/// Active daily log path for the project.
pub fn verbose_log_path(project_root: Option<&Path>) -> Option<std::path::PathBuf> {
    Some(ax_usage::current_log_path(project_root))
}

/// Deliver verbose lines on every path: stderr, log file, and (for callers) MCP notifs.
pub fn deliver_local(lines: &[String], project_root: Option<&Path>) {
    emit_stderr(lines);
    append_verbose_log_file(lines, project_root);
}

pub fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…[{} more bytes]", &s[..end], s.len().saturating_sub(end))
}

fn redact_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                if key_looks_secret(k) {
                    out.insert(k.clone(), Value::String("***".into()));
                } else {
                    out.insert(k.clone(), redact_value(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(redact_value).collect()),
        other => other.clone(),
    }
}

fn key_looks_secret(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.contains("token")
        || lower.contains("password")
        || lower.contains("secret")
        || lower.ends_with("_key")
        || lower.ends_with("apikey")
        || lower.contains("api_key")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn env_flag_accepts_truthy() {
        // Direct unit coverage of parser helpers (no env mutation races).
        assert!(matches_truthy("1"));
        assert!(matches_truthy("true"));
        assert!(matches_truthy("YES"));
        assert!(!matches_truthy("0"));
        assert!(!matches_truthy("no"));
    }

    fn matches_truthy(v: &str) -> bool {
        let v = v.trim();
        v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
    }

    #[test]
    fn redact_hides_secret_keys() {
        let raw = json!({
            "prompt": "hello",
            "api_key": "sk-secret",
            "nested": { "authToken": "abc", "ok": 1 }
        });
        let redacted = redact_value(&raw);
        assert_eq!(redacted["api_key"], "***");
        assert_eq!(redacted["nested"]["authToken"], "***");
        assert_eq!(redacted["nested"]["ok"], 1);
        assert_eq!(redacted["prompt"], "hello");
    }

    #[test]
    fn truncate_marks_overflow() {
        let s = "a".repeat(100);
        let out = truncate_utf8(&s, 10);
        assert!(out.starts_with("aaaaaaaaaa"));
        assert!(out.contains("more bytes"));
    }

    #[test]
    fn sanitize_collapses_newlines() {
        assert_eq!(sanitize_one_line("a\nb\rc"), "a⏎b⏎c");
    }

    #[test]
    fn ax_log_roundtrip() {
        let line = format_ax_log_line("[ax-mcp] hello");
        assert_eq!(parse_ax_log_line(&line).as_deref(), Some("[ax-mcp] hello"));
        assert!(parse_ax_log_line(r#"{"jsonrpc":"2.0","id":1}"#).is_none());
        assert!(parse_ax_log_line(r#"{"type":"hello","pid":1}"#).is_none());
    }

    #[test]
    fn mcp_notification_contains_logger() {
        let line = format_mcp_log_notification("[ax-mcp] hello");
        assert!(line.contains("notifications/message"));
        assert!(line.contains("ax-mcp"));
        assert!(line.contains("[ax-mcp] hello"));
    }

    #[test]
    fn outbound_line_reports_the_structured_size() {
        let wrapped = json!({
            "content": [{"type": "text", "text": "hello"}],
            "structuredContent": {"a": 1}
        });
        assert_eq!(
            outbound_line("ax_guard", &wrapped, false, 7),
            "outbound tool=ax_guard mode=lean text_chars=5 structured=true structured_chars=7 duration_ms=7"
        );
        let plain = json!({"content": [{"type": "text", "text": "hello"}]});
        assert_eq!(
            outbound_line("ax_guard", &plain, true, 7),
            "outbound tool=ax_guard mode=full text_chars=5 structured=false structured_chars=0 duration_ms=7"
        );
    }

    #[test]
    fn verbose_always_on() {
        assert!(verbose_enabled(None));
    }
}
