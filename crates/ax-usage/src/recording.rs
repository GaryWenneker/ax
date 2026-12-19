//! The switch that keeps a run out of ax's own logs: `AX_NO_RECORD=1`.
//!
//! A validation round calls ax hundreds of times in a real project. With the
//! switch on, those calls leave no call-log row, no activity event and no
//! session-index row, and a session that already exists is not touched (its
//! status and last-update time stay). What a command is asked to store (a
//! memory, a turn, a new session) is still stored.

/// Whether `AX_NO_RECORD` is on for this process (`1`, `true`, `yes`, `on`).
pub fn no_record() -> bool {
    is_on(std::env::var("AX_NO_RECORD").ok().as_deref())
}

fn is_on(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::is_on;

    #[test]
    fn only_a_clear_yes_switches_recording_off() {
        for on in ["1", "true", "YES", " on "] {
            assert!(is_on(Some(on)), "{on}");
        }
        for off in [None, Some(""), Some("0"), Some("false"), Some("off")] {
            assert!(!is_on(off), "{off:?}");
        }
    }
}
