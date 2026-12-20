//! The session-state scan: durable facts from every vendor's own session
//! folders (checkpoints, plans, notes, memories; Codex's memory database) become memory proposals of
//! the project they belong to, once, never confirmed on their own.
//!
//! Each run reads the files that changed since the last run (a ledger in
//! `.ax/intel/session-state-scan.json` keeps their size and change time),
//! takes the candidate facts of [`ax_usage::chat_sources::session_state`],
//! and drops what is already known before it proposes anything:
//!
//! 1. the same fact seen before: the proposal id is a hash of vendor, session,
//!    file and text, and a proposal of any state (dismissed too) blocks it;
//! 2. a proposal with the same trigger, title or nearly the same words;
//! 3. a vault memory (curated or imported) that says the same;
//! 4. a line of the project's rules or skills (`.agents/`) that says the same.
//!
//! Vendor folders are only read. A session that ran in another project is
//! counted and left for that project's own scan; a session with no folder
//! (plans, machine-wide memories) is counted as without a project.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use ax_memory::intel::{self, Proposal, Proposed};
use ax_usage::chat_sources::session_state::{self, StateFile};
use ax_usage::chat_sources::{SourceHome, Vendor};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// The ledger of the scan, in the project's `.ax/intel/`.
const LEDGER_FILE: &str = "session-state-scan.json";
/// Default age after which a scan is due again (hours); `AX_STATE_SCAN_HOURS`
/// changes it, 0 turns the automatic scan off.
const DEFAULT_EVERY_HOURS: f64 = 6.0;
/// A rule or skill line this alike covers a fact.
const POLICY_SIMILARITY: f32 = 0.6;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ledger {
    #[serde(default)]
    last_run_ms: i64,
    /// Path of a scanned file -> `mtime:size` when it was read.
    #[serde(default)]
    files: BTreeMap<String, String>,
}

fn ledger_path(root: &Path) -> PathBuf {
    intel::intel_dir(root).join(LEDGER_FILE)
}

fn read_ledger(root: &Path) -> Ledger {
    std::fs::read_to_string(ledger_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_ledger(root: &Path, ledger: &Ledger) -> Result<(), String> {
    let dir = intel::intel_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(ignore, "*\n");
    }
    let text = serde_json::to_string_pretty(ledger).map_err(|e| e.to_string())?;
    std::fs::write(ledger_path(root), text).map_err(|e| e.to_string())
}

/// How often the automatic scan runs, in milliseconds; `None` when it is off.
pub fn every_ms() -> Option<i64> {
    let hours = std::env::var("AX_STATE_SCAN_HOURS")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(DEFAULT_EVERY_HOURS);
    (hours > 0.0).then_some((hours * 3_600_000.0) as i64)
}

/// Whether the last scan of `root` is older than the set age.
pub fn due(root: &Path, now_ms: i64) -> bool {
    match every_ms() {
        Some(every) => now_ms - read_ledger(root).last_run_ms >= every,
        None => false,
    }
}

/// What one run does.
#[derive(Debug, Clone, Default)]
pub struct ScanOptions {
    /// Empty: every vendor.
    pub vendors: Vec<Vendor>,
    /// Report what would be proposed; store nothing.
    pub dry_run: bool,
    /// Read every file again, also the unchanged ones.
    pub force: bool,
    /// Import new chat turns first, as `ax history import --vendor all`.
    pub import_turns: bool,
}

/// One vendor's part of a run.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VendorReport {
    pub vendor: String,
    /// Sessions (or memory folders) with session-state files.
    pub sessions: usize,
    pub files: usize,
    /// Files read this run (changed since the last one, or all with force).
    pub files_read: usize,
    pub sessions_this_project: usize,
    pub sessions_other_project: usize,
    /// Sessions that name no folder, or a folder that is no ax project.
    pub sessions_without_project: usize,
    pub candidates: usize,
    pub new: usize,
    /// Already proposed, in the vault, or covered by a rule or skill.
    pub duplicates: usize,
    pub covered_by_policy: usize,
    /// Lines left out as temporary, secret or copied.
    pub skipped: usize,
}

/// What a run did.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub dry_run: bool,
    pub ran_at_ms: i64,
    pub vendors: Vec<VendorReport>,
    pub new: usize,
    pub duplicates: usize,
    /// The new proposals (or, in a dry run, the ones that would be made).
    pub proposals: Vec<Proposal>,
    /// Chat sessions the turn import read, when it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turns_imported: Option<usize>,
}

impl ScanReport {
    pub fn text(&self) -> String {
        let mut out = format!(
            "{} session-state scan: {} new proposal(s), {} duplicate(s) skipped.\n",
            if self.dry_run {
                "Dry run of the"
            } else {
                "The"
            },
            self.new,
            self.duplicates
        );
        if let Some(n) = self.turns_imported {
            out.push_str(&format!("Chat import: {n} session(s) read.\n"));
        }
        for v in &self.vendors {
            out.push_str(&format!(
                "- {}: {} session(s), {} file(s) ({} read), this project {}, other projects {}, without a project {}; {} candidate(s), {} new, {} duplicate(s) ({} covered by rules or skills), {} line(s) left out\n",
                v.vendor,
                v.sessions,
                v.files,
                v.files_read,
                v.sessions_this_project,
                v.sessions_other_project,
                v.sessions_without_project,
                v.candidates,
                v.new,
                v.duplicates,
                v.covered_by_policy,
                v.skipped
            ));
        }
        for p in &self.proposals {
            out.push_str(&format!(
                "  {} [{}] {}: {}\n",
                p.id, p.kind, p.title, p.source
            ));
        }
        if !self.dry_run && self.new > 0 {
            out.push_str("Review them with `ax intel proposals --origin session-state`; `ax intel accept <id>` saves one.\n");
        }
        out
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn same_place(a: &Path, b: &Path) -> bool {
    let a = a.canonicalize().unwrap_or_else(|_| a.to_path_buf());
    let b = b.canonicalize().unwrap_or_else(|_| b.to_path_buf());
    a == b
}

/// Where a file belongs: this project, another ax project, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Belongs {
    Here,
    Elsewhere,
    Nowhere,
}

fn belongs(root: &Path, file: &StateFile) -> Belongs {
    let Some(cwd) = &file.cwd else {
        return Belongs::Nowhere;
    };
    let (place, _) = ax_context::directory::chat_place(cwd);
    if !ax_context::directory::is_initialized(&place) {
        return Belongs::Nowhere;
    }
    if same_place(&place, root) {
        Belongs::Here
    } else {
        Belongs::Elsewhere
    }
}

fn policy_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                policy_files(&path, depth - 1, out);
            }
        } else if path.extension().is_some_and(|e| e == "md" || e == "mdc") {
            out.push(path);
        }
    }
}

/// The lines of the project's rules and skills, for the policy check.
fn policy_lines(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut files = Vec::new();
    for dir in [
        root.join(".agents").join("rules"),
        root.join(".agents").join("skills"),
    ] {
        policy_files(&dir, 2, &mut files);
    }
    {
        for path in files {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for line in text.lines() {
                let line = line.trim().trim_start_matches(['-', '*', '#', '>', ' ']);
                if line.split_whitespace().count() >= 6 {
                    out.push(line.to_string());
                }
            }
        }
    }
    out
}

fn covered_by_policy(lines: &[String], text: &str) -> bool {
    lines
        .iter()
        .any(|l| intel::similarity(l, text) >= POLICY_SIMILARITY)
}

/// Runs the scan for the project at `root`. `pool` is its vault (memories),
/// for the duplicate check against memories; without it only proposals and
/// policy are checked.
pub async fn scan(
    root: &Path,
    pool: Option<&SqlitePool>,
    home: Option<SourceHome>,
    opts: &ScanOptions,
) -> Result<ScanReport, String> {
    let vendors = if opts.vendors.is_empty() {
        Vendor::supported_all()
    } else {
        opts.vendors.clone()
    };
    let mut report = ScanReport {
        dry_run: opts.dry_run,
        ran_at_ms: now_ms(),
        ..ScanReport::default()
    };
    if opts.import_turns && !opts.dry_run {
        if let Some(r) =
            ax_usage::chat_sources::import_new_chats(&ax_context::directory::chat_place, None).await
        {
            report.turns_imported = serde_json::to_value(&r)
                .ok()
                .and_then(|v| v.get("sessionsRead").or_else(|| v.get("sessions")).cloned())
                .and_then(|v| {
                    v.as_u64()
                        .map(|n| n as usize)
                        .or_else(|| v.as_array().map(Vec::len))
                });
        }
    }
    let Some(home) = home.or_else(SourceHome::detect) else {
        return Ok(report);
    };
    let mut files = tokio::task::spawn_blocking({
        let home = home.clone();
        let vendors = vendors.clone();
        move || session_state::discover(&home, &vendors)
    })
    .await
    .map_err(|e| e.to_string())?;
    if vendors.contains(&Vendor::Codex) {
        files.extend(session_state::discover_codex(&home).await);
    }
    let mut ledger = read_ledger(root);
    let existing: HashMap<String, Proposal> = intel::proposals(root)
        .into_iter()
        .map(|p| (p.id.clone(), p))
        .collect();
    let policy = policy_lines(root);
    let mut by_vendor: BTreeMap<&'static str, (VendorReport, Vec<String>)> = BTreeMap::new();
    for v in &vendors {
        by_vendor.insert(
            v.name(),
            (
                VendorReport {
                    vendor: v.name().to_string(),
                    ..VendorReport::default()
                },
                Vec::new(),
            ),
        );
    }
    let mut sessions_seen: HashMap<(&'static str, String), Belongs> = HashMap::new();
    for file in &files {
        let Some((vr, _)) = by_vendor.get_mut(file.vendor.name()) else {
            continue;
        };
        vr.files += 1;
        let place = belongs(root, file);
        let session_key = (file.vendor.name(), file.session.clone());
        if let std::collections::hash_map::Entry::Vacant(seen) = sessions_seen.entry(session_key) {
            vr.sessions += 1;
            match place {
                Belongs::Here => vr.sessions_this_project += 1,
                Belongs::Elsewhere => vr.sessions_other_project += 1,
                Belongs::Nowhere => vr.sessions_without_project += 1,
            }
            seen.insert(place);
        }
        if place != Belongs::Here {
            continue;
        }
        let ledger_key = file.path.to_string_lossy().into_owned();
        let stamp = format!("{}:{}", file.mtime_ms, file.size);
        if !opts.force && ledger.files.get(&ledger_key) == Some(&stamp) {
            continue;
        }
        vr.files_read += 1;
        let Some(text) = session_state::read(file) else {
            continue;
        };
        let (found, skipped) = session_state::candidates(file, &text);
        vr.skipped += skipped;
        for c in found {
            vr.candidates += 1;
            let id = format!("ss-{}", &blake3::hash(c.key.as_bytes()).to_hex()[..16]);
            if existing.contains_key(&id) || report.proposals.iter().any(|p| p.id == id) {
                vr.duplicates += 1;
                continue;
            }
            if covered_by_policy(&policy, &format!("{} {}", c.title, c.body)) {
                vr.duplicates += 1;
                vr.covered_by_policy += 1;
                continue;
            }
            let proposal = Proposal {
                id: id.clone(),
                kind: c.kind.clone(),
                title: c.title.clone(),
                body: c.body.clone(),
                trigger: String::new(),
                topic: String::new(),
                turn_id: String::new(),
                session_id: format!("{}{}", file.vendor.session_prefix(), file.session),
                at_ms: 0,
                status: "pending".into(),
                memory_id: String::new(),
                origin: "session-state".into(),
                source: format!("{}:{}/{}", file.vendor.name(), file.session, file.artifact),
            };
            if let Some(pool) = pool {
                if crate::intel_tool::vault_duplicate(pool, &proposal)
                    .await
                    .is_some()
                {
                    vr.duplicates += 1;
                    continue;
                }
            }
            if opts.dry_run {
                // A dry run checks against the proposals that exist, not against itself.
                if existing.values().any(|old| {
                    old.status != "dismissed"
                        && intel::is_duplicate(
                            &old.title,
                            &old.body,
                            &old.trigger,
                            &proposal.title,
                            &proposal.body,
                            "",
                        )
                }) {
                    vr.duplicates += 1;
                    continue;
                }
                vr.new += 1;
                report.proposals.push(proposal);
                continue;
            }
            match intel::propose(root, proposal)? {
                Proposed::Added(p) => {
                    vr.new += 1;
                    report.proposals.push(p);
                }
                Proposed::Duplicate(_) => vr.duplicates += 1,
            }
        }
        if !opts.dry_run {
            ledger.files.insert(ledger_key, stamp);
        }
    }
    report.vendors = by_vendor.into_values().map(|(v, _)| v).collect();
    report.new = report.vendors.iter().map(|v| v.new).sum();
    report.duplicates = report.vendors.iter().map(|v| v.duplicates).sum();
    if !opts.dry_run {
        ledger.last_run_ms = report.ran_at_ms;
        write_ledger(root, &ledger)?;
    }
    Ok(report)
}

/// Starts a scan in the background when the last one is older than the set
/// age (`AX_STATE_SCAN_HOURS`, default 6). At most one per project runs at a time.
pub fn spawn_if_due(root: &Path, pool: Option<SqlitePool>) {
    if std::env::var_os("AX_STATE_SCAN_OFF").is_some() || !due(root, now_ms()) {
        return;
    }
    static RUNNING: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
        std::sync::OnceLock::new();
    let running = RUNNING.get_or_init(Default::default);
    let root = root.to_path_buf();
    if !running
        .lock()
        .map(|mut r| r.insert(root.clone()))
        .unwrap_or(false)
    {
        return;
    }
    tokio::spawn(async move {
        let opts = ScanOptions::default();
        if let Err(e) = scan(&root, pool.as_ref(), None, &opts).await {
            tracing::warn!("ax: session-state scan of {}: {e}", root.display());
        }
        if let Ok(mut r) = running.lock() {
            r.remove(&root);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    struct Fixture {
        _home: tempfile::TempDir,
        _project: tempfile::TempDir,
        home: SourceHome,
        root: PathBuf,
    }

    fn fixture() -> Fixture {
        let home_dir = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        // An ax project, as `chat_place` knows one.
        std::fs::write(
            root.join(".ax").join(ax_context::directory::DB_FILENAME),
            b"",
        )
        .unwrap();
        let home = SourceHome::at(home_dir.path());
        let cwd = root.to_string_lossy().replace('\\', "/");
        let s = home.home.join(".copilot/session-state/cp-1");
        write(
            &s.join("events.jsonl"),
            &format!(r#"{{"type":"session.start","data":{{"context":{{"cwd":"{cwd}"}}}}}}"#),
        );
        write(
            &s.join("checkpoints/001.md"),
            "<technical_details>\n- Always run npm ci in web-ui before the Rust build, because build.rs reads dist.\n- The SQLite journal must stay in WAL mode, otherwise the admin feed misses writes.\n- Never push to main without a pull request; the release job builds from tags.\n</technical_details>\n",
        );
        // A session of no project, and one of a folder that is no ax project.
        let other = home.home.join(".copilot/session-state/cp-2");
        write(
            &other.join("events.jsonl"),
            r#"{"type":"session.start","data":{}}"#,
        );
        write(
            &other.join("plan.md"),
            "## Notes\n- Always keep the plan short because nobody reads long plans.\n",
        );
        Fixture {
            _home: home_dir,
            _project: project,
            home,
            root,
        }
    }

    #[tokio::test]
    async fn a_scan_proposes_once_and_a_repeat_stores_nothing() {
        let f = fixture();
        // A rule that already says one of the facts.
        write(
            &f.root.join(".agents/rules/git.md"),
            "# Git\n- Never push to main without a pull request; the release job builds from tags.\n",
        );
        let opts = ScanOptions {
            vendors: vec![Vendor::CopilotCli],
            ..ScanOptions::default()
        };
        let first = scan(&f.root, None, Some(f.home.clone()), &opts)
            .await
            .unwrap();
        let cp = &first.vendors[0];
        assert_eq!(cp.vendor, "copilot-cli");
        assert_eq!(cp.sessions, 2);
        assert_eq!(cp.sessions_this_project, 1);
        assert_eq!(cp.sessions_without_project, 1);
        assert_eq!(first.new, 2, "{}", first.text());
        assert_eq!(cp.covered_by_policy, 1);
        let p = &first.proposals[0];
        assert_eq!(p.status, "pending", "never confirmed on its own");
        assert_eq!(p.origin, "session-state");
        assert_eq!(p.session_id, "cpl_cp-1");
        assert_eq!(p.source, "copilot-cli:cp-1/checkpoints/001.md");
        assert_eq!(intel::proposals(&f.root).len(), 2);

        // Unchanged files are not read again; nothing new.
        let again = scan(&f.root, None, Some(f.home.clone()), &opts)
            .await
            .unwrap();
        assert_eq!(again.new, 0);
        assert_eq!(again.vendors[0].files_read, 0);
        // Read again on purpose: every fact is a duplicate, still nothing new.
        let forced = scan(
            &f.root,
            None,
            Some(f.home.clone()),
            &ScanOptions {
                force: true,
                ..opts.clone()
            },
        )
        .await
        .unwrap();
        assert_eq!(forced.new, 0);
        assert_eq!(forced.duplicates, 3);
        assert_eq!(intel::proposals(&f.root).len(), 2);

        // A dismissed proposal is not proposed again either.
        intel::settle(&f.root, &first.proposals[0].id, "dismissed", "").unwrap();
        let after = scan(
            &f.root,
            None,
            Some(f.home.clone()),
            &ScanOptions {
                force: true,
                ..opts
            },
        )
        .await
        .unwrap();
        assert_eq!(after.new, 0);
    }

    #[tokio::test]
    async fn a_dry_run_stores_nothing_and_due_follows_the_ledger() {
        let f = fixture();
        let opts = ScanOptions {
            vendors: vec![Vendor::CopilotCli],
            dry_run: true,
            ..ScanOptions::default()
        };
        let dry = scan(&f.root, None, Some(f.home.clone()), &opts)
            .await
            .unwrap();
        assert_eq!(dry.new, 3);
        assert!(intel::proposals(&f.root).is_empty());
        assert!(due(&f.root, now_ms()), "no scan has run");
        scan(
            &f.root,
            None,
            Some(f.home.clone()),
            &ScanOptions {
                dry_run: false,
                ..opts
            },
        )
        .await
        .unwrap();
        assert!(!due(&f.root, now_ms()));
        assert!(due(&f.root, now_ms() + 7 * 3_600_000));
    }

    #[tokio::test]
    async fn a_fact_already_in_the_vault_is_a_duplicate() {
        let f = fixture();
        std::fs::write(f.root.join("lib.rs"), "pub fn f() {}\n").unwrap();
        let ax = ax_core::Ax::init(&f.root).await.unwrap();
        // A memory in the vault, saved the usual way; its proposal is then gone.
        let p = crate::intel_tool::intel_call(
            &f.root,
            Some(ax.db_pool()),
            &serde_json::json!({"action":"propose","kind":"convention","title":"Run npm ci before the Rust build","body":"Always run npm ci in web-ui before the Rust build, because build.rs reads dist."}),
        )
        .await
        .unwrap();
        let id = p["proposal"]["id"].as_str().unwrap().to_string();
        crate::intel_tool::intel_call(
            &f.root,
            Some(ax.db_pool()),
            &serde_json::json!({"action":"accept","id":id}),
        )
        .await
        .unwrap();
        std::fs::remove_file(intel::intel_dir(&f.root).join("proposals.jsonl")).unwrap();
        let opts = ScanOptions {
            vendors: vec![Vendor::CopilotCli],
            ..ScanOptions::default()
        };
        let r = scan(&f.root, Some(ax.db_pool()), Some(f.home.clone()), &opts)
            .await
            .unwrap();
        assert_eq!(r.new, 2, "{}", r.text());
        assert_eq!(r.duplicates, 1);
    }

    async fn sqlite(path: &Path, sql: &[&'static str], cwd: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        for q in sql {
            let query = sqlx::query(*q);
            let query = if q.contains('?') {
                query.bind(cwd)
            } else {
                query
            };
            query.execute(&pool).await.unwrap();
        }
        pool.close().await;
    }

    #[tokio::test]
    async fn codex_memories_of_this_project_become_proposals() {
        let f = fixture();
        let codex = f.home.home.join(".codex");
        let cwd = f.root.to_string_lossy().into_owned();
        sqlite(
            &codex.join("state_5.sqlite"),
            &[
                "CREATE TABLE threads (id TEXT PRIMARY KEY, cwd TEXT NOT NULL)",
                "INSERT INTO threads VALUES ('t-here', ?), ('t-else', '/somewhere/else')",
            ],
            &cwd,
        )
        .await;
        let db = codex.join("memories_1.sqlite");
        sqlite(
            &db,
            &[
                "CREATE TABLE stage1_outputs (thread_id TEXT PRIMARY KEY, source_updated_at INTEGER NOT NULL, raw_memory TEXT NOT NULL, rollout_summary TEXT NOT NULL, generated_at INTEGER NOT NULL)",
                "INSERT INTO stage1_outputs VALUES ('t-here', 10, '# Use pnpm in this repo\n\nThe lock file is pnpm-lock.yaml, so npm install breaks the build.', '', 0)",
                "INSERT INTO stage1_outputs VALUES ('t-else', 11, '# Another project\n\nThis memory belongs to a folder that is not this project.', '', 0)",
                "INSERT INTO stage1_outputs VALUES ('t-none', 12, '   ', '', 0)",
            ],
            "",
        )
        .await;
        let before = std::fs::read(&db).unwrap();

        let found = session_state::discover_codex(&f.home).await;
        assert_eq!(found.len(), 2, "the empty memory is left out");

        let opts = ScanOptions {
            vendors: vec![Vendor::Codex],
            ..ScanOptions::default()
        };
        let first = scan(&f.root, None, Some(f.home.clone()), &opts)
            .await
            .unwrap();
        let cx = &first.vendors[0];
        assert_eq!(cx.vendor, "codex");
        assert_eq!(cx.sessions_this_project, 1);
        assert_eq!(cx.sessions_without_project, 1);
        assert_eq!(first.new, 1, "{}", first.text());
        let p = &first.proposals[0];
        assert_eq!(p.title, "Use pnpm in this repo");
        assert_eq!(p.status, "pending");
        assert_eq!(p.session_id, "cx_t-here");
        assert_eq!(p.source, "codex:t-here/memories_1.sqlite#t-here");

        let again = scan(&f.root, None, Some(f.home.clone()), &opts)
            .await
            .unwrap();
        assert_eq!(again.new, 0);
        assert_eq!(again.vendors[0].files_read, 0);
        assert_eq!(
            std::fs::read(&db).unwrap(),
            before,
            "Codex files are only read"
        );
    }
}
