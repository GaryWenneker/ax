//! Plan 07 of docs/specs/ax-intelligence: estimate, reserve, reconcile.

use std::sync::Arc;

use ax_intelligence::budget::{
    self, day_and_month, BudgetLimit, Ledger, Period, Price, ReserveRequest, SIMULATED_CYCLES,
    SIMULATED_PERCENT,
};
use ax_intelligence::config::{BudgetConfig, IntelligenceConfig};
use ax_intelligence::storage::{self, Scope};
use ax_intelligence::IntelligenceError;
use sqlx::SqlitePool;

/// 2026-11-29 12:00:00 UTC.
const NOON: i64 = 1_795_953_600_000;
const DAY_MS: i64 = 86_400_000;

fn eur() -> BudgetConfig {
    IntelligenceConfig::default().budget
}

fn usd() -> BudgetConfig {
    BudgetConfig {
        currency: "USD".into(),
        ..eur()
    }
}

fn price(input: f64, output: f64, currency: &str) -> Price {
    Price {
        input,
        output,
        currency: currency.into(),
        version: "2026-11-29".into(),
    }
}

async fn user_db(dir: &tempfile::TempDir) -> SqlitePool {
    let pool = storage::open_user(&dir.path().join("intelligence.db"))
        .await
        .unwrap();
    storage::migrate(&pool, Scope::User).await.unwrap();
    pool
}

fn limit(scope: &str, id: &str, period: Period, micros: i64, hard: bool) -> BudgetLimit {
    BudgetLimit {
        scope: scope.into(),
        scope_id: id.into(),
        period,
        limit_micros: micros,
        currency: "EUR".into(),
        hard,
    }
}

fn request(id: &str, micros: i64, now_ms: i64) -> ReserveRequest {
    ReserveRequest {
        request_id: id.into(),
        project_id: "proj-a".into(),
        capability: "context".into(),
        provider_id: "primary".into(),
        model_id: "model-x".into(),
        micros,
        currency: "EUR".into(),
        pricing_version: "2026-11-29".into(),
        max_task_micros: None,
        now_ms,
    }
}

async fn committed(ledger: &Ledger<'_>, scope: &str, now_ms: i64) -> i64 {
    ledger
        .status(now_ms)
        .await
        .unwrap()
        .iter()
        .find(|s| s.limit.scope == scope)
        .unwrap()
        .committed_micros
}

// ---- G1, G5, G6: the estimate -------------------------------------------------

#[test]
fn g1_the_estimate_is_all_input_plus_output_at_its_cap() {
    // 1,000 in at 2.00 and 500 out at 8.00 per million: 0.002 + 0.004 = 0.006.
    assert_eq!(
        budget::estimate(1_000, 500, Some(&price(2.0, 8.0, "USD")), &usd()).unwrap(),
        6_000
    );
    assert_eq!(
        budget::estimate(0, 0, Some(&price(2.0, 8.0, "USD")), &usd()).unwrap(),
        0
    );
    // A fraction of a micro rounds up, never down.
    assert_eq!(
        budget::estimate(1, 0, Some(&price(0.1, 0.0, "USD")), &usd()).unwrap(),
        1
    );
    // A known price of zero (a local model) is zero.
    assert_eq!(
        budget::estimate(5_000, 5_000, Some(&price(0.0, 0.0, "USD")), &usd()).unwrap(),
        0
    );
    assert_eq!(
        budget::actual(1_000, 100, Some(&price(2.0, 8.0, "USD")), &usd()).unwrap(),
        2_800
    );
}

#[test]
fn g5_a_model_without_a_price_is_refused_or_uses_the_configured_price_never_zero() {
    assert_eq!(
        budget::estimate(1_000, 500, None, &usd()).unwrap_err(),
        IntelligenceError::PriceUnknown
    );
    assert_eq!(IntelligenceError::PriceUnknown.code(), "price_unknown");
    let conservative = BudgetConfig {
        unknown_price: Some(30.0),
        ..usd()
    };
    // (1,000 + 500) tokens at 30.00 per million = 0.045.
    assert_eq!(
        budget::estimate(1_000, 500, None, &conservative).unwrap(),
        45_000
    );
    assert!(budget::estimate(1, 0, None, &conservative).unwrap() > 0);
}

#[test]
fn g6_a_price_in_another_currency_needs_the_configured_rate() {
    let dollars = price(2.0, 8.0, "USD");
    assert_eq!(
        budget::estimate(1_000, 500, Some(&dollars), &eur()).unwrap_err(),
        IntelligenceError::CurrencyRateMissing
    );
    assert_eq!(
        IntelligenceError::CurrencyRateMissing.code(),
        "currency_rate_missing"
    );
    let with_rate = BudgetConfig {
        usd_per_eur: Some(1.25),
        ..eur()
    };
    // 0.006 USD / 1.25 = 0.0048 EUR.
    assert_eq!(
        budget::estimate(1_000, 500, Some(&dollars), &with_rate).unwrap(),
        4_800
    );
    let usd_budget = BudgetConfig {
        usd_per_eur: Some(1.25),
        ..usd()
    };
    // 0.006 EUR * 1.25 = 0.0075 USD.
    assert_eq!(
        budget::estimate(1_000, 500, Some(&price(2.0, 8.0, "EUR")), &usd_budget).unwrap(),
        7_500
    );
    assert_eq!(
        budget::estimate(1_000, 500, Some(&price(2.0, 8.0, "EUR")), &eur()).unwrap(),
        6_000
    );
    assert_eq!(
        budget::estimate(1, 1, Some(&price(2.0, 8.0, "GBP")), &with_rate).unwrap_err(),
        IntelligenceError::CurrencyRateMissing
    );
    assert_eq!(
        eur().monthly_limit,
        10.0,
        "the default monthly budget is EUR 10"
    );
    assert_eq!(eur().currency, "EUR");
}

#[test]
fn the_calendar_day_and_month_are_utc() {
    assert_eq!(
        day_and_month(NOON),
        ("2026-11-29".to_string(), "2026-11".to_string())
    );
    assert_eq!(day_and_month(0).0, "1970-01-01");
    assert_eq!(day_and_month(951_782_400_000).0, "2000-02-29");
    assert_eq!(day_and_month(NOON + 12 * 3_600_000 - 1).0, "2026-11-29");
    assert_eq!(day_and_month(NOON + 12 * 3_600_000).0, "2026-11-30");
    assert_eq!(
        day_and_month(NOON + 2 * DAY_MS),
        ("2026-12-01".to_string(), "2026-12".to_string())
    );
    assert_eq!(day_and_month(1_798_761_599_999).0, "2026-12-31");
    assert_eq!(
        day_and_month(1_798_761_600_000),
        ("2027-01-01".to_string(), "2027-01".to_string())
    );
}

// ---- G1: every budget that applies ----------------------------------------------

#[tokio::test]
async fn g1_each_scope_and_period_blocks_on_its_own() {
    for (scope, id, period) in [
        ("user", "*", Period::Month),
        ("user", "*", Period::Day),
        ("project", "proj-a", Period::Month),
        ("provider", "primary", Period::Day),
        ("model", "model-x", Period::Month),
        ("capability", "context", Period::Day),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let pool = user_db(&dir).await;
        let ledger = Ledger::new(&pool);
        ledger
            .set_limit(&limit(scope, id, period, 1_000, true))
            .await
            .unwrap();
        // A budget for something else never applies.
        ledger
            .set_limit(&limit("project", "proj-other", Period::Month, 1, true))
            .await
            .unwrap();
        assert_eq!(
            ledger.reserve(&request("r1", 600, NOON)).await.unwrap(),
            vec![],
            "{scope}"
        );
        assert_eq!(
            ledger.reserve(&request("r2", 400, NOON)).await.unwrap(),
            vec![],
            "exactly at the limit fits"
        );
        assert_eq!(
            ledger.reserve(&request("r3", 1, NOON)).await.unwrap_err(),
            IntelligenceError::BudgetExceeded,
            "{scope}"
        );
        assert_eq!(committed(&ledger, scope, NOON).await, 1_000);
        assert_eq!(
            ledger.export(0, i64::MAX).await.unwrap().len(),
            2,
            "a refused request leaves no row"
        );
    }
}

#[tokio::test]
async fn g1_a_day_budget_starts_again_the_next_day_and_the_month_budget_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let pool = user_db(&dir).await;
    let ledger = Ledger::new(&pool);
    ledger
        .set_limit(&limit("user", "*", Period::Day, 1_000, true))
        .await
        .unwrap();
    ledger
        .set_limit(&limit("project", "proj-a", Period::Month, 1_500, true))
        .await
        .unwrap();
    ledger
        .reserve(&request("r1", 1_000, NOON - DAY_MS))
        .await
        .unwrap();
    assert_eq!(
        ledger
            .reserve(&request("r2", 1, NOON - DAY_MS))
            .await
            .unwrap_err(),
        IntelligenceError::BudgetExceeded
    );
    ledger.reserve(&request("r3", 500, NOON)).await.unwrap();
    assert_eq!(
        ledger.reserve(&request("r4", 1, NOON)).await.unwrap_err(),
        IntelligenceError::BudgetExceeded,
        "month"
    );
    // December: both periods are new.
    ledger
        .reserve(&request("r5", 1_000, NOON + 2 * DAY_MS))
        .await
        .unwrap();
}

#[tokio::test]
async fn g1_a_task_cap_and_a_currency_mismatch_refuse_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let pool = user_db(&dir).await;
    let ledger = Ledger::new(&pool);
    ledger
        .set_limit(&limit("user", "*", Period::Month, 10_000_000, true))
        .await
        .unwrap();
    let mut capped = request("r1", 501, NOON);
    capped.max_task_micros = Some(500);
    assert_eq!(
        ledger.reserve(&capped).await.unwrap_err(),
        IntelligenceError::BudgetExceeded
    );
    capped.micros = 500;
    ledger.reserve(&capped).await.unwrap();
    let mut dollars = request("r2", 1, NOON);
    dollars.currency = "USD".into();
    assert_eq!(
        ledger.reserve(&dollars).await.unwrap_err(),
        IntelligenceError::CurrencyRateMissing
    );
    assert_eq!(
        ledger.reserve(&request("r3", -1, NOON)).await.unwrap_err(),
        IntelligenceError::BudgetExceeded
    );
    // The same request id cannot be reserved twice.
    assert_eq!(ledger.reserve(&capped).await.unwrap_err().code(), "storage");
    assert_eq!(ledger.export(0, i64::MAX).await.unwrap().len(), 1);
    for bad in [
        limit("galaxy", "x", Period::Day, 1, true),
        limit("user", "", Period::Day, 1, true),
        limit("user", "*", Period::Day, -1, true),
    ] {
        assert_eq!(
            ledger.set_limit(&bad).await.unwrap_err().code(),
            "config_invalid"
        );
    }
}

// ---- G2: concurrency --------------------------------------------------------------

async fn fifty_against_room_for_ten(round: usize) {
    let dir = tempfile::tempdir().unwrap();
    let pool = Arc::new(user_db(&dir).await);
    Ledger::new(&pool)
        .set_limit(&limit("user", "*", Period::Month, 10_000, true))
        .await
        .unwrap();
    Ledger::new(&pool)
        .set_limit(&limit("project", "proj-a", Period::Day, 10_500, true))
        .await
        .unwrap();
    let mut tasks = Vec::new();
    for i in 0..50 {
        let pool = Arc::clone(&pool);
        tasks.push(tokio::spawn(async move {
            Ledger::new(&pool)
                .reserve(&request(&format!("r{i}"), 1_000, NOON))
                .await
        }));
    }
    let mut reserved = 0;
    let mut refused = 0;
    for task in tasks {
        match task.await.unwrap() {
            Ok(_) => reserved += 1,
            Err(IntelligenceError::BudgetExceeded) => refused += 1,
            Err(other) => panic!("round {round}: unexpected {other:?}"),
        }
    }
    assert_eq!((reserved, refused), (10, 40), "round {round}");
    let ledger = Ledger::new(&pool);
    assert_eq!(committed(&ledger, "user", NOON).await, 10_000);
    assert_eq!(ledger.export(0, i64::MAX).await.unwrap().len(), 10);
}

/// `AX_INTELLIGENCE_STRESS_ROUNDS=100` is what the gauntlet runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn g2_fifty_concurrent_requests_against_room_for_ten() {
    let rounds = std::env::var("AX_INTELLIGENCE_STRESS_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    for round in 0..rounds {
        fifty_against_room_for_ten(round).await;
    }
}

// ---- G3, G4, release ------------------------------------------------------------------

#[tokio::test]
async fn g3_reported_usage_replaces_the_reservation_and_missing_usage_keeps_the_estimate() {
    let dir = tempfile::tempdir().unwrap();
    let pool = user_db(&dir).await;
    let ledger = Ledger::new(&pool);
    ledger
        .set_limit(&limit("user", "*", Period::Month, 10_000, true))
        .await
        .unwrap();
    ledger
        .reserve(&request("with-usage", 6_000, NOON))
        .await
        .unwrap();
    ledger
        .reserve(&request("no-usage", 3_000, NOON))
        .await
        .unwrap();
    assert_eq!(
        ledger
            .reserve(&request("too-much", 1_001, NOON))
            .await
            .unwrap_err(),
        IntelligenceError::BudgetExceeded
    );

    assert!(ledger
        .reconcile("with-usage", (1_000, 100, 7), Some(2_800), NOON + 10)
        .await
        .unwrap());
    assert!(ledger
        .reconcile("no-usage", (0, 0, 0), None, NOON + 10)
        .await
        .unwrap());
    assert!(
        !ledger
            .reconcile("with-usage", (1, 1, 1), Some(1), NOON + 20)
            .await
            .unwrap(),
        "settled once"
    );
    assert!(!ledger
        .reconcile("unknown", (1, 1, 1), Some(1), NOON + 20)
        .await
        .unwrap());
    assert_eq!(committed(&ledger, "user", NOON).await, 2_800 + 3_000);
    // The freed 3,200 can be reserved again.
    ledger
        .reserve(&request("next", 4_200, NOON + 30))
        .await
        .unwrap();

    let rows = ledger.export(0, i64::MAX).await.unwrap();
    let row = |id: &str| rows.iter().find(|r| r.request_id == id).unwrap().clone();
    assert_eq!(
        (
            row("with-usage").state.as_str(),
            row("with-usage").estimated_micros,
            row("with-usage").actual_micros
        ),
        ("settled", 6_000, Some(2_800))
    );
    assert_eq!(
        (
            row("with-usage").input_tokens,
            row("with-usage").output_tokens,
            row("with-usage").reasoning_tokens
        ),
        (1_000, 100, 7)
    );
    assert_eq!(
        (
            row("no-usage").state.as_str(),
            row("no-usage").estimated_micros,
            row("no-usage").actual_micros
        ),
        ("estimated", 3_000, None)
    );
    assert_eq!(row("next").state, "reserved");
}

#[tokio::test]
async fn g3_an_actual_cost_above_the_reservation_is_recorded_as_spent() {
    let dir = tempfile::tempdir().unwrap();
    let pool = user_db(&dir).await;
    let ledger = Ledger::new(&pool);
    ledger
        .set_limit(&limit("user", "*", Period::Month, 1_000, true))
        .await
        .unwrap();
    ledger.reserve(&request("r1", 400, NOON)).await.unwrap();
    ledger
        .reconcile("r1", (10, 10, 0), Some(900), NOON)
        .await
        .unwrap();
    assert_eq!(committed(&ledger, "user", NOON).await, 900);
    assert_eq!(
        ledger.reserve(&request("r2", 101, NOON)).await.unwrap_err(),
        IntelligenceError::BudgetExceeded
    );
    ledger.reserve(&request("r3", 100, NOON)).await.unwrap();
}

#[tokio::test]
async fn b3_a_released_reservation_gives_its_budget_back() {
    let dir = tempfile::tempdir().unwrap();
    let pool = user_db(&dir).await;
    let ledger = Ledger::new(&pool);
    ledger
        .set_limit(&limit("user", "*", Period::Month, 1_000, true))
        .await
        .unwrap();
    ledger.reserve(&request("r1", 1_000, NOON)).await.unwrap();
    assert!(ledger.release("r1", NOON + 5).await.unwrap());
    assert!(!ledger.release("r1", NOON + 6).await.unwrap());
    assert!(
        !ledger
            .reconcile("r1", (1, 1, 0), Some(1), NOON + 7)
            .await
            .unwrap(),
        "a released row is closed"
    );
    assert_eq!(committed(&ledger, "user", NOON).await, 0);
    ledger
        .reserve(&request("r2", 1_000, NOON + 8))
        .await
        .unwrap();
    let rows = ledger.export(0, i64::MAX).await.unwrap();
    assert_eq!(rows[0].state, "released");
    assert_eq!(rows[0].actual_micros, None);
}

#[tokio::test]
async fn g4_a_reservation_left_open_by_a_crash_is_kept_at_its_estimate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("intelligence.db");
    {
        let pool = storage::open_user(&path).await.unwrap();
        storage::migrate(&pool, Scope::User).await.unwrap();
        let ledger = Ledger::new(&pool);
        ledger
            .set_limit(&limit("user", "*", Period::Month, 10_000, true))
            .await
            .unwrap();
        ledger.reserve(&request("old", 4_000, NOON)).await.unwrap();
        ledger
            .reserve(&request("fresh", 1_000, NOON + 100_000))
            .await
            .unwrap();
        pool.close().await; // the process ends between reserve and reconcile
    }
    let pool = storage::open_user(&path).await.unwrap();
    let ledger = Ledger::new(&pool);
    assert_eq!(ledger.recover(NOON + 120_000, 60_000).await.unwrap(), 1);
    assert_eq!(
        ledger.recover(NOON + 120_000, 60_000).await.unwrap(),
        0,
        "recovery is idempotent"
    );
    let rows = ledger.export(0, i64::MAX).await.unwrap();
    assert_eq!(
        rows.iter().find(|r| r.request_id == "old").unwrap().state,
        "unreconciled"
    );
    assert_eq!(
        rows.iter()
            .find(|r| r.request_id == "old")
            .unwrap()
            .actual_micros,
        None
    );
    assert_eq!(
        rows.iter().find(|r| r.request_id == "fresh").unwrap().state,
        "reserved"
    );
    assert_eq!(
        committed(&ledger, "user", NOON).await,
        5_000,
        "the unreconciled estimate still counts"
    );
    assert!(!ledger
        .reconcile("old", (1, 1, 0), Some(1), NOON + 130_000)
        .await
        .unwrap());
    // Exactly at the age limit counts as old.
    assert_eq!(ledger.recover(NOON + 160_000, 60_000).await.unwrap(), 1);
}

// ---- G7 ----------------------------------------------------------------------------------

#[tokio::test]
async fn g7_a_soft_budget_warns_and_a_hard_budget_still_stops() {
    let dir = tempfile::tempdir().unwrap();
    let pool = user_db(&dir).await;
    let ledger = Ledger::new(&pool);
    ledger
        .set_limit(&limit("capability", "context", Period::Day, 1_000, false))
        .await
        .unwrap();
    ledger
        .set_limit(&limit("user", "*", Period::Month, 3_000, true))
        .await
        .unwrap();
    assert_eq!(
        ledger.reserve(&request("r1", 900, NOON)).await.unwrap(),
        vec![]
    );
    let warnings = ledger.reserve(&request("r2", 900, NOON)).await.unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        (
            warnings[0].scope.as_str(),
            warnings[0].scope_id.as_str(),
            warnings[0].period
        ),
        ("capability", "context", Period::Day)
    );
    assert_eq!(
        (warnings[0].limit_micros, warnings[0].committed_micros),
        (1_000, 1_800)
    );
    ledger.reserve(&request("r3", 900, NOON)).await.unwrap();
    assert_eq!(
        ledger.reserve(&request("r4", 900, NOON)).await.unwrap_err(),
        IntelligenceError::BudgetExceeded
    );

    let status = ledger.status(NOON).await.unwrap();
    let soft = status
        .iter()
        .find(|s| s.limit.scope == "capability")
        .unwrap();
    assert_eq!(
        (
            soft.committed_micros,
            soft.remaining_micros,
            soft.limit.hard
        ),
        (2_700, -1_700, false)
    );
    let hard = status.iter().find(|s| s.limit.scope == "user").unwrap();
    assert_eq!((hard.committed_micros, hard.remaining_micros), (2_700, 300));
    assert_eq!(ledger.limits().await.unwrap().len(), 2);
}

// ---- property: no interleaving overspends a hard budget --------------------------------------

#[tokio::test]
async fn property_no_sequence_of_reserve_settle_release_passes_a_hard_limit() {
    let mut state: u64 = 0x1234_5678_9ABC_DEF0;
    let mut next = move |bound: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % bound
    };
    for round in 0..20 {
        let dir = tempfile::tempdir().unwrap();
        let pool = user_db(&dir).await;
        let ledger = Ledger::new(&pool);
        let cap = 2_000 + next(8_000) as i64;
        ledger
            .set_limit(&limit("user", "*", Period::Month, cap, true))
            .await
            .unwrap();
        let mut open: Vec<(String, i64)> = Vec::new();
        let mut expected = 0i64;
        for step in 0..60 {
            match next(4) {
                0 | 1 => {
                    let micros = next(1_500) as i64;
                    let id = format!("r{round}-{step}");
                    match ledger.reserve(&request(&id, micros, NOON)).await {
                        Ok(_) => {
                            assert!(expected + micros <= cap, "reserved past the limit");
                            expected += micros;
                            open.push((id, micros));
                        }
                        Err(IntelligenceError::BudgetExceeded) => {
                            assert!(expected + micros > cap, "refused with room left")
                        }
                        Err(other) => panic!("{other:?}"),
                    }
                }
                2 if !open.is_empty() => {
                    let (id, reserved) = open.swap_remove(next(open.len() as u64) as usize);
                    let spent = next(reserved as u64 + 1) as i64; // never above the estimate
                    assert!(ledger
                        .reconcile(&id, (1, 1, 0), Some(spent), NOON)
                        .await
                        .unwrap());
                    expected += spent - reserved;
                }
                3 if !open.is_empty() => {
                    let (id, reserved) = open.swap_remove(next(open.len() as u64) as usize);
                    assert!(ledger.release(&id, NOON).await.unwrap());
                    expected -= reserved;
                }
                _ => {}
            }
            let now = committed(&ledger, "user", NOON).await;
            assert_eq!(now, expected, "round {round} step {step}");
            assert!(now <= cap);
        }
    }
}

// ---- G9, G10 ---------------------------------------------------------------------------------

#[test]
fn g9_the_simulation_covers_every_load_of_the_spec() {
    let rows = budget::simulate(2_000, 300, Some(&price(1.0, 4.0, "EUR")), &eur()).unwrap();
    assert_eq!(SIMULATED_CYCLES, [50, 100, 200, 500]);
    assert_eq!(SIMULATED_PERCENT, [5, 10, 25, 50]);
    assert_eq!(rows.len(), 16);
    // One call: 2,000 * 1.00 + 300 * 4.00 per million = 0.0032.
    let find = |cycles: u32, percent: u32| {
        rows.iter()
            .find(|r| r.cycles_per_day == cycles && r.external_percent == percent)
            .unwrap()
    };
    assert_eq!(find(50, 5).external_calls_per_month, 75);
    assert_eq!(find(50, 5).monthly_micros, 75 * 3_200);
    assert_eq!(find(100, 10).external_calls_per_month, 300);
    assert_eq!(find(200, 25).monthly_micros, 1_500 * 3_200);
    assert_eq!(find(500, 50).external_calls_per_month, 7_500);
    assert_eq!(find(500, 50).monthly_micros, 24_000_000);
    assert_eq!(
        budget::simulate(1, 1, None, &eur()).unwrap_err(),
        IntelligenceError::PriceUnknown
    );
}

#[tokio::test]
async fn g10_the_export_keeps_estimated_and_actual_apart() {
    let dir = tempfile::tempdir().unwrap();
    let pool = user_db(&dir).await;
    let ledger = Ledger::new(&pool);
    let mut odd = request("r,1 \"quoted\"", 6_000, NOON);
    odd.project_id = "proj,a".into();
    ledger.reserve(&odd).await.unwrap();
    ledger
        .reconcile("r,1 \"quoted\"", (1_000, 100, 0), Some(2_800), NOON)
        .await
        .unwrap();
    ledger
        .reserve(&request("r2", 3_000, NOON + DAY_MS))
        .await
        .unwrap();
    ledger
        .reconcile("r2", (0, 0, 0), None, NOON + DAY_MS)
        .await
        .unwrap();
    ledger
        .reserve(&request("r3", 10, NOON + 3 * DAY_MS))
        .await
        .unwrap();

    let rows = ledger.export(NOON, NOON + 2 * DAY_MS).await.unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| r.request_id.as_str())
            .collect::<Vec<_>>(),
        ["r,1 \"quoted\"", "r2"]
    );
    assert_eq!(
        ledger.export(NOON + 1, NOON + DAY_MS).await.unwrap().len(),
        0,
        "from is inclusive, to is exclusive"
    );
    assert_eq!(
        ledger.export(NOON, NOON + DAY_MS + 1).await.unwrap().len(),
        2
    );

    let csv = budget::to_csv(&rows);
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(
        lines[0],
        "day,project,capability,provider,model,input_tokens,output_tokens,reasoning_tokens,estimated_micros,actual_micros,currency,state,request_id"
    );
    assert_eq!(lines[1], "2026-11-29,\"proj,a\",context,primary,model-x,1000,100,0,6000,2800,EUR,settled,\"r,1 \"\"quoted\"\"\"");
    assert_eq!(
        lines[2],
        "2026-11-30,proj-a,context,primary,model-x,0,0,0,3000,,EUR,estimated,r2"
    );
}
