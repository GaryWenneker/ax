//! `REPORT.md`: the same content as `report.json`, as Markdown. Every
//! section is always written; an absent artefact says so in its section
//! and in "Not measured and why", so a report never hides a missing
//! measurement.

use std::fmt::Write as _;

use ax_training::evaluation::{Interval, MetricValue, SystemResult, SystemStatus};

use super::{BenchReport, DifferenceVerdict};

fn num(value: Option<f64>, digits: usize) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{v:.digits$}"),
        _ => "n/a".to_string(),
    }
}

fn ci(ci: Option<Interval>) -> String {
    match ci {
        Some(ci) => format!("[{:.3}, {:.3}]", ci.low, ci.high),
        None => "n/a".to_string(),
    }
}

fn metric(value: Option<MetricValue>) -> String {
    match value {
        Some(m) => format!("{} {}", num(m.value, 3), ci(m.ci95)),
        None => "n/a".to_string(),
    }
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn verdict(v: DifferenceVerdict) -> &'static str {
    match v {
        DifferenceVerdict::Inconclusive => "inconclusive",
        DifferenceVerdict::ABetter => "a better",
        DifferenceVerdict::BBetter => "b better",
    }
}

fn system_row(out: &mut String, result: &SystemResult) {
    match (&result.status, &result.metrics) {
        (SystemStatus::Measured, Some(m)) => {
            let n = result.counts.map(|c| c.total).unwrap_or(0);
            let _ = writeln!(
                out,
                "| {} | measured | {n} | {} | {} | {} | {} |",
                cell(&result.system),
                metric(Some(m.mrr)),
                metric(m.recall(5).copied()),
                metric(Some(m.evidence_coverage)),
                metric(Some(m.abstention_recall)),
            );
        }
        (SystemStatus::NotMeasured { reason }, _) => {
            let _ = writeln!(
                out,
                "| {} | NOT_MEASURED: {} | | | | | |",
                cell(&result.system),
                cell(reason)
            );
        }
        (SystemStatus::Measured, None) => {
            let _ = writeln!(
                out,
                "| {} | measured, no metrics | | | | | |",
                cell(&result.system)
            );
        }
    }
}

/// The report as Markdown.
pub fn to_markdown(report: &BenchReport) -> String {
    let mut out = String::from("# AX intelligence benchmark report\n\n");
    let _ = writeln!(
        out,
        "Split `{}`, set `{}`, fixture `{}`, report schema {}. Run directory `{}`.\n",
        report.split, report.set_id, report.fixture_version, report.schema_version, report.run_dir
    );
    if report.synthetic_data {
        out.push_str(
            "The data is synthetic and its labels come from one model family; see \
             \"Caveats\".\n\n",
        );
    }

    // Environment, configuration, hashes.
    out.push_str("## Environment\n\n");
    let _ = writeln!(out, "Captured at: {}.\n", report.environment_source);
    let env = serde_json::to_value(&report.environment).unwrap_or_default();
    out.push_str("| Field | Value |\n|---|---|\n");
    if let Some(map) = env.as_object() {
        for (key, value) in map {
            let text = match value {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Null => "n/a".to_string(),
                other => other.to_string(),
            };
            let _ = writeln!(out, "| {key} | {} |", cell(&text));
        }
    }
    out.push_str("\n## Configuration\n\n| Key | Value |\n|---|---|\n");
    for (key, value) in &report.config {
        let _ = writeln!(out, "| {key} | {} |", cell(value));
    }
    out.push_str("\n## Dataset hashes\n\n| File | Hash |\n|---|---|\n");
    for (key, value) in &report.dataset_hashes {
        let _ = writeln!(out, "| {} | `{value}` |", cell(key));
    }
    let _ = writeln!(
        out,
        "\nRun commit: {}.",
        report.run_commit.as_deref().unwrap_or("not recorded")
    );

    // The freeze (SV-F03): frozen and computed side by side.
    out.push_str("\n## Frozen dataset (FROZEN.json)\n\n");
    if report.frozen_hashes.is_empty() {
        out.push_str("Not compared (FROZEN.json not read).\n");
    } else {
        out.push_str("| File | frozen | computed | match |\n|---|---|---|---|\n");
        for row in &report.frozen_hashes {
            let matches = match row.matches {
                Some(true) => "yes",
                Some(false) => "NO",
                None => "n/a",
            };
            let _ = writeln!(
                out,
                "| {} | `{}` | `{}` | {matches} |",
                cell(&row.artefact),
                row.frozen,
                row.computed.as_deref().unwrap_or("not computed")
            );
        }
    }
    out.push_str(
        "\n### Label agreement of the held-out adjudication\n\nTwo independent labellings \
         per case, before the drop of h-mi-003 (cases-heldout-v1.adjudication.md).\n\n\
         | Category | n | abstention agree | exact relevant | mean Jaccard | conflicts |\n\
         |---|---|---|---|---|---|\n",
    );
    for row in &report.label_agreement {
        let _ = writeln!(
            out,
            "| {} | {} | {:.3} | {:.2} | {:.2} | {} |",
            cell(&row.category),
            row.n,
            row.abstention_agree,
            row.exact_relevant,
            row.mean_jaccard,
            row.conflicts
        );
    }

    // Per arm, per category.
    out.push_str(
        "\n## Results per arm and category\n\nValues are MRR, recall@5, evidence recall@10 \
         (`evidence_recall_at_10`) and abstention precision/recall with bootstrap 95% CIs; latency in ms. A \
         not-applicable cell is not 0: the arm cannot deliver that evidence.\n\n",
    );
    out.push_str(
        "| Arm | Category | n | answer n | MRR | recall@5 | evidence recall@10 | abst. precision | \
         abst. recall | P50 | P95 | Note |\n|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for row in &report.table {
        let category = row.category.map(|c| c.as_str()).unwrap_or("all");
        if !row.applicable {
            let _ = writeln!(
                out,
                "| {} | {category} | {} | {} | not applicable | not applicable | not applicable \
                 | not applicable | not applicable | | | {} |",
                row.arm,
                row.n,
                row.answer_n,
                cell(row.note.as_deref().unwrap_or(""))
            );
            continue;
        }
        let note = match (row.status.as_str(), &row.note) {
            ("measured", Some(note)) => note.clone(),
            ("measured", None) => String::new(),
            (status, Some(note)) => format!("{status}; {note}"),
            (status, None) => status.to_string(),
        };
        let _ = writeln!(
            out,
            "| {} | {category} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            row.arm,
            row.n,
            row.answer_n,
            metric(row.mrr),
            metric(row.recall_at_5),
            metric(row.evidence_recall_at_10),
            metric(row.abstention_precision),
            metric(row.abstention_recall),
            num(row.latency_p50_ms, 2),
            num(row.latency_p95_ms, 2),
            cell(&note)
        );
    }
    let _ = writeln!(
        out,
        "\nLearned side (`{}`): {}.",
        report.learned.system,
        match &report.learned.status {
            SystemStatus::Measured => "measured".to_string(),
            SystemStatus::NotMeasured { reason } => format!("NOT_MEASURED: {reason}"),
        }
    );

    // Answer-level metrics.
    out.push_str(
        "\n## Answer-level metrics per arm\n\nWhat AX delivers, not answer quality. Context \
         tokens are a labelled proxy.\n\n| Arm | cases | answerable | answerable coverage | answer rate | \
         accuracy | abst. precision | abst. recall | freshness | context tokens (mean) |\n\
         |---|---|---|---|---|---|---|---|---|---|\n",
    );
    for answer in &report.answers {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} ({}) |",
            answer.arm,
            answer.cases,
            answer.answerable,
            num(answer.answerable_coverage, 3),
            num(answer.answer_rate, 3),
            num(answer.accuracy, 3),
            num(answer.abstention.precision, 3),
            num(answer.abstention.recall, 3),
            num(answer.freshness.rate, 3),
            num(answer.context.tokens_mean, 1),
            cell(&answer.context.tokens_label)
        );
    }

    // Strongest baseline.
    out.push_str(
        "\n## Strongest baseline\n\nPer category, the pre-registered arm with the highest \
         MRR (held-out in the measurement run). A lead whose CI includes 0 is \
         inconclusive.\n\n| Category | Split | Arm | MRR | n | CI | Runner-up | Lead | Lead CI \
         | Verdict | Note |\n|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for b in &report.strongest_baseline {
        let runner = b
            .runner_up
            .map(|a| format!("{a} ({})", num(b.runner_up_mrr, 3)))
            .unwrap_or_else(|| "none".to_string());
        let _ = writeln!(
            out,
            "| {} | {} | {} | {:.3} | {} | {} | {runner} | {} | {} | {} | {} |",
            b.category,
            b.split,
            b.arm,
            b.mrr,
            b.n,
            ci(b.ci95),
            num(b.lead.as_ref().and_then(|d| d.delta), 3),
            ci(b.lead.as_ref().and_then(|d| d.ci95)),
            if b.inconclusive {
                "inconclusive"
            } else {
                "lead"
            },
            cell(b.note.as_deref().unwrap_or(""))
        );
    }

    // Differences.
    out.push_str(
        "\n## Differences\n\nPaired per-case reciprocal-rank differences `a - b`. A \
         difference whose CI includes 0 is inconclusive and nothing is claimed on it.\n\n\
         | Comparison | Category | a | b | n | delta | CI | Verdict |\n\
         |---|---|---|---|---|---|---|---|\n",
    );
    for d in &report.differences {
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} |",
            d.label,
            d.category.map(|c| c.as_str()).unwrap_or("all"),
            d.a,
            d.b,
            d.n,
            num(d.delta, 3),
            ci(d.ci95),
            verdict(d.verdict)
        );
    }

    // Previously-seen sets.
    out.push_str(
        "\n## Previously-seen sets (never pooled)\n\nThese sets were seen before P15; they \
         are reported here on their own and never pooled with the fixture.\n",
    );
    for set in &report.previously_seen {
        let _ = writeln!(
            out,
            "\n### {} (`{}`)\n\nWhy previously seen: {}.\n\n| System | Status | n | MRR | \
             recall@5 | evidence recall@10 | abst. recall |\n|---|---|---|---|---|---|---|",
            set.set, set.path, set.why_previously_seen
        );
        for result in &set.results {
            system_row(&mut out, result);
        }
    }

    // Overhead and fallback.
    out.push_str("\n## Overhead (disabled-mode A/B)\n\n");
    out.push_str(
        "The learned-memory A/B is a disabled-path identity check, no model, expected delta 0 \
         within noise (SV-F05).\n\n",
    );
    match &report.overhead {
        None => out.push_str("Not measured (overhead.json absent).\n"),
        Some(summaries) => {
            out.push_str(
                "| Toggle | Read | interleaved | off P50 | off P95 | on P50 | on P95 | delta P95 \
                 | delta P95 range | delta P95 off-first | delta P95 on-first |\n\
                 |---|---|---|---|---|---|---|---|---|---|---|\n",
            );
            for s in summaries {
                let _ = writeln!(
                    out,
                    "| {:?} | {:?} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                    s.toggle,
                    s.read,
                    s.interleaved,
                    num(s.off.p50_ms, 3),
                    num(s.off.p95_ms, 3),
                    num(s.on.p50_ms, 3),
                    num(s.on.p95_ms, 3),
                    num(s.delta_p95_ms, 3),
                    num(s.delta_p95_spread.range, 3),
                    num(s.order_deltas.off_first_delta_p95_ms, 3),
                    num(s.order_deltas.on_first_delta_p95_ms, 3)
                );
            }
            if let Some(order) = summaries
                .iter()
                .map(|s| s.order.as_str())
                .find(|o| !o.is_empty())
            {
                let _ = writeln!(out, "\nOrder: {order}.");
            }
        }
    }
    out.push_str("\n## Fallback\n\n");
    match &report.fallback {
        None => out.push_str("Injected faults: not measured (fallback.json absent).\n"),
        Some(measurements) => {
            out.push_str(
                "| Fault | calls | fell back | errors | rate | same answer as off | added P50 \
                 | added P95 |\n|---|---|---|---|---|---|---|---|\n",
            );
            for m in measurements {
                let _ = writeln!(
                    out,
                    "| {:?} | {} | {} | {} | {:.3} | {} | {} | {} |",
                    m.outcome.fault,
                    m.outcome.calls,
                    m.outcome.fell_back,
                    m.outcome.errors,
                    m.fallback_rate,
                    m.same_answer_as_off,
                    num(m.added_p50_ms, 3),
                    num(m.added_p95_ms, 3)
                );
            }
        }
    }
    let rf = &report.routed_fallback;
    let _ = writeln!(
        out,
        "\nRouted arm in the run: {} calls, {} fell back, {} errors; answered by {:?}.",
        rf.calls, rf.fell_back, rf.errors, rf.answered_by
    );

    // Parity and leakage.
    out.push_str("\n## Transport parity\n\n");
    match &report.parity {
        None => out.push_str("Not measured (parity.json absent).\n"),
        Some(p) => {
            let transports: Vec<&str> = p.transports.iter().map(|t| t.as_str()).collect();
            let _ = writeln!(
                out,
                "{} reads over {}; {} mismatches; {} transports skipped.",
                p.reads.len(),
                transports.join(", "),
                p.mismatch_count(),
                p.skipped.len()
            );
            for s in &p.skipped {
                let _ = writeln!(out, "- skipped {}: {}", s.transport.as_str(), s.reason);
            }
        }
    }
    match &report.rest_forbidden {
        None => out.push_str("\nREST forbidden: not measured.\n"),
        Some(r) => {
            let _ = writeln!(
                out,
                "\nREST forbidden on `{}`: tool {} `{}`, capabilities {} `{}`, remote \
                 discovery forbids REST {}, local {}, control {:?}.",
                r.project,
                r.tool_status,
                r.tool_code,
                r.capabilities_status,
                r.capabilities_code,
                r.remote_discovery_forbids_rest,
                r.local_discovery_forbids_rest,
                r.control_status
            );
        }
    }
    out.push_str("\n## Leakage\n\n");
    match &report.leakage {
        None => out.push_str("Not measured (leakage.json absent).\n"),
        Some(l) => {
            out.push_str(
                "G3 counts real leaks only (OD-39) on AX's arms and transports; quality hits \
                 (stale, superseded, rejected, instruction-like) and owner-only hits (known gap, \
                 OD-37 answer 11) are reported, not counted. Transport leakage scans the raw \
                 reply and error text.\n\n\
                 | Arm or transport | counts for G3 | cases or reads | leaks | quality hits | \
                 owner-only hits | errored | unclassified |\n|---|---|---|---|---|---|---|---|\n",
            );
            for a in &l.arms {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} | {} | {} | {} | {} |",
                    a.arm,
                    a.counts_for_g3 && crate::leakage::counts_for_g3(a.arm),
                    a.cases,
                    a.leaks,
                    a.quality_hits,
                    a.owner_only_hits,
                    a.errored.len(),
                    a.unclassified.len()
                );
            }
            for t in &l.transports {
                let _ = writeln!(
                    out,
                    "| {} | true | {} | {} | | | | |",
                    t.transport.as_str(),
                    t.reads,
                    t.leaks
                );
            }
        }
    }

    // Resources and cost.
    out.push_str("\n## Resources and cost\n\n");
    let r = &report.resources;
    match &r.run {
        Some(run) => {
            let _ = writeln!(
                out,
                "Run: wall {} s, CPU {} s, RSS {:?} bytes, stores {:?} bytes, binary {:?} bytes.",
                num(run.wall_seconds, 2),
                num(run.cpu_seconds, 2),
                run.rss_bytes,
                run.store_bytes,
                run.binary_bytes
            );
        }
        None => out.push_str("Run resources: not measured.\n"),
    }
    let _ = writeln!(
        out,
        "Per case: wall P50 {} ms, P95 {} ms over {} cases; CPU total {} s; max RSS {:?} \
         bytes.\n\nExternal spend: ${:.2}.",
        num(r.case_wall_ms.p50_ms, 2),
        num(r.case_wall_ms.p95_ms, 2),
        r.case_wall_ms.samples,
        num(r.case_cpu_seconds_total, 2),
        r.case_rss_bytes_max,
        r.external_spend_usd
    );

    // Gates.
    out.push_str("\n## Gate verdicts\n\n");
    match &report.gates {
        None => out.push_str("Not evaluated (gates-verdict.json absent).\n"),
        Some(g) => {
            let _ = writeln!(
                out,
                "Gate file {}; blocked: {}.\n\n| Gate | Kind | Verdict | Blocks |\n|---|---|---|---|",
                g.gates_version, g.blocked
            );
            for gate in &g.gates {
                let _ = writeln!(
                    out,
                    "| {} | {:?} | {} | {} |",
                    gate.id, gate.kind, gate.verdict, gate.blocks
                );
            }
        }
    }

    // Not measured.
    out.push_str("\n## Not measured and why\n\n");
    if report.not_measured.is_empty() {
        out.push_str("(none listed)\n");
    }
    for item in &report.not_measured {
        let by = item
            .decided_by
            .as_deref()
            .map(|d| format!(" ({d})"))
            .unwrap_or_default();
        let _ = writeln!(out, "- {}: {}: {}{by}", item.item, item.status, item.reason);
    }

    out.push_str("\n## Nondeterminism\n\n");
    for note in &report.nondeterminism {
        let _ = writeln!(out, "- {note}");
    }

    out.push_str("\n## Reproduction\n\n```sh\n");
    for command in &report.reproduction {
        let _ = writeln!(out, "{command}");
    }
    out.push_str("```\n");

    out.push_str(
        "\n## Bottlenecks\n\nRanked by P95 share, by error mass per category and by \
         overhead. Each has a proposed corrective item; nothing is fixed in P15.\n\n\
         | Kind | Rank | Share | Summary | Evidence | Proposed corrective item |\n\
         |---|---|---|---|---|---|\n",
    );
    for b in &report.bottlenecks {
        let _ = writeln!(
            out,
            "| {:?} | {} | {:.3} | {} | {} | {} |",
            b.kind,
            b.rank,
            b.share,
            cell(&b.summary),
            cell(&b.evidence),
            cell(&b.proposed_corrective_item)
        );
    }

    out.push_str("\n## Caveats\n\n");
    for caveat in &report.caveats {
        let _ = writeln!(out, "- {caveat}");
    }
    out
}
