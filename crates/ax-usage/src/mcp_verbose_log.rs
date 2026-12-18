//! Daily MCP verbose log files under `<project>/.ax/mcp-verbose-YYYY-MM-DD.log`.
//!
//! Calendar day boundaries follow `[ui].timezone` in `.ax/ship.toml` (empty / `local` = host local).

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, NaiveDate, Utc};
use chrono_tz::Tz;
use serde::Deserialize;

pub const LEGACY_LOG_NAME: &str = "mcp-verbose.log";
pub const DATED_LOG_PREFIX: &str = "mcp-verbose-";
pub const DATED_LOG_SUFFIX: &str = ".log";

#[derive(Debug, Deserialize, Default)]
struct ShipUiFile {
    #[serde(default)]
    ui: UiSection,
}

#[derive(Debug, Deserialize, Default)]
struct UiSection {
    #[serde(default)]
    timezone: String,
}

/// MCP verbose file logging is always on.
pub fn verbose_enabled(_project_root: Option<&Path>) -> bool {
    true
}

/// Path to today's log file for a project (after legacy migration attempt).
pub fn mcp_verbose_log_path(project_root: &Path) -> PathBuf {
    current_log_path(Some(project_root))
}

/// Active dated log path for `project_root` (or `~/.ax/` when None).
pub fn current_log_path(project_root: Option<&Path>) -> PathBuf {
    let ax_dir = ax_dir_for(project_root);
    let _ = migrate_legacy_log(project_root);
    let day = rotation_calendar_date(project_root, Utc::now());
    path_for_date(&ax_dir, day)
}

pub fn path_for_date(ax_dir: &Path, day: NaiveDate) -> PathBuf {
    ax_dir.join(format!(
        "{DATED_LOG_PREFIX}{}{DATED_LOG_SUFFIX}",
        day.format("%Y-%m-%d")
    ))
}

pub fn parse_log_day_from_filename(name: &str) -> Option<NaiveDate> {
    let stem = name
        .strip_prefix(DATED_LOG_PREFIX)?
        .strip_suffix(DATED_LOG_SUFFIX)?;
    NaiveDate::parse_from_str(stem, "%Y-%m-%d").ok()
}

/// Calendar date in the configured rotation timezone at `instant`.
pub fn rotation_calendar_date(project_root: Option<&Path>, instant: DateTime<Utc>) -> NaiveDate {
    let tz_str = read_ship_timezone(project_root);
    if tz_str.is_empty() || tz_str.eq_ignore_ascii_case("local") {
        return instant.with_timezone(&Local).date_naive();
    }
    if let Ok(tz) = tz_str.parse::<Tz>() {
        return instant.with_timezone(&tz).date_naive();
    }
    instant.date_naive()
}

pub fn read_ship_timezone(project_root: Option<&Path>) -> String {
    let Some(root) = project_root else {
        return String::new();
    };
    let root = strip_verbatim_prefix(root);
    let path = root.join(".ax").join("ship.toml");
    let Ok(text) = fs::read_to_string(&path) else {
        return String::new();
    };
    toml::from_str::<ShipUiFile>(&text)
        .map(|c| c.ui.timezone.trim().to_string())
        .unwrap_or_default()
}

/// Append trace lines with UTC ISO timestamps (one line per event).
///
/// Never creates a project `.ax/` folder. Quiet hooks in uninitialized
/// checkouts must stay side-effect free (`hooks_without_ax` tests).
pub fn append_verbose_log(lines: &[String], project_root: Option<&Path>) {
    if lines.is_empty() || !verbose_enabled(project_root) {
        return;
    }
    if let Some(root) = project_root {
        let ax_dir = strip_verbatim_prefix(root).join(".ax");
        if !ax_dir.is_dir() {
            return;
        }
    }
    let _ = migrate_legacy_log(project_root);
    let path = current_log_path(project_root);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    // A new day's file means the log rotated: apply the project's opt-in
    // `[retention]` limits to the older files.
    let rotated = !path.exists();
    let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) else {
        return;
    };
    if let (true, Some(root)) = (rotated, project_root) {
        let root = strip_verbatim_prefix(root);
        let limit = crate::retention::read_retention_settings(&root).verbose_log;
        let today = rotation_calendar_date(Some(&root), Utc::now());
        crate::retention::prune_verbose_logs(&root, limit, today);
    }
    let ts = iso_timestamp_utc();
    let (session, turn) = correlation(project_root);
    for line in lines {
        let body = stamp_correlation(
            &sanitize_one_line(line),
            session.as_deref(),
            turn.as_deref(),
        );
        let _ = writeln!(f, "{ts} {body}");
    }
}

fn correlation(project_root: Option<&Path>) -> (Option<String>, Option<String>) {
    if let Some((session, turn)) = project_root.and_then(open_turn) {
        return (Some(session), Some(turn));
    }
    // A CLI command bound to a session (`ax preflight`, `ax explore`, ...) logs under it.
    if let Some((session, turn)) = crate::cli_session::log_correlation() {
        return (Some(session), turn);
    }
    (crate::read_active_cursor_session(), None)
}

fn open_turn(root: &Path) -> Option<(String, String)> {
    let text = fs::read_to_string(root.join(".ax").join("turns").join("current.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let session = log_token(value.get("session_id")?.as_str()?)?;
    let turn = log_token(value.get("turn_id")?.as_str()?)?;
    Some((session, turn))
}

/// The chat of the turn that is open in this project, for a CLI call that
/// carries no chat id of its own.
///
/// The hook writes the marker at every prompt and nothing removes it, so one
/// left by a chat that ended days ago would hand every later CLI call in the
/// folder to that chat. A marker not written for `OPEN_TURN_MAX_AGE` names no
/// open turn.
pub(crate) fn open_turn_session(root: &Path) -> Option<String> {
    let marker = root.join(".ax").join("turns").join("current.json");
    let age = fs::metadata(&marker).ok()?.modified().ok()?.elapsed();
    // A time in the future (clock change) counts as just written.
    if age.is_ok_and(|age| age > OPEN_TURN_MAX_AGE) {
        return None;
    }
    open_turn(root).map(|(session, _)| session)
}

/// How long after the prompt hook wrote it the turn marker still names the
/// chat a CLI call joins. Longer than any turn runs, shorter than a day-old
/// leftover.
pub(crate) const OPEN_TURN_MAX_AGE: std::time::Duration =
    std::time::Duration::from_secs(24 * 60 * 60);

fn log_token(value: &str) -> Option<String> {
    let id = value.trim();
    if id.is_empty() || id.chars().any(|c| c.is_whitespace() || c == '=') {
        return None;
    }
    Some(id.to_string())
}

fn stamp_correlation(body: &str, session: Option<&str>, turn: Option<&str>) -> String {
    let mut out = body.to_string();
    if let Some(session) = session {
        if !out.contains("session=") {
            out.push_str(" session=");
            out.push_str(session);
        }
    }
    if let Some(turn) = turn {
        if !out.contains("turn=") {
            out.push_str(" turn=");
            out.push_str(turn);
        }
    }
    out
}

/// Verified file layout for received logs. Native append/export never uses this directory.
pub fn replicated_log_files(project_root: &Path) -> Vec<(NaiveDate, PathBuf)> {
    let mut out = Vec::new();
    let mut dir = project_root.join(".ax");
    for part in ["server", "replicated-logs"] {
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            return out;
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return out;
        }
        dir = dir.join(part);
    }
    let Ok(meta) = fs::symlink_metadata(&dir) else {
        return out;
    };
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return out;
    }
    let Ok(origins) = fs::read_dir(&dir) else {
        return out;
    };
    for entry in origins.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.is_empty()
            || name.len() > 128
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            || !entry.file_type().is_ok_and(|m| m.is_dir())
        {
            continue;
        }
        let Ok(files) = fs::read_dir(entry.path()) else {
            continue;
        };
        for file in files.flatten() {
            if !file.file_type().is_ok_and(|m| m.is_file()) {
                continue;
            }
            let name = file.file_name().to_string_lossy().to_string();
            let legacy = name == LEGACY_LOG_NAME
                || name
                    .strip_prefix("mcp-verbose.")
                    .and_then(|s| s.strip_suffix(".log"))
                    .is_some_and(|h| {
                        h.len() == 64
                            && h.bytes()
                                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    });
            if legacy {
                if let Ok(input) = fs::File::open(file.path()) {
                    let mut text = String::new();
                    let _ = input.take(4096).read_to_string(&mut text);
                    let mtime = file
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .and_then(|d| DateTime::<Utc>::from_timestamp(d.as_secs() as i64, 0));
                    let day = infer_legacy_log_day(Some(project_root), &text, mtime);
                    out.push((day, file.path()));
                }
                continue;
            }
            let stem = name
                .strip_prefix(DATED_LOG_PREFIX)
                .and_then(|s| s.strip_suffix(DATED_LOG_SUFFIX));
            if let Some(stem) = stem {
                let (date, segment) = stem
                    .split_once('.')
                    .map_or((stem, None), |(d, h)| (d, Some(h)));
                if segment.is_some_and(|h| {
                    h.len() != 64
                        || !h
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                }) {
                    continue;
                }
                if let Ok(day) = NaiveDate::parse_from_str(date, "%Y-%m-%d") {
                    out.push((day, file.path()));
                }
            }
        }
    }
    out.sort();
    out
}
pub fn replicated_log_origin(project_root: &Path, path: &Path) -> Option<String> {
    let relative = path
        .strip_prefix(project_root.join(".ax/server/replicated-logs"))
        .ok()?;
    let parts: Vec<_> = relative.components().collect();
    if parts.len() != 2 {
        return None;
    }
    Some(parts[0].as_os_str().to_string_lossy().to_string())
}
pub fn label_log_line(line: &str, origin: Option<&str>) -> String {
    let Some(origin) = origin else {
        return line.to_owned();
    };
    match line.split_once(' ') {
        Some((ts, rest)) => format!("{ts} [node:{origin}] {rest}"),
        None => format!("[node:{origin}] {line}"),
    }
}

/// All dated log files for a project, oldest first.
pub fn list_dated_log_files(project_root: &Path) -> Vec<(NaiveDate, PathBuf)> {
    let _ = migrate_legacy_log(Some(project_root));
    let ax_dir = ax_dir_for(Some(project_root));
    let mut out = Vec::new();
    let Ok(read) = fs::read_dir(&ax_dir) else {
        return out;
    };
    for entry in read.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if let Some(day) = parse_log_day_from_filename(&name) {
            out.push((day, entry.path()));
        }
    }
    out.extend(replicated_log_files(project_root));
    out.sort_by_key(|(d, _)| *d);
    out
}

pub fn read_log_file_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

pub fn read_log_for_day(project_root: &Path, day: NaiveDate) -> String {
    let mut merged = std::collections::BTreeMap::<String, usize>::new();
    for (date, path) in list_dated_log_files(project_root) {
        if date == day {
            let origin = replicated_log_origin(project_root, &path);
            let mut file_counts = std::collections::BTreeMap::<String, usize>::new();
            for line in read_log_file_text(&path).lines() {
                *file_counts
                    .entry(label_log_line(line, origin.as_deref()))
                    .or_default() += 1;
            }
            // Retained segments may overlap a current file. Keep the maximum count
            // across segments, preserving repeated events within each file.
            for (line, count) in file_counts {
                let existing = merged.entry(line).or_default();
                *existing = (*existing).max(count);
            }
        }
    }
    merged
        .into_iter()
        .flat_map(|(line, count)| (0..count).map(move |_| line.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn previous_calendar_day(day: NaiveDate) -> NaiveDate {
    day.pred_opt().unwrap_or(day)
}

pub fn has_older_log_day(project_root: &Path, day: NaiveDate) -> bool {
    let prev = previous_calendar_day(day);
    path_for_date(&ax_dir_for(Some(project_root)), prev).is_file()
}

/// Nearest existing dated log file strictly before `before`, skipping gaps
/// (a day with verbose logging off, or a historical rotation bug) instead of
/// dead-ending on the very next calendar day like `has_older_log_day` does.
/// Returns the found day plus whether an even-older dated file exists beyond it.
pub fn nearest_dated_log_before(
    project_root: &Path,
    before: NaiveDate,
) -> Option<(NaiveDate, bool)> {
    let older: Vec<NaiveDate> = list_dated_log_files(project_root)
        .into_iter()
        .map(|(d, _)| d)
        .filter(|d| *d < before)
        .collect();
    let &day = older.last()?;
    let has_older = older.iter().any(|d| *d < day);
    Some((day, has_older))
}

/// Merge all verbose logs (dated + any unmigrated legacy) for audit windows.
pub fn read_merged_verbose_log(project_root: &Path) -> String {
    read_merged_verbose_log_since(project_root, 0)
}

/// Merge the verbose logs that can hold lines at or after `since_ms` (Unix ms).
///
/// Dated files from before the day of `since_ms` (one extra day of margin for
/// nodes in another rotation timezone) are not read. Legacy undated files are
/// always read, because their name gives only the day of their first line.
/// `since_ms <= 0` reads the whole history.
pub fn read_merged_verbose_log_since(project_root: &Path, since_ms: i64) -> String {
    let _ = migrate_legacy_log(Some(project_root));
    let cutoff = (since_ms > 0)
        .then(|| DateTime::<Utc>::from_timestamp_millis(since_ms))
        .flatten()
        .map(|t| previous_calendar_day(rotation_calendar_date(Some(project_root), t)));
    let mut parts = Vec::new();
    for (day, path) in list_dated_log_files(project_root) {
        let dated = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(DATED_LOG_PREFIX));
        if dated && cutoff.is_some_and(|c| day < c) {
            continue;
        }
        let origin = replicated_log_origin(project_root, &path);
        let text = read_log_file_text(&path)
            .lines()
            .map(|line| label_log_line(line, origin.as_deref()))
            .collect::<Vec<_>>()
            .join("\n");
        if !text.trim().is_empty() {
            parts.push(text);
        }
    }
    let legacy = ax_dir_for(Some(project_root)).join(LEGACY_LOG_NAME);
    if legacy.is_file() {
        let text = read_log_file_text(&legacy);
        if !text.trim().is_empty() {
            parts.push(text);
        }
    }
    parts.join("\n")
}

/// Idempotent: move or merge legacy monolithic log into a dated file.
pub fn migrate_legacy_log(project_root: Option<&Path>) -> std::io::Result<()> {
    let ax_dir = ax_dir_for(project_root);
    let legacy = ax_dir.join(LEGACY_LOG_NAME);
    if !legacy.is_file() {
        return Ok(());
    }
    let _ = fs::create_dir_all(&ax_dir);
    let meta = fs::metadata(&legacy)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| DateTime::<Utc>::from_timestamp(d.as_secs() as i64, 0));
    let text = fs::read_to_string(&legacy)?;
    let day = infer_legacy_log_day(project_root, &text, mtime);
    let target = path_for_date(&ax_dir, day);
    if target.exists() {
        let mut existing = fs::read_to_string(&target)?;
        if !existing.is_empty() && !existing.ends_with('\n') {
            existing.push('\n');
        }
        existing.push_str(&text);
        fs::write(&target, existing)?;
    } else {
        fs::rename(&legacy, &target)?;
        return Ok(());
    }
    fs::remove_file(&legacy)?;
    Ok(())
}

fn infer_legacy_log_day(
    project_root: Option<&Path>,
    text: &str,
    mtime: Option<DateTime<Utc>>,
) -> NaiveDate {
    if let Some(first) = text.lines().find(|l| !l.trim().is_empty()) {
        if let Some(ts) = parse_line_timestamp(first) {
            return rotation_calendar_date(project_root, ts);
        }
    }
    if let Some(ts) = mtime {
        return rotation_calendar_date(project_root, ts);
    }
    rotation_calendar_date(project_root, Utc::now())
}

fn parse_line_timestamp(line: &str) -> Option<DateTime<Utc>> {
    let trimmed = line.trim();
    if trimmed.len() < 20 {
        return None;
    }
    let prefix = trimmed.get(..24)?;
    if !prefix.as_bytes().get(10).is_some_and(|b| *b == b'T') {
        return None;
    }
    DateTime::parse_from_rfc3339(prefix)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
        .or_else(|| {
            if !trimmed.starts_with("20") {
                return None;
            }
            let z = format!("{}Z", trimmed.get(..19)?);
            DateTime::parse_from_rfc3339(&z)
                .ok()
                .map(|dt| dt.with_timezone(&Utc))
        })
}

fn ax_dir_for(project_root: Option<&Path>) -> PathBuf {
    if let Some(root) = project_root {
        strip_verbatim_prefix(root).join(".ax")
    } else {
        ax_utils::paths::home_dir()
            .map(|h| h.join(".ax"))
            .unwrap_or_else(|| PathBuf::from(".ax"))
    }
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

fn sanitize_one_line(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\n' | '\r' => '⏎',
            '\t' => ' ',
            other => other,
        })
        .collect()
}

fn iso_timestamp_utc() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs() as i64;
    let millis = dur.subsec_millis();
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400) as u32;
    let (y, m, d) = civil_from_days(days);
    let hh = day_secs / 3600;
    let mm = (day_secs % 3600) / 60;
    let ss = day_secs % 60;
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}.{millis:03}Z")
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_since_skips_dated_files_before_the_window() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let ax = dir.join(".ax");
        let remote = ax.join("server/replicated-logs/node");
        fs::create_dir_all(&remote).unwrap();
        fs::write(
            ax.join("mcp-verbose-2020-01-01.log"),
            "2020-01-01T10:00:00.000Z [ax-mcp] old-local\n",
        )
        .unwrap();
        fs::write(
            remote.join("mcp-verbose-2020-01-02.log"),
            "2020-01-02T10:00:00.000Z [ax-mcp] old-remote\n",
        )
        .unwrap();
        // A received legacy file is named by its first line but may hold newer lines.
        fs::write(
            remote.join(LEGACY_LOG_NAME),
            "2020-01-03T10:00:00.000Z [ax-mcp] legacy-first\n",
        )
        .unwrap();
        let now = Utc::now();
        let today = rotation_calendar_date(Some(&dir), now);
        fs::write(
            path_for_date(&ax, today),
            format!("{} [ax-mcp] new-local\n", now.to_rfc3339()),
        )
        .unwrap();

        let since_ms = now.timestamp_millis() - 30 * 60_000;
        let text = read_merged_verbose_log_since(&dir, since_ms);
        assert!(text.contains("new-local"), "{text}");
        assert!(text.contains("legacy-first"), "{text}");
        assert!(!text.contains("old-local"), "{text}");
        assert!(!text.contains("old-remote"), "{text}");

        // No bound: the whole history.
        let all = read_merged_verbose_log_since(&dir, 0);
        assert!(all.contains("old-local") && all.contains("old-remote"));
        assert_eq!(all, read_merged_verbose_log(&dir));
    }

    #[test]
    fn parse_line_timestamp_handles_multibyte_char_at_byte_18() {
        // `é` spans bytes 18-19; byte 24 is a boundary, byte 19 is not.
        let line = "2026-07-20T10:00:0\u{e9}xxxx [ax] something";
        assert!(!line.is_char_boundary(19));
        assert!(line.is_char_boundary(24));
        assert_eq!(parse_line_timestamp(line), None);
        // Still parses a plain timestamp without a zone suffix.
        assert!(parse_line_timestamp("2026-07-20T10:00:00 [ax] ok and more").is_some());
    }

    #[test]
    fn received_segments_preserve_repeated_events_without_duplicating_overlaps() {
        let dir = tempfile_dir();
        let remote = dir.join(".ax/server/replicated-logs/node");
        fs::create_dir_all(&remote).unwrap();
        let line = "2026-10-12T11:00:00.000Z [ax-mcp] same event\n";
        fs::write(dir.join(".ax/mcp-verbose-2026-10-12.log"), line.repeat(2)).unwrap();
        fs::write(remote.join("mcp-verbose-2026-10-12.log"), line.repeat(2)).unwrap();
        fs::write(
            remote.join(format!("mcp-verbose-2026-10-12.{}.log", "0".repeat(64))),
            line,
        )
        .unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
        let text = read_log_for_day(&dir, day);
        assert_eq!(text.lines().count(), 4);
        assert_eq!(
            text.lines().filter(|l| l.contains("[node:node]")).count(),
            2
        );
        assert_eq!(
            nearest_dated_log_before(&dir, day.succ_opt().unwrap()),
            Some((day, false))
        );
    }

    #[test]
    fn verbose_enabled_always_on() {
        let dir = tempfile_dir();
        assert!(verbose_enabled(Some(&dir)));
        assert!(verbose_enabled(None));
    }

    #[test]
    fn cli_line_without_session_picks_up_the_open_turn() {
        let dir = tempfile_dir();
        fs::create_dir_all(dir.join(".ax/turns")).unwrap();
        fs::write(
            dir.join(".ax/turns/current.json"),
            r#"{"session_id":"conv-1","turn_id":"gen-1"}"#,
        )
        .unwrap();
        append_verbose_log(&["inbound tool=ax_explore args={}".to_string()], Some(&dir));
        let text = fs::read_to_string(current_log_path(Some(&dir))).unwrap();
        assert!(
            text.contains("session=conv-1"),
            "session did not propagate: {text}"
        );
        assert!(
            text.contains("turn=gen-1"),
            "turn did not propagate: {text}"
        );
    }

    #[test]
    fn dated_filename_roundtrip() {
        let day = NaiveDate::from_ymd_opt(2026, 7, 24).unwrap();
        let p = path_for_date(Path::new("/tmp/.ax"), day);
        assert!(p.to_string_lossy().ends_with("mcp-verbose-2026-07-24.log"));
        assert_eq!(
            parse_log_day_from_filename("mcp-verbose-2026-07-24.log"),
            Some(day)
        );
    }

    #[test]
    fn legacy_migration_idempotent() {
        let dir = tempfile_dir();
        let ax = dir.join(".ax");
        fs::create_dir_all(&ax).unwrap();
        fs::write(
            ax.join(LEGACY_LOG_NAME),
            "2026-07-20T10:00:00.000Z [ax-mcp] test\n",
        )
        .unwrap();
        migrate_legacy_log(Some(&dir)).unwrap();
        assert!(!ax.join(LEGACY_LOG_NAME).exists());
        assert!(ax.join("mcp-verbose-2026-07-20.log").exists());
        migrate_legacy_log(Some(&dir)).unwrap();
        assert!(!ax.join(LEGACY_LOG_NAME).exists());
    }

    #[test]
    fn nearest_dated_log_before_skips_gaps() {
        let dir = tempfile_dir();
        let ax = dir.join(".ax");
        fs::create_dir_all(&ax).unwrap();
        // Gap between 07-22 and 07-25: no 07-23 / 07-24 files (mirrors a stale
        // daemon that mixed real activity into the wrong dated file for two days).
        fs::write(ax.join("mcp-verbose-2026-07-22.log"), "line\n").unwrap();
        fs::write(ax.join("mcp-verbose-2026-07-20.log"), "line\n").unwrap();

        let before = NaiveDate::from_ymd_opt(2026, 7, 25).unwrap();
        let (day, has_older) = nearest_dated_log_before(&dir, before).unwrap();
        assert_eq!(day, NaiveDate::from_ymd_opt(2026, 7, 22).unwrap());
        assert!(has_older, "07-20 exists before 07-22");

        let before2 = NaiveDate::from_ymd_opt(2026, 7, 22).unwrap();
        let (day2, has_older2) = nearest_dated_log_before(&dir, before2).unwrap();
        assert_eq!(day2, NaiveDate::from_ymd_opt(2026, 7, 20).unwrap());
        assert!(!has_older2, "nothing before 07-20");

        let before3 = NaiveDate::from_ymd_opt(2026, 7, 20).unwrap();
        assert!(nearest_dated_log_before(&dir, before3).is_none());
    }

    /// A temporary project folder, removed when the test ends (also on panic).
    struct TestDir {
        _tmp: tempfile::TempDir,
        path: PathBuf,
    }

    impl std::ops::Deref for TestDir {
        type Target = PathBuf;
        fn deref(&self) -> &PathBuf {
            &self.path
        }
    }

    fn tempfile_dir() -> TestDir {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().to_path_buf();
        TestDir { _tmp: tmp, path }
    }

    #[test]
    fn rotation_keeps_old_logs_without_a_retention_setting() {
        let tmp = tempfile::tempdir().unwrap();
        let ax = tmp.path().join(".ax");
        fs::create_dir_all(&ax).unwrap();
        fs::write(ax.join("mcp-verbose-2020-01-01.log"), "old\n").unwrap();
        append_verbose_log(&["inbound tool=ax_explore".to_string()], Some(tmp.path()));
        assert!(ax.join("mcp-verbose-2020-01-01.log").is_file());
    }

    #[test]
    fn rotation_applies_the_verbose_log_retention_setting() {
        let tmp = tempfile::tempdir().unwrap();
        let ax = tmp.path().join(".ax");
        fs::create_dir_all(&ax).unwrap();
        fs::write(ax.join("ship.toml"), "[retention]\nverbose_log_days = 30\n").unwrap();
        fs::write(ax.join("mcp-verbose-2020-01-01.log"), "old\n").unwrap();
        append_verbose_log(&["inbound tool=ax_explore".to_string()], Some(tmp.path()));
        assert!(!ax.join("mcp-verbose-2020-01-01.log").exists());
        assert!(current_log_path(Some(tmp.path())).is_file());
    }
}
