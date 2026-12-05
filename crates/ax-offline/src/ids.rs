//! Identifier rules shared by events, file names and references.
//!
//! An identifier is 1 to 128 characters from `[A-Za-z0-9._:-]`, does not start
//! with `.` and contains no `..`. That keeps every id usable as a file name on
//! Windows, macOS and Linux and makes path traversal impossible. An event id
//! additionally contains no `:` because Windows forbids it in file names.

/// Prefix of an identifier the writer invented because no authoritative ax id
/// was available. Import maps it to a canonical id and keeps the original.
pub const PROVISIONAL_PREFIX: &str = "offline:";

/// Longest identifier accepted.
pub const MAX_ID_LEN: usize = 128;

/// True when `id` follows the identifier rules.
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && !id.starts_with('.')
        && !id.contains("..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// True when `id` is a valid identifier that is also safe as an event file
/// stem on every platform.
pub fn is_valid_event_id(id: &str) -> bool {
    is_valid_id(id) && !id.contains(':') && !is_reserved_windows_name(id)
}

/// True for an identifier the writer invented (`offline:` prefix).
pub fn is_provisional(id: &str) -> bool {
    id.starts_with(PROVISIONAL_PREFIX) && id.len() > PROVISIONAL_PREFIX.len()
}

/// A new event id: a lowercase hyphenated UUID v4.
pub fn new_event_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// A new provisional id, for a session, turn or stream that has no ax id yet.
pub fn new_provisional_id() -> String {
    format!("{PROVISIONAL_PREFIX}{}", uuid::Uuid::new_v4())
}

fn is_reserved_windows_name(id: &str) -> bool {
    let stem = id.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_and_separators_are_not_ids() {
        for bad in [
            "", "..", "../x", "a/b", "a\\b", ".hidden", "a..b", "a b", "ä",
        ] {
            assert!(!is_valid_id(bad), "{bad:?} must be rejected");
        }
        assert!(!is_valid_id(&"a".repeat(MAX_ID_LEN + 1)));
    }

    #[test]
    fn uuids_and_ax_ids_are_ids() {
        assert!(is_valid_event_id(&new_event_id()));
        assert!(is_valid_id("axs_3f59fbb525654661"));
        assert!(is_valid_id("AX-SPEC-RESILIENT-MEMORY"));
        assert!(is_valid_id("A.4"));
    }

    #[test]
    fn event_ids_avoid_windows_file_name_traps() {
        assert!(!is_valid_event_id("offline:abc"));
        assert!(!is_valid_event_id("CON"));
        assert!(!is_valid_event_id("com1"));
        assert!(!is_valid_event_id("nul.json"));
        assert!(is_valid_event_id("console"));
    }

    #[test]
    fn provisional_ids_are_recognised() {
        let id = new_provisional_id();
        assert!(is_provisional(&id));
        assert!(is_valid_id(&id));
        assert!(!is_provisional("offline:"));
        assert!(!is_provisional("axs_1"));
    }
}
