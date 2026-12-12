//! Preflight retrieval evaluation on real data, read-only.
//!
//! The cases are real `ax_preflight` calls from a copy of the usage database:
//! each call's prompt, and as expected context what the agent fetched itself
//! later in the same turn (the scorer's "missing" fetches): the files and
//! symbols its `ax_explore`, `ax_node` and `ax_search` calls returned and the
//! paths it guarded before an edit. Each prompt is sent to preflight again on
//! a project whose `.ax/ax.db` is a copy; the report gives the hit rate (an
//! expected file or symbol is in the inject), the tokens injected and the
//! latency (p50, p95).
//!
//! ```text
//! AX_EVAL_ROOT=<dir with a .backup copy of .ax/ax.db> \
//! AX_EVAL_USAGE_DB=<.backup copy of ~/.ax/usage.db> \
//! cargo test -p ax-mcp --test preflight_retrieval_eval -- --ignored --nocapture
//! ```
//!
//! `AX_EVAL_TRANSCRIPT_CASES` adds the files the agent read and edited itself
//! (`tools/preflight_eval_cases.py`); `AX_EVAL_GIT` (an ax checkout) drops
//! expected files first committed after the prompt; `AX_MODELS_DIR` with a
//! model on turns on ranking by meaning, `AX_EVAL_EMBED=1` embeds the copy's
//! symbols first; `AX_EVAL_DEBUG=<dir>` writes each inject. Each case is
//! measured as the first preflight of a chat and again as a later turn.
//! `AX_EVAL_PROJECTS` (default `/Users/gary/io,/Users/gary/io/ax`) names the
//! projects whose calls are read, `AX_EVAL_DAYS` (default 7) the window, ending
//! at the newest call of the copy. The usage database is opened read-only;
//! preflight's own writes go to a temporary usage database. Never point
//! `AX_EVAL_ROOT` at a live project: preflight writes to its database.
mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Row as _, SqlitePool};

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

/// Tools whose reply names the code the agent went looking for.
const FETCHES: &[&str] = &[
    "ax_explore",
    "ax_node",
    "ax_search",
    "ax_callers",
    "ax_callees",
    "ax_impact",
    "ax_context",
    "ax_guard",
];

/// `ax-wt/x/crates/a.rs`, `ax/crates/a.rs`, `ax/.claude/worktrees/y/crates/a.rs`
/// → `crates/a.rs`: the same file in the evaluated checkout.
fn normalize(path: &str) -> String {
    let path = path.trim();
    // `/Users/gary/io/ax-wt/x/crates/…` → `ax-wt/x/crates/…`
    let path = ["/Users/gary/io/", "/private/tmp/"]
        .iter()
        .find_map(|root| path.find(root).map(|at| &path[at + root.len()..]))
        .unwrap_or(path)
        .trim_start_matches("./");
    let parts: Vec<&str> = path.split('/').collect();
    let mut start = 0;
    let mut i = 0;
    while i < parts.len() {
        match parts[i] {
            "ax-wt" | "worktrees" if i + 1 < parts.len() => {
                start = i + 2;
                i += 2;
            }
            "ax" | ".claude" if i == start => {
                start = i + 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    parts[start.min(parts.len())..].join("/")
}

/// Files and symbols a fetch reply names: `## Entry 1: path::Symbol (Kind) — …`
/// and `- path::Symbol — …` lines.
fn reply_targets(reply: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    for line in reply.lines() {
        let rest = line
            .strip_prefix("## Entry ")
            .and_then(|r| r.split_once(": ").map(|(_, r)| r))
            .or_else(|| line.strip_prefix("- "));
        let Some(rest) = rest else { continue };
        let head = rest.split([' ', '\t']).next().unwrap_or("");
        let Some((path, symbol)) = head.split_once("::") else {
            continue;
        };
        if path.contains('.') && !path.contains(' ') {
            out.push((normalize(path), Some(symbol.to_string())));
        }
    }
    out
}

/// Paths an `ax_guard` request names.
fn guard_paths(request: &str) -> Vec<String> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(request.trim()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(p) = map.get("path").and_then(Value::as_str) {
        out.push(normalize(p));
    }
    if let Some(list) = map.get("paths").and_then(Value::as_array) {
        out.extend(list.iter().filter_map(Value::as_str).map(normalize));
    }
    out
}

#[derive(Debug)]
struct Case {
    id: i64,
    prompt: String,
    files: BTreeSet<String>,
    symbols: BTreeSet<String>,
}

/// A fetch of one turn: what was asked, and the reply.
struct Fetch {
    tool: String,
    request: String,
    reply: String,
}

/// The request without its session: the same question asked in another chat.
fn asked(fetch: &Fetch) -> String {
    match serde_json::from_str::<Value>(fetch.request.trim()) {
        Ok(Value::Object(mut map)) => {
            map.remove("session");
            format!("{} {}", fetch.tool, Value::Object(map))
        }
        _ => format!("{} {}", fetch.tool, fetch.request.trim()),
    }
}

/// Entries of one explore reply that count: its first three.
const ENTRIES_PER_FETCH: usize = 3;

/// A question asked in this many turns or more is a probe (a validation
/// script, a benchmark), not context the turn's prompt needed.
const PROBE_TURNS: usize = 3;

fn prompt_of(prompt: Option<String>, request: &str) -> String {
    if let Some(p) = prompt.filter(|p| !p.trim().is_empty()) {
        return p;
    }
    serde_json::from_str::<Value>(request.trim())
        .ok()
        .and_then(|v| v.get("prompt").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

/// Files the agent read or edited with its own tools in a turn, by preflight
/// call id: `AX_EVAL_TRANSCRIPT_CASES`, a JSON list of `{id, read, edit}` that a
/// script makes from the Claude Code transcripts (the call log does not see
/// Read or Edit). See the ax-mac-validate skill.
fn native_files() -> std::collections::HashMap<i64, Vec<String>> {
    let Some(path) = std::env::var_os("AX_EVAL_TRANSCRIPT_CASES") else {
        return Default::default();
    };
    let text = std::fs::read_to_string(&path).expect("read AX_EVAL_TRANSCRIPT_CASES");
    let list: Vec<Value> = serde_json::from_str(&text).expect("a JSON list");
    list.iter()
        .filter_map(|c| {
            let id = c["id"].as_i64()?;
            let files = ["read", "edit"]
                .iter()
                .flat_map(|k| c[*k].as_array().cloned().unwrap_or_default())
                .filter_map(|f| f.as_str().map(normalize))
                .collect();
            Some((id, files))
        })
        .collect()
}

/// Whether `file` was in the repository before the turn (`at`, Unix ms): its
/// first commit in `AX_EVAL_GIT` is older. The eval index is a later snapshot,
/// so a file the turn itself created is in it, but preflight could never have
/// named it. Without `AX_EVAL_GIT` every indexed file counts.
fn existed_before(file: &str, at: i64) -> bool {
    let Some(repo) = std::env::var_os("AX_EVAL_GIT") else {
        return true;
    };
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["log", "--format=%ct", "--", file])
        .output();
    let Ok(out) = out else { return false };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().parse::<i64>().ok())
        .min()
        .is_some_and(|first| first * 1000 < at)
}

async fn cases(
    usage: &SqlitePool,
    projects: &[String],
    days: i64,
    indexed: &BTreeSet<String>,
) -> (usize, Vec<Case>) {
    let native = native_files();
    let newest: i64 = sqlx::query_scalar("SELECT MAX(created_at) FROM mcp_call_log")
        .fetch_one(usage)
        .await
        .unwrap();
    let since = newest - days * 86_400_000;
    let mut calls = 0;
    let mut turns: Vec<(i64, i64, String, Vec<Fetch>)> = Vec::new();
    for project in projects {
        let rows = sqlx::query(
            "SELECT id, session_id, created_at, prompt, COALESCE(request_preview, '')
             FROM mcp_call_log
             WHERE tool = 'ax_preflight' AND internal = 0 AND ok = 1 AND project = ?1
               AND created_at >= ?2 ORDER BY id",
        )
        .bind(project)
        .bind(since)
        .fetch_all(usage)
        .await
        .unwrap();
        for row in rows {
            calls += 1;
            let id: i64 = row.get(0);
            let session: Option<String> = row.get(1);
            let at: i64 = row.get(2);
            let prompt = prompt_of(row.get(3), &row.get::<String, _>(4));
            if prompt.trim().is_empty() {
                continue;
            }
            // A call without a session has no turn in the call log; its
            // transcript files may still name what it needed.
            let session = session.unwrap_or_default();
            // The turn: the session's calls up to its next preflight, at most 2 h.
            let later = sqlx::query(
                "SELECT tool, COALESCE(request_preview, ''), COALESCE(response_preview, '')
                 FROM mcp_call_log
                 WHERE session_id = ?1 AND project = ?2 AND id > ?3 AND created_at <= ?4
                   AND internal = 0 ORDER BY id LIMIT 400",
            )
            .bind(&session)
            .bind(project)
            .bind(id)
            .bind(at + 2 * 3_600_000)
            .fetch_all(usage)
            .await
            .unwrap();
            let mut fetches = Vec::new();
            for call in later {
                let tool: String = call.get(0);
                if tool == "ax_preflight" {
                    break;
                }
                if FETCHES.contains(&tool.as_str()) {
                    fetches.push(Fetch {
                        tool,
                        request: call.get(1),
                        reply: call.get(2),
                    });
                }
            }
            turns.push((id, at, prompt, fetches));
        }
    }
    let mut asked_in: std::collections::HashMap<String, BTreeSet<i64>> = Default::default();
    for (id, _, _, fetches) in &turns {
        for f in fetches {
            asked_in.entry(asked(f)).or_default().insert(*id);
        }
    }
    let mut out = Vec::new();
    for (id, at, prompt, fetches) in turns {
        let mut case = Case {
            id,
            prompt,
            files: BTreeSet::new(),
            symbols: BTreeSet::new(),
        };
        for f in &fetches {
            if asked_in[&asked(f)].len() >= PROBE_TURNS {
                continue;
            }
            if f.tool == "ax_guard" {
                case.files.extend(guard_paths(&f.request));
                continue;
            }
            for (file, symbol) in reply_targets(&f.reply)
                .into_iter()
                .filter(|(file, _)| indexed.contains(file))
                .take(ENTRIES_PER_FETCH)
            {
                case.files.insert(file);
                case.symbols.extend(symbol);
            }
        }
        if let Some(files) = native.get(&id) {
            case.files.extend(files.iter().cloned());
        }
        case.files
            .retain(|f| indexed.contains(f) && existed_before(f, at));
        if !case.files.is_empty() {
            out.push(case);
        }
    }
    (calls, out)
}

fn percentile(sorted: &[u128], p: f64) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[((sorted.len() as f64 - 1.0) * p).round() as usize]
}

/// A symbol name that does not occur in ordinary text: `snake_case`,
/// `camelCase` or `Type::method`, six characters or more (`filter` is not).
fn distinctive(symbol: &str) -> bool {
    symbol.len() >= 6
        && (symbol.contains('_')
            || symbol.contains("::")
            || symbol.chars().skip(1).any(|c| c.is_ascii_uppercase()))
}

/// An expected file or symbol named in the inject.
fn hit(case: &Case, inject: &str) -> Option<String> {
    case.files
        .iter()
        .find(|f| inject.contains(f.as_str()))
        .cloned()
        .or_else(|| {
            case.symbols
                .iter()
                .filter(|s| distinctive(s))
                .find(|s| inject.contains(s.as_str()))
                .cloned()
        })
}

#[tokio::test]
#[ignore = "reads real data: set AX_EVAL_ROOT and AX_EVAL_USAGE_DB"]
async fn preflight_injects_the_code_the_turn_fetched() {
    let (Ok(root), Ok(usage_db)) = (
        std::env::var("AX_EVAL_ROOT"),
        std::env::var("AX_EVAL_USAGE_DB"),
    ) else {
        eprintln!("AX_EVAL_ROOT and AX_EVAL_USAGE_DB are not set; nothing to evaluate");
        return;
    };
    // Preflight writes its own call log and sessions: never to the real usage db.
    common::isolate_process();
    let root = PathBuf::from(root);
    let projects: Vec<String> = std::env::var("AX_EVAL_PROJECTS")
        .unwrap_or_else(|_| "/Users/gary/io,/Users/gary/io/ax".into())
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    let days: i64 = std::env::var("AX_EVAL_DAYS")
        .ok()
        .and_then(|d| d.parse().ok())
        .unwrap_or(7);
    let usage = read_only(Path::new(&usage_db)).await;
    let ax = ax_core::Ax::open(&root)
        .await
        .expect("open the eval project copy");
    // With AX_MODELS_DIR (a search-by-meaning model on), embed the copy's
    // symbols first: preflight ranks stored vectors and never embeds itself.
    if std::env::var_os("AX_EVAL_EMBED").is_some() {
        if let Some(spec) = ax_neural::semantic::search_active() {
            let started = Instant::now();
            let mut total = 0;
            loop {
                let n = ax_neural::semantic::code::backfill(ax.db_pool(), spec, 2_000)
                    .await
                    .expect("embed symbols");
                total += n;
                if n == 0 {
                    break;
                }
            }
            println!("embedded {total} symbols in {:?}", started.elapsed());
        } else {
            println!("AX_EVAL_EMBED: no search-by-meaning model on (set AX_MODELS_DIR)");
        }
    }
    let indexed: BTreeSet<String> = sqlx::query_scalar::<_, String>("SELECT path FROM files")
        .fetch_all(ax.db_pool())
        .await
        .unwrap()
        .into_iter()
        .collect();
    let (calls, cases) = cases(&usage, &projects, days, &indexed).await;
    println!(
        "{calls} preflight calls in {days} days; {} have a later fetch of indexed code",
        cases.len()
    );
    assert!(
        !cases.is_empty(),
        "no cases: check AX_EVAL_PROJECTS and the copy"
    );
    drop(ax);
    // The wire path an agent uses (session state, lean structured output).
    let mut engine = ax_mcp::McpEngine::with_project_root(root.clone());
    // Warm up (opening the policy and the source store), not measured.
    preflight(
        &mut engine,
        json!({"prompt": "warm up", "session": "eval-warm"}),
    )
    .await;
    let (mut hits, mut tokens, mut later_tokens) = (0usize, 0usize, 0usize);
    let mut latencies = Vec::new();
    for case in &cases {
        // The first preflight of a chat (what the case's call was in most
        // sessions), then the same prompt as a later turn of that chat.
        let args = json!({ "prompt": case.prompt, "session": format!("eval-{}", case.id) });
        let started = Instant::now();
        let (inject, reply) = preflight(&mut engine, args.clone()).await;
        latencies.push(started.elapsed().as_millis());
        let (later, _) = preflight(&mut engine, args).await;
        let t = ax_usage::count_tokens(&inject);
        let lt = ax_usage::count_tokens(&later);
        tokens += t;
        later_tokens += lt;
        let found = hit(case, &inject);
        hits += usize::from(found.is_some());
        let prompt: String = case.prompt.chars().take(110).collect();
        if let Some(dir) = std::env::var_os("AX_EVAL_DEBUG") {
            println!("  contextBudget: {}", reply["contextBudget"]);
            println!("  timings: {}", reply["timings"]);
            let _ = std::fs::write(Path::new(&dir).join(format!("{}.md", case.id)), &inject);
            let _ = std::fs::write(
                Path::new(&dir).join(format!("{}-later.md", case.id)),
                &later,
            );
        }
        println!(
            "\n[#{}] {} tokens (later turn {}), {} ms — {}\n  prompt: {}\n  expected: {:?} {:?}",
            case.id,
            t,
            lt,
            latencies.last().unwrap(),
            match &found {
                Some(f) => format!("HIT {f}"),
                None => "MISS".into(),
            },
            prompt.replace('\n', " "),
            case.files.iter().take(4).collect::<Vec<_>>(),
            case.symbols.iter().take(4).collect::<Vec<_>>(),
        );
    }
    latencies.sort_unstable();
    println!(
        "\nHit rate {hits}/{} ({:.0}%); tokens injected avg {} (first turn), {} (later turn); latency p50 {} ms, p95 {} ms",
        cases.len(),
        100.0 * hits as f64 / cases.len() as f64,
        tokens / cases.len(),
        later_tokens / cases.len(),
        percentile(&latencies, 0.5),
        percentile(&latencies, 0.95)
    );
}

/// One preflight over the MCP wire path: the text the agent reads, and the
/// structured reply.
async fn preflight(engine: &mut ax_mcp::McpEngine, args: Value) -> (String, Value) {
    let out = ax_mcp::server::handle_request(
        engine,
        "tools/call",
        json!({"name": "ax_preflight", "arguments": args}),
    )
    .await
    .result
    .unwrap_or_else(|_| json!({}));
    let text = out["content"][0]["text"].as_str().unwrap_or("").to_string();
    (text, out["structuredContent"].clone())
}

#[test]
fn paths_of_worktrees_and_checkouts_name_the_same_file() {
    assert_eq!(
        normalize("ax-wt/pi-merged/crates/a/src/b.rs"),
        "crates/a/src/b.rs"
    );
    assert_eq!(normalize("ax/crates/a/src/b.rs"), "crates/a/src/b.rs");
    assert_eq!(
        normalize("ax/.claude/worktrees/agent-1/crates/a/src/b.rs"),
        "crates/a/src/b.rs"
    );
    assert_eq!(normalize("crates/a/src/b.rs"), "crates/a/src/b.rs");
    assert_eq!(
        normalize("/Users/gary/io/ax-wt/history-extras/crates/a/src/b.rs"),
        "crates/a/src/b.rs"
    );
    assert_eq!(
        normalize("/Users/gary/io/ax/crates/a/src/b.rs"),
        "crates/a/src/b.rs"
    );
    assert!(!distinctive("filter") && distinctive("plan_history") && distinctive("QualityRow"));
    assert_eq!(
        reply_targets(
            "## Entry 1: ax/crates/x/src/y.rs::run (Function) — a\n- crates/z.rs::Thing — b"
        ),
        vec![
            ("crates/x/src/y.rs".to_string(), Some("run".to_string())),
            ("crates/z.rs".to_string(), Some("Thing".to_string()))
        ]
    );
}
