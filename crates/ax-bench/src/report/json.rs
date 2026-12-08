//! `report.json`: the plain serde form of [`BenchReport`].

use std::path::{Path, PathBuf};

use super::{markdown, BenchReport, REPORT_JSON_FILE, REPORT_MARKDOWN_FILE};

/// The report as pretty JSON.
pub fn to_json(report: &BenchReport) -> anyhow::Result<String> {
    Ok(serde_json::to_string_pretty(report)?)
}

/// A report read back from JSON.
pub fn from_json(text: &str) -> anyhow::Result<BenchReport> {
    Ok(serde_json::from_str(text)?)
}

/// Writes `report.json` and `REPORT.md` into `dir` (created when absent)
/// and returns their paths.
pub fn write_report(dir: &Path, report: &BenchReport) -> anyhow::Result<(PathBuf, PathBuf)> {
    std::fs::create_dir_all(dir)?;
    let json_path = dir.join(REPORT_JSON_FILE);
    let markdown_path = dir.join(REPORT_MARKDOWN_FILE);
    std::fs::write(&json_path, to_json(report)? + "\n")?;
    std::fs::write(&markdown_path, markdown::to_markdown(report))?;
    Ok((json_path, markdown_path))
}
