//! `REPORT.md`. Owned by round R09, which writes the tables, the
//! strongest baseline, "Not measured and why", the gates, the ranked
//! bottlenecks and the reproduction commands. R01 fixes the signature and
//! emits only the "Not measured and why" section, so even an early report
//! never hides a missing measurement.

use std::fmt::Write as _;

use super::BenchReport;

/// The report as Markdown.
pub fn to_markdown(report: &BenchReport) -> String {
    let mut out = String::from("# AX intelligence benchmark report\n\n");
    let _ = writeln!(out, "Schema version {}.\n", report.schema_version);
    out.push_str("## Not measured and why\n\n");
    if report.not_measured.is_empty() {
        out.push_str("(none listed)\n");
    }
    for item in &report.not_measured {
        let by = item
            .decided_by
            .as_deref()
            .map(|d| format!(" ({d})"))
            .unwrap_or_default();
        let state = if item.deferred {
            "DEFERRED"
        } else {
            "NOT_MEASURED"
        };
        let _ = writeln!(out, "- {}: {state}: {}{by}", item.item, item.reason);
    }
    out
}
