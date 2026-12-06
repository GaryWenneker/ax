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
//! Every admitted call holds an [`Admission`] and reports through it. The
//! admission is an RAII guard: dropping it without a verdict (for example
//! because the caller dropped the future that was running the call) releases
//! a held probe, so a lost probe can never leave the breaker open for good
//! (finding P02-R05-F01).
//!
//! Each provider's breaker carries a generation that changes whenever the
//! breaker opens, a probe is claimed or a probe closes it. An admission
//! records the generation it was given. A verdict from an older generation,
//! or from an ordinary (non-probe) call while the breaker is open, is
//! ignored: calls admitted before the breaker opened can neither extend the
//! cool-down again nor close an open breaker without a probe (finding
//! P02-R05-F03).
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
    /// Changes on every opening, probe claim and probe close.
    generation: u64,
}

/// One admitted call. Report its verdict with [`Admission::success`],
/// [`Admission::failure`] or [`Admission::release`]; dropping it without one
/// releases it, so a held half-open probe is always given back.
#[must_use = "an admission must report its verdict; dropping it releases the call"]
#[derive(Debug)]
pub struct Admission<'a> {
    book: &'a BreakerBook,
    provider: String,
    generation: u64,
    probe: bool,
    settled: bool,
}

impl Admission<'_> {
    /// Whether this call holds the half-open probe.
    pub fn is_probe(&self) -> bool {
        self.probe
    }

    /// The breaker generation this call was admitted in.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The provider answered. A probe closes the breaker; an ordinary call
    /// resets the failure count while the breaker is still closed in the
    /// generation it was admitted in.
    pub fn success(mut self) {
        self.settled = true;
        self.book
            .record_success(&self.provider, self.generation, self.probe);
    }

    /// The provider failed. Counts toward opening, or reopens the breaker for
    /// twice as long after a failed probe. Ignored when the call is from an
    /// older generation or the breaker is open and this is not the probe.
    pub fn failure(mut self, now_ms: i64) {
        self.settled = true;
        self.book
            .record_failure(&self.provider, self.generation, self.probe, now_ms);
    }

    /// The call ended without a verdict (cancelled, or never sent). Nothing is
    /// counted; a held probe is given back.
    pub fn release(mut self) {
        self.settled = true;
        self.book
            .record_release(&self.provider, self.generation, self.probe);
    }
}

impl Drop for Admission<'_> {
    fn drop(&mut self) {
        if !self.settled {
            self.settled = true;
            self.book
                .record_release(&self.provider, self.generation, self.probe);
        }
    }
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

    /// Call before sending. `None` when the breaker is open or another call
    /// already holds the half-open probe. Otherwise the call's admission,
    /// which claims the probe when the breaker is half-open.
    pub fn admit(&self, provider: &str, now_ms: i64) -> Option<Admission<'_>> {
        let (generation, probe) = {
            let mut map = self.map();
            match map.get_mut(provider) {
                None => (0, false),
                Some(health) if health.open_until_ms == 0 => (health.generation, false),
                Some(health) if health.open_until_ms > now_ms || health.probing => return None,
                Some(health) => {
                    health.probing = true;
                    health.generation = health.generation.wrapping_add(1);
                    (health.generation, true)
                }
            }
        };
        Some(Admission {
            book: self,
            provider: provider.to_string(),
            generation,
            probe,
            settled: false,
        })
    }

    fn record_success(&self, provider: &str, generation: u64, probe: bool) {
        let mut map = self.map();
        let Some(health) = map.get_mut(provider) else {
            // Never failed: closed, nothing to reset.
            return;
        };
        if health.generation != generation {
            return;
        }
        if probe {
            if !health.probing {
                return;
            }
            // Close the breaker and forget its failures.
            *health = Health {
                generation: health.generation.wrapping_add(1),
                ..Health::default()
            };
        } else if health.open_until_ms == 0 {
            health.consecutive_failures = 0;
        }
    }

    fn record_failure(&self, provider: &str, generation: u64, probe: bool, now_ms: i64) {
        let settings = self.settings;
        let mut map = self.map();
        let health = map.entry(provider.to_string()).or_default();
        if health.generation != generation {
            return;
        }
        if probe {
            if !health.probing {
                return;
            }
            health.probing = false;
        } else if health.open_until_ms != 0 {
            // Open: only the probe's verdict counts.
            return;
        }
        health.consecutive_failures = health.consecutive_failures.saturating_add(1);
        if probe || health.consecutive_failures >= settings.failures.max(1) {
            health.opened = health.opened.saturating_add(1);
            let cooldown = i64::try_from(settings.cooldown_for(health.opened)).unwrap_or(i64::MAX);
            health.open_until_ms = now_ms.saturating_add(cooldown);
            health.generation = health.generation.wrapping_add(1);
        }
    }

    fn record_release(&self, provider: &str, generation: u64, probe: bool) {
        if !probe {
            return;
        }
        if let Some(health) = self.map().get_mut(provider) {
            if health.generation == generation {
                health.probing = false;
            }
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

    /// One admitted call to `provider` that fails at `now_ms`.
    fn fail(book: &BreakerBook, provider: &str, now_ms: i64) {
        book.admit(provider, now_ms)
            .expect("admitted while closed")
            .failure(now_ms);
    }

    #[test]
    fn closed_opens_after_consecutive_failures_then_half_opens_and_closes() {
        let clock = FakeClock(AtomicI64::new(1_000));
        let book = book();
        for _ in 0..2 {
            fail(&book, "p", clock.now_ms());
            assert_eq!(book.state("p", clock.now_ms()), BreakerState::Closed);
        }
        fail(&book, "p", clock.now_ms());
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Open);
        assert!(book.admit("p", clock.now_ms()).is_none());

        clock.advance(99);
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Open);
        clock.advance(1);
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::HalfOpen);

        // Exactly one probe.
        let probe = book.admit("p", clock.now_ms()).unwrap();
        assert!(probe.is_probe());
        assert!(book.admit("p", clock.now_ms()).is_none());
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Open);

        probe.success();
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::Closed);
        assert_eq!(book.consecutive_failures("p"), 0);
        assert!(!book.admit("p", clock.now_ms()).unwrap().is_probe());
    }

    #[test]
    fn success_while_closed_resets_the_count() {
        let book = book();
        fail(&book, "p", 0);
        fail(&book, "p", 0);
        assert_eq!(book.consecutive_failures("p"), 2);
        book.admit("p", 0).unwrap().success();
        assert_eq!(book.consecutive_failures("p"), 0);
        assert_eq!(book.state("p", 0), BreakerState::Closed);
    }

    #[test]
    fn failed_probe_reopens_with_doubled_capped_cooldown() {
        let clock = FakeClock(AtomicI64::new(0));
        let book = book();
        for _ in 0..3 {
            fail(&book, "p", clock.now_ms());
        }
        clock.advance(100);
        let probe = book.admit("p", clock.now_ms()).unwrap();
        assert!(probe.is_probe());
        probe.failure(clock.now_ms());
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
            fail(&book, "p", clock.now_ms());
        }
        clock.advance(100);
        book.admit("p", clock.now_ms()).unwrap().release();
        assert_eq!(book.state("p", clock.now_ms()), BreakerState::HalfOpen);
        assert_eq!(book.consecutive_failures("p"), 3);
        assert!(book.admit("p", clock.now_ms()).unwrap().is_probe());
    }

    /// P02-R05-F01: a probe whose admission is dropped without a verdict is
    /// given back, so the breaker does not stay open.
    #[test]
    fn dropped_probe_is_released() {
        let book = book();
        for _ in 0..3 {
            fail(&book, "p", 0);
        }
        {
            let probe = book.admit("p", 100).unwrap();
            assert!(probe.is_probe());
            assert_eq!(book.state("p", 100), BreakerState::Open);
        }
        assert_eq!(book.state("p", 100), BreakerState::HalfOpen);
        assert_eq!(book.consecutive_failures("p"), 3);
        assert!(book.admit("p", 100).unwrap().is_probe());
    }

    /// P02-R05-F03: failures of calls admitted before the breaker opened do
    /// not extend the cool-down or add to the count.
    #[test]
    fn stale_failures_do_not_extend_the_cooldown() {
        let book = BreakerBook::new(BreakerSettings {
            failures: 1,
            cooldown_ms: 100,
        });
        let first = book.admit("p", 0).unwrap();
        let second = book.admit("p", 0).unwrap();
        let third = book.admit("p", 0).unwrap();
        first.failure(0);
        assert_eq!(book.state("p", 0), BreakerState::Open);
        second.failure(50);
        third.failure(90);
        assert_eq!(book.consecutive_failures("p"), 1);
        assert_eq!(book.state("p", 99), BreakerState::Open);
        assert_eq!(book.state("p", 100), BreakerState::HalfOpen);
    }

    /// P02-R05-F03: a success of a call admitted before the breaker opened
    /// neither closes the open breaker nor settles a later probe.
    #[test]
    fn stale_success_does_not_close_an_open_breaker() {
        let book = BreakerBook::new(BreakerSettings {
            failures: 1,
            cooldown_ms: 100,
        });
        let first = book.admit("p", 0).unwrap();
        let second = book.admit("p", 0).unwrap();
        let third = book.admit("p", 0).unwrap();
        first.failure(0);
        second.success();
        assert_eq!(book.state("p", 50), BreakerState::Open);
        assert_eq!(book.consecutive_failures("p"), 1);

        let probe = book.admit("p", 100).unwrap();
        assert!(probe.is_probe());
        third.success();
        // Still held by the probe, not closed by the stale success.
        assert_eq!(book.state("p", 100), BreakerState::Open);
        assert!(book.admit("p", 100).is_none());
        probe.success();
        assert_eq!(book.state("p", 100), BreakerState::Closed);
    }

    #[test]
    fn breakers_are_per_provider() {
        let book = book();
        for _ in 0..3 {
            fail(&book, "a", 0);
        }
        assert_eq!(book.state("a", 0), BreakerState::Open);
        assert_eq!(book.state("b", 0), BreakerState::Closed);
        assert!(book.admit("b", 0).is_some());
    }
}
