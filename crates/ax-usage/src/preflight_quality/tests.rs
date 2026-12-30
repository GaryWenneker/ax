use super::*;

const REPLY: &str = "# Ax context

Project: `/p/app`

<ax_policy note=\"Team rules\">
## Rules (matched for this prompt)

### [CRITICAL] build-gate

# Build gate
Run the build after every commit.

## Forbidden
- skipping tests

### [WARNING] docs-map

# Docs map
Where the docs live.

## Skills (matched for this prompt)

### skill: old-coder

The loop.
</ax_policy>
<ax_policy_refs note=\"names only\">
- english-only (CRITICAL): English only
- modal-forms (CRITICAL): Modals for forms
</ax_policy_refs>

## Relevant memories — ax_recall by ID for full content

- mem_1234abcd [decision] Admin lists are virtual
- mem_9999zzzz [lesson] Never move .ax

### Indexed source: crates/ax-admin/src/server.rs:10-40
Selection: graph (freshness: fresh)
````text
fn serve() {}
````
<ax_session_context>
Already answered in this conversation.
- ax_explore how logs work files=crates/ax-mcp/src/tools.rs id=c_abc123
</ax_session_context>
<ax_chat session=axs_1>Pass the session.</ax_chat>
<ax_left_out>Left out: spec (ax spec show).</ax_left_out>
";

fn kinds(items: &[InjectItem]) -> Vec<String> {
    items.iter().map(InjectItem::key).collect()
}

#[test]
fn a_reply_splits_into_its_items() {
    let items = parse_inject(REPLY);
    assert_eq!(
        kinds(&items),
        vec![
            "rule:build-gate",
            "rule:docs-map",
            "skill:old-coder",
            "ref:english-only",
            "ref:modal-forms",
            "memory:mem_1234abcd",
            "memory:mem_9999zzzz",
            "source:crates/ax-admin/src/server.rs:10-40",
            "ctx:c_abc123",
            "meta:ax_chat",
            "meta:ax_left_out",
        ]
    );
    // A rule body runs to the next item, its own `##` headings included.
    let gate = &items[0];
    assert!(
        gate.chars > "### [CRITICAL] build-gate".len() as i64 + 40,
        "{gate:?}"
    );
    assert_eq!(items[7].files, vec!["crates/ax-admin/src/server.rs"]);
    assert_eq!(items[8].files, vec!["crates/ax-mcp/src/tools.rs"]);
    // Every item is counted: the items never take more than the reply.
    let sum: i64 = items.iter().map(|i| i.chars).sum();
    assert!(sum <= REPLY.len() as i64 + 1, "{sum} > {}", REPLY.len());
}

#[test]
fn always_apply_policy_is_sized_but_not_scored() {
    let reply = "<ax_policy note=\"x\">
## Rules (always apply)

### [CRITICAL] english-only

# English only
Write English.

## Skills (always apply)

### skill: old-coder

A long loop body that goes with every turn.

## Rules (matched for this prompt)

### [CRITICAL] modal-forms

# Modals
Forms open in a modal.
</ax_policy>
";
    let items = parse_inject(reply);
    assert_eq!(
        kinds(&items),
        [
            "policy:english-only",
            "policy:old-coder",
            "rule:modal-forms"
        ]
    );
    assert!(!items[0].scored() && !items[1].scored() && items[2].scored());
    let later = vec![call(1, "ax_search", "{\"query\": \"unrelated\"}", 50)];
    let (q, verdicts, _) = score(&items, &[], &later, &[], 0, None);
    // One scored item, unused: relevance 0 and its characters are the noise; the
    // always-apply policy is neither, but its share is reported.
    assert_eq!(q.items, 1);
    assert_eq!(q.relevance, Some(0.0));
    let policy: i64 = items[..2].iter().map(|i| i.chars).sum();
    assert_eq!(q.policy_chars, policy);
    assert_eq!(q.noise_chars, items[2].chars);
    assert!(q.policy_share.unwrap() > 0.5, "{q:?}");
    assert!(verdicts
        .iter()
        .filter(|v| v.kind == "policy")
        .all(|v| !v.scored && !v.used));
    // A later reply without an always section scores its rules again.
    assert_eq!(
        kinds(&parse_inject(
            "<ax_policy>\n### [CRITICAL] a-rule\nbody\n</ax_policy>\n"
        )),
        ["rule:a-rule"]
    );
}

#[test]
fn tags_mentioned_inside_a_body_are_not_blocks() {
    let text =
        "<ax_policy>\n### [CRITICAL] a-rule\nRead `<ax_session_context>` first.\n</ax_policy>\n";
    assert_eq!(kinds(&parse_inject(text)), vec!["rule:a-rule"]);
}

#[test]
fn only_a_preflight_gets_a_manifest_and_it_round_trips() {
    assert_eq!(manifest_json("ax_explore", REPLY), None);
    assert_eq!(manifest_json("ax_preflight", "   "), None);
    let raw = manifest_json("ax_preflight", REPLY).unwrap();
    assert_eq!(manifest_from_json(&raw), parse_inject(REPLY));
    // Compact: short keys, files only where there are some.
    assert!(
        raw.contains("\"k\":\"rule\"") && !raw.contains("\"f\":[]"),
        "{raw}"
    );
}

#[test]
fn targets_come_from_json_arguments_and_command_lines() {
    assert_eq!(
        call_targets("{\n  \"id\": \"c_ABC123\",\n  \"limit\": 3\n}"),
        vec!["c_abc123"]
    );
    assert_eq!(
        call_targets("{\"paths\": [\"a.rs\", \"b.rs\"], \"name\": \"Serve\"}"),
        vec!["serve", "a.rs", "b.rs"]
    );
    assert_eq!(
        call_targets("recall --cue admin-lists"),
        vec!["admin-lists"]
    );
    assert!(call_targets("status").is_empty());
}

#[test]
fn the_used_list_is_read_from_arguments_and_flags() {
    assert_eq!(
        used_list("{\"used\": \"rule:A, skill:b\"}"),
        vec!["rule:a", "skill:b"]
    );
    assert_eq!(used_list("{\"used\": [\"ctx:c_1\"]}"), vec!["ctx:c_1"]);
    assert_eq!(
        used_list("preflight --prompt x --used rule:x,skill:y"),
        vec!["rule:x", "skill:y"]
    );
    assert!(used_list("{\"prompt\": \"x\"}").is_empty());
}

fn call(id: i64, tool: &str, request: &str, tokens: i64) -> LaterCall {
    LaterCall {
        id,
        tool: tool.into(),
        request: request.into(),
        tokens,
        empty: false,
    }
}

#[test]
fn a_turn_with_no_later_call_is_not_scored() {
    // The agent may have used every item with its own tools: nothing shows it.
    let items = parse_inject(REPLY);
    let (q, _, missing) = score(&items, &[], &[], &[], 0, None);
    assert!(!q.observed);
    assert_eq!(q.evidence, "none");
    assert_eq!(
        q.items, 7,
        "two rule pointers count for neither noise nor relevance"
    );
    assert_eq!((q.relevance, q.noise, q.missing_ratio), (None, None, None));
    assert!(missing.is_empty());
    assert!(q.injected_chars > 0, "the size is still measured");
}

#[test]
fn nothing_used_scores_zero_relevance_and_all_noise() {
    let items = parse_inject(REPLY);
    let later = [call(30, "ax_status", "{}", 50)];
    let (q, verdicts, missing) = score(&items, &[], &later, &[], 0, None);
    assert!(q.observed);
    assert_eq!(q.items, 7, "meta lines and rule pointers are not rated");
    assert_eq!(q.evidence, "ax calls");
    assert_eq!(q.used_items, 0);
    assert_eq!(q.relevance, Some(0.0));
    // Every rated item is noise; the rule pointers are policy overhead.
    assert!(q.noise.unwrap() > 0.7, "{q:?}");
    assert!(q.policy_chars > 0, "{q:?}");
    assert_eq!(q.missing_ratio, None, "nothing needed, nothing missing");
    assert!(missing.is_empty());
    assert!(verdicts.iter().all(|v| !v.used));
}

#[test]
fn each_way_of_using_an_item_counts() {
    let items = parse_inject(REPLY);
    let later = vec![
        call(10, "ax_expand", "{\"id\": \"c_abc123\"}", 400),
        call(11, "ax_rules", "{\"name\": \"modal-forms\"}", 300),
        call(12, "ax_recall", "{\"id\": \"mem_1234abcd\"}", 200),
        call(
            13,
            "ax_guard",
            "{\"path\": \"crates/ax-admin/src/server.rs\", \"operation\": \"write\"}",
            50,
        ),
        call(14, "ax_skill", "skill old-coder", 900),
    ];
    let (q, verdicts, missing) = score(&items, &[], &later, &["rule:build-gate".into()], 0, None);
    let how = |key: &str| {
        verdicts
            .iter()
            .find(|v| format!("{}:{}", v.kind, v.id) == key)
            .and_then(|v| v.how.clone())
    };
    assert_eq!(how("ctx:c_abc123").as_deref(), Some("expanded"));
    assert_eq!(how("ref:modal-forms").as_deref(), Some("opened"));
    assert_eq!(how("memory:mem_1234abcd").as_deref(), Some("recalled"));
    assert_eq!(
        how("source:crates/ax-admin/src/server.rs:10-40").as_deref(),
        Some("edited its file")
    );
    assert_eq!(
        how("skill:old-coder").as_deref(),
        Some("opened"),
        "a command line names it"
    );
    assert_eq!(how("rule:build-gate").as_deref(), Some("reported used"));
    assert_eq!(how("rule:docs-map"), None);
    assert_eq!(q.used_items, 5, "the used rule pointer is not rated");
    assert_eq!(q.relevance, Some(round3(5.0 / 7.0)));
    assert!(
        missing.is_empty(),
        "every fetch matched something: {missing:?}"
    );
    assert_eq!(q.missing_ratio, Some(0.0));
    assert_eq!(q.turn_calls, 5);
}

#[test]
fn fetches_that_match_nothing_are_missing_once_each() {
    let items = parse_inject(REPLY);
    let later = vec![
        call(
            20,
            "ax_explore",
            "{\"query\": \"how the call log pages\"}",
            3_000,
        ),
        call(
            21,
            "ax_explore",
            "{\"query\": \"how the call log pages\"}",
            3_000,
        ),
        call(22, "ax_node", "{\"name\": \"logs_tool\"}", 1_200),
        // Not a fetch: never missing.
        call(23, "ax_sessions", "{\"action\": \"list\"}", 100),
        // A fetch with no target (a plain list): not counted.
        call(24, "ax_rules", "{}", 100),
        // A fetch of what was injected: a use, not missing.
        call(25, "ax_recall", "{\"cue\": \"mem_9999zzzz\"}", 80),
    ];
    let (q, _, missing) = score(&items, &[], &later, &[], 0, None);
    assert_eq!(
        missing
            .iter()
            .map(|m| (m.call_id, m.tool.as_str()))
            .collect::<Vec<_>>(),
        vec![(20, "ax_explore"), (22, "ax_node")]
    );
    assert_eq!(q.missing, 2);
    assert_eq!(q.missing_tokens, 4_200);
    assert_eq!(q.used_items, 1);
    assert_eq!(q.missing_ratio, Some(round3(2.0 / 3.0)));
}

#[test]
fn fetches_that_found_nothing_are_not_missing() {
    let items = parse_inject(REPLY);
    let mut none = call(40, "ax_search", "{\"query\": \"plan_history\"}", 20);
    none.empty = true;
    let later = vec![
        none,
        call(41, "ax_search", "{\"query\": \"sync_changed\"}", 60),
    ];
    let (q, _, missing) = score(&items, &[], &later, &[], 0, None);
    assert_eq!(
        missing.iter().map(|m| m.call_id).collect::<Vec<_>>(),
        vec![41]
    );
    assert_eq!(q.empty_fetches, 1);
    assert!(empty_reply("Search: plan_history\n(no matches)"));
    assert!(empty_reply("No memories match '2026-11-30'."));
    assert!(!empty_reply(
        "Search: sync_changed (1)\n- crates/a.rs::sync_changed"
    ));
}

#[test]
fn repeats_in_one_reply_and_bodies_sent_again_are_duplicates() {
    let body = "x".repeat(300);
    let text = format!("<ax_policy>\n### [CRITICAL] a\n{body}\n### [CRITICAL] a\n{body}\n### [CRITICAL] b\nshort\n</ax_policy>\n");
    let items = parse_inject(&text);
    let (q, verdicts, _) = score(&items, &[], &[], &[], 0, None);
    assert_eq!(verdicts.iter().filter(|v| v.duplicate).count(), 1);
    assert!(q.duplicate_chars >= 300);

    // The previous preflight sent `a` with its body: sending it again is a duplicate,
    // even when this turn used it. A short pointer sent again is not.
    let earlier = parse_inject(&format!(
        "<ax_policy>\n### [CRITICAL] a\n{body}\n### [CRITICAL] b\nshort\n</ax_policy>\n"
    ));
    let now = parse_inject(&format!(
        "<ax_policy>\n### [CRITICAL] a\n{body}\n### [CRITICAL] b\nshort\n</ax_policy>\n"
    ));
    let (q, verdicts, _) = score(
        &now,
        &earlier,
        &[call(1, "ax_rules", "{\"name\": \"a\"}", 10)],
        &[],
        0,
        None,
    );
    let a = verdicts.iter().find(|v| v.id == "a").unwrap();
    assert!(a.used && a.duplicate);
    assert!(!verdicts.iter().find(|v| v.id == "b").unwrap().duplicate);
    assert_eq!(
        q.noise_chars,
        q.duplicate_chars + verdicts.iter().find(|v| v.id == "b").unwrap().chars
    );
}

#[test]
fn rule_pointers_are_policy_overhead_not_noise() {
    // A prompt that matched nothing: the reply is pointers and protocol only.
    let reply = "<ax_policy_refs note=\"names only\">
- english-only (CRITICAL): English only
- utf8-no-bom (CRITICAL): UTF-8 without BOM
- modal-forms (CRITICAL): Modals for forms
</ax_policy_refs>
<ax_chat session=axs_1>Pass the session.</ax_chat>
<ax_left_out>Left out: spec (ax spec show).</ax_left_out>
";
    let items = parse_inject(reply);
    assert!(items.iter().any(|i| i.kind == "ref"), "{items:?}");
    let later = [call(1, "ax_status", "{}", 10)];
    let (q, _, _) = score(&items, &[], &later, &[], 0, None);
    assert_eq!(q.noise, Some(0.0), "{q:?}");
    assert_eq!(q.noise_chars, 0);
    let refs: i64 = items
        .iter()
        .filter(|i| i.kind == "ref")
        .map(|i| i.chars)
        .sum();
    assert_eq!(q.policy_chars, refs);
    assert!(q.policy_share.unwrap() > 0.0);
    // Opening a pointer still shows as its use.
    let opened = [call(2, "ax_rules", "{\"name\": \"modal-forms\"}", 10)];
    let (_, verdicts, _) = score(&items, &[], &opened, &[], 0, None);
    assert!(verdicts.iter().any(|v| v.id == "modal-forms" && v.used));
}

#[test]
fn noise_is_measured_against_what_the_agent_got() {
    let items = parse_inject(REPLY);
    let all: i64 = items.iter().map(|i| i.chars).sum();
    let later = [call(1, "ax_status", "{}", 10)];
    let (alone, _, _) = score(&items, &[], &later, &[], 0, None);
    let (bigger, _, _) = score(&items, &[], &later, &[], all * 2, None);
    assert_eq!(alone.injected_chars, all);
    assert_eq!(bigger.injected_chars, all * 2);
    assert!(bigger.noise.unwrap() < alone.noise.unwrap());
}

#[test]
fn days_and_weeks_start_at_utc_midnight_and_on_monday() {
    // 2026-12-10 is a Thursday.
    let thursday_noon = 20_797 * 86_400_000 + 12 * 3_600_000;
    let day = bucket_start(thursday_noon, false);
    assert_eq!(day % 86_400_000, 0);
    assert!(thursday_noon - day < 86_400_000);
    let week = bucket_start(thursday_noon, true);
    assert_eq!((day - week) / 86_400_000, 3);
    assert_eq!(bucket_start(week, true), week);
}

fn row(id: i64, at: i64, agent: &str, relevance: Option<f64>, noise: f64) -> QualityRow {
    QualityRow {
        id,
        at,
        session_id: None,
        agent: agent.into(),
        transport: "mcp".into(),
        prompt: None,
        tokens: 1_000,
        chars: 4_000,
        duration_ms: Some(100),
        gate_noise: None,
        partial: false,
        quality: Quality {
            relevance,
            noise: Some(noise),
            ..Quality::default()
        },
    }
}

#[test]
fn the_trend_averages_per_slice_and_agent() {
    let day = 86_400_000;
    let rows = vec![
        row(1, 0, "claude", Some(0.5), 0.2),
        row(2, 10, "claude", Some(1.0), 0.4),
        row(3, 20, "cursor", None, 0.6),
        row(4, day + 5, "claude", Some(0.0), 1.0),
    ];
    let by_agent = trend(&rows, false, true);
    assert_eq!(by_agent.len(), 3);
    assert_eq!(by_agent[0].agent, "claude");
    assert_eq!(by_agent[0].averages.relevance, Some(0.75));
    assert_eq!(by_agent[0].averages.noise, Some(0.3));
    assert_eq!(
        by_agent[1].averages.relevance, None,
        "no scored items, no relevance"
    );
    let all = trend(&rows, false, false);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].averages.calls, 3);
    assert_eq!(all[1].start, day);
}

#[tokio::test]
async fn the_call_log_is_scored_per_turn_and_session() {
    use crate::savings::{record_mcp_call, McpCallRecord};
    let _env = crate::store::UsageDbEnv::new().await;
    let record = |tool: &str, session: &str, request: &str, text: &str| McpCallRecord {
        tool: tool.into(),
        project: Some("/p/app".into()),
        response_chars: text.len().max(10) as i64,
        response_tokens_est: (text.len() / 4).max(5) as i64,
        counterfactual_files: None,
        counterfactual_exact_files: None,
        counterfactual_tokens_est: None,
        tokens_saved_est: None,
        duration_ms: Some(120),
        ok: true,
        savings_eligible: false,
        response_preview: Some(text.into()),
        counterfactual_preview: None,
        transport: "mcp".into(),
        internal: false,
        request_preview: Some(request.into()),
        session_id: Some(session.into()),
        prompt: None,
        follow_up: None,
        noise_ratio: None,
        inject_items: manifest_json(tool, text),
    };
    let rec = |r| async move { record_mcp_call(r).await.unwrap() };
    // A rule with a body long enough to count as a duplicate when it is sent again.
    let long = REPLY.replace(
        "Run the build after every commit.",
        &"Run the build after every commit. ".repeat(10),
    );
    rec(record(
        "ax_preflight",
        "s1",
        "{\"prompt\": \"fix the server\"}",
        &long,
    ))
    .await;
    rec(record("ax_expand", "s1", "{\"id\": \"c_abc123\"}", "body")).await;
    rec(record(
        "ax_explore",
        "s1",
        "{\"query\": \"retention\"}",
        "answer",
    ))
    .await;
    // Another session's calls are not this turn's.
    rec(record("ax_rules", "s2", "{\"name\": \"docs-map\"}", "rule")).await;
    // The next preflight of s1 ends the turn and reports what it used.
    rec(record(
        "ax_preflight",
        "s1",
        "{\"prompt\": \"next\", \"used\": \"rule:build-gate\"}",
        &long,
    ))
    .await;
    rec(record("ax_rules", "s1", "{\"name\": \"docs-map\"}", "rule")).await;

    let pool = crate::store::open_pool().await.unwrap();
    assert_eq!(quality_count_in(&pool, "/p/app", 0, None).await.unwrap(), 2);
    assert_eq!(
        quality_count_in(&pool, "/p/other", 0, None).await.unwrap(),
        0
    );
    let rows = quality_window_in(&pool, "/p/app", 0, None, 0, 10)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    let (newest, first) = (&rows[0], &rows[1]);
    assert!(!first.partial, "a stored manifest is complete");
    assert_eq!(
        first.quality.used_items, 2,
        "expanded ctx + reported rule: {first:?}"
    );
    assert_eq!(first.quality.missing, 1, "the explore matched nothing");
    assert_eq!(first.quality.turn_calls, 2);
    // The second preflight resent every body of the first: they are duplicates.
    assert!(newest.quality.duplicate_chars > 0);
    assert_eq!(newest.quality.used_items, 1, "its turn opened docs-map");

    let detail = quality_call_in(&pool, "/p/app", first.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detail.next_preflight, Some(newest.id));
    assert_eq!(detail.missing_fetches[0].tool, "ax_explore");
    assert!(detail.injected.iter().any(|v| v.id == "c_abc123" && v.used));
    assert!(quality_call_in(&pool, "/p/other", first.id)
        .await
        .unwrap()
        .is_none());

    // Without a manifest the kept preview is read, and the row says so.
    sqlx::query("UPDATE mcp_call_log SET inject_items = NULL")
        .execute(&pool)
        .await
        .unwrap();
    let rows = quality_window_in(&pool, "/p/app", 0, None, 0, 10)
        .await
        .unwrap();
    assert!(rows.iter().all(|r| r.partial));
    assert_eq!(rows[1].quality.used_items, 2);

    let all = quality_rows_since_in(&pool, "/p/app", 0, 1_000)
        .await
        .unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(trend(&all, true, false)[0].averages.calls, 2);

    // A settled call is scored once: later reads take its score from the store.
    sqlx::query("UPDATE mcp_call_log SET created_at = created_at - 3600000")
        .execute(&pool)
        .await
        .unwrap();
    let scored = quality_window_in(&pool, "/p/app", 0, None, 0, 10)
        .await
        .unwrap();
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM preflight_quality_score")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept, 2);
    sqlx::query("UPDATE mcp_call_log SET response_preview = NULL")
        .execute(&pool)
        .await
        .unwrap();
    let again = quality_window_in(&pool, "/p/app", 0, None, 0, 10)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&again).unwrap(),
        serde_json::to_value(&scored).unwrap(),
        "the stored scores, in the same order"
    );
}

#[tokio::test]
async fn turn_finish_used_feedback_scores_the_turn_without_a_next_preflight() {
    use crate::savings::{record_mcp_call, McpCallRecord};
    let _env = crate::store::UsageDbEnv::new().await;
    record_mcp_call(McpCallRecord {
        tool: "ax_preflight".into(),
        project: Some("/p/app".into()),
        response_chars: REPLY.len() as i64,
        response_tokens_est: (REPLY.len() / 4) as i64,
        counterfactual_files: None,
        counterfactual_exact_files: None,
        counterfactual_tokens_est: None,
        tokens_saved_est: None,
        duration_ms: Some(50),
        ok: true,
        savings_eligible: false,
        response_preview: Some(REPLY.into()),
        counterfactual_preview: None,
        transport: "cli".into(),
        internal: false,
        request_preview: Some("{\"prompt\": \"fix the server\"}".into()),
        session_id: Some("copilot-1".into()),
        prompt: None,
        follow_up: None,
        noise_ratio: None,
        inject_items: manifest_json("ax_preflight", REPLY),
    })
    .await
    .unwrap();
    // A hook-driven agent: no later ax call, only `ax turn finish --used`, sent twice.
    for _ in 0..2 {
        record_turn_feedback(
            std::path::Path::new("/p/app"),
            "copilot-1",
            "t1",
            &["rule:build-gate".into(), "skill:old-coder".into()],
        )
        .await
        .unwrap();
    }
    let pool = crate::store::open_pool().await.unwrap();
    let sent: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_call_log WHERE tool = ?1")
        .bind(TURN_FEEDBACK_TOOL)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sent, 1, "a replayed finish is recorded once");
    let rows = quality_window_in(&pool, "/p/app", 0, None, 0, 10)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "the feedback row is not a preflight");
    let q = &rows[0].quality;
    assert_eq!(q.used_items, 2, "{q:?}");
    assert_eq!(q.turn_calls, 0, "feedback is not a call of the turn: {q:?}");
}

/// Scores a copy of a real usage database, opened read-only:
/// `AX_PQ_DB=<copy> AX_PQ_PROJECTS=/a,/b cargo test -p ax-usage --lib real_copy -- --ignored --nocapture`.
#[tokio::test]
#[ignore]
async fn real_copy() {
    use sqlx::sqlite::SqliteConnectOptions;
    use std::str::FromStr;
    let Ok(path) = std::env::var("AX_PQ_DB") else {
        return;
    };
    let opts = SqliteConnectOptions::from_str(&format!("sqlite://{path}"))
        .unwrap()
        .read_only(true);
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await
        .unwrap();
    let since = chrono::Utc::now().timestamp_millis() - 7 * 86_400_000;
    let mut all = Vec::new();
    for project in std::env::var("AX_PQ_PROJECTS")
        .unwrap_or_default()
        .split(',')
        .filter(|p| !p.is_empty())
    {
        let rows = quality_rows_since_in(&pool, project, since, 5_000)
            .await
            .unwrap();
        let refs: Vec<&QualityRow> = rows.iter().collect();
        println!("{project}: {:?}", averages(&refs));
        all.extend(rows.into_iter().map(|r| (project.to_string(), r)));
    }
    let refs: Vec<&QualityRow> = all.iter().map(|(_, r)| r).collect();
    println!("ALL: {:?}", averages(&refs));
    let agents: BTreeSet<&str> = refs.iter().map(|r| r.agent.as_str()).collect();
    for a in agents {
        let rows: Vec<&QualityRow> = refs.iter().copied().filter(|r| r.agent == a).collect();
        println!("agent {a}: {:?}", averages(&rows));
    }
    let mut worst: Vec<&(String, QualityRow)> =
        all.iter().filter(|(_, r)| r.quality.items > 0).collect();
    let bad = |r: &QualityRow| {
        (1.0 - r.quality.relevance.unwrap_or(1.0))
            + r.quality.missing_ratio.unwrap_or(0.0)
            + r.quality.noise.unwrap_or(0.0)
    };
    worst.sort_by(|a, b| bad(&b.1).partial_cmp(&bad(&a.1)).unwrap());
    for (project, r) in worst.iter().take(3) {
        let d = quality_call_in(&pool, project, r.id)
            .await
            .unwrap()
            .unwrap();
        println!(
            "WORST #{} {} agent={} partial={} tokens={} ms={:?} {:?}\n  prompt={:?}\n  unused={:?}\n  missing={:?}",
            r.id, project, r.agent, r.partial, r.tokens, r.duration_ms, r.quality,
            r.prompt.as_deref().map(|p| p.chars().take(120).collect::<String>()),
            d.injected.iter().filter(|v| v.scored && !v.used).map(|v| format!("{}:{}", v.kind, v.id)).collect::<Vec<_>>(),
            d.missing_fetches.iter().map(|m| format!("{} {}", m.tool, m.target)).collect::<Vec<_>>(),
        );
    }
}

fn turn_of(read: &[&str], edited: &[&str], searches: &[&str], text: &str) -> TurnEvidence {
    TurnEvidence {
        terms: HashMap::new(),
        activity: TurnActivity {
            read: read.iter().map(|s| s.to_string()).collect(),
            edited: edited.iter().map(|s| s.to_string()).collect(),
            searches: searches.iter().map(|s| s.to_string()).collect(),
            tool_calls: (read.len() + edited.len() + searches.len()) as i64,
            text: text.to_lowercase(),
        },
    }
}

#[test]
fn a_transcript_turn_scores_a_call_without_later_ax_calls() {
    let items = parse_inject(REPLY);
    let turn = turn_of(
        &[
            "/Users/x/repo/crates/ax-admin/src/server.rs",
            "/Users/x/repo/crates/other/src/lib.rs",
        ],
        &[],
        &["fn main /Users/x/repo"],
        "I keep Modal Forms in mind and follow old-coder.",
    );
    let (q, verdicts, missing) = score(&items, &[], &[], &[], 0, Some(&turn));
    assert!(q.observed);
    assert_eq!(q.evidence, "transcript");
    assert_eq!((q.read_files, q.edited_files), (2, 0));
    let how = |key: &str| {
        verdicts
            .iter()
            .find(|v| format!("{}:{}", v.kind, v.id) == key)
            .and_then(|v| v.how.clone())
    };
    assert_eq!(
        how("source:crates/ax-admin/src/server.rs:10-40").as_deref(),
        Some("read its file")
    );
    assert_eq!(how("skill:old-coder").as_deref(), Some("named in the turn"));
    assert_eq!(
        how("ref:modal-forms").as_deref(),
        Some("named in the turn"),
        "spaced form"
    );
    assert_eq!(how("rule:docs-map"), None);
    assert!(q.relevance.unwrap() > 0.0);
    let targets: Vec<&str> = missing.iter().map(|m| m.tool.as_str()).collect();
    assert_eq!(
        targets,
        vec!["Read", "Search"],
        "the uncovered read and the search: {missing:?}"
    );
    assert!(missing[0].target.contains("other/src/lib.rs"));
}

#[test]
fn an_edit_beats_a_read_and_scratch_reads_are_not_missing() {
    let items = parse_inject(REPLY);
    let turn = turn_of(
        &[
            "/r/crates/ax-admin/src/server.rs",
            "/private/tmp/x/scratch.txt",
            "/Users/g/.claude/memory/a.md",
        ],
        &["/r/crates/ax-admin/src/server.rs"],
        &[],
        "",
    );
    let (q, verdicts, missing) = score(&items, &[], &[], &[], 0, Some(&turn));
    let v = verdicts.iter().find(|v| v.kind == "source").unwrap();
    assert_eq!(v.how.as_deref(), Some("edited its file"));
    assert!(missing.is_empty(), "{missing:?}");
    assert_eq!(q.missing_ratio, Some(0.0));
}

#[test]
fn an_empty_transcript_turn_is_no_evidence() {
    let items = parse_inject(REPLY);
    let turn = TurnEvidence::default();
    let (q, _, _) = score(&items, &[], &[], &[], 0, Some(&turn));
    assert_eq!(q.evidence, "none");
    assert_eq!(q.relevance, None);
}

#[test]
fn a_rule_counts_as_used_when_the_turn_repeats_one_of_its_own_terms() {
    let inject = "<ax_policy>\n## Rules (matched for this prompt)\n### [CRITICAL] modal-forms\nUse `ModalShell` from `components/ModalShell.tsx`.\n### [CRITICAL] web-ui-rebuild\nRun `npm run build` then `cargo build --release -p ax-cli`.\n### [CRITICAL] other\nNothing `special-term-x` here.\n</ax_policy>\n";
    let items = parse_inject(inject);
    let terms = item_terms(inject);
    assert!(
        terms["rule:modal-forms"].contains(&"modalshell".to_string()),
        "{terms:?}"
    );
    let ev = TurnEvidence {
        terms,
        activity: TurnActivity {
            tool_calls: 1,
            text: "edit {\"new_string\":\"<modalshell title=x>\"}\n".into(),
            ..TurnActivity::default()
        },
    };
    let (q, verdicts, _) = score(&items, &[], &[], &[], 0, Some(&ev));
    let how = |id: &str| {
        verdicts
            .iter()
            .find(|v| v.id == id)
            .and_then(|v| v.how.clone())
    };
    assert_eq!(how("modal-forms").as_deref(), Some("used `modalshell`"));
    assert_eq!(how("web-ui-rebuild"), None);
    assert_eq!(how("other"), None);
    assert_eq!(q.used_items, 1);
    assert_eq!(q.relevance, Some(round3(1.0 / 3.0)));
}

#[test]
fn a_term_in_many_items_shows_nothing() {
    let inject = "<ax_policy>\n### [CRITICAL] a\n`ax_preflight` first\n### [CRITICAL] b\n`ax_preflight` again\n### [CRITICAL] c\nand `ax_preflight`\n</ax_policy>\n";
    let terms = item_terms(inject);
    assert!(terms.values().all(|t| t.is_empty()), "{terms:?}");
}

#[test]
fn a_path_with_a_line_number_is_a_term_of_its_file() {
    let inject =
        "<ax_code>\n- `recall` — crates/ax-memory/src/store.rs:120 (function)\n</ax_code>\n";
    let terms = item_terms(inject);
    let all: Vec<&String> = terms.values().flatten().collect();
    assert!(
        all.iter()
            .any(|t| t.as_str() == "crates/ax-memory/src/store.rs"),
        "{all:?}"
    );
}

/// Times the trend's scoring on a copy of a real usage.db: set AX_PQ_BENCH_DB.
#[tokio::test]
#[ignore]
async fn bench_rows_since_on_a_real_database() {
    let Ok(path) = std::env::var("AX_PQ_BENCH_DB") else {
        return;
    };
    // A copy of a real usage.db: the run stores the settled scores in it.
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{path}?mode=rw"))
        .await
        .unwrap();
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS preflight_quality_score (call_id INTEGER PRIMARY KEY, \
         project TEXT NOT NULL, at INTEGER NOT NULL, version INTEGER NOT NULL, row_json TEXT NOT NULL)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let project = std::env::var("AX_PQ_BENCH_PROJECT").unwrap_or_else(|_| "/Users/gary/io".into());
    let since = chrono::Utc::now().timestamp_millis() - 30 * 86_400_000;
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let rows = super::quality_rows_since_in(&pool, &project, since, 20_000)
            .await
            .unwrap();
        eprintln!("rows {} in {:?}", rows.len(), t.elapsed());
    }
}

#[tokio::test]
async fn rules_and_skills_are_counted_per_item_and_hook_preflights_are_left_out() {
    use crate::savings::{record_mcp_call, McpCallRecord};
    let _env = crate::store::UsageDbEnv::new().await;
    let record =
        |tool: &str, session: &str, transport: &str, request: &str, text: &str| McpCallRecord {
            tool: tool.into(),
            project: Some("/p/app".into()),
            response_chars: text.len().max(10) as i64,
            response_tokens_est: (text.len() / 4).max(5) as i64,
            counterfactual_files: None,
            counterfactual_exact_files: None,
            counterfactual_tokens_est: None,
            tokens_saved_est: None,
            duration_ms: Some(120),
            ok: true,
            savings_eligible: false,
            response_preview: Some(text.into()),
            counterfactual_preview: None,
            transport: transport.into(),
            internal: false,
            request_preview: Some(request.into()),
            session_id: Some(session.into()),
            prompt: None,
            follow_up: None,
            noise_ratio: None,
            inject_items: manifest_json(tool, text),
        };
    let rec = |r| async move { record_mcp_call(r).await.unwrap() };
    // An agent that starts its turns at the CLI and names itself: it reads the reply.
    for request in [
        "turn begin --prompt-stdin --agent copilot --json",
        "turn begin --session axs_1 --prompt-stdin --agent copilot --json",
    ] {
        rec(McpCallRecord {
            project: Some("/p/cli".into()),
            ..record("ax_preflight", "axs_1", "cli", request, REPLY)
        })
        .await;
    }
    // A Copilot hook's turn begin: its reply reaches no model.
    rec(record(
        "ax_preflight",
        "s0",
        "cli",
        "turn begin --session s0 --path /p/app --prompt-stdin --agent copilot --json",
        REPLY,
    ))
    .await;
    rec(record(
        "ax_preflight",
        "s1",
        "mcp",
        "{\"prompt\": \"fix\"}",
        REPLY,
    ))
    .await;
    rec(record(
        "ax_skill",
        "s1",
        "mcp",
        "{\"name\": \"old-coder\"}",
        "skill",
    ))
    .await;
    rec(record(
        "ax_rules",
        "s1",
        "mcp",
        "{\"name\": \"release-flow\"}",
        "rule",
    ))
    .await;
    rec(record(
        "ax_preflight",
        "s1",
        "mcp",
        "{\"prompt\": \"next\", \"used\": \"rule:build-gate\"}",
        REPLY,
    ))
    .await;

    let pool = crate::store::open_pool().await.unwrap();
    assert_eq!(
        quality_count_in(&pool, "/p/app", 0, None).await.unwrap(),
        2,
        "the hook's turn begin is not a scored preflight"
    );
    assert_eq!(
        quality_count_in(&pool, "/p/cli", 0, None).await.unwrap(),
        2,
        "a CLI agent's own turn begin is one"
    );
    let stats = item_stats_in(&pool, "/p/app", 0, None, None, 1_000)
        .await
        .unwrap();
    assert_eq!(stats.calls, 2);
    let item = |id: &str| stats.items.iter().find(|i| i.id == id).unwrap().clone();
    let gate = item("build-gate");
    assert_eq!(
        (
            gate.kind.as_str(),
            gate.delivered_body,
            gate.delivered_pointer
        ),
        ("rule", 2, 0)
    );
    assert_eq!(gate.used, 1, "reported used by the next preflight");
    assert_eq!(gate.how.get("reported used"), Some(&1));
    let coder = item("old-coder");
    assert_eq!(coder.kind, "skill");
    assert_eq!((coder.used, coder.opened), (1, 1));
    let english = item("english-only");
    assert_eq!(
        (
            english.kind.as_str(),
            english.delivered_body,
            english.delivered_pointer
        ),
        ("ref", 0, 2)
    );
    let missed = item("release-flow");
    assert_eq!(
        (missed.kind.as_str(), missed.missed, missed.delivered_body),
        ("rule", 1, 0)
    );
    assert!(gate.chars > 0 && gate.agents.values().sum::<i64>() == 2);
    // One agent only.
    let none = item_stats_in(&pool, "/p/app", 0, None, Some("claude"), 1_000)
        .await
        .unwrap();
    assert_eq!(none.calls, 0);

    // Settled calls keep their item verdicts; a second read gives the same figures.
    sqlx::query("UPDATE mcp_call_log SET created_at = created_at - 3600000")
        .execute(&pool)
        .await
        .unwrap();
    let first = item_stats_in(&pool, "/p/app", 0, None, None, 1_000)
        .await
        .unwrap();
    let kept: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM preflight_quality_score WHERE items_json IS NOT NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, 2);
    sqlx::query("UPDATE mcp_call_log SET response_preview = NULL, inject_items = NULL")
        .execute(&pool)
        .await
        .unwrap();
    let again = item_stats_in(&pool, "/p/app", 0, None, None, 1_000)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&again.items).unwrap(),
        serde_json::to_value(&first.items).unwrap()
    );
}

#[test]
fn a_recorded_copilot_turn_marks_the_rules_it_relied_on_used() {
    // A Copilot CLI session-state transcript: the agent's own `ax preflight`,
    // then it follows a rule's term, names a skill and edits the snippet's file.
    let inject = "<ax_policy>\n## Rules (matched for this prompt)\n### [CRITICAL] modal-forms\nUse `ModalShell` from `components/ModalShell.tsx`.\n### [CRITICAL] other-rule\nNothing `special-term-x` here.\n## Skills (matched for this prompt)\n### skill: old-coder\nThe loop.\n</ax_policy>\n### Indexed source: crates/ax-admin/src/server.rs:10-40\nSelection: graph (freshness: fresh)\n````text\nfn serve() {}\n````\n";
    let line = |v: Value| v.to_string();
    let events = [
        line(serde_json::json!({"type":"user.message","timestamp":"2026-12-15T10:00:01Z","data":{"content":"add the edit dialog"}})),
        line(serde_json::json!({"type":"tool.execution_start","timestamp":"2026-12-15T10:00:02Z","data":{"toolCallId":"c1","toolName":"bash","arguments":{"command":"ax preflight --session axs_7 --prompt-stdin"}}})),
        line(serde_json::json!({"type":"tool.execution_complete","timestamp":"2026-12-15T10:00:04Z","data":{"toolCallId":"c1","success":true,"result":{"content":inject}}})),
        line(serde_json::json!({"type":"tool.execution_start","timestamp":"2026-12-15T10:00:05Z","data":{"toolCallId":"c2","toolName":"edit","arguments":{"path":"/r/crates/ax-admin/src/server.rs","new_str":"<ModalShell title=\"Edit\"/>"}}})),
        line(serde_json::json!({"type":"assistant.message","timestamp":"2026-12-15T10:00:07Z","data":{"content":"Done, following the old-coder loop."}})),
    ]
    .join("\n");
    let anchors = crate::agent_activity::parse_copilot(&events);
    let a = &anchors[0];
    let ev = TurnEvidence {
        activity: a.turn.as_ref().clone(),
        terms: a.inject.as_deref().map(item_terms).unwrap_or_default(),
    };
    let items = parse_inject(a.inject.as_deref().unwrap());
    let (q, verdicts, _) = score(&items, &[], &[], &[], 0, Some(&ev));
    assert_eq!(q.evidence, "transcript");
    let used = |id: &str| {
        verdicts
            .iter()
            .find(|v| v.id.starts_with(id))
            .map(|v| v.used)
    };
    assert_eq!(used("modal-forms"), Some(true), "{verdicts:?}");
    assert_eq!(used("old-coder"), Some(true));
    assert_eq!(used("crates/ax-admin/src/server.rs"), Some(true));
    assert_eq!(used("other-rule"), Some(false));
}
