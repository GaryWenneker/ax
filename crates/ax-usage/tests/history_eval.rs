//! Retrieval evaluation on real data, read-only: the questions in
//! `fixtures/history_questions.json` against a project's memory database, the
//! chats database and the project's git history, specs and docs.
//!
//! ```text
//! AX_EVAL_ROOT=~/io/ax cargo test -p ax-usage --test history_eval -- --ignored --nocapture
//! ```
//!
//! `AX_EVAL_MEMORY_DB` (default `<root>/.ax/ax.db`) and `AX_EVAL_USAGE_DB`
//! (default `~/.ax/usage.db`) are opened read-only. The report gives, per
//! question, the top 3 of the topic search and of the loose-word lookup it
//! replaced, the hit rate of both and the latency (p50, p95). It fails when the
//! topic search misses a question it is expected to answer.

use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;

async fn read_only(path: &Path) -> SqlitePool {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .create_if_missing(false);
    SqlitePoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .unwrap_or_else(|e| panic!("open {} read-only: {e}", path.display()))
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").expect("HOME"))
}

fn hits(expect: &[String], top: &[(String, String)]) -> bool {
    top.iter().any(|(id, title)| {
        let text = format!("{id} {title}").to_lowercase();
        expect.iter().any(|e| text.contains(&e.to_lowercase()))
    })
}

fn percentile(sorted: &[u128], p: f64) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let at = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[at]
}

#[tokio::test]
#[ignore = "reads real data: set AX_EVAL_ROOT"]
async fn history_questions_find_what_they_ask_about() {
    let Ok(root) = std::env::var("AX_EVAL_ROOT") else {
        eprintln!("AX_EVAL_ROOT is not set; nothing to evaluate");
        return;
    };
    let root = PathBuf::from(root.replace('~', &home().to_string_lossy()));
    let memory_db = std::env::var("AX_EVAL_MEMORY_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| root.join(".ax/ax.db"));
    let usage_db = std::env::var("AX_EVAL_USAGE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| home().join(".ax/usage.db"));
    // With a semantic model on (`ax model use`), findings are reranked by meaning.
    let semantic = std::env::var_os("AX_EVAL_LEXICAL").is_none()
        && ax_neural::semantic::search_active().is_some();
    if semantic {
        ax_usage::topic_search::set_embedder(std::sync::Arc::new(
            |query: &str, texts: &[String]| {
                let spec = ax_neural::semantic::search_active().ok_or("no semantic model is on")?;
                Ok(ax_usage::topic_search::Embedded {
                    model: spec.id.to_string(),
                    query: ax_neural::semantic::embed_query(spec, query)?,
                    passages: if texts.is_empty() {
                        Vec::new()
                    } else {
                        ax_neural::semantic::embed_passages(spec, texts)?
                    },
                })
            },
        ));
    }
    println!("Rerank by meaning: {}", if semantic { "on" } else { "off" });
    let memory = read_only(&memory_db).await;
    let usage = read_only(&usage_db).await;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/history_questions.json")).expect("fixture");
    let now_ms = chrono::DateTime::parse_from_rfc3339(fixture["now"].as_str().unwrap())
        .unwrap()
        .timestamp_millis();
    let mut topic_cases = 0usize;
    let (mut before_hits, mut after_hits) = (0usize, 0usize);
    let mut plan_cases = 0usize;
    let mut plan_ok = 0usize;
    let mut latencies: Vec<u128> = Vec::new();
    let mut misses: Vec<String> = Vec::new();
    for case in fixture["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let question = case["question"].as_str().unwrap();
        let since = case["since"].as_str();
        // A question about ax itself: answered from ax's own state, never a history search.
        if let Some(want) = case["expect_system"].as_str() {
            plan_cases += 1;
            let asked = ax_usage::system_ask::with_previous(question, case["previous"].as_str());
            let got = match ax_usage::system_ask::system_ask(&asked) {
                Some(kind) => kind.id().to_string(),
                None if ax_usage::system_ask::is_contentless(&asked) => "no topic".to_string(),
                None => "history search".to_string(),
            };
            let ok = got == want;
            plan_ok += usize::from(ok);
            if !ok {
                misses.push(format!("{id}: read as {got}, expected {want}"));
            }
            println!(
                "\n[{id}] {question}\n  system: {got} (expected {want}) {}",
                if ok { "PASS" } else { "FAIL" }
            );
            continue;
        }
        if let Some(want) = case["expect_plan"].as_str() {
            plan_cases += 1;
            let plan = ax_usage::work_overview::plan_history(Some(question), since, None, now_ms);
            let got = match &plan {
                Ok(ax_usage::work_overview::HistoryPlan::Overview { .. }) => "overview",
                Ok(_) => "search",
                Err(_) => "error",
            };
            let mut ok = got == want;
            if let (
                Some(wanted),
                Ok(ax_usage::work_overview::HistoryPlan::Overview { since_ms, until_ms }),
            ) = (case["expect_delivered"].as_array(), &plan)
            {
                let delivered_asked = ax_usage::work_overview::asks_for_delivery(question);
                let features =
                    ax_usage::work_overview::delivered_by_feature(&root, *since_ms, *until_ms);
                let names: Vec<String> =
                    features.iter().map(|f| f.feature.to_lowercase()).collect();
                let all = wanted
                    .iter()
                    .filter_map(|w| w.as_str())
                    .all(|w| names.iter().any(|n| n.contains(&w.to_lowercase())));
                println!(
                    "  delivery asked: {delivered_asked}; features: {}",
                    names.join(", ")
                );
                ok = ok && delivered_asked && all;
            }
            plan_ok += usize::from(ok);
            if !ok {
                misses.push(format!("{id}: read as {got}, expected {want}"));
            }
            println!(
                "\n[{id}] {question}\n  plan: {got} (expected {want}) {}",
                if ok { "PASS" } else { "FAIL" }
            );
            continue;
        }
        topic_cases += 1;
        let expect: Vec<String> = case["expect"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let plan = ax_usage::work_overview::plan_history(Some(question), since, None, now_ms)
            .expect("plan");
        let (query, since_ms, until_ms) = match plan {
            ax_usage::work_overview::HistoryPlan::Search {
                query,
                since_ms,
                until_ms,
            } => (query, since_ms, until_ms),
            other => panic!("{id}: expected a topic search, got {other:?}"),
        };
        // Before: the loose-word lookup.
        let before = ax_usage::work_overview::word_search(
            &memory, &usage, &root, &query, since_ms, until_ms,
        )
        .await;
        let before_top: Vec<(String, String)> = before.into_iter().take(3).collect();
        // After: the topic search over every source.
        let topic = ax_usage::topic_search::clean_topic(&query);
        let sources = ax_usage::topic_search::Sources {
            memory: Some(&memory),
            chats: Some(&usage),
            every_folder: true,
            root: &root,
        };
        let started = Instant::now();
        let answer =
            ax_usage::work_overview::answer_topic(&sources, &topic, since_ms, until_ms).await;
        let took = started.elapsed().as_millis();
        latencies.push(took);
        let findings = answer.value["findings"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let after_top: Vec<(String, String)> = findings
            .iter()
            .take(3)
            .map(|f| {
                (
                    f["id"].as_str().unwrap_or("").to_string(),
                    format!(
                        "{} {}",
                        f["title"].as_str().unwrap_or(""),
                        f["snippet"].as_str().unwrap_or("")
                    ),
                )
            })
            .collect();
        let b = hits(&expect, &before_top);
        let mut a = hits(&expect, &after_top);
        // The ask itself must come first, not a line that matches spread-out words.
        if let Some(first) = case["expect_first"].as_str() {
            let top = after_top
                .first()
                .map(|(i, t)| format!("{i} {t}"))
                .unwrap_or_default();
            let ok = top.to_lowercase().contains(&first.to_lowercase());
            println!(
                "  first finding holds {first:?}: {}",
                if ok { "PASS" } else { "FAIL" }
            );
            if !ok {
                misses.push(format!("{id}: the first finding is not {first:?}: {top}"));
            }
            a = a && ok;
        }
        before_hits += usize::from(b);
        after_hits += usize::from(a);
        if !a {
            misses.push(format!("{id}: top 3 holds none of {expect:?}"));
        }
        println!(
            "\n[{id}] {question}\n  topic: {}  ({} ms)",
            topic.label(),
            took
        );
        println!("  before top 3 ({}):", if b { "HIT" } else { "miss" });
        for (i, t) in &before_top {
            println!("    - {i}: {}", t.chars().take(110).collect::<String>());
        }
        println!("  after top 3 ({}):", if a { "HIT" } else { "miss" });
        for (i, t) in &after_top {
            println!("    - {i}: {}", t.chars().take(110).collect::<String>());
        }
        println!(
            "  answer:\n{}",
            answer
                .text
                .lines()
                .take(18)
                .map(|l| format!("    {l}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    latencies.sort_unstable();
    println!(
        "\nTopic questions: {topic_cases}; hit rate (expected item in top 3) before {before_hits}/{topic_cases}, after {after_hits}/{topic_cases}"
    );
    println!("Period/file questions read correctly: {plan_ok}/{plan_cases}");
    println!(
        "Topic search latency: p50 {} ms, p95 {} ms, max {} ms",
        percentile(&latencies, 0.5),
        percentile(&latencies, 0.95),
        latencies.last().copied().unwrap_or(0)
    );
    assert!(misses.is_empty(), "misses:\n{}", misses.join("\n"));
}
