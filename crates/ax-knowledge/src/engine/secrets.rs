//! Secret filter (decision 8, P06.F). A statement is scanned with two
//! existing detectors before anything is stored:
//!
//! 1. the ax-offline credential detector
//!    ([`ax_offline::validate::find_credential`]), which ignores plain
//!    snake_case and kebab-case words → [`QuarantineReason::CredentialDetected`];
//! 2. the redaction patterns of [`ax_utils::redact::redact_text`] (provider
//!    key prefixes, AWS ids, JWTs, `password=`/`token:` markers, `Bearer`
//!    values, URL passwords, PEM private key blocks)
//!    → [`QuarantineReason::SecretPattern`]. A statement is a hit when
//!    redaction would change it.
//!
//! Plain identifiers (32 or more lowercase letters joined by at least two
//! `_` or `-`, such as a long test name) are masked before step 2, the same
//! exemption the credential detector makes; otherwise every long function
//! name in a code relationship would be quarantined.
//!
//! A hit puts the record in quarantine: the store keeps the id, the lineage
//! and the reason, never the text. The filter fails closed: a marker word
//! such as `password:` followed by ordinary text is still a hit.

use serde_json::Value;

use crate::model::QuarantineReason;

/// Why `statement` must not be stored, if it holds a secret.
pub fn scan(statement: &str) -> Option<QuarantineReason> {
    if ax_offline::validate::find_credential(&Value::String(statement.to_string())).is_some() {
        return Some(QuarantineReason::CredentialDetected);
    }
    let masked = mask_plain_identifiers(statement);
    if ax_utils::redact::redact_text(&masked) != masked {
        return Some(QuarantineReason::SecretPattern);
    }
    None
}

/// `statement` with every plain identifier replaced by `identifier`.
fn mask_plain_identifiers(statement: &str) -> String {
    let mut out = String::with_capacity(statement.len());
    let mut piece = String::new();
    for c in statement.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            piece.push(c);
        } else {
            flush(&mut piece, &mut out);
            out.push(c);
        }
    }
    flush(&mut piece, &mut out);
    out
}

fn flush(piece: &mut String, out: &mut String) {
    if is_plain_identifier(piece) {
        out.push_str("identifier");
    } else {
        out.push_str(piece);
    }
    piece.clear();
}

/// 32 or more characters, lowercase ASCII letters, `_` and `-` only, with
/// at least two separators: a name, not a key (keys carry digits or
/// capitals).
fn is_plain_identifier(piece: &str) -> bool {
    piece.len() >= 32
        && piece
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '_' || c == '-')
        && piece.chars().filter(|c| matches!(c, '_' | '-')).count() >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_keys_are_detected() {
        let key = format!("ghp_{}", "A1b2".repeat(9));
        let statement = format!("The staging deploy key is {key} for now");
        assert!(scan(&statement).is_some());
    }

    #[test]
    fn credential_markers_are_detected() {
        assert!(scan("Connect with password=Hunter22 on the test box").is_some());
        assert!(scan("Use postgres://app:Sup3rS3cret@db.internal/app for staging").is_some());
    }

    #[test]
    fn ordinary_statements_pass() {
        assert_eq!(
            scan("Use runtime sqlx queries, not compile-time macros"),
            None
        );
        assert_eq!(
            scan("store_tests_check_that_dry_runs_write_nothing calls open_at"),
            None
        );
        assert_eq!(
            scan("Commit 0123456789abcdef0123456789abcdef01234567 fixed it"),
            None
        );
    }

    #[test]
    fn masking_keeps_keys_with_digits() {
        assert!(is_plain_identifier(
            "a_very_long_plain_rust_test_function_name"
        ));
        assert!(!is_plain_identifier(
            "a_very_long_plain_rust_test_function_name_1"
        ));
        assert!(!is_plain_identifier(
            "averylongwordwithoutanyseparatorsatallxx"
        ));
    }
}
