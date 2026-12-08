//! Retries a fallible operation with a growing backoff.

use crate::config;

/// Calls `op` until it succeeds or `config::retry_limit()` attempts fail.
pub fn with_retry<F>(mut op: F) -> Result<(), String>
where
    F: FnMut() -> Result<(), String>,
{
    let limit = config::retry_limit();
    let mut last = String::new();
    for attempt in 0..limit {
        match op() {
            Ok(()) => return Ok(()),
            Err(err) => {
                last = err;
                std::thread::sleep(std::time::Duration::from_millis(backoff_ms(attempt)));
            }
        }
    }
    Err(format!("gave up after {limit} attempts: {last}"))
}

/// 50 ms, doubling per attempt, capped at 800 ms.
fn backoff_ms(attempt: u32) -> u64 {
    (50u64 << attempt.min(4)).min(800)
}
