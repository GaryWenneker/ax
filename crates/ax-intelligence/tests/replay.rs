//! Plan 13: Replay Intelligence.

use ax_intelligence::capability::replay::{self, Entry, Reference, ReplayPackage, Session, Turn};

fn entry(id: &str, kind: &str, text: &str) -> Entry {
    Entry {
        id: id.into(),
        kind: kind.into(),
        text: text.into(),
        turn_id: "t2".into(),
    }
}

const RULE: &str = "CRITICAL: never write to old ax.\n  Ask before every build.";

fn session() -> Session {
    Session {
        session_id: "0d1f-session".into(),
        chat_id: "chat-7".into(),
        agent: "claude-code".into(),
        objective: None,
        turns: vec![
            Turn {
                turn_id: "t1".into(),
                role: "user".into(),
                text: "Add replication to the headless build.".into(),
            },
            Turn {
                turn_id: "t2".into(),
                role: "assistant".into(),
                text: "Moved the gate.".into(),
            },
            Turn {
                turn_id: "t3".into(),
                role: "tool".into(),
                text: "cargo test: 47 passed".into(),
            },
        ],
        entries: vec![
            entry(
                "f1",
                "fact",
                &"The eight server modules do not name ax_web. ".repeat(6),
            ),
            entry("f2", "fact", "ax version prints (headless)."),
            entry("d1", "decision", "Change the gate, not the code (D1)."),
            entry(
                "c1",
                "completed",
                &"Feature replication added to ax-cli. ".repeat(6),
            ),
            entry("c2", "completed", "Server command test written."),
            entry("r1", "remaining", "Update slim/README.md."),
            entry("r2", "remaining", "Run the gauntlet."),
            entry("b1", "blocker", "The launch agent is not loaded."),
            entry("q1", "question", "Do memory cues replicate?"),
        ],
        references: vec![
            Reference {
                kind: "spec".into(),
                id: "headless-replication".into(),
                version: Some(3),
                hash: Some("9f86d081884c7d65".into()),
                text: None,
                mandatory: false,
            },
            Reference {
                kind: "plan".into(),
                id: "plan-a".into(),
                version: Some(1),
                hash: None,
                text: None,
                mandatory: false,
            },
            Reference {
                kind: "rule".into(),
                id: "slim-ax-only".into(),
                version: None,
                hash: None,
                text: Some(RULE.into()),
                mandatory: true,
            },
            Reference {
                kind: "file".into(),
                id: "crates/ax-cli/src/main.rs".into(),
                version: None,
                hash: None,
                text: None,
                mandatory: false,
            },
        ],
    }
}

#[test]
fn i6_the_package_holds_every_section_and_copies_identifiers_exactly() {
    let package = replay::build(&session(), 10_000);
    assert_eq!(package.schema_version, 1);
    assert_eq!(
        (
            package.session_id.as_str(),
            package.chat_id.as_str(),
            package.last_turn_id.as_str(),
            package.source_agent.as_str()
        ),
        ("0d1f-session", "chat-7", "t3", "claude-code")
    );
    assert_eq!(
        package.objective, "Add replication to the headless build.",
        "the first user turn, when no objective was recorded"
    );
    assert_eq!(package.decisions.len(), 1);
    assert_eq!(
        (
            package.completed.len(),
            package.remaining.len(),
            package.blockers.len(),
            package.open_questions.len(),
            package.facts.len()
        ),
        (2, 2, 1, 1, 2)
    );
    assert_eq!(package.references, session().references);
    assert_eq!(
        package.next_actions,
        [
            "Resolve blocker b1: The launch agent is not loaded.",
            "Get an answer to q1: Do memory cues replicate?",
            "Continue with r1: Update slim/README.md.",
            "Continue with r2: Run the gauntlet."
        ]
    );
    assert_eq!(
        (
            package.missing.clone(),
            package.completeness,
            package.trimmed
        ),
        (vec![], 1.0, 0)
    );

    let check = replay::verify(&session(), &package);
    assert!(check.exact(), "{:?}", check.lost);
    assert_eq!(
        check.expected,
        3 + 4 + 1 + 5,
        "three ids, four references, one mandatory text, five entries that must survive"
    );

    // The package survives JSON as it is.
    let text = serde_json::to_string(&package).unwrap();
    assert!(
        text.contains("\"schemaVersion\":1") && text.contains("\"sessionId\":\"0d1f-session\"")
    );
    assert_eq!(
        serde_json::from_str::<ReplayPackage>(&text).unwrap(),
        package
    );
}

#[test]
fn i6_a_tight_budget_drops_facts_then_completed_work_and_nothing_else() {
    let full = replay::build(&session(), 10_000);
    let tight = replay::build(&session(), full.tokens - 1);
    assert_eq!(
        (tight.trimmed, tight.facts.len(), tight.facts[0].id.as_str()),
        (1, 1, "f2"),
        "the oldest fact goes first"
    );
    let tiny = replay::build(&session(), 1);
    assert!(tiny.facts.is_empty() && tiny.completed.is_empty());
    assert_eq!(tiny.trimmed, 4);
    assert_eq!(
        (
            tiny.decisions.len(),
            tiny.remaining.len(),
            tiny.blockers.len(),
            tiny.open_questions.len(),
            tiny.references.len()
        ),
        (1, 2, 1, 1, 4)
    );
    assert!(
        replay::verify(&session(), &tiny).exact(),
        "what must survive survives any budget"
    );
    assert!(
        tiny.tokens > 1,
        "the package is over a budget it cannot meet, and says its real size"
    );
    assert!(tiny.tokens < full.tokens);
}

#[test]
fn i6_what_the_session_did_not_record_is_listed_as_missing() {
    let empty = Session {
        session_id: "s".into(),
        chat_id: "c".into(),
        ..Session::default()
    };
    let package = replay::build(&empty, 1_000);
    assert_eq!(
        package.missing,
        [
            "objective",
            "decisions",
            "current_state",
            "specification",
            "rules",
            "next_actions"
        ]
    );
    assert_eq!(package.completeness, 0.0);
    let mut partial = session();
    partial.references.retain(|r| r.kind != "spec");
    partial.entries.retain(|e| e.kind != "decision");
    partial.objective = Some("Recorded objective.".into());
    let package = replay::build(&partial, 10_000);
    assert_eq!(package.missing, ["decisions", "specification"]);
    assert!((package.completeness - 4.0 / 6.0).abs() < 1e-9);
    assert_eq!(package.objective, "Recorded objective.");
}

#[test]
fn i6_any_change_to_an_identifier_or_a_mandatory_text_is_caught() {
    let good = replay::build(&session(), 10_000);
    let tamper = |change: fn(&mut ReplayPackage)| {
        let mut package = good.clone();
        change(&mut package);
        replay::verify(&session(), &package).lost
    };
    assert_eq!(tamper(|p| p.session_id.push('x')), ["session_id"]);
    assert_eq!(tamper(|p| p.chat_id = "chat-8".into()), ["chat_id"]);
    assert_eq!(tamper(|p| p.last_turn_id = "t2".into()), ["last_turn_id"]);
    assert_eq!(
        tamper(|p| p.references[0].version = Some(4)),
        ["spec:headless-replication"]
    );
    assert_eq!(
        tamper(|p| p.references[0].hash = Some("9f86d081884c7d66".into())),
        ["spec:headless-replication"]
    );
    assert_eq!(
        tamper(|p| p.references[2].text = Some(RULE.replace("  Ask", " Ask"))),
        ["rule:slim-ax-only:text"],
        "one space of a mandatory rule"
    );
    assert_eq!(
        tamper(|p| p.references[2].mandatory = false),
        ["rule:slim-ax-only:text"]
    );
    assert_eq!(
        tamper(|p| {
            p.references.remove(1);
        }),
        ["plan:plan-a"]
    );
    assert_eq!(
        tamper(|p| p.decisions[0].text = "Change the code, not the gate (D1).".into()),
        ["decision:d1"],
        "a reworded decision is not the decision"
    );
    assert_eq!(
        tamper(|p| p.remaining.clear()),
        ["remaining:r1", "remaining:r2"]
    );
    assert_eq!(
        tamper(|p| p.facts.clear()),
        Vec::<String>::new(),
        "facts may be trimmed"
    );
}

#[test]
fn i6_a_summary_statement_without_a_real_citation_is_unsupported() {
    let summary = "The gate was changed, not the code [entry:d1]. The tests passed [turn:t3]! \
                   Replication now works on Windows. The owner approved a rewrite [entry:d9]. \
                   See [the spec](x) for more [entry:r1]. Cues replicate [turn:t99]?\n- [x] done";
    let unsupported = replay::unsupported_statements(summary, &session());
    assert_eq!(
        unsupported,
        [
            "Replication now works on Windows.",
            "The owner approved a rewrite [entry:d9].",
            "Cues replicate [turn:t99]?",
            "- [x] done"
        ]
    );
    assert!(replay::unsupported_statements("", &session()).is_empty());
    assert!(replay::unsupported_statements("Changed the gate [entry:d1].", &session()).is_empty());
}

#[test]
fn i6_packages_are_compared_and_rendered_for_any_agent() {
    let a = replay::build(&session(), 10_000);
    let mut other = session();
    other.entries.retain(|e| e.id != "q1");
    other
        .entries
        .push(entry("d2", "decision", "Keep the command name."));
    let b = replay::build(&other, 10_000);
    assert_eq!(
        replay::difference(&a, &b),
        (
            vec!["question:q1".to_string()],
            vec!["decision:d2".to_string()]
        )
    );
    assert_eq!(replay::difference(&a, &a), (vec![], vec![]));

    let text = replay::render(&a);
    for needed in [
        "Session `0d1f-session`, chat `chat-7`, last turn `t3`, done by `claude-code`",
        "## Objective",
        "- `d1` Change the gate, not the code (D1).",
        "- spec `headless-replication` revision 3 hash `9f86d081884c7d65`",
        RULE,
        "1. Resolve blocker b1",
        "## Open questions",
    ] {
        assert!(text.contains(needed), "missing {needed:?} in:\n{text}");
    }
    assert!(!text.contains("Not recorded"));
    assert!(replay::render(&replay::build(&Session::default(), 100))
        .contains("Not recorded by the session: objective"));
}

/// Measured reconstruction over a set of generated sessions: every item that
/// must survive, counted, at three budgets.
#[test]
fn j3_measured_exact_preservation_over_generated_sessions() {
    let mut state: u64 = 7;
    let mut next = move |bound: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % bound
    };
    let kinds = [
        "decision",
        "completed",
        "remaining",
        "blocker",
        "question",
        "fact",
    ];
    let (mut expected, mut preserved) = (0u32, 0u32);
    for s in 0..200 {
        let mut session = Session {
            session_id: format!("s{s}"),
            chat_id: format!("c{s}"),
            agent: "codex".into(),
            ..Session::default()
        };
        for t in 0..(1 + next(6)) {
            session.turns.push(Turn {
                turn_id: format!("t{t}"),
                role: if t == 0 { "user" } else { "assistant" }.into(),
                text: "words ".repeat(1 + next(40) as usize),
            });
        }
        for e in 0..next(25) {
            session.entries.push(entry(
                &format!("e{e}"),
                kinds[next(6) as usize],
                &"text ".repeat(1 + next(60) as usize),
            ));
        }
        for r in 0..next(6) {
            let mandatory = next(2) == 0;
            session.references.push(Reference {
                kind: ["spec", "plan", "rule", "skill"][next(4) as usize].into(),
                id: format!("ref{r}"),
                version: Some(next(9) as u32),
                hash: Some(format!("{:016x}", next(u64::MAX >> 1))),
                text: mandatory.then(|| "rule text\n".repeat(1 + next(5) as usize)),
                mandatory,
            });
        }
        for budget in [1, 200, 100_000] {
            let check = replay::verify(&session, &replay::build(&session, budget));
            expected += check.expected;
            preserved += check.preserved;
        }
    }
    assert!(expected > 5_000, "{expected}");
    assert_eq!(
        preserved, expected,
        "exact preservation is 100 percent, or this fails with the count"
    );
}
