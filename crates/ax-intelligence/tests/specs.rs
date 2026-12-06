//! Plan 12: Specification and Plan Intelligence.

use std::collections::BTreeSet;

use ax_intelligence::capability::specs::{self, Document, Inputs, PlanDocument};
use ax_intelligence::contract::FindingStatus;

const SPEC: &str = "# SPEC: thing

Status: approved.

| # | Given | Then |
|---|---|---|
| A1 | Build without the feature | It compiles; see `crates/thing/src/lib.rs` |
| A2 | No configuration | Reports off |
| B1 | A request | The answer should be fast enough |
| B2 | A deadline | Cancelled at the deadline |
| B2 | A second deadline | Duplicate id |

```text
| Z9 | inside a code block | not a requirement |
- [x] not a checkbox either
```

- [x] Reviewed by the owner — evidence: `docs/specs/thing/EVIDENCE.md`
- [x] Nothing to show
- [x] Points nowhere — evidence: `docs/specs/thing/MISSING.md`
- [ ] Still open
";

const PLAN_A: &str = "# Plan 01

- Spec scenarios: A1-A2

- [x] Build gate — evidence: [the test](../tests/core.rs)
- [x] Claimed
- [ ] Open
";

const PLAN_B: &str = "# Plan 02

Covers B1.

- [ ] Deadline
";

fn files() -> BTreeSet<String> {
    [
        "docs/specs/thing/SPEC.md",
        "docs/specs/thing/EVIDENCE.md",
        "docs/specs/thing/tests/core.rs",
        "crates/thing/src/lib.rs",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn doc(id: &str, path: &str, text: &str) -> Document {
    Document {
        id: id.into(),
        path: path.into(),
        text: text.into(),
    }
}

fn report(changed: &[&str], tests: &[&str], spec_version: u32) -> specs::SpecReport {
    let spec = doc("spec-thing", "docs/specs/thing/SPEC.md", SPEC);
    let plans = [
        PlanDocument {
            document: doc("plan-01", "docs/specs/thing/plans/PLAN-01.md", PLAN_A),
            pinned_spec_version: 2,
        },
        PlanDocument {
            document: doc("plan-02", "docs/specs/thing/plans/PLAN-02.md", PLAN_B),
            pinned_spec_version: 1,
        },
    ];
    let changed: BTreeSet<String> = changed.iter().map(|s| s.to_string()).collect();
    let tests: Vec<String> = tests.iter().map(|s| s.to_string()).collect();
    specs::validate(&Inputs {
        spec: &spec,
        spec_version,
        plans: &plans,
        existing_files: &files(),
        changed_since_approval: &changed,
        test_names: &tests,
    })
}

#[test]
fn i5_markdown_is_read_into_requirements_checkboxes_and_files() {
    let parsed = specs::parse(SPEC);
    assert_eq!(
        parsed
            .requirements
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["A1", "A2", "B1", "B2", "B2"],
        "the row in the code block is not read"
    );
    assert_eq!(parsed.requirements[0].line, 7);
    assert!(parsed.requirements[0]
        .text
        .starts_with("Build without the feature | It compiles"));
    assert_eq!(parsed.checkboxes.len(), 4);
    assert_eq!(
        parsed
            .checkboxes
            .iter()
            .map(|c| c.checked)
            .collect::<Vec<_>>(),
        [true, true, true, false]
    );
    assert_eq!(
        parsed.checkboxes[0].evidence,
        ["docs/specs/thing/EVIDENCE.md"]
    );
    assert!(parsed.checkboxes[1].evidence.is_empty());
    assert!(parsed.files.contains("crates/thing/src/lib.rs"));
    let plan = specs::parse(PLAN_A);
    assert_eq!(
        plan.checkboxes[0].evidence,
        ["../tests/core.rs"],
        "a link target counts as evidence"
    );
    let odd = specs::parse("- [X] Upper — Evidence: `a.rs` and https://example.com/x and [w](https://example.com)\n* [ ] star\n| header | x |\n| AB12 | two letters |\n| ABC1 | three letters is not an id |\n| A | no digits |");
    assert_eq!(
        (odd.checkboxes.len(), odd.checkboxes[0].evidence.clone()),
        (2, vec!["a.rs".to_string()])
    );
    assert_eq!(
        odd.requirements
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["AB12"]
    );
}

#[test]
fn i5_deterministic_findings_are_confirmed_and_readings_are_suspected() {
    let report = report(
        &["crates/thing/src/lib.rs", "unrelated.rs"],
        &[
            "tests::a1_builds_without_the_feature",
            "b2_deadline",
            "other",
        ],
        2,
    );
    let kinds = |kind: &str| {
        report
            .findings
            .iter()
            .filter(|f| f.kind == kind)
            .collect::<Vec<_>>()
    };

    let unverified = kinds("checked_without_evidence");
    assert_eq!(unverified.len(), 2, "one in the spec, one in plan 01");
    assert!(unverified
        .iter()
        .all(|f| f.status == FindingStatus::Confirmed));
    assert_eq!(
        unverified[0].evidence[0].locator.as_deref(),
        Some("docs/specs/thing/SPEC.md:19")
    );
    assert_eq!(unverified[1].source_ids, ["plan-01"]);

    let not_found = kinds("evidence_not_found");
    assert_eq!(not_found.len(), 1);
    assert!(not_found[0]
        .description
        .contains("docs/specs/thing/MISSING.md"));

    assert_eq!(kinds("duplicate_requirement_id").len(), 1);
    let stale = kinds("stale_plan");
    assert_eq!(
        (stale.len(), stale[0].source_ids.clone(), stale[0].status),
        (1, vec!["plan-02".to_string()], FindingStatus::Confirmed)
    );

    let drift = kinds("possible_drift");
    assert_eq!(drift.len(), 1);
    assert_eq!(
        (drift[0].status, drift[0].evidence[0].locator.as_deref()),
        (FindingStatus::Suspected, Some("crates/thing/src/lib.rs"))
    );

    let vague = kinds("ambiguous_requirement");
    assert_eq!(vague.len(), 1);
    assert!(vague[0].description.contains("B1") && vague[0].status == FindingStatus::Suspected);

    let no_plan = kinds("requirement_without_plan");
    assert_eq!(no_plan.len(), 1);
    assert!(no_plan[0].description.contains("B2"));
    let no_test = kinds("requirement_without_test");
    assert_eq!(
        no_test
            .iter()
            .map(|f| f.description.clone())
            .collect::<Vec<_>>(),
        [
            "No test name starts with `a2_`.",
            "No test name starts with `b1_`."
        ]
    );

    assert!(
        report
            .findings
            .iter()
            .all(|f| !f.evidence.is_empty() && !f.recommended_action.is_empty()),
        "every finding has evidence and an action"
    );
    assert_eq!(report.progress["plan-01"], (2, 3));
    assert_eq!(report.progress["plan-02"], (0, 1));
}

#[test]
fn i5_requirements_are_traced_to_plans_and_tests() {
    let report = report(
        &[],
        &[
            "tests::a1_builds_without_the_feature",
            "suite::a1_other",
            "b2_deadline",
            "xa1_not_this",
        ],
        2,
    );
    let trace = |id: &str| {
        report
            .traces
            .iter()
            .find(|t| t.requirement == id)
            .unwrap()
            .clone()
    };
    assert_eq!(report.traces.len(), 4, "one per distinct scenario id");
    assert_eq!(trace("A1").plans, ["plan-01"], "the range A1-A2 covers A1");
    assert_eq!(
        trace("A1").tests,
        ["tests::a1_builds_without_the_feature", "suite::a1_other"]
    );
    assert_eq!(trace("A2").plans, ["plan-01"]);
    assert!(trace("A2").tests.is_empty());
    assert_eq!(trace("B1").plans, ["plan-02"]);
    assert!(trace("B2").plans.is_empty());
    assert_eq!(trace("B2").tests, ["b2_deadline"]);
}

#[test]
fn i5_a_spec_with_nothing_to_check_is_a_critical_finding_and_a_current_plan_is_not_stale() {
    let spec = doc(
        "spec-empty",
        "docs/specs/empty/SPEC.md",
        "# SPEC\n\nWe will make it good.\n",
    );
    let none = BTreeSet::new();
    let report = specs::validate(&Inputs {
        spec: &spec,
        spec_version: 1,
        plans: &[],
        existing_files: &none,
        changed_since_approval: &none,
        test_names: &[],
    });
    assert_eq!(report.findings.len(), 1);
    assert_eq!(
        (report.findings[0].kind.as_str(), report.findings[0].status),
        ("missing_acceptance_criteria", FindingStatus::Confirmed)
    );
    assert!(self::report(&[], &[], 1)
        .findings
        .iter()
        .all(|f| f.kind != "stale_plan"));
    assert!(
        self::report(&[], &[], 2)
            .findings
            .iter()
            .all(|f| f.kind != "requirement_without_test"),
        "with no test names given, tests are not judged"
    );
}

#[test]
fn i5_a_box_may_be_checked_only_with_evidence_that_resolves() {
    let parsed = specs::parse("- [ ] a — evidence: `docs/specs/thing/EVIDENCE.md`\n- [ ] b\n- [ ] c — evidence: `nope.md`\n- [ ] d — evidence: [t](../tests/core.rs) and `docs/specs/thing/EVIDENCE.md`\n- [ ] e — evidence: [t](../../../../../etc/passwd)\n- [ ] f — evidence: [anchor](EVIDENCE.md#run-2)");
    let path = "docs/specs/thing/plans/PLAN-01.md";
    let allowed: Vec<bool> = parsed
        .checkboxes
        .iter()
        .map(|c| specs::may_check(c, path, &files()))
        .collect();
    assert_eq!(allowed, [true, false, false, true, false, false]);
    assert!(
        specs::may_check(&parsed.checkboxes[5], "docs/specs/thing/SPEC.md", &files()),
        "relative to the document's own folder, anchor ignored"
    );
}
