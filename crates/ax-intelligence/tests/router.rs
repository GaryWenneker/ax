//! Plan 06 of docs/specs/ax-intelligence: selection, breaker, backoff.

use ax_intelligence::contract::{ExecutionProfile, ModelCapabilities};
use ax_intelligence::policy::Target;
use ax_intelligence::router::{self, backoff_ms, Breaker, Candidate, HealthBook, Requirements};

fn candidate(
    provider: &str,
    model: &str,
    local: bool,
    rank: u32,
    price: Option<(f64, f64)>,
    window: Option<u64>,
) -> Candidate {
    Candidate {
        target: Target {
            provider_id: provider.into(),
            model_id: model.into(),
            local,
        },
        capabilities: ModelCapabilities {
            context_window: window,
            input_price: price.map(|p| p.0),
            output_price: price.map(|p| p.1),
            ..ModelCapabilities::default()
        },
        quality_rank: rank,
    }
}

fn pool() -> Vec<Candidate> {
    let mut strong = candidate("a", "strong", false, 1, Some((10.0, 40.0)), Some(200_000));
    strong.capabilities.reasoning = Some(true);
    let mut embed = candidate("a", "embed", false, 9, Some((0.1, 0.0)), Some(8_000));
    embed.capabilities.embeddings = Some(true);
    vec![
        strong,
        candidate("b", "cheap", false, 3, Some((0.5, 2.0)), Some(100_000)),
        candidate("c", "unpriced", false, 2, None, None),
        candidate("local", "small", true, 5, Some((0.0, 0.0)), Some(8_000)),
        embed,
    ]
}

fn needs(profile: ExecutionProfile) -> Requirements {
    Requirements {
        profile,
        input_tokens: 2_000,
        max_output_tokens: 500,
    }
}

fn order(profile: ExecutionProfile) -> Vec<String> {
    router::select(&pool(), &needs(profile), &HealthBook::default(), 0)
        .order
        .into_iter()
        .map(|t| t.model_id)
        .collect()
}

#[test]
fn f1_the_deterministic_profile_selects_no_model() {
    let decision = router::select(
        &pool(),
        &needs(ExecutionProfile::Deterministic),
        &HealthBook::default(),
        0,
    );
    assert!(decision.order.is_empty());
    assert_eq!(decision.rejected.len(), 5);
    assert!(decision
        .rejected
        .iter()
        .all(|(_, reason)| reason.contains("deterministic")));
}

#[test]
fn f3_each_profile_orders_by_its_own_rule() {
    assert_eq!(
        order(ExecutionProfile::Fast),
        ["small", "cheap", "strong", "unpriced"],
        "cheapest first, unknown price last"
    );
    assert_eq!(
        order(ExecutionProfile::Balanced),
        ["strong", "unpriced", "cheap", "small"]
    );
    assert_eq!(order(ExecutionProfile::Reasoning), ["strong"]);
    assert_eq!(
        order(ExecutionProfile::LongContext),
        ["strong", "cheap", "small"],
        "unknown window is not long context"
    );
    assert_eq!(order(ExecutionProfile::Local), ["small"]);
    assert_eq!(order(ExecutionProfile::Embedding), ["embed"]);
    assert_eq!(
        order(ExecutionProfile::Custom),
        ["strong", "cheap", "unpriced", "small"],
        "configured order"
    );
}

#[test]
fn f3_every_rejected_candidate_has_its_reason() {
    let mut big = needs(ExecutionProfile::Fast);
    big.input_tokens = 50_000;
    let decision = router::select(&pool(), &big, &HealthBook::default(), 0);
    let reason = |model: &str| {
        decision
            .rejected
            .iter()
            .find(|(t, _)| t.model_id == model)
            .map(|(_, r)| *r)
    };
    assert_eq!(reason("small"), Some("context window too small"));
    assert_eq!(reason("embed"), Some("embedding model"));
    assert_eq!(reason("cheap"), None);
    let lines = decision.explain();
    assert_eq!(lines[0], "1: b/cheap");
    assert!(
        lines.contains(&"rejected local/small: context window too small".to_string()),
        "{lines:?}"
    );
    assert_eq!(lines.len(), 5);
    // Same inputs, same decision.
    assert_eq!(
        router::select(&pool(), &big, &HealthBook::default(), 0),
        decision
    );

    let mut capped = pool();
    capped[1].capabilities.max_output_tokens = Some(100);
    let decision = router::select(
        &capped,
        &needs(ExecutionProfile::Fast),
        &HealthBook::default(),
        0,
    );
    assert!(decision
        .rejected
        .iter()
        .any(|(t, r)| t.model_id == "cheap" && *r == "output limit too small"));
    let reasoning = router::select(
        &pool(),
        &needs(ExecutionProfile::Reasoning),
        &HealthBook::default(),
        0,
    );
    assert!(
        reasoning
            .rejected
            .iter()
            .any(|(t, r)| t.model_id == "unpriced" && *r == "no reasoning support"),
        "C4: no record means no reasoning"
    );
}

#[test]
fn f4_three_failures_open_the_breaker_and_one_probe_is_let_through() {
    let health = HealthBook::default();
    assert_eq!(health.state("b", 0), Breaker::Closed);
    health.failure("b", 100);
    health.failure("b", 200);
    assert_eq!(health.state("b", 300), Breaker::Closed);
    assert!(health.admit("b", 300));
    health.failure("b", 1_000);
    assert_eq!(health.consecutive_failures("b"), 3);
    assert_eq!(health.state("b", 1_999), Breaker::Open);
    assert!(!health.admit("b", 1_999));
    let decision = router::select(&pool(), &needs(ExecutionProfile::Fast), &health, 1_500);
    assert!(decision
        .rejected
        .iter()
        .any(|(t, r)| t.model_id == "cheap" && *r == "circuit open"));
    assert!(!decision.order.iter().any(|t| t.provider_id == "b"));

    // After the first backoff of one second: half-open, exactly one probe.
    assert_eq!(health.state("b", 2_000), Breaker::HalfOpen);
    assert!(health.admit("b", 2_000));
    assert!(
        !health.admit("b", 2_000),
        "a second request does not ride along with the probe"
    );
    assert_eq!(health.state("b", 2_000), Breaker::Open);
    // The probe fails: open again, for twice as long.
    health.failure("b", 2_100);
    assert_eq!(health.state("b", 4_099), Breaker::Open);
    assert_eq!(health.state("b", 4_100), Breaker::HalfOpen);
    assert!(health.admit("b", 4_100));
    health.success("b");
    assert_eq!(health.state("b", 4_101), Breaker::Closed);
    assert_eq!(health.consecutive_failures("b"), 0);
    assert!(health.admit("b", 4_101) && health.admit("b", 4_101));
    // Another provider is unaffected throughout.
    assert_eq!(health.state("a", 1_500), Breaker::Closed);
}

#[test]
fn f4_a_success_between_failures_resets_the_count() {
    let health = HealthBook::default();
    health.failure("b", 1);
    health.failure("b", 2);
    health.success("b");
    health.failure("b", 3);
    health.failure("b", 4);
    assert_eq!(health.state("b", 5), Breaker::Closed);
}

#[test]
fn f4_backoff_doubles_up_to_its_cap() {
    assert_eq!(
        [1, 2, 3, 4, 5].map(backoff_ms),
        [1_000, 2_000, 4_000, 8_000, 16_000]
    );
    assert_eq!(backoff_ms(9), 256_000);
    assert_eq!(backoff_ms(10), 300_000);
    assert_eq!(backoff_ms(64), 300_000);
    assert_eq!(backoff_ms(u32::MAX), 300_000);
    assert_eq!(backoff_ms(0), 1_000);
}
