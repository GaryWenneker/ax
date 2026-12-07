//! Behaviour tests for the redactor that pin the cases mutation testing
//! (`cargo mutants --file crates/ax-utils/src/redact.rs`) found unpinned:
//! secrets that must go, and readable values that must stay. All secrets here
//! are fake.

use ax_utils::redact::{looks_like_secret, redact_json, redact_text, secret_key, KeyBlockLines};
use serde_json::json;

/// 40 mixed-case key characters: long enough to be a secret, not hex, so not
/// a commit id.
const LONG_KEY: &str = "Zx9Qw2Er5Ty8Ui1Op4As7Df0Gh3Jk6Lz9Xc2Vb5N";

#[test]
fn authorization_key_and_header_value_are_redacted() {
    assert!(secret_key("Authorization"));
    assert_eq!(
        redact_json(&json!({"authorization": "abc"})),
        json!({"authorization": "[redacted]"})
    );
    assert_eq!(
        redact_text("Authorization: Basic dXNlcjpwYXNz"),
        "Authorization: Basic [redacted]"
    );
}

#[test]
fn keys_ending_in_underscore_key_are_secret() {
    assert!(secret_key("private_key"));
    assert_eq!(
        redact_json(&json!({"private_key": "abc"})),
        json!({"private_key": "[redacted]"})
    );
    assert_eq!(redact_text("private_key: abc"), "private_key: [redacted]");
}

#[test]
fn apikey_without_separator_is_secret() {
    assert!(secret_key("apikey"));
    assert_eq!(
        redact_json(&json!({"apikey": "abc"})),
        json!({"apikey": "[redacted]"})
    );
    assert_eq!(redact_text("apikey: abc"), "apikey: [redacted]");
}

#[test]
fn credential_later_in_a_query_string_is_redacted() {
    assert!(looks_like_secret("?page=1&token=abc123"));
    assert!(looks_like_secret("?page=1&password=hunter2"));
    // Only the credential's value goes; the rest of the path stays readable.
    assert_eq!(
        redact_text("GET /cb?page=1&token=abc123"),
        "GET /cb?page=1&token=[redacted]"
    );
    assert_eq!(
        redact_text("GET /cb?page=1&password=hunter2"),
        "GET /cb?page=1&password=[redacted]"
    );
}

#[test]
fn sk_key_of_twenty_one_characters_is_redacted() {
    let key = "sk-Ab3dEf6hIj9kLm2nOp";
    assert_eq!(key.len(), 21);
    assert_eq!(redact_text(&format!("key {key}")), "key [redacted]");
}

#[test]
fn sk_word_of_twenty_characters_stays() {
    let word = "sk-dropdown-variant1";
    assert_eq!(word.len(), 20);
    assert_eq!(
        redact_text(&format!("class {word}")),
        format!("class {word}")
    );
}

#[test]
fn ordinary_twenty_character_word_stays() {
    let word = "configuration-loader";
    assert_eq!(word.len(), 20);
    assert_eq!(
        redact_text(&format!("module {word}")),
        format!("module {word}")
    );
}

#[test]
fn long_run_of_key_characters_is_redacted() {
    assert_eq!(LONG_KEY.len(), 40);
    assert_eq!(redact_text(&format!("key {LONG_KEY}")), "key [redacted]");
}

#[test]
fn long_run_with_underscore_is_redacted() {
    let key = "Zx9Qw2Er5Ty8Ui1Op4As_7Df0Gh3Jk6Lz9Xc2Vb5";
    assert_eq!(redact_text(&format!("key {key}")), "key [redacted]");
}

#[test]
fn long_file_path_stays() {
    let path = "crates/ax-orchestrator/src/store.rs";
    assert!(path.len() >= 32);
    assert_eq!(redact_text(&format!("edit {path}")), format!("edit {path}"));
}

#[test]
fn uuid_shaped_token_with_non_hex_letters_is_redacted() {
    // 8-4-4-4-12 like a UUID, but not hex: a secret, not an identifier.
    let key = "Zx9Qw2Er-y8Ui-Op4A-7Df0-Gh3Jk6Lz9Xc2";
    assert_eq!(redact_text(&format!("key {key}")), "key [redacted]");
}

#[test]
fn dotted_name_of_three_parts_is_not_a_jwt() {
    let name = "settings.orchestrator_store.redaction_policy";
    assert_eq!(redact_text(&format!("set {name}")), format!("set {name}"));
}

#[test]
fn jwt_with_dash_in_signature_is_redacted() {
    assert_eq!(
        redact_text("jwt eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.dozjgNryP4J3-jVmNHl0w5NX"),
        "jwt [redacted]"
    );
}

#[test]
fn counts_with_separators_after_a_marker_stay() {
    assert_eq!(redact_text("token: 1,200"), "token: 1,200");
    assert_eq!(redact_text("token: 12.5"), "token: 12.5");
}

#[test]
fn plain_key_value_pair_stays() {
    assert_eq!(redact_text("set mode=fast"), "set mode=fast");
}

#[test]
fn prose_about_a_private_key_stays() {
    let text = "never commit a PRIVATE KEY\nnext line\n";
    assert_eq!(redact_text(text), text);
}

#[test]
fn key_block_lines_redacts_only_the_block() {
    let mut lines = KeyBlockLines::default();
    let out: Vec<String> = [
        "start",
        "never commit a PRIVATE KEY",
        "-----BEGIN CERTIFICATE-----",
        "-----BEGIN RSA PRIVATE KEY-----",
        "MIIabc",
        "-----END RSA PRIVATE KEY-----",
        "after",
    ]
    .iter()
    .map(|line| lines.line(line))
    .collect();
    assert_eq!(
        out,
        [
            "start",
            "never commit a PRIVATE KEY",
            "-----BEGIN CERTIFICATE-----",
            "[redacted]",
            "[redacted]",
            "[redacted]",
            "after",
        ]
    );
}
