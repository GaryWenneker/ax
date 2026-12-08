//! `report.json`. Owned by round R09; R01 gives the plain serde form.

use super::BenchReport;

/// The report as pretty JSON.
pub fn to_json(report: &BenchReport) -> anyhow::Result<String> {
    Ok(serde_json::to_string_pretty(report)?)
}

/// A report read back from JSON.
pub fn from_json(text: &str) -> anyhow::Result<BenchReport> {
    Ok(serde_json::from_str(text)?)
}
