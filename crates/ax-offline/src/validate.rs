//! Validation of an event file as untrusted input (SPEC.md section 6).
//!
//! The checks run in a fixed order and the first failure decides. A failure
//! carries a reason code and a detail that never contains payload text.

use serde_json::{Map, Value};

use ax_utils::redact::{looks_like_secret, secret_key};

use crate::ids::{is_valid_event_id, is_valid_id};
use crate::limits::Limits;
use crate::model::{Event, EventType, ReceiptStatus};
use crate::{EVENT_PROTOCOL, SCHEMA_VERSION};

/// Why an event cannot be imported now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectionCode {
    /// The file or one of its folders is a symbolic link or not a regular file.
    UnsafePath,
    TooLarge,
    /// Not a UTF-8 JSON object (may still be being written; see the grace period).
    MalformedJson,
    UnsupportedVersion,
    InvalidEnvelope,
    InvalidProject,
    /// The manifest has no project id yet; the event waits.
    ProjectIdentityUnresolved,
    UnsupportedEventType,
    InvalidPayload,
    CredentialDetected,
}

impl RejectionCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnsafePath => "unsafe_path",
            Self::TooLarge => "too_large",
            Self::MalformedJson => "malformed_json",
            Self::UnsupportedVersion => "unsupported_version",
            Self::InvalidEnvelope => "invalid_envelope",
            Self::InvalidProject => "invalid_project",
            Self::ProjectIdentityUnresolved => "project_identity_unresolved",
            Self::UnsupportedEventType => "unsupported_event_type",
            Self::InvalidPayload => "invalid_payload",
            Self::CredentialDetected => "credential_detected",
        }
    }

    /// False when the event should stay pending and be tried again later.
    pub fn is_permanent(self) -> bool {
        !matches!(self, Self::ProjectIdentityUnresolved)
    }

    /// The receipt status that records this rejection.
    pub fn receipt_status(self) -> ReceiptStatus {
        match self {
            Self::UnsupportedVersion => ReceiptStatus::UnsupportedVersion,
            Self::InvalidProject => ReceiptStatus::InvalidProject,
            Self::ProjectIdentityUnresolved => ReceiptStatus::Deferred,
            _ => ReceiptStatus::Rejected,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub code: RejectionCode,
    /// Field names and limits only; never payload text or secret values.
    pub detail: String,
}

impl Rejection {
    fn new(code: RejectionCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.detail)
    }
}

/// An event that passed every check.
#[derive(Debug, Clone, PartialEq)]
pub struct Validated {
    pub event: Event,
    pub event_type: EventType,
    /// blake3 hex of the exact file bytes; the idempotency fingerprint.
    pub content_hash: String,
}

/// blake3 hex of event bytes.
pub fn content_hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Validate the bytes of `pending/<file_stem>.json`.
///
/// `manifest_project` is the project id from `manifest.json`; `None` means the
/// spool does not know its project yet and every otherwise valid event is
/// deferred with [`RejectionCode::ProjectIdentityUnresolved`].
pub fn validate_event(
    bytes: &[u8],
    file_stem: &str,
    manifest_project: Option<&str>,
    limits: &Limits,
) -> Result<Validated, Rejection> {
    if bytes.len() as u64 > limits.max_event_size_bytes {
        return Err(Rejection::new(
            RejectionCode::TooLarge,
            format!(
                "{} bytes, limit {}",
                bytes.len(),
                limits.max_event_size_bytes
            ),
        ));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| Rejection::new(RejectionCode::MalformedJson, "not UTF-8"))?;
    if text.starts_with('\u{feff}') {
        return Err(Rejection::new(
            RejectionCode::MalformedJson,
            "UTF-8 byte order mark is not allowed",
        ));
    }
    let raw: Value = serde_json::from_str(text).map_err(|e| {
        Rejection::new(
            RejectionCode::MalformedJson,
            format!(
                "JSON does not parse (line {}, column {})",
                e.line(),
                e.column()
            ),
        )
    })?;
    let Some(object) = raw.as_object() else {
        return Err(Rejection::new(
            RejectionCode::MalformedJson,
            "top level is not an object",
        ));
    };

    if object.get("protocol").and_then(Value::as_str) != Some(EVENT_PROTOCOL) {
        return Err(Rejection::new(
            RejectionCode::UnsupportedVersion,
            format!("protocol must be \"{EVENT_PROTOCOL}\""),
        ));
    }
    match object.get("schema_version").and_then(Value::as_u64) {
        Some(v) if v == u64::from(SCHEMA_VERSION) => {}
        Some(v) => {
            return Err(Rejection::new(
                RejectionCode::UnsupportedVersion,
                format!("schema_version {v} is not supported; this ax reads {SCHEMA_VERSION}"),
            ))
        }
        None => {
            return Err(Rejection::new(
                RejectionCode::UnsupportedVersion,
                "schema_version is missing or not an integer",
            ))
        }
    }

    let event: Event = serde_json::from_value(raw.clone()).map_err(|e| {
        Rejection::new(
            RejectionCode::InvalidEnvelope,
            envelope_error(&e.to_string()),
        )
    })?;

    check_envelope(&event, file_stem, limits)?;

    if crate::ids::is_provisional(&event.project_id) {
        return Err(Rejection::new(
            RejectionCode::ProjectIdentityUnresolved,
            "project_id is provisional; the project must be resolved before import",
        ));
    }
    match manifest_project {
        None => {
            return Err(Rejection::new(
                RejectionCode::ProjectIdentityUnresolved,
                "manifest.json has no project_id yet",
            ))
        }
        Some(expected) if expected != event.project_id => {
            return Err(Rejection::new(
                RejectionCode::InvalidProject,
                "project_id does not match this project's manifest",
            ))
        }
        Some(_) => {}
    }

    let Some(event_type) = EventType::parse(&event.event_type) else {
        return Err(Rejection::new(
            RejectionCode::UnsupportedEventType,
            "event_type is not a schema version 1 type",
        ));
    };

    let Some(payload) = event.payload.as_object() else {
        return Err(Rejection::new(
            RejectionCode::InvalidPayload,
            "payload must be an object",
        ));
    };
    check_shape(&event.payload, "payload", 0, limits)?;
    check_payload(event_type, payload, &event)?;
    check_credentials(&raw, "$", false)?;

    Ok(Validated {
        event,
        event_type,
        content_hash: content_hash(bytes),
    })
}

/// serde messages can quote the offending value; keep only the field part.
fn envelope_error(message: &str) -> String {
    if let Some(rest) = message.strip_prefix("unknown field ") {
        let field: String = rest
            .chars()
            .skip_while(|c| *c == '`')
            .take_while(|c| *c != '`')
            .take(64)
            .collect();
        return format!("unknown field {field:?}");
    }
    if let Some(rest) = message.strip_prefix("missing field ") {
        let field: String = rest.chars().filter(|c| *c != '`').take(64).collect();
        return format!("missing field {field:?}");
    }
    "an envelope field has the wrong type".into()
}

fn check_envelope(event: &Event, file_stem: &str, limits: &Limits) -> Result<(), Rejection> {
    let invalid = |detail: String| Err(Rejection::new(RejectionCode::InvalidEnvelope, detail));
    if !is_valid_event_id(&event.event_id) {
        return invalid("event_id is not a valid event identifier".into());
    }
    if event.event_id != file_stem {
        return invalid("event_id does not match the file name".into());
    }
    for (field, value) in event.identifiers() {
        if !is_valid_id(value) {
            return invalid(format!("{field} is not a valid identifier"));
        }
    }
    if event.depends_on.len() > limits.max_dependencies {
        return invalid(format!(
            "depends_on has more than {} entries",
            limits.max_dependencies
        ));
    }
    if event.depends_on.iter().any(|d| d == &event.event_id) {
        return invalid("an event cannot depend on itself".into());
    }
    let agent = event.source.agent.trim();
    if agent.is_empty() || agent.len() > 64 || agent.chars().any(char::is_control) {
        return invalid("source.agent must be 1 to 64 printable characters".into());
    }
    if event.source.transport.len() > 32 {
        return invalid("source.transport is longer than 32 characters".into());
    }
    if event.source.reason.as_ref().is_some_and(|r| r.len() > 256) {
        return invalid("source.reason is longer than 256 characters".into());
    }
    if let Some(created_at) = &event.created_at {
        let Some(ms) = parse_created_at(created_at) else {
            return invalid("created_at is not an RFC 3339 timestamp".into());
        };
        if ms < EARLIEST_CREATED_AT_MS {
            return invalid("created_at is before the year 2000".into());
        }
        let latest = chrono::Utc::now()
            .timestamp_millis()
            .saturating_add(MAX_CLOCK_SKEW_MS);
        if ms > latest {
            return invalid("created_at is more than a day in the future".into());
        }
    }
    Ok(())
}

/// `created_at` earlier than this (2000-01-01T00:00:00Z) is not a real
/// capture time; the event is invalid.
pub const EARLIEST_CREATED_AT_MS: i64 = 946_684_800_000;

/// How far `created_at` may lie ahead of this machine's clock (a writer on
/// another machine may run fast). Beyond it the event is invalid; within it,
/// importers clamp the time to their own clock ([`capture_time_ms`]).
pub const MAX_CLOCK_SKEW_MS: i64 = 24 * 3600 * 1000;

/// `created_at` as Unix milliseconds: an RFC 3339 time of at most 64 bytes.
pub fn parse_created_at(value: &str) -> Option<i64> {
    if value.len() > 64 {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// How far before the import `created_at` is kept (30 days, the default
/// retention of imported events). An earlier time is recorded as the import
/// time minus this window (P04-R05-F07): an agent that worked offline for
/// up to a month keeps its real capture times, while an event, forged or
/// not, can never date a memory, session or turn further back than that.
/// Events are not refused for it: a long wait (an unresolved project, a
/// dependency) must not lose the work.
pub const MAX_CAPTURE_AGE_MS: i64 = 30 * 24 * 3600 * 1000;

/// The capture time of an event in Unix milliseconds, within
/// `now_ms - MAX_CAPTURE_AGE_MS ..= now_ms`: skew within
/// [`MAX_CLOCK_SKEW_MS`] is clamped to `now_ms`, and a time further back
/// than [`MAX_CAPTURE_AGE_MS`] to the start of that window. `None` when the
/// event carries no readable `created_at`; importers then use the import
/// time. Validation has already rejected unreadable and far-off values.
pub fn capture_time_ms(event: &Event, now_ms: i64) -> Option<i64> {
    // Never above `now_ms`, so the clamp below cannot panic.
    let earliest = now_ms.saturating_sub(MAX_CAPTURE_AGE_MS);
    event
        .created_at
        .as_deref()
        .and_then(parse_created_at)
        .map(|ms| ms.clamp(earliest, now_ms))
}

fn check_shape(value: &Value, path: &str, depth: usize, limits: &Limits) -> Result<(), Rejection> {
    let bad = |detail: String| Err(Rejection::new(RejectionCode::InvalidPayload, detail));
    if depth > limits.max_depth {
        return bad(format!("{path} nests deeper than {}", limits.max_depth));
    }
    match value {
        Value::String(s) if s.len() > limits.max_string_bytes => bad(format!(
            "{path} is longer than {} bytes",
            limits.max_string_bytes
        )),
        Value::Array(items) => {
            if items.len() > limits.max_array_items {
                return bad(format!(
                    "{path} has more than {} items",
                    limits.max_array_items
                ));
            }
            for (i, item) in items.iter().enumerate() {
                check_shape(item, &format!("{path}[{i}]"), depth + 1, limits)?;
            }
            Ok(())
        }
        Value::Object(map) => {
            for (key, item) in map {
                if key.len() > 128 {
                    return bad(format!("{path} has a key longer than 128 bytes"));
                }
                check_shape(
                    item,
                    &format!("{path}.{}", safe_key(key)),
                    depth + 1,
                    limits,
                )?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn safe_key(key: &str) -> String {
    key.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect()
}

fn check_payload(
    t: EventType,
    payload: &Map<String, Value>,
    event: &Event,
) -> Result<(), Rejection> {
    use EventType::*;
    let refs = event.references.clone().unwrap_or_default();
    match t {
        MemoryCreated | DecisionRecorded | LessonLearned => {
            need_text(payload, "body")?;
            opt_text(payload, &["title", "kind"])?;
            opt_text_list(payload, &["tags", "files", "triggers"])
        }
        MemoryUpdated => {
            need_id(payload, "memory_id")?;
            if !has_text(payload, "body") && !has_text(payload, "title") {
                return payload_err("memory.updated needs body or title");
            }
            opt_text(payload, &["body", "title", "kind", "expected_updated_at"])?;
            opt_text_list(payload, &["tags", "files"])
        }
        MemoryDeleted => need_id(payload, "memory_id"),
        SessionStarted | SessionUpdated | SessionCompleted => {
            opt_text(payload, &["objective", "summary"])
        }
        TurnStarted | TurnCompleted | TurnFailed => {
            opt_text(payload, &["prompt", "outcome", "error"])?;
            opt_text_list(payload, &["files"])
        }
        SpecCreated => {
            need_text(payload, "title")?;
            need_text(payload, "body")
        }
        SpecUpdated => {
            need_text(payload, "body")?;
            need_revision(payload)?;
            need_ref(&refs.spec_id, "references.spec_id")
        }
        PlanCreated => {
            need_text(payload, "title")?;
            need_text(payload, "body")?;
            need_ref(&refs.spec_id, "references.spec_id")
        }
        PlanUpdated => {
            need_text(payload, "body")?;
            need_revision(payload)?;
            need_ref(&refs.plan_id, "references.plan_id")
        }
        PlanStepStarted | PlanStepCompleted | PlanStepFailed | PlanStepBlocked => {
            need_ref(&refs.plan_id, "references.plan_id")?;
            need_ref(&refs.step_id, "references.step_id")?;
            opt_text(payload, &["note"])?;
            opt_text_list(payload, &["evidence"])
        }
        PlanCompleted => need_ref(&refs.plan_id, "references.plan_id"),
        ContextUpdated => {
            let lists = ["facts", "decisions", "files", "symbols", "open_questions"];
            opt_text_list(payload, &lists)?;
            opt_text(payload, &["objective"])?;
            let any = has_text(payload, "objective")
                || lists.iter().any(|k| {
                    payload
                        .get(*k)
                        .and_then(Value::as_array)
                        .is_some_and(|a| !a.is_empty())
                });
            if any {
                Ok(())
            } else {
                payload_err("context.updated needs objective or a non-empty list")
            }
        }
        ContextCheckpoint => need_text(payload, "summary"),
        TestResult => {
            need_text(payload, "command")?;
            match payload.get("status").and_then(Value::as_str) {
                Some("passed" | "failed" | "skipped" | "not_run") => {}
                _ => return payload_err("status must be passed, failed, skipped or not_run"),
            }
            opt_text(payload, &["summary"])
        }
        ErrorRecorded => need_text(payload, "message"),
    }
}

fn payload_err(detail: impl Into<String>) -> Result<(), Rejection> {
    Err(Rejection::new(RejectionCode::InvalidPayload, detail))
}

fn has_text(payload: &Map<String, Value>, key: &str) -> bool {
    payload
        .get(key)
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
}

fn need_text(payload: &Map<String, Value>, key: &str) -> Result<(), Rejection> {
    if has_text(payload, key) {
        Ok(())
    } else {
        payload_err(format!("payload.{key} must be a non-empty string"))
    }
}

fn need_id(payload: &Map<String, Value>, key: &str) -> Result<(), Rejection> {
    match payload.get(key).and_then(Value::as_str) {
        Some(id) if is_valid_id(id) => Ok(()),
        _ => payload_err(format!("payload.{key} must be a valid identifier")),
    }
}

fn need_revision(payload: &Map<String, Value>) -> Result<(), Rejection> {
    match payload.get("based_on_revision").and_then(Value::as_u64) {
        Some(_) => Ok(()),
        None => payload_err("payload.based_on_revision must be a non-negative integer"),
    }
}

fn need_ref(value: &Option<String>, name: &str) -> Result<(), Rejection> {
    if value.is_some() {
        Ok(())
    } else {
        payload_err(format!("{name} is required for this event type"))
    }
}

fn opt_text(payload: &Map<String, Value>, keys: &[&str]) -> Result<(), Rejection> {
    for key in keys {
        if let Some(v) = payload.get(*key) {
            if !v.is_string() && !v.is_null() {
                return payload_err(format!("payload.{key} must be a string"));
            }
        }
    }
    Ok(())
}

fn opt_text_list(payload: &Map<String, Value>, keys: &[&str]) -> Result<(), Rejection> {
    for key in keys {
        if let Some(v) = payload.get(*key) {
            let ok = v.is_null()
                || v.as_array()
                    .is_some_and(|items| items.iter().all(Value::is_string));
            if !ok {
                return payload_err(format!("payload.{key} must be a list of strings"));
            }
        }
    }
    Ok(())
}

/// Credentials never enter the spool's import path (SPEC.md section 6, item 10).
/// The field path of the first value that looks like a credential, for
/// writers outside the spool (snapshots). Never returns the value itself.
pub fn find_credential(value: &Value) -> Option<String> {
    check_credentials(value, "", false).err().map(|r| r.detail)
}

/// The same detector over a whole event envelope, with the paths validation
/// reports (`$.payload.…`). [`crate::Spool::publish`] uses it so a
/// credential is refused at capture, before it is written, and not only
/// quarantined at import. Never returns the value itself.
pub fn find_event_credential(event: &Event) -> Option<String> {
    let value = serde_json::to_value(event).ok()?;
    check_credentials(&value, "$", false)
        .err()
        .map(|r| r.detail)
}

/// [`find_credential`] for a snapshot ax writes from its own records: the value
/// of an identifier field (`id`, `memory_id`, `session_id`, ...) is an id ax
/// stored, however long, and is not read as a credential. Every other field is
/// checked as usual.
pub fn find_credential_in_snapshot(value: &Value) -> Option<String> {
    check_credentials(value, "", true).err().map(|r| r.detail)
}

/// Replace every value of a snapshot that reads as a credential with
/// `[withheld]`, and say how many were replaced. Identifier fields are left as
/// in [`find_credential_in_snapshot`]. One such value (a memory title, say) then
/// costs that value, not the whole snapshot.
pub fn withhold_credentials_in_snapshot(value: &mut Value) -> usize {
    const WITHHELD: &str = "[withheld]";
    match value {
        Value::Object(map) => {
            let mut count = 0;
            for (key, item) in map.iter_mut() {
                if secret_key(key) && !is_empty_value(item) {
                    *item = Value::String(WITHHELD.into());
                    count += 1;
                } else if identifier_key(key) && item.is_string() {
                    continue;
                } else {
                    count += withhold_credentials_in_snapshot(item);
                }
            }
            count
        }
        Value::Array(items) => items.iter_mut().map(withhold_credentials_in_snapshot).sum(),
        Value::String(text) if text.split_whitespace().any(credential_token) => {
            *text = WITHHELD.into();
            1
        }
        _ => 0,
    }
}

fn identifier_key(key: &str) -> bool {
    key == "id" || key.ends_with("_id") || key.ends_with("Id")
}

fn check_credentials(
    value: &Value,
    path: &str,
    ids_are_identifiers: bool,
) -> Result<(), Rejection> {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                let child = format!("{path}.{}", safe_key(key));
                if secret_key(key) && !is_empty_value(item) {
                    return Err(Rejection::new(
                        RejectionCode::CredentialDetected,
                        format!("{child} names a credential"),
                    ));
                }
                if ids_are_identifiers && identifier_key(key) && item.is_string() {
                    continue;
                }
                check_credentials(item, &child, ids_are_identifiers)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                check_credentials(item, &format!("{path}[{i}]"), ids_are_identifiers)?;
            }
            Ok(())
        }
        Value::String(text) => {
            if text.split_whitespace().any(credential_token) {
                Err(Rejection::new(
                    RejectionCode::CredentialDetected,
                    format!("{path} contains a value that looks like a credential"),
                ))
            } else {
                Ok(())
            }
        }
        _ => Ok(()),
    }
}

fn is_empty_value(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        // A count such as `context_tokens: 1200` is not a credential.
        Value::Bool(_) | Value::Number(_) => true,
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}

/// The shared detector, minus plain words: a long snake_case or kebab-case
/// name (a Rust test name, a file stem) has no digit or capital and is not a
/// key. Surrounding Markdown and punctuation are ignored.
fn credential_token(raw: &str) -> bool {
    let token = raw.trim_matches(|c: char| {
        matches!(
            c,
            '`' | '"'
                | '\''
                | ','
                | '.'
                | ';'
                | ':'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
        )
    });
    if !looks_like_secret(token) {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    if lower.contains("password=") || lower.contains("token=") || lower.contains("api_key=") {
        return true;
    }
    token
        .bytes()
        .any(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn base(event_type: &str, payload: Value) -> Value {
        json!({
            "protocol": "ax.offline", "schema_version": 1, "event_id": "e1",
            "event_type": event_type, "project_id": "proj", "stream_id": "offline:s1",
            "sequence": 1, "source": {"agent": "claude"}, "payload": payload
        })
    }

    fn check(v: &Value) -> Result<Validated, Rejection> {
        let bytes = serde_json::to_vec(v).unwrap();
        validate_event(&bytes, "e1", Some("proj"), &Limits::default())
    }

    fn code(v: &Value) -> RejectionCode {
        check(v).unwrap_err().code
    }

    #[test]
    fn a_decision_passes_and_is_hashed() {
        let ok = check(&base(
            "decision.recorded",
            json!({"body": "Use one spool."}),
        ))
        .unwrap();
        assert_eq!(ok.event_type, EventType::DecisionRecorded);
        assert_eq!(ok.content_hash.len(), 64);
    }

    #[test]
    fn every_type_has_a_minimal_valid_payload() {
        let refs = json!({"spec_id": "S", "plan_id": "P", "step_id": "B.1"});
        let cases: Vec<(&str, Value)> = vec![
            ("memory.created", json!({"body": "b"})),
            ("memory.updated", json!({"memory_id": "m1", "title": "t"})),
            ("memory.deleted", json!({"memory_id": "m1"})),
            ("decision.recorded", json!({"body": "b"})),
            ("lesson.learned", json!({"body": "b"})),
            ("session.started", json!({})),
            ("session.updated", json!({"objective": "o"})),
            ("session.completed", json!({})),
            ("turn.started", json!({})),
            ("turn.completed", json!({"outcome": "done"})),
            ("turn.failed", json!({"error": "e"})),
            ("spec.created", json!({"title": "t", "body": "b"})),
            ("spec.updated", json!({"body": "b", "based_on_revision": 2})),
            ("plan.created", json!({"title": "t", "body": "b"})),
            ("plan.updated", json!({"body": "b", "based_on_revision": 1})),
            ("plan.step.started", json!({})),
            ("plan.step.completed", json!({"evidence": ["cargo test"]})),
            ("plan.step.failed", json!({})),
            ("plan.step.blocked", json!({"note": "n"})),
            ("plan.completed", json!({})),
            ("context.updated", json!({"facts": ["f"]})),
            ("context.checkpoint", json!({"summary": "s"})),
            (
                "test.result",
                json!({"command": "cargo test", "status": "passed"}),
            ),
            ("error.recorded", json!({"message": "m"})),
        ];
        assert_eq!(cases.len(), EventType::ALL.len());
        for (t, payload) in cases {
            let mut v = base(t, payload);
            v["references"] = refs.clone();
            assert!(check(&v).is_ok(), "{t}: {:?}", check(&v).err());
        }
    }

    #[test]
    fn required_payload_fields_are_enforced() {
        assert_eq!(
            code(&base("decision.recorded", json!({}))),
            RejectionCode::InvalidPayload
        );
        assert_eq!(
            code(&base("plan.step.completed", json!({}))),
            RejectionCode::InvalidPayload
        );
        assert_eq!(
            code(&base(
                "test.result",
                json!({"command": "x", "status": "green"})
            )),
            RejectionCode::InvalidPayload
        );
        assert_eq!(
            code(&base("context.updated", json!({"facts": []}))),
            RejectionCode::InvalidPayload
        );
        assert_eq!(
            code(&base("decision.recorded", json!("text"))),
            RejectionCode::InvalidPayload
        );
    }

    #[test]
    fn version_and_protocol_are_checked_first() {
        let mut v = base("decision.recorded", json!({"body": "b"}));
        v["schema_version"] = json!(2);
        assert_eq!(code(&v), RejectionCode::UnsupportedVersion);
        v["schema_version"] = json!(1);
        v["protocol"] = json!("other");
        assert_eq!(code(&v), RejectionCode::UnsupportedVersion);
    }

    #[test]
    fn incomplete_and_odd_json_is_malformed() {
        let limits = Limits::default();
        for bytes in [
            &b"{\"protocol\": \"ax.off"[..],
            b"[1,2]",
            b"\xff\xfe",
            "\u{feff}{}".as_bytes(),
        ] {
            let err = validate_event(bytes, "e1", Some("proj"), &limits).unwrap_err();
            assert_eq!(err.code, RejectionCode::MalformedJson);
        }
    }

    #[test]
    fn ids_must_be_safe_and_match_the_file() {
        let mut v = base("decision.recorded", json!({"body": "b"}));
        v["session_id"] = json!("../../etc");
        assert_eq!(code(&v), RejectionCode::InvalidEnvelope);
        let v = base("decision.recorded", json!({"body": "b"}));
        let bytes = serde_json::to_vec(&v).unwrap();
        let err = validate_event(&bytes, "other", Some("proj"), &Limits::default()).unwrap_err();
        assert_eq!(err.code, RejectionCode::InvalidEnvelope);
    }

    #[test]
    fn a_self_dependency_is_refused() {
        let mut v = base("decision.recorded", json!({"body": "b"}));
        v["depends_on"] = json!(["e1"]);
        assert_eq!(code(&v), RejectionCode::InvalidEnvelope);
    }

    #[test]
    fn project_identity_is_enforced_or_deferred() {
        let v = base("decision.recorded", json!({"body": "b"}));
        let bytes = serde_json::to_vec(&v).unwrap();
        let limits = Limits::default();
        let wrong = validate_event(&bytes, "e1", Some("other"), &limits).unwrap_err();
        assert_eq!(wrong.code, RejectionCode::InvalidProject);
        assert!(wrong.code.is_permanent());
        let unknown = validate_event(&bytes, "e1", None, &limits).unwrap_err();
        assert_eq!(unknown.code, RejectionCode::ProjectIdentityUnresolved);
        assert!(!unknown.code.is_permanent());
    }

    #[test]
    fn an_unknown_type_is_classified_not_lost() {
        assert_eq!(
            code(&base("memory.exploded", json!({"body": "b"}))),
            RejectionCode::UnsupportedEventType
        );
    }

    #[test]
    fn credentials_are_detected_without_echoing_them() {
        let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let v = base(
            "decision.recorded",
            json!({"body": format!("use token {secret} here")}),
        );
        let err = check(&v).unwrap_err();
        assert_eq!(err.code, RejectionCode::CredentialDetected);
        assert!(!err.detail.contains(secret));

        let v = base("decision.recorded", json!({"body": "b", "api_key": "x"}));
        assert_eq!(code(&v), RejectionCode::CredentialDetected);
    }

    #[test]
    fn long_plain_names_are_not_credentials() {
        let v = base(
            "decision.recorded",
            json!({"body": "see `a_finished_plan_file_is_a_draft_and_a_fragment_is_not` and crates/ax-offline/src/validate.rs, commit 0123456789abcdef0123456789abcdef01234567"}),
        );
        assert!(check(&v).is_ok(), "{:?}", check(&v).err());
    }

    #[test]
    fn size_depth_and_breadth_are_bounded() {
        let limits = Limits {
            max_event_size_bytes: 64,
            ..Limits::default()
        };
        let v = base("decision.recorded", json!({"body": "b".repeat(100)}));
        let bytes = serde_json::to_vec(&v).unwrap();
        assert_eq!(
            validate_event(&bytes, "e1", Some("proj"), &limits)
                .unwrap_err()
                .code,
            RejectionCode::TooLarge
        );
        let mut deep = json!("x");
        for _ in 0..20 {
            deep = json!({ "n": deep });
        }
        let v = base("decision.recorded", json!({"body": "b", "extra": deep}));
        assert_eq!(code(&v), RejectionCode::InvalidPayload);
    }

    #[test]
    fn envelope_errors_do_not_quote_values() {
        let mut v = base("decision.recorded", json!({"body": "b"}));
        v["sequence"] = json!("hunter2-value");
        let err = check(&v).unwrap_err();
        assert_eq!(err.code, RejectionCode::InvalidEnvelope);
        assert!(!err.detail.contains("hunter2"));
    }

    #[test]
    fn created_at_must_be_a_plausible_time() {
        let mut v = base("decision.recorded", json!({"body": "b"}));
        v["created_at"] = json!("2026-12-03T11:48:00Z");
        assert!(check(&v).is_ok(), "{:?}", check(&v).err());
        for bad in [
            "yesterday",
            "1999-12-31T23:59:59Z",
            "0001-01-01T00:00:00Z",
            "9999-01-01T00:00:00Z",
        ] {
            v["created_at"] = json!(bad);
            assert_eq!(code(&v), RejectionCode::InvalidEnvelope, "{bad}");
        }
        // A writer whose clock runs an hour fast is accepted.
        let soon = (chrono::Utc::now() + chrono::Duration::hours(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        v["created_at"] = json!(soon);
        assert!(check(&v).is_ok(), "{:?}", check(&v).err());
        let late = (chrono::Utc::now() + chrono::Duration::days(3))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        v["created_at"] = json!(late);
        assert_eq!(code(&v), RejectionCode::InvalidEnvelope);
    }

    #[test]
    fn the_capture_time_is_kept_and_clamped_to_now() {
        let mut v = base("decision.recorded", json!({"body": "b"}));
        v["created_at"] = json!("2026-12-03T11:48:00Z");
        let event = check(&v).unwrap().event;
        let expected = parse_created_at("2026-12-03T11:48:00Z").unwrap();
        let day = 24 * 3600 * 1000;
        assert_eq!(capture_time_ms(&event, expected + day), Some(expected));
        assert_eq!(capture_time_ms(&event, expected - 5), Some(expected - 5));
        v.as_object_mut().unwrap().remove("created_at");
        let event = check(&v).unwrap().event;
        assert_eq!(capture_time_ms(&event, 1), None);
    }

    /// P04-R05-F07: a capture time is kept up to 30 days before the import;
    /// an older one is recorded at the start of that window, so an event
    /// cannot backdate a memory by years.
    #[test]
    fn the_capture_time_is_bounded_below_by_the_import_window() {
        let mut v = base("decision.recorded", json!({"body": "b"}));
        v["created_at"] = json!("2026-12-03T11:48:00Z");
        let event = check(&v).unwrap().event;
        let captured = parse_created_at("2026-12-03T11:48:00Z").unwrap();
        let day = 24 * 3600 * 1000;
        // Imported 29 days later: the real capture time is kept.
        assert_eq!(capture_time_ms(&event, captured + 29 * day), Some(captured));
        // Exactly at the edge of the window: kept.
        let edge = captured + MAX_CAPTURE_AGE_MS;
        assert_eq!(capture_time_ms(&event, edge), Some(captured));
        // Imported a year later: recorded 30 days before the import.
        let late = captured + 365 * day;
        assert_eq!(
            capture_time_ms(&event, late),
            Some(late - MAX_CAPTURE_AGE_MS)
        );
        // A forged time from 2001 is valid, but cannot date the memory back.
        v["created_at"] = json!("2001-01-01T00:00:00Z");
        let forged = check(&v).unwrap().event;
        let now = chrono::Utc::now().timestamp_millis();
        let kept = capture_time_ms(&forged, now).unwrap();
        assert_eq!(kept, now - MAX_CAPTURE_AGE_MS);
    }

    #[test]
    fn an_event_credential_is_named_by_its_path() {
        let v = base(
            "decision.recorded",
            json!({"body": "token ghp_abcdefghijklmnopqrstuvwxyz0123456789"}),
        );
        let event: Event = serde_json::from_value(v).unwrap();
        let found = find_event_credential(&event).unwrap();
        assert!(found.starts_with("$.payload.body"), "{found}");
        assert!(!found.contains("ghp_"));
        let clean: Event =
            serde_json::from_value(base("decision.recorded", json!({"body": "b"}))).unwrap();
        assert_eq!(find_event_credential(&clean), None);
    }
}
