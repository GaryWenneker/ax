//! U7 (review 09 round 3): the `Not firing: <reason> — <advice>` sentence a
//! refused last fire carries as `lastFire.notFiring`, one advice per cause.

use ax_orchestrator::schedule;

/// Each refusal cause has its own advice; an outcome that does not stop the
/// schedule (skipped, cooldown, rate_limited, missed, expired) has none.
#[test]
fn each_refusal_cause_has_its_advice() {
    use schedule::not_firing as sentence;
    let cases = [
        (
            "invalid definition: agent site is disabled",
            "Not firing: agent `site` is disabled — enable it or pause this schedule",
        ),
        (
            "agent site is archived",
            "Not firing: agent `site` is archived — unarchive it or pause this schedule",
        ),
        (
            "agent site was not found",
            "Not firing: agent `site` does not exist — create it or point this schedule at another agent",
        ),
        (
            "invalid definition: a template cannot run",
            "Not firing: agent `site` is a template, which cannot run — point this schedule at an agent made from it",
        ),
        (
            "failed: no runtime for vendor 'claude'",
            "Not firing: no runtime for vendor 'claude' — install that vendor's command on this machine or give agent `site` another vendor",
        ),
        (
            "orchestration is off: the kill switch is on",
            "Not firing: the kill switch is on — turn it off to let schedules fire again",
        ),
        (
            "over budget: the limit is 1 run per day; run r1 is budget_exceeded",
            "Not firing: over budget: the limit is 1 run per day; run r1 is budget_exceeded — raise the period limit or wait for the next period",
        ),
        (
            "blocked: this runtime cannot enforce network",
            "Not firing: blocked: this runtime cannot enforce network — loosen the agent's restrictions or give it a vendor that enforces them",
        ),
        (
            "something else went wrong",
            "Not firing: something else went wrong — fix the cause or pause this schedule",
        ),
    ];
    for (reason, expected) in cases {
        assert_eq!(
            sentence("refused", reason, "site").as_deref(),
            Some(expected),
            "{reason}"
        );
    }
    for outcome in [
        "started",
        "skipped",
        "cooldown",
        "rate_limited",
        "missed",
        "expired",
    ] {
        assert_eq!(sentence(outcome, "any reason", "site"), None, "{outcome}");
    }
}
