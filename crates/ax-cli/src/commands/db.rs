//! `ax db check` and `ax db repair`.

use std::path::{Path, PathBuf};

use ax_db::integrity::{
    check_database, clear_incident, is_transient, record_incident, repair_database, CheckOptions,
    CheckReport, Finding, RepairOptions, RepairReport,
};
use serde::Serialize;

use super::resolve_project_root;

pub async fn run_check(
    path: Option<String>,
    which: String,
    quick: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let targets = targets(&root, &which)?;
    let model = active_model();
    let mut reports = Vec::new();
    for target in targets {
        if !target.required && !target.path.exists() {
            continue;
        }
        let report = check_database(
            &target.path,
            &CheckOptions {
                quick,
                embedding_model: target.embedding_model.then(|| model.clone()),
            },
        )
        .await;
        settle_incident(&target.path, &report.path, &report.findings);
        reports.push(report);
    }
    emit_checks(&reports, json);
    if check_failed(&reports) {
        return Err("integrity check failed".into());
    }
    Ok(())
}

/// A check fails on damage only. Transient findings (WAL frames not yet
/// checkpointed while ax servers run, another writer active) are reported but
/// are not damage, the same judgement `ax doctor` and the incident file make.
fn check_failed(reports: &[CheckReport]) -> bool {
    reports.iter().any(|report| is_incident(&report.findings))
}

pub async fn run_repair(
    path: Option<String>,
    which: String,
    dry_run: bool,
    salvage: bool,
    stop_writers: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path.clone());
    if stop_writers {
        super::daemon::run(path, super::daemon::DaemonAction::Stop).await?;
    }
    let targets = targets(&root, &which)?;
    let model = active_model();
    let mut reports = Vec::new();
    for target in targets {
        if !target.required && !target.path.exists() {
            continue;
        }
        let embedding_model = target.embedding_model.then(|| model.clone());
        let mut repair = repair_database(
            &target.path,
            &RepairOptions {
                dry_run,
                salvage,
                backup_dir: None,
                embedding_model: embedding_model.clone(),
                quick: false,
            },
        )
        .await;
        let mut follow_error = None;
        if repair.proceed && !dry_run {
            match follow_memory(&target.path, &repair.follow_up).await {
                Ok(actions) => repair.actions.extend(actions),
                Err(err) => {
                    follow_error = Some(ax_db::integrity::Finding {
                        code: "io".into(),
                        subject: "follow-up".into(),
                        detail: format!("follow-up step failed: {err}"),
                    })
                }
            }
        }
        let after = check_database(
            &target.path,
            &CheckOptions {
                quick: false,
                embedding_model,
            },
        )
        .await;
        settle_remaining(&mut repair, after.findings, follow_error);
        if !dry_run {
            settle_incident(&target.path, &repair.path, &repair.remaining);
        }
        reports.push(repair);
    }
    emit_repairs(&reports, json);
    if reports.iter().any(|report| !report.ok) {
        return Err("integrity repair left findings".into());
    }
    Ok(())
}

/// Makes the incident file match a check that just ran. Damage is recorded, which
/// blocks writers until `ax db repair`. A clean result, or one where every finding is
/// transient (WAL frames not yet checkpointed, another writer active), is not damage:
/// it clears an older incident instead of blocking writes, as the daemon's quick check does.
fn settle_incident(db_path: &Path, report_path: &str, findings: &[Finding]) {
    if is_incident(findings) {
        let _ = record_incident(
            db_path,
            &CheckReport {
                path: report_path.to_string(),
                ok: false,
                findings: findings.to_vec(),
            },
        );
    } else {
        clear_incident(db_path);
    }
}

/// True when the findings describe damage, not a busy database.
fn is_incident(findings: &[Finding]) -> bool {
    findings.iter().any(|finding| !is_transient(&finding.code))
}

/// Sets what is left after a repair: the re-check's findings, plus a failed follow-up step
/// (re-embed, vector rebuild, re-index), which the database re-check cannot see.
fn settle_remaining(
    repair: &mut RepairReport,
    after: Vec<ax_db::integrity::Finding>,
    follow_error: Option<ax_db::integrity::Finding>,
) {
    repair.remaining = after;
    repair.remaining.extend(follow_error);
    repair.ok = repair.remaining.is_empty();
}

struct Target {
    path: PathBuf,
    required: bool,
    embedding_model: bool,
}

fn targets(root: &Path, which: &str) -> Result<Vec<Target>, String> {
    let project = Target {
        path: root.join(".ax").join("ax.db"),
        required: true,
        embedding_model: true,
    };
    let usage = Target {
        path: ax_usage::usage_db_path(),
        required: which != "all",
        embedding_model: false,
    };
    let global = Target {
        path: ax_utils::paths::resolve_global_db_path(ax_utils::paths::home_dir())
            .unwrap_or_else(|| PathBuf::from(".ax").join("global.db")),
        required: which != "all",
        embedding_model: false,
    };
    match which {
        "project" => Ok(vec![project]),
        "usage" => Ok(vec![usage]),
        "global" => Ok(vec![global]),
        "all" => Ok(vec![project, usage, global]),
        _ => Err("db must be project, usage, global, or all".into()),
    }
}

fn active_model() -> String {
    ax_memory::embed::embed_labeled("ax").1.to_string()
}

async fn follow_memory(path: &Path, follow_up: &[String]) -> Result<Vec<String>, String> {
    if follow_up.is_empty() {
        return Ok(Vec::new());
    }
    let db = ax_db::Database::open(path)
        .await
        .map_err(|err| err.to_string())?;
    let mut done = Vec::new();
    if follow_up.iter().any(|action| action == "reembed") {
        let mut total = 0usize;
        for _ in 0..10_000 {
            let updated = ax_memory::reembed_stale(db.pool(), 200)
                .await
                .map_err(|err| err.to_string())?;
            total += updated;
            if updated == 0 {
                break;
            }
        }
        done.push(format!("reembed:{total}"));
    }
    if follow_up.iter().any(|action| action == "rebuild_vectors") {
        let indexed = ax_memory::rebuild_vector_index(db.pool())
            .await
            .map_err(|err| err.to_string())?;
        done.push(format!("rebuild_vectors:{indexed}"));
    }
    if follow_up
        .iter()
        .any(|action| action.starts_with("reindex:"))
    {
        if let Some(root) = project_root_of(path) {
            let queries = ax_db::queries::QueryBuilder::new(db.pool().clone());
            let actions = ax_extraction::reindex_damaged_files(&root, &queries, follow_up)
                .await
                .map_err(|err| err.to_string())?;
            done.extend(actions);
        }
    }
    db.close().await;
    Ok(done)
}

fn project_root_of(path: &Path) -> Option<std::path::PathBuf> {
    let parent = path.parent()?;
    if parent.file_name().and_then(|name| name.to_str()) == Some(".ax") {
        parent.parent().map(Path::to_path_buf)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{check_failed, is_incident, project_root_of, settle_incident, settle_remaining};
    use ax_db::integrity::{CheckReport, Finding, RepairReport};
    use std::path::Path;

    fn report() -> RepairReport {
        RepairReport {
            path: "/work/app/.ax/ax.db".into(),
            ok: false,
            proceed: true,
            dry_run: false,
            backup: None,
            actions: vec!["rebuilt indexes".into()],
            follow_up: vec!["reindex:src/foo.rs".into()],
            remaining: Vec::new(),
        }
    }

    fn finding(code: &str, detail: &str) -> Finding {
        Finding {
            code: code.into(),
            subject: String::new(),
            detail: detail.into(),
        }
    }

    #[test]
    fn a_failed_follow_up_step_fails_the_repair_even_when_the_recheck_is_clean() {
        let mut repair = report();
        settle_remaining(
            &mut repair,
            Vec::new(),
            Some(finding(
                "io",
                "follow-up step failed: src/foo.rs unreadable",
            )),
        );
        assert!(!repair.ok);
        assert_eq!(repair.remaining.len(), 1);
        assert!(repair.remaining[0].detail.contains("src/foo.rs unreadable"));
    }

    #[test]
    fn a_failed_follow_up_step_is_kept_next_to_the_recheck_findings() {
        let mut repair = report();
        settle_remaining(
            &mut repair,
            vec![finding("stale_embedding", "3 memories")],
            Some(finding("io", "follow-up step failed: reembed")),
        );
        assert!(!repair.ok);
        let codes: Vec<&str> = repair.remaining.iter().map(|f| f.code.as_str()).collect();
        assert_eq!(codes, ["stale_embedding", "io"]);
    }

    #[test]
    fn a_clean_recheck_without_follow_up_errors_is_ok() {
        let mut repair = report();
        repair
            .remaining
            .push(finding("stale", "replaced by the re-check"));
        settle_remaining(&mut repair, Vec::new(), None);
        assert!(repair.ok);
        assert!(repair.remaining.is_empty());
    }

    #[test]
    fn a_check_fails_on_damage_and_not_on_wal_frames() {
        let busy = CheckReport {
            path: "ax.db".into(),
            ok: false,
            findings: vec![finding("wal_uncheckpointed", "frames")],
        };
        assert!(!check_failed(std::slice::from_ref(&busy)));
        let damaged = CheckReport {
            path: "usage.db".into(),
            ok: false,
            findings: vec![finding("orphan_file_contents", "1 row")],
        };
        assert!(check_failed(&[busy, damaged]));
    }

    #[test]
    fn only_transient_findings_are_not_an_incident() {
        assert!(!is_incident(&[]));
        assert!(!is_incident(&[finding("wal_uncheckpointed", "frames")]));
        assert!(!is_incident(&[
            finding("wal_uncheckpointed", "frames"),
            finding("writers_active", "daemon"),
        ]));
        assert!(is_incident(&[
            finding("wal_uncheckpointed", "frames"),
            finding("orphan_file_contents", "1 row"),
        ]));
    }

    #[test]
    fn a_check_with_only_wal_frames_clears_an_older_incident_and_damage_records_one() {
        let dir = std::env::temp_dir().join(format!("ax-db-incident-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("ax.db");
        let incident = ax_db::integrity::incident_path(&db);

        settle_incident(&db, "ax.db", &[finding("orphan_file_contents", "1 row")]);
        assert!(ax_db::integrity::writers_blocked(&db));

        settle_incident(&db, "ax.db", &[finding("wal_uncheckpointed", "frames")]);
        assert!(!incident.exists());
        assert!(!ax_db::integrity::writers_blocked(&db));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_database_inside_dot_ax_names_the_project_and_any_other_file_does_not() {
        assert_eq!(
            project_root_of(Path::new("/work/app/.ax/ax.db")).as_deref(),
            Some(Path::new("/work/app"))
        );
        assert!(project_root_of(Path::new("/tmp/ax.db")).is_none());
    }
}

fn emit_checks(reports: &[CheckReport], json: bool) {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(reports).unwrap_or_else(|_| "[]".into())
        );
        return;
    }
    for report in reports {
        println!("{}", report.path);
        if !report.ok && !is_incident(&report.findings) {
            println!("ok: true (busy, not damaged)");
        } else {
            println!("ok: {}", report.ok);
        }
        for finding in &report.findings {
            let note = if is_transient(&finding.code) {
                "note: "
            } else {
                ""
            };
            println!("- {note}{}: {}", finding.code, finding.detail);
        }
    }
}

#[derive(Serialize)]
struct RepairView<'a> {
    path: &'a str,
    ok: bool,
    dry_run: bool,
    backup: &'a Option<String>,
    actions: &'a [String],
    remaining: &'a [ax_db::integrity::Finding],
}

fn emit_repairs(reports: &[RepairReport], json: bool) {
    if json {
        let views: Vec<RepairView> = reports
            .iter()
            .map(|report| RepairView {
                path: &report.path,
                ok: report.ok,
                dry_run: report.dry_run,
                backup: &report.backup,
                actions: &report.actions,
                remaining: &report.remaining,
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&views).unwrap_or_else(|_| "[]".into())
        );
        return;
    }
    for report in reports {
        println!("{}", report.path);
        println!("ok: {}", report.ok);
        if let Some(backup) = &report.backup {
            println!("backup: {backup}");
        }
        for action in &report.actions {
            println!("- {action}");
        }
        for finding in &report.remaining {
            println!("- {}: {}", finding.code, finding.detail);
        }
    }
}
