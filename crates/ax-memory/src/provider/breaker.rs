//! A circuit breaker per provider id (P02.F).
//!
//! Local to this crate on purpose: slim builds without `ax-intelligence` must
//! compile. The semantics mirror `ax_intelligence::router::HealthBook`:
//!
//! - closed: calls go through; consecutive failures are counted.
//! - open: after `failures` consecutive failures no call is sent until the
//!   cool-down has passed. The cool-down doubles with every opening, starting
//!   at `cooldown_ms` and capped at [`MAX_COOLDOWN_MS`] (or `cooldown_ms` when
//!   that is larger).
//! - half-open: the cool-down passed; exactly one probe is admitted. A
//!   successful probe closes the breaker; a failed probe opens it again for
//!   twice as long. A probe that ends without a verdict (cancelled, or no
//!   concurrency permit) is released, so the next caller may probe.
//!
//! Time is passed in as `now_ms`, so tests drive it with a fake [`Clock`].

use std::collections::BTreeMap;
use std::sync::Mutex;

/// Upper bound of the exponential cool-down, unless `cooldown_ms` is larger.
pub const MAX_COOLDOWN_MS: u64 = 300_000;

/// Milliseconds since some fixed point. Injectable so tests control time.
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;
}

/// Wall-clock milliseconds since the Unix epoch.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    }
}

/// When the breaker opens and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BreakerSettings {
    /// Consecutive failures that open the breaker. At least 1.
    pub failures: u32,
    /// First cool-down in milliseconds. At least 1.
    pub cooldown_ms: u64,
}

impl Default for BreakerSettings {
    fn default() -> Self {
        Self {
            failures: 3,
            cooldown_ms: 1_000,
        }
    }
}

impl BreakerSettings {
    /// Cool-down for opening number `opened` (1-based): doubles each time,
    /// capped at [`MAX_COOLDOWN_MS`] or `cooldown_ms`, whichever is larger.
    pub fn cooldown_for(&self, opened: u32) -> u64 {
        let base = self.cooldown_ms.max(1);
        let cap = MAX_COOLDOWN_MS.max(base);
        let shift = opened.saturating_sub(1).min(32);
        base.saturating_mul(1u64 << shift).min(cap)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakerState {
    Closed,
    /// No call is sent.
    Open,
    /// The cool-down passed: one probe is allowed.
    HalfOpen,
}

#[derive(Debug, Clone, Default)]
struct Health {
    consecutive_failures: u32,
    opened: u32,
    /// 0 while closed.
    open_until_ms: i64,
    probing: bool,
}

/// Breaker state per provider id, for one executor.
#[derive(Debug, Default)]
pub struct BreakerBook {
    settings: BreakerSettings,
    health: Mutex<BTreeMap<String, Health>>,
}

impl BreakerBook {
    pub fn new(settings: BreakerSettings) -> Self {
        Self {
            settings,
            health: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn settings(&self) -> BreakerSettings {
        self.settings
    }

    fn map(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Health>> {
        self.health
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The state of `provider` at `now_ms`. A held probe reads as open.
    pub fn state(&self, provider: &str, now_ms: i64) -> BreakerState {
        match self.map().get(provider) {
            Some(health) if health.open_until_ms == 0 => BreakerState::Closed,
            Some(health) if health.open_until_ms > now_ms || health.probing => BreakerState::Open,
            Some(_) => BreakerState::HalfOpen,
            None => BreakerState::Closed,
        }
    }

    /// Call before sending. False when the breaker is open or another call
    /// already holds the half-open probe; true claims the probe when half-open.
    pub fn admit(&self, provider: &str, now_ms: i64) -> bool {
        let mut map = self.map();
        let Some(health) = map.get_mut(provider) else {
            return true;
        };
        if health.open_until_ms == 0 {
            return true;
        }
        if health.open_until_ms > now_ms || health.probing {
            return false;
        }
        health.probing = true;
        true
    }

    /// The provider answered: close the breaker and forget its failures.
    pub fn success(&self, provider: &str) {
        self.map().remove(provider);
    }

    /// The provider failed. `failures` in a row open the breaker; a failed
    /// probe opens it again for twice as long.
    pub fn failure(&self, provider: &str, now_ms: i64) {
        let settings = self.settings;
        let mut map = self.map();
        let health = map.entry(provider.to_string()).or_default();
        health.consecutive_failures = health.consecutive_failures.saturating_add(1);
        let probe_failed = health.probing;
        health.probing = false;
        if health.consecutive_failures >= settings.failures.max(1) || probe_failed {
            health.opened = health.opened.saturating_add(1);
            let cooldown = i64::try_from(settings.cooldown_for(health.opened)).unwrap_or(i64::MAX);
            health.open_until_ms = now_ms.saturating_add(cooldown);
        }
    }

    /// The call ended without a verdict (cancelled, or never sent). Nothing is
    /// counted; a held probe is given back.
    pub fn release(&self, provider: &str) {
        if let Some(health) = self.map().get_mut(provider) {
            health.probing = false;
        }
    }

    pub fn consecutive_failures(&self, provider: &str) -> u32 {
        self.map()
            .get(provider)
            .map_or(0, |health| health.consecutive_failures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};

    struct FakeClock(AtomicI64);

    impl FakeClock {
        fn advance(&self, ms: i64) {
            self.0.fetch_add(ms, Ordering::SeqCst);
        }
    }

    impl Clock for FakeClock {
        fn now_ms(&self) -> i64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn book() -> BreakerBook {
        BreakerBook::new(BreakerSettings {
            failures: 3,
            cooldown_ms: 100,
        })
    }

    #[test]
    fn closed_opens_after_consecutive_failures_then_half_opens_and_closes() {
        let clock = FakeClock(AtomicI64::new(1_000));
        let book = book();
        for _ in 0..2 {
            assert!(book.admit("p", clock.now_ms()));
            book.failure("p", clock.now_ms());
            assert_eq!(book.state("p", clock.now_ms()), BreakerState::Closed);
        }
        book.failure("p", clock.now_ms());
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Open);
        assert!(!book.admit("p", clock.now_ms()));

        clock.advance(99);
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Open);
        clock.advance(1);
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::HalfOpen);

        // Exactly one probe.
        assert!(book.admit("p", clock.now_ms()));
        assert!(!book.admit("p", clock.now_ms()));
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Open);

        book.success("p");
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Closed);
        assert_eq!(book.consecutive_failures("p"), 0);
    }

    #[test]
    fn failed_probe_reopens_with_doubled_capped_cooldown() {
        let clock = FakeClock(AtomicI64::new(0));
        let book = book();
        for _ in 0..3 {
            book.failure("p", clock.now_ms());
        }
        clock.advance(100);
        assert!(book.admit("p", clock.now_ms()));
        book.failure("p", clock.now_ms());
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Open);
        clock.advance(199);
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Open);
        clock.advance(1);
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::HalfOpen);

        let settings = book.settings();
        assert_eq!(settings.cooldown_for(1), 100);
        assert_eq!(settings.cooldown_for(2), 200);
        assert_eq!(settings.cooldown_for(40), MAX_COOLDOWN_MS);
    }

    #[test]
    fn released_probe_is_not_a_failure() {
        let clock = FakeClock(AtomicI64::new(0));
        let book = book();
        for _ in 0..3 {
            book.failure("p", clock.now_ms());
        }
        clock.advance(100);
        assert!(book.admit("p", clock.now_ms()));
        book.release("p");
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::HalfOpen);
        assert_eq!(book.consecutive_failures("p"), 3);
        assert!(book.admit("p", clock.now_ms()));
    }

    #[test]
    fn breakers_are_per_provider() {
        let book = book();
        for _ in 0..3 {
            book.failure("a", 0);
        }
        assert_eq!(book.state("a", 0), BreakerState::Open);
        assert_eq!(book.state("b", 0), BreakerState::Closed);
        assert!(book.admit("b", 0));
    }
}
