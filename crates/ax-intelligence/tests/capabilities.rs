//! Plans 14, 15 and 16: agent matching, prediction, code findings.

use std::collections::{BTreeMap, BTreeSet};

use ax_intelligence::capability::agents::{self, Support};
use ax_intelligence::capability::code::{self, GraphFacts, Symbol};
use ax_intelligence::capability::predictive::{self, History, Tracker};
use ax_intelligence::contract::{FindingStatus, Severity};

fn symbol(name: &str, file: &str) -> Symbol {
    Symbol {
        name: name.into(),
        file: file.into(),
    }
}

// ---- I7: code ---------------------------------------------------------------------

#[test]
fn i7_graph_facts_become_findings_with_all_eight_parts() {
    let facts = GraphFacts {
        cycles: vec![
            vec![
                symbol("a::parse", "src/a.rs"),
                symbol("b::resolve", "src/b.rs"),
            ],
            vec![symbol("lonely", "src/c.rs")],
        ],
        unreferenced: vec![symbol("old_helper", "src/util.rs")],
        degrees: vec![
            (symbol("Config", "src/config.rs"), 57),
            (symbol("small", "src/s.rs"), 3),
        ],
        changed_without_test: vec![symbol("budget::reserve", "src/budget.rs")],
        alike: vec![
            (
                symbol("read_a", "src/a.rs"),
                symbol("read_b", "src/b.rs"),
                0.91,
            ),
            (symbol("x", "src/x.rs"), symbol("y", "src/y.rs"), 0.4),
        ],
        specs_by_file: BTreeMap::from([
            ("src/budget.rs".to_string(), vec!["spec-budget".to_string()]),
            ("src/a.rs".to_string(), vec!["spec-parse".to_string()]),
        ]),
    };
    let found = code::findings(&facts);
    assert_eq!(
        found
            .iter()
            .map(|f| (f.finding.kind.as_str(), f.finding.status))
            .collect::<Vec<_>>(),
        [
            ("changed_code_without_test", FindingStatus::Confirmed),
            ("circular_dependency", FindingStatus::Confirmed),
            ("dead_code_candidate", FindingStatus::Suspected),
            ("high_coupling", FindingStatus::Suspected),
            ("possible_duplication", FindingStatus::Suspected),
        ],
        "warnings first; a one-symbol cycle, a low degree and a weak likeness are not findings"
    );
    for f in &found {
        assert!(
            !f.finding.description.is_empty() && !f.files.is_empty() && !f.symbols.is_empty(),
            "{:?}",
            f.finding.kind
        );
        assert!(
            !f.finding.evidence.is_empty()
                && f.finding.evidence.iter().all(|e| e.locator.is_some())
        );
        assert!(!f.finding.recommended_action.is_empty() && !f.limitations.is_empty());
        assert!(matches!(
            f.finding.severity,
            Severity::Warning | Severity::Info
        ));
    }
    let untested = &found[0];
    assert_eq!(
        (untested.files.clone(), untested.specifications.clone()),
        (
            vec!["src/budget.rs".to_string()],
            vec!["spec-budget".to_string()]
        )
    );
    let cycle = &found[1];
    assert!(cycle
        .finding
        .description
        .contains("a::parse -> b::resolve -> a::parse"));
    assert_eq!(
        (cycle.files.clone(), cycle.specifications.clone()),
        (
            vec!["src/a.rs".to_string(), "src/b.rs".to_string()],
            vec!["spec-parse".to_string()]
        )
    );
    assert_eq!(found[2].specifications, Vec::<String>::new());
    assert!(
        found[2].limitations.contains("public item"),
        "a dead-code candidate says why it may be alive"
    );
    assert!(code::findings(&GraphFacts::default()).is_empty());
    assert_eq!(
        code::findings(&facts),
        found,
        "the same facts give the same findings in the same order"
    );
}

// ---- I8: predictive ------------------------------------------------------------------

fn history() -> History {
    History {
        recent_files: vec!["src/auth/login.rs".into(), "src/auth/session.rs".into()],
        co_changes: vec![
            ("src/auth/session.rs".into(), "tests/auth.rs".into(), 6),
            ("src/auth/login.rs".into(), "docs/auth.md".into(), 2),
            ("src/auth/login.rs".into(), "src/auth/session.rs".into(), 9),
            ("src/unrelated.rs".into(), "src/other.rs".into(), 50),
        ],
        neighbours: BTreeMap::from([(
            "src/auth/session.rs".to_string(),
            vec![
                "src/auth/token.rs".to_string(),
                "src/auth/login.rs".to_string(),
            ],
        )]),
    }
}

#[test]
fn i8_predictions_come_from_what_changed_together_and_what_is_connected() {
    let predictions = predictive::predict(
        "refresh the session token after login",
        &history(),
        &Tracker::default(),
        10,
    );
    let ids: Vec<&str> = predictions.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "tests/auth.rs",
            "authentication_policy",
            "docs/auth.md",
            "src/auth/token.rs"
        ]
    );
    assert!(
        !ids.contains(&"src/auth/session.rs") && !ids.contains(&"src/other.rs"),
        "nothing already open, nothing unrelated"
    );
    assert_eq!(
        predictions[0].score, 6.0,
        "the most recent file's companion counts in full"
    );
    assert_eq!(
        predictions[2].score, 1.0,
        "an older file's companion counts for half"
    );
    assert_eq!(
        predictions[0].reason,
        "changed 6 times together with src/auth/session.rs"
    );
    assert_eq!(
        (predictions[1].kind, predictions[1].reason.as_str()),
        ("topic", "the task mentions \"login\"")
    );
    assert_eq!(
        predictive::predict(
            "refresh the session token",
            &history(),
            &Tracker::default(),
            2
        )
        .len(),
        2,
        "the limit holds"
    );
    assert!(predictive::predict("tidy", &History::default(), &Tracker::default(), 10).is_empty());
}

#[test]
fn i8_a_prediction_that_keeps_missing_is_no_longer_made() {
    let mut tracker = Tracker::default();
    assert_eq!(tracker.hit_rate(), None);
    let predicted = vec!["tests/auth.rs".to_string(), "docs/auth.md".to_string()];
    let used = BTreeSet::from(["tests/auth.rs".to_string()]);
    for _ in 0..2 {
        tracker.record(&predicted, &used);
    }
    assert!(
        !tracker.suppressed("docs/auth.md"),
        "two misses are not yet a pattern"
    );
    tracker.record(&predicted, &used);
    assert!(tracker.suppressed("docs/auth.md") && !tracker.suppressed("tests/auth.rs"));
    assert_eq!(tracker.hit_rate(), Some(0.5));
    let after = predictive::predict(
        "refresh the session token after login",
        &history(),
        &tracker,
        10,
    );
    assert!(!after.iter().any(|p| p.id == "docs/auth.md"));
    // One use brings it back.
    tracker.record(
        &["docs/auth.md".to_string()],
        &BTreeSet::from(["docs/auth.md".to_string()]),
    );
    assert!(!tracker.suppressed("docs/auth.md"));
    let stored = serde_json::to_string(&tracker).unwrap();
    assert_eq!(
        serde_json::from_str::<Tracker>(&stored).unwrap(),
        tracker,
        "the tracker is kept between sessions as JSON"
    );
}

// ---- I9: agents ------------------------------------------------------------------------

#[test]
fn i9_the_matrix_states_only_what_has_a_source() {
    let matrix = agents::builtin_matrix();
    assert_eq!(matrix.len(), 13);
    for (target, row) in &matrix {
        assert_eq!(row.len(), agents::CAPABILITIES.len(), "{target}");
        for (capability, support) in row {
            match support {
                Support::Yes { source } | Support::No { source } => assert!(
                    source.contains("ax-installer"),
                    "{target}/{capability} cites this repository only"
                ),
                Support::NotVerified => {}
            }
        }
        assert!(matches!(row["instructions_file"], Support::Yes { .. }));
        for unknown in ["mcp", "skills", "subagents", "hooks"] {
            assert_eq!(
                row[unknown],
                Support::NotVerified,
                "{target}/{unknown}: no vendor capability is invented"
            );
        }
    }
    assert!(matches!(
        matrix["codex"]["headless_cli"],
        Support::Yes { .. }
    ));
    assert_eq!(matrix["zed"]["headless_cli"], Support::NotVerified);
}

#[test]
fn i9_a_task_is_matched_to_installed_targets_with_a_stated_reason() {
    let mut matrix = agents::builtin_matrix();
    let matches = agents::match_task(
        &["headless_cli", "mcp"],
        &["zed", "claude", "codex", "not-a-target"],
        &matrix,
    );
    assert_eq!(
        matches
            .iter()
            .map(|m| m.target.as_str())
            .collect::<Vec<_>>(),
        ["claude", "codex", "zed"]
    );
    assert_eq!(
        (matches[0].confirmed.clone(), matches[0].unverified.clone()),
        (vec!["headless_cli".to_string()], vec!["mcp".to_string()])
    );
    assert_eq!(matches[0].reason, "has headless_cli; not verified: mcp");
    assert_eq!(
        matches[2].reason,
        "nothing is verified for it yet: headless_cli, mcp"
    );

    // A recorded fact needs a source, and a known "no" rules a target out.
    assert!(!agents::record(&mut matrix, "claude", "mcp", true, "  "));
    assert!(!agents::record(
        &mut matrix,
        "claude",
        "telepathy",
        true,
        "docs"
    ));
    assert!(!agents::record(
        &mut matrix,
        "nonesuch",
        "mcp",
        true,
        "docs"
    ));
    assert!(agents::record(
        &mut matrix,
        "claude",
        "mcp",
        true,
        "vendor documentation, read 2026-11-29"
    ));
    assert!(agents::record(
        &mut matrix,
        "zed",
        "headless_cli",
        false,
        "vendor documentation, read 2026-11-29"
    ));
    let matches = agents::match_task(
        &["headless_cli", "mcp"],
        &["zed", "claude", "codex"],
        &matrix,
    );
    assert_eq!(
        matches
            .iter()
            .map(|m| m.target.as_str())
            .collect::<Vec<_>>(),
        ["claude", "codex"]
    );
    assert_eq!(
        matches[0].reason,
        "has everything the task needs: headless_cli, mcp"
    );
    assert_eq!(
        agents::match_task(&["mcp"], &["claude"], &matrix),
        agents::match_task(&["mcp"], &["claude"], &matrix),
        "deterministic"
    );
    assert!(agents::match_task(&["mcp"], &[], &matrix).is_empty());
}
