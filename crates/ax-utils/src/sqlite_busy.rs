//! How many SQLITE_BUSY errors this process met since it started (SPEC-11
//! U5). ax-db counts each busy attempt it retries; the orchestrator counts
//! each busy error its queries return. The health model reports the total.

use std::sync::atomic::{AtomicU64, Ordering};

static BUSY: AtomicU64 = AtomicU64::new(0);

/// True when an SQLite error message says the database was busy or locked
/// (code 5 and its extended codes).
pub fn is_busy_message(message: &str) -> bool {
    message.contains("database is locked")
        || message.contains("(code: 5)")
        || message.contains("(code: 261)")
        || message.contains("(code: 517)")
        || message.contains("SQLITE_BUSY")
}

/// Count `message` when it is a busy error; returns whether it was.
pub fn note(message: &str) -> bool {
    let busy = is_busy_message(message);
    if busy {
        BUSY.fetch_add(1, Ordering::Relaxed);
    }
    busy
}

/// The busy errors counted since this process started.
pub fn count() -> u64 {
    BUSY.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_busy_messages_are_counted() {
        let before = count();
        assert!(note(
            "error returned from database: (code: 5) database is locked"
        ));
        assert!(!note(
            "error returned from database: (code: 17) vtable constructor failed"
        ));
        assert!(!note("no such table: orch_runs"));
        assert_eq!(count(), before + 1);
    }
}
