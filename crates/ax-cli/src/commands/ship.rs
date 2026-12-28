use crate::commands::{quiet_and_uninitialized, resolve_target_dir};

pub struct ShipArgs {
    pub path: Option<String>,
    pub watch: bool,
    pub evaluate: bool,
    pub ci: bool,
    pub draft: bool,
    pub title: Option<String>,
    pub port: u16,
    pub open: bool,
    pub auto_commit: bool,
    pub revert_on_fail: bool,
    pub quiet: bool,
}

pub async fn run(args: ShipArgs) -> Result<(), String> {
    let ShipArgs {
        path,
        watch,
        evaluate,
        ci,
        draft,
        title,
        port,
        open,
        auto_commit,
        revert_on_fail,
        quiet,
    } = args;
    let root = resolve_target_dir(path);
    if evaluate && quiet_and_uninitialized(&root, quiet) {
        return Ok(());
    }

    if evaluate || ci {
        let mode = if ci { "ci" } else { "evaluate" };
        if ci {
            ax_usage::log_ship_ci(Some(&root), "start");
        } else {
            ax_usage::log_ship(Some(&root), format!("start mode={mode}"));
        }
        let overrides = ax_ship::AutoCommitOverride {
            enabled: if auto_commit { Some(true) } else { None },
            revert_on_fail: if revert_on_fail { Some(true) } else { None },
        };
        // Test runners run in their own process group, which a Ctrl+C in
        // the terminal does not reach. Dropping the evaluate on Ctrl+C stops
        // them (and the test processes they started) before ax exits.
        let evaluated = tokio::select! {
            r = ax_ship::evaluate_project_with_overrides(root.clone(), overrides) => r,
            _ = tokio::signal::ctrl_c() => Err("interrupted".to_string()),
        };
        let report = match evaluated {
            Ok(r) => r,
            Err(e) => {
                if ci {
                    ax_usage::log_ship_ci(Some(&root), "fail stage=evaluate");
                } else {
                    ax_usage::log_ship(Some(&root), format!("fail mode={mode}"));
                }
                return Err(e);
            }
        };
        let json = serde_json::to_string_pretty(&report).unwrap_or_default();
        if ci {
            let status = if report.quality_gate.passed {
                "passed"
            } else {
                "failed"
            };
            ax_usage::log_ship_ci(
                Some(&root),
                format!("status={status} steps={}", report.quality_gate.steps.len()),
            );
            eprintln!(
                "ax-ship-ci: status={status} steps={} sonar={}",
                report.quality_gate.steps.len(),
                report
                    .quality_gate
                    .sonar
                    .as_ref()
                    .map(|s| if s.passed { "passed" } else { "failed" })
                    .unwrap_or("n/a")
            );
            println!("{json}");
            if !report.quality_gate.passed {
                // Not `std::process::exit`: when stdout is a pipe or a file,
                // `main` copies it through a pipe of its own, and a process
                // that exits here ends before the report has been copied.
                super::exit_with_status(1);
            }
            return Ok(());
        }
        ax_usage::log_ship(
            Some(&root),
            format!(
                "ok mode=evaluate passed={}",
                if report.quality_gate.passed { "1" } else { "0" }
            ),
        );
        if quiet {
            if let Some(line) =
                quiet_failure_line(report.quality_gate.passed, &report.quality_gate.steps)
            {
                eprintln!("{line}");
            }
        } else {
            println!("{json}");
        }
        return Ok(());
    }

    if draft {
        ax_usage::log_ship(Some(&root), "start mode=draft");
        let daemon = ax_ship::ShipDaemon::new(root.clone());
        let cfg = daemon.config().await;
        let pipeline = ax_ship::ShipPipeline::new(root.clone(), cfg, daemon.bus);
        let pr = match pipeline
            .create_draft_pr(
                title.as_deref().unwrap_or("ax ship draft"),
                "Draft PR created by ax Command Center",
            )
            .await
        {
            Ok(pr) => pr,
            Err(e) => {
                ax_usage::log_ship(Some(&root), "fail mode=draft");
                return Err(e);
            }
        };
        ax_usage::log_ship(Some(&root), format!("ok mode=draft pr={}", pr.number));
        println!("Draft PR #{} — {}", pr.number, pr.url);
        return Ok(());
    }

    if watch {
        #[cfg(feature = "web")]
        {
            ax_usage::log_ship(Some(&root), format!("start mode=watch port={port}"));
            return ax_web::serve(root, port, open).await;
        }
        #[cfg(not(feature = "web"))]
        {
            let _ = (port, open);
            return Err(crate::commands::unavailable_in_headless_build(
                "ax ship --watch",
            ));
        }
    }

    Err("usage: ax ship --watch | --evaluate | --ci | --draft".into())
}

/// The single stderr line `ax ship --evaluate --quiet` prints; `None` when the gate passed.
pub(crate) fn quiet_failure_line(
    passed: bool,
    steps: &[ax_ship::GateStepStatus],
) -> Option<String> {
    if passed {
        return None;
    }
    let failed: Vec<&str> = steps
        .iter()
        .filter(|s| s.status == "failed")
        .map(|s| s.step.as_str())
        .collect();
    if failed.is_empty() {
        Some("ax: quality gate failed".into())
    } else {
        Some(format!("ax: quality gate failed: {}", failed.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::quiet_failure_line;
    use ax_ship::GateStepStatus;

    fn step(name: &str, status: &str) -> GateStepStatus {
        GateStepStatus {
            step: name.into(),
            status: status.into(),
            detail: None,
        }
    }

    #[test]
    fn passing_gate_prints_nothing() {
        let steps = [step("index", "passed"), step("sonar", "skipped")];
        assert_eq!(quiet_failure_line(true, &steps), None);
    }

    #[test]
    fn failing_gate_lists_failed_steps() {
        let steps = [
            step("tests", "failed"),
            step("sonar", "skipped"),
            step("policy", "failed"),
        ];
        assert_eq!(
            quiet_failure_line(false, &steps).as_deref(),
            Some("ax: quality gate failed: tests, policy")
        );
    }

    #[test]
    fn failing_gate_without_failed_step_still_says_so() {
        let steps = [step("index", "passed")];
        assert_eq!(
            quiet_failure_line(false, &steps).as_deref(),
            Some("ax: quality gate failed")
        );
    }
}
