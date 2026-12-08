//! Secret redaction for text that ax stores or logs: tool arguments and
//! previews in the verbose log, activity summaries, turn prompts and outcomes,
//! and everything the agent orchestrator stores about a run. Whitespace and
//! line breaks are kept, so Markdown keeps its shape.

use serde_json::Value;

pub const REDACTED: &str = "[redacted]";

/// A key whose value is a credential: `password`, `token`, `secret`,
/// `api_key`, `apikey`, `*_key`, `authorization`.
pub fn secret_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.contains("password")
        || lower.contains("passwd")
        || lower.contains("token")
        || lower.contains("secret")
        || lower.contains("api_key")
        || lower.contains("apikey")
        || lower.ends_with("_key")
        || lower == "authorization"
}

/// A single whitespace-free token that looks like a credential: an `sk-` key,
/// an AWS access key id, or a long run of key characters. UUIDs and hex
/// commit ids (40 or 64 hex digits) are identifiers, not secrets.
pub fn looks_like_secret(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    if lower.contains("password=") || lower.contains("token=") || lower.contains("api_key=") {
        return true;
    }
    if token.starts_with("sk-") && token.len() > 20 {
        return true;
    }
    if token.len() == 20
        && token.starts_with("AKIA")
        && token
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return true;
    }
    if token.len() >= 16
        && KNOWN_PREFIXES
            .iter()
            .any(|prefix| token.starts_with(prefix))
    {
        return true;
    }
    if is_jwt(token) {
        return true;
    }
    if is_uuid(token) || is_commit_id(token) {
        return false;
    }
    token.len() >= 32
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Prefixes of provider keys that are secrets even when they are short:
/// GitHub, GitLab, Slack, Google, Stripe, npm, PyPI, Hugging Face, Netlify.
const KNOWN_PREFIXES: [&str; 18] = [
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxs-",
    "AIza",
    "sk_live_",
    "rk_live_",
    "npm_",
    "pypi-",
    "hf_",
    "nfp_",
];

/// A JSON Web Token: three base64url parts, the first a JSON header (`eyJ`).
fn is_jwt(token: &str) -> bool {
    let parts: Vec<&str> = token.split('.').collect();
    token.starts_with("eyJ")
        && token.len() >= 30
        && parts.len() == 3
        && parts[..2].iter().all(|part| !part.is_empty())
        && parts.iter().all(|part| {
            part.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
}

/// `scheme://user:password@host…` with the password replaced, or None when the
/// token holds no credentials in a URL.
fn url_without_password(token: &str) -> Option<String> {
    let start = token.find("://")? + 3;
    let rest = &token[start..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let at = rest[..authority_end].rfind('@')?;
    let colon = rest[..at].find(':')?;
    let password_start = start + colon + 1;
    let password_end = start + at;
    if password_end <= password_start {
        return None;
    }
    Some(format!(
        "{}{REDACTED}{}",
        &token[..password_start],
        &token[password_end..]
    ))
}

/// Characters that separate a secret from the text around it in one token.
const SEPARATORS: &[char] = &[
    '"', '\'', '`', ',', ';', '(', ')', '[', ']', '{', '}', '<', '>', ':', '=',
];

/// What may close a value: a quote, a bracket, a comma or semicolon. Not `=`,
/// which ends base64 padding.
const CLOSERS: &[char] = &['"', '\'', '`', ',', ';', ')', ']', '}', '>'];

/// Quotes that may open a token: `"Authorization: Basic …"`.
const QUOTES: &[char] = &['"', '\'', '`'];

/// A URL or query string with the value of every credential parameter
/// replaced (`?page=1&client_secret=…`), or None when it holds none.
fn query_without_secrets(token: &str) -> Option<String> {
    let first = token.find(['?', '&'])?;
    let mut out = String::with_capacity(token.len());
    let mut changed = query_part(&token[..first], &mut out);
    let mut rest = &token[first..];
    while let Some(delimiter) = rest.chars().next() {
        out.push(delimiter);
        rest = &rest[delimiter.len_utf8()..];
        let end = rest.find(['?', '&']).unwrap_or(rest.len());
        changed |= query_part(&rest[..end], &mut out);
        rest = &rest[end..];
    }
    changed.then_some(out)
}

/// One `key=value` part of a query: the value of a credential key becomes
/// `[redacted]`, a fragment or closing quote after it stays. True when redacted.
fn query_part(part: &str, out: &mut String) -> bool {
    match part.split_once('=') {
        Some((key, value)) if secret_key(key) && !value.is_empty() && !plain_number(value) => {
            let value_end = value.find(['#', '"', '\'', '`']).unwrap_or(value.len());
            out.push_str(key);
            out.push('=');
            out.push_str(REDACTED);
            out.push_str(&value[value_end..]);
            true
        }
        _ => {
            out.push_str(part);
            false
        }
    }
}

/// `8-4-4-4-12` hex digits.
fn is_uuid(token: &str) -> bool {
    let groups: Vec<&str> = token.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(group, len)| group.len() == len && group.chars().all(|c| c.is_ascii_hexdigit()))
}

/// A lowercase SHA-1 or SHA-256 commit id, or a UUID without dashes (32 hex
/// digits, the form ax uses for run, event and workflow ids).
fn is_commit_id(token: &str) -> bool {
    matches!(token.len(), 32 | 40 | 64)
        && token
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// A word that announces a credential in the next word or after a colon:
/// `Authorization:`, `Bearer`, `password:`, `api-key:`, `token:`.
fn secret_marker(word: &str) -> bool {
    let lower = word.to_ascii_lowercase().replace('-', "_");
    lower == "bearer" || (secret_key(&lower) && !lower.ends_with("tokens"))
}

/// A value after a marker that is a count, not a credential (`token: 1200`).
fn plain_number(value: &str) -> bool {
    value
        .chars()
        .all(|c| c.is_ascii_digit() || c == ',' || c == '.')
}

/// Redact one token. Returns true when the token is a marker whose value is
/// the next token (`password:` or `Bearer`).
fn redact_token(token: &str, after_marker: bool, out: &mut String) -> bool {
    if after_marker {
        // `Authorization: Bearer <value>`: the scheme stays, its value goes.
        if matches!(token.to_ascii_lowercase().as_str(), "bearer" | "basic") {
            out.push_str(token);
            return true;
        }
        // The value goes; a closing quote or bracket after it stays.
        let value = token.trim_end_matches(CLOSERS);
        if value.is_empty() {
            out.push_str(token);
            return true;
        }
        if !plain_number(value) {
            out.push_str(REDACTED);
            out.push_str(&token[value.len()..]);
            return false;
        }
    }
    if let Some(clean) = query_without_secrets(token) {
        out.push_str(&clean);
        return false;
    }
    if let Some((key, value)) = token.split_once('=') {
        if !value.is_empty() && secret_key(key) {
            out.push_str(key);
            out.push('=');
            out.push_str(REDACTED);
            return false;
        }
    }
    if let Some((key, value)) = token.split_once(':') {
        // `"Authorization:` as written in a quoted curl header is a marker too.
        if secret_marker(key.trim_start_matches(QUOTES)) {
            if value.is_empty() {
                out.push_str(token);
                return true;
            }
            // `Authorization:Bearer <value>`: the scheme stays, the next word goes.
            if matches!(value.to_ascii_lowercase().as_str(), "bearer" | "basic") {
                out.push_str(token);
                return true;
            }
            if !plain_number(value) {
                out.push_str(key);
                out.push(':');
                out.push_str(REDACTED);
                return false;
            }
        }
    }
    if let Some(clean) = url_without_password(token) {
        out.push_str(&clean);
        return false;
    }
    if looks_like_secret(token) {
        out.push_str(REDACTED);
        return false;
    }
    // The same check on each piece between quotes, brackets, `:` and `=`:
    // `"ghp_…",` or `{"key":"ghp_…"}` still holds a secret.
    let mut pieces = token
        .split(SEPARATORS)
        .filter(|piece| looks_like_secret(piece));
    if pieces.next().is_some() {
        let mut piece = String::new();
        for c in token.chars() {
            if SEPARATORS.contains(&c) {
                out.push_str(if looks_like_secret(&piece) {
                    REDACTED
                } else {
                    &piece
                });
                piece.clear();
                out.push(c);
            } else {
                piece.push(c);
            }
        }
        out.push_str(if looks_like_secret(&piece) {
            REDACTED
        } else {
            &piece
        });
        return false;
    }
    out.push_str(token);
    token.eq_ignore_ascii_case("bearer")
}

/// Every line of a PEM private key block, its BEGIN and END lines included,
/// becomes `[redacted]`. Other lines stay as they are.
fn redact_key_blocks(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("PRIVATE KEY") {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut inside = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if body.contains("-----BEGIN") && body.contains("PRIVATE KEY") {
            inside = true;
        }
        if inside {
            out.push_str(REDACTED);
            out.push_str(&line[body.len()..]);
            if body.contains("-----END") {
                inside = false;
            }
        } else {
            out.push_str(line);
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Redacts a private key block that arrives one line at a time, as a
/// process's output does: each line from a `-----BEGIN … PRIVATE KEY-----`
/// line up to its `-----END` line is replaced. Keep one per stream.
#[derive(Debug, Default)]
pub struct KeyBlockLines {
    inside: bool,
}

impl KeyBlockLines {
    /// `line` as it may be stored: `[redacted]` inside a key block, else
    /// the line itself (other secrets are left to [`redact_text`]).
    pub fn line(&mut self, line: &str) -> String {
        if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
            self.inside = true;
        }
        if !self.inside {
            return line.to_string();
        }
        if line.contains("-----END") {
            self.inside = false;
        }
        REDACTED.to_string()
    }
}

/// Replace secrets in `text` with `[redacted]`. Every separator between
/// tokens (spaces, tabs, line breaks) is kept as it was.
pub fn redact_text(text: &str) -> String {
    let text = redact_key_blocks(text);
    let mut out = String::with_capacity(text.len());
    let mut rest: &str = &text;
    let mut after_marker = false;
    while !rest.is_empty() {
        let start = rest
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(rest.len());
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if end > 0 {
            after_marker = redact_token(&rest[..end], after_marker, &mut out);
        }
        rest = &rest[end..];
    }
    out
}

/// Redact a JSON value: a string under a secret key becomes `[redacted]`, and
/// every other string is passed through [`redact_text`]. Numbers and booleans
/// stay, so a `max_tokens` limit is still visible.
pub fn redact_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| {
                    let redacted = if secret_key(key) && item.is_string() {
                        Value::String(REDACTED.into())
                    } else {
                        redact_json(item)
                    };
                    (key.clone(), redacted)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(redact_json).collect()),
        Value::String(text) => Value::String(redact_text(text)),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn basic_credentials_in_a_quoted_curl_header_are_redacted() {
        let out = redact_text(
            r#"curl -H "Authorization: Basic dXNlcjpwYXNzd29yZA==" https://example.com"#,
        );
        assert!(!out.contains("dXNlcjpwYXNzd29yZA"), "{out}");
        assert!(
            out.contains(r#""Authorization: Basic [redacted]" https://example.com"#),
            "{out}"
        );
        let single = redact_text("curl -H 'Authorization: Bearer abc123def' x");
        assert_eq!(single, "curl -H 'Authorization: Bearer [redacted]' x");
    }

    #[test]
    fn every_credential_parameter_in_a_query_is_redacted() {
        assert_eq!(
            redact_text("https://example.com/cb?page=1&client_secret=abc123#top"),
            "https://example.com/cb?page=1&client_secret=[redacted]#top"
        );
        assert_eq!(
            redact_text("https://example.com/login?user=ann&passwd=abc123"),
            "https://example.com/login?user=ann&passwd=[redacted]"
        );
        assert_eq!(
            redact_text("password=abc123&next=home&access_token=xyz789"),
            "password=[redacted]&next=home&access_token=[redacted]"
        );
        // Counts and ordinary parameters stay readable.
        assert_eq!(
            redact_text("https://example.com/s?q=rust&page=2&max_tokens=100"),
            "https://example.com/s?q=rust&page=2&max_tokens=100"
        );
    }

    #[test]
    fn a_scheme_glued_to_the_colon_keeps_the_next_word_redacted() {
        assert_eq!(
            redact_text("Authorization:Bearer abc123def"),
            "Authorization:Bearer [redacted]"
        );
        assert_eq!(
            redact_text("authorization:basic dXNlcjpwYXNz"),
            "authorization:basic [redacted]"
        );
    }

    #[test]
    fn a_quote_after_a_marked_value_stays() {
        assert_eq!(
            redact_text(r#""X-Api-Key: abc123""#),
            r#""X-Api-Key: [redacted]""#
        );
    }

    #[test]
    fn text_keeps_its_line_breaks_and_loses_its_secrets() {
        let text = "# Plan\n\n- set TOKEN=abc123\n\tkey sk-abcdefghijklmnopqrstuvwxyz0123\n";
        assert_eq!(
            redact_text(text),
            "# Plan\n\n- set TOKEN=[redacted]\n\tkey [redacted]\n"
        );
        assert_eq!(redact_text("aws AKIAIOSFODNN7EXAMPLE"), "aws [redacted]");
        assert_eq!(
            redact_text("path crates/ax-usage/src/lib.rs"),
            "path crates/ax-usage/src/lib.rs"
        );
        assert_eq!(redact_text(""), "");
        assert_eq!(redact_text("  \n"), "  \n");
    }

    #[test]
    fn identifiers_stay_and_secrets_after_a_marker_go() {
        assert_eq!(
            redact_text("resumed session 3f2b9c1e-8d7a-4b6c-9e5f-1a2b3c4d5e6f"),
            "resumed session 3f2b9c1e-8d7a-4b6c-9e5f-1a2b3c4d5e6f"
        );
        assert_eq!(
            redact_text("run bfad9544aa7f452f82089d949edede6a"),
            "run bfad9544aa7f452f82089d949edede6a"
        );
        let sha = "0f0bd4da9c1e8d7a4b6c9e5f1a2b3c4d5e6f7a8b";
        assert_eq!(redact_text(&format!("at {sha}")), format!("at {sha}"));
        assert_eq!(
            redact_text("curl -H Authorization: Bearer sk_live_short"),
            "curl -H Authorization: Bearer [redacted]"
        );
        assert_eq!(redact_text("password: hunter2"), "password: [redacted]");
        assert_eq!(redact_text("password:hunter2"), "password:[redacted]");
        assert_eq!(redact_text("api-key: abc"), "api-key: [redacted]");
        assert_eq!(redact_text("bearer abc123"), "bearer [redacted]");
        assert_eq!(redact_text("tokens: 1200 used"), "tokens: 1200 used");
        assert_eq!(redact_text("token: 1200"), "token: 1200");
        assert_eq!(redact_text("note: fine"), "note: fine");
        assert_eq!(
            redact_text("https://example.com/a"),
            "https://example.com/a"
        );
    }

    #[test]
    fn provider_keys_tokens_urls_and_key_blocks_go() {
        assert_eq!(
            redact_text(concat!("use glpat", "-xY7zQ2wV9uT4sR1pN6mK")),
            "use [redacted]"
        );
        assert_eq!(
            redact_text("jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.dozjgNryP4J3jVmNHl0w5N_X"),
            "jwt [redacted]"
        );
        assert_eq!(
            redact_text("git clone https://deploy:Sup3rS3cretPw@example.com/r.git"),
            "git clone https://deploy:[redacted]@example.com/r.git"
        );
        assert_eq!(
            redact_text("{\"key\":\"ghp_R8xKq2mZ7vLp4Ns9Tc3Wd6Yb1Hf5Jg0Ae2Q\"}"),
            "{\"key\":\"[redacted]\"}"
        );
        assert_eq!(
            redact_text(
                "a\n-----BEGIN RSA PRIVATE KEY-----\nMIIabc\n-----END RSA PRIVATE KEY-----\nb"
            ),
            "a\n[redacted]\n[redacted]\n[redacted]\nb"
        );
        // Identifiers and plain URLs stay.
        assert_eq!(
            redact_text("see https://example.com/a@b and v1.2.3 x.y.z"),
            "see https://example.com/a@b and v1.2.3 x.y.z"
        );
        assert_eq!(redact_text("user@example.com"), "user@example.com");
    }

    #[test]
    fn json_redacts_secret_keys_and_strings() {
        let value = json!({
            "api_key": "k",
            "nested": {"password": "p", "list": ["secret=s3", "fine"]},
            "max_tokens": 2
        });
        assert_eq!(
            redact_json(&value),
            json!({
                "api_key": "[redacted]",
                "nested": {"password": "[redacted]", "list": ["secret=[redacted]", "fine"]},
                "max_tokens": 2
            })
        );
    }
}
