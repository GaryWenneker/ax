//! Versioned managed blocks and their refresh (spec P03.G, ADR-010).
//!
//! An ax-managed block sits between a start and an end marker inside a file
//! the user also writes in (`AGENTS.md`, `.claude/CLAUDE.md`, …). The line
//! right after the start marker records the instructions version and a hash
//! of the block body as ax wrote it:
//!
//! ```text
//! <!-- AX_START -->
//! <!-- ax:instructions v=1 sha=0123456789abcdef -->
//! ## ax
//! …
//! <!-- AX_END -->
//! ```
//!
//! The marker strings are unchanged, so every older ax and every `ax upgrade`
//! still finds the block. The hash is the first 16 hex digits of the BLAKE3
//! hash of the body (the text after the stamp line up to the end marker),
//! with CRLF read as LF so a Git checkout with `autocrlf` does not count as
//! an edit.
//!
//! [`refresh`] rewrites a block only when ax owns it (both markers present)
//! and it is unmodified: its body still has the recorded hash, or, for a
//! block written before stamps existed, its body is a text ax is known to
//! have written. A block the user edited is kept and reported. Text outside
//! the markers is never touched. Full conflict handling is P05.F.
//!
//! What the stamp proves (P03-R05-F11): it shows that ax wrote the block and
//! that nobody changed the body since, so a refresh may replace it. It does
//! not protect the block's integrity: the hash is unkeyed, so anyone who can
//! edit the file can write a body with a matching stamp, and ax then treats
//! that body as its own (and refreshes it on the next run). Signed stamps
//! are planned (P05.F, P14.A); until then a stamp is an ownership mark, not
//! a security control.

use std::path::{Component, Path, PathBuf};

/// The version of the managed instruction text. Raise it when the meaning of
/// the seeded instructions changes; the hash covers every text change anyway.
pub const INSTRUCTIONS_VERSION: u32 = 1;

const STAMP_PREFIX: &str = "<!-- ax:instructions v=";
const STAMP_SHA: &str = " sha=";
const STAMP_SUFFIX: &str = " -->";
/// Hex digits of the body hash kept in the stamp.
const HASH_HEX_LEN: usize = 16;

/// The two marker lines of one managed block family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Markers {
    pub start: &'static str,
    pub end: &'static str,
}

/// The MCP-mode IDE bootstrap blocks (`crate::ide_seed`).
pub const AX_MARKERS: Markers = Markers {
    start: "<!-- AX_START -->",
    end: "<!-- AX_END -->",
};

/// The CLI-only blocks (`ax_installer::cli_only`).
pub const AX_CLI_MARKERS: Markers = Markers {
    start: "<!-- AX_CLI_START -->",
    end: "<!-- AX_CLI_END -->",
};

/// The version and hash a stamp records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub version: u32,
    pub sha: String,
}

fn normalized(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains("\r\n") {
        std::borrow::Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// The 16-hex-digit BLAKE3 hash of a block body, CRLF read as LF.
pub fn content_hash(body: &str) -> String {
    let hex = blake3::hash(normalized(body).as_bytes()).to_hex();
    hex.as_str()[..HASH_HEX_LEN].to_string()
}

/// The stamp line for `body` at `version`.
pub fn stamp_line(version: u32, body: &str) -> String {
    format!(
        "{STAMP_PREFIX}{version}{STAMP_SHA}{}{STAMP_SUFFIX}",
        content_hash(body)
    )
}

/// The version and hash of a stamp line, `None` when the line is not one.
pub fn parse_stamp(line: &str) -> Option<Stamp> {
    let rest = line.trim().strip_prefix(STAMP_PREFIX)?;
    let rest = rest.strip_suffix(STAMP_SUFFIX)?;
    let (version, sha) = rest.split_once(STAMP_SHA)?;
    let version = version.trim().parse().ok()?;
    let sha = sha.trim();
    (sha.len() == HASH_HEX_LEN && sha.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Stamp {
        version,
        sha: sha.to_ascii_lowercase(),
    })
}

/// The text between the markers of an unstamped `template` block
/// (`start` + inner + `end`). The whole template when it has no markers.
fn template_inner<'a>(template: &'a str, markers: &Markers) -> &'a str {
    let inner = template.strip_prefix(markers.start).unwrap_or(template);
    inner.strip_suffix(markers.end).unwrap_or(inner)
}

/// The body of an unstamped `template` block: its inner text without the
/// line break that follows the start marker.
fn template_body<'a>(template: &'a str, markers: &Markers) -> &'a str {
    let inner = template_inner(template, markers);
    inner
        .strip_prefix("\r\n")
        .or_else(|| inner.strip_prefix('\n'))
        .unwrap_or(inner)
}

/// `template` (an unstamped block: start marker, line break, body, end
/// marker) with the stamp of the current [`INSTRUCTIONS_VERSION`] after the
/// start marker.
pub fn stamped_block(template: &str, markers: &Markers) -> String {
    let body = template_body(template, markers);
    format!(
        "{}\n{}\n{body}{}",
        markers.start,
        stamp_line(INSTRUCTIONS_VERSION, body),
        markers.end
    )
}

/// The fingerprint of an unstamped block's inner text (everything between
/// the markers), for [`refresh`]'s list of texts earlier ax versions wrote:
/// 64-bit FNV-1a, CRLF read as LF. It identifies known texts; it is not a
/// security check.
pub fn legacy_fingerprint(inner: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalized(inner).bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Byte ranges of the closed fenced code blocks (```` ``` ```` or `~~~`,
/// at most three spaces of indentation) in `content`, each from the start of
/// its opening line to the end of its closing line. A fence that is never
/// closed is not counted: a stray fence line must not hide every block after
/// it, or each run would append another block.
fn fenced_ranges(content: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut open: Option<(usize, u8, usize)> = None;
    let mut at = 0;
    for line in content.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let text = line.trim_end_matches(['\n', '\r']);
        let indent = text.len() - text.trim_start_matches(' ').len();
        if indent > 3 {
            continue;
        }
        let text = &text[indent..];
        let Some(&mark) = text
            .as_bytes()
            .first()
            .filter(|b| **b == b'`' || **b == b'~')
        else {
            continue;
        };
        let run = text.bytes().take_while(|b| *b == mark).count();
        if run < 3 {
            continue;
        }
        match open {
            None => open = Some((start, mark, run)),
            Some((from, open_mark, open_run))
                if mark == open_mark && run >= open_run && text[run..].trim().is_empty() =>
            {
                out.push((from, at));
                open = None;
            }
            Some(_) => {}
        }
    }
    out
}

/// Byte ranges of every well-formed block, in file order. A block is an end
/// marker paired with the closest start marker before it (and after the
/// previous block). Stray or reversed markers are not a block, and markers
/// inside a fenced code block (an example in the user's text) are ignored.
pub fn block_ranges(content: &str, markers: &Markers) -> Vec<(usize, usize)> {
    let fences = fenced_ranges(content);
    let fenced = |at: usize| fences.iter().any(|&(from, to)| at >= from && at < to);
    let starts: Vec<usize> = content
        .match_indices(markers.start)
        .map(|(at, _)| at)
        .filter(|at| !fenced(*at))
        .collect();
    let mut out = Vec::new();
    let mut floor = 0;
    for (end, _) in content.match_indices(markers.end) {
        if end < floor || fenced(end) {
            continue;
        }
        if let Some(&start) = starts
            .iter()
            .rev()
            .find(|&&start| start >= floor && start + markers.start.len() <= end)
        {
            out.push((start, end + markers.end.len()));
            floor = end + markers.end.len();
        }
    }
    out
}

/// Byte range of the first well-formed block (see [`block_ranges`]): from
/// the start marker to just after the end marker.
pub fn block_range(content: &str, markers: &Markers) -> Option<(usize, usize)> {
    block_ranges(content, markers).into_iter().next()
}

/// `content` with `block` appended. Every byte of `content` is kept,
/// trailing whitespace included; only the line breaks needed to put the
/// block after a blank line are added, and the result ends with a line
/// break.
pub fn append_block(content: &str, block: &str) -> String {
    let sep = if content.is_empty() || content.ends_with("\n\n") || content.ends_with("\n\r\n") {
        ""
    } else if content.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let end = if block.ends_with('\n') { "" } else { "\n" };
    format!("{content}{sep}{block}{end}")
}

/// Write `content` to a file the user shares with ax, atomically: a
/// temporary file in the same folder is renamed over it, so a failed write
/// leaves the old file whole ([`ax_utils::atomic_write`], which also keeps
/// its permissions). A symbolic link is followed and its target written, so
/// a link such as `CLAUDE.md -> AGENTS.md` stays a link.
///
/// The written file must lie inside `root` (the project): a link, or a
/// linked folder, that leads outside it is not followed and the write fails
/// with an error [`is_outside_project`] recognises (P03-C01-F02). A dangling
/// link inside the project gets its target created, atomically as well.
pub fn write_shared(root: &Path, path: &Path, content: &str) -> std::io::Result<()> {
    let target = resolve_within(root, path)?;
    ax_utils::atomic_write(&target, content.as_bytes())
}

/// The file a write to `path` lands on, when it lies inside `root`: `path`
/// itself, or the target of the link at `path`. A target outside `root`
/// is an error [`is_outside_project`] recognises.
pub fn resolve_within(root: &Path, path: &Path) -> std::io::Result<PathBuf> {
    let target = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => link_target(path)?,
        _ => path.to_path_buf(),
    };
    let root_real = std::fs::canonicalize(root)?;
    let real = real_location(&target)?;
    if real.starts_with(&root_real) {
        Ok(target)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            OutsideProject {
                path: path.to_path_buf(),
                real,
            },
        ))
    }
}

/// Whether `err` is the refusal of [`write_shared`] / [`resolve_within`] to
/// write outside the project.
pub fn is_outside_project(err: &std::io::Error) -> bool {
    err.get_ref()
        .is_some_and(|inner| inner.downcast_ref::<OutsideProject>().is_some())
}

#[derive(Debug)]
struct OutsideProject {
    path: PathBuf,
    real: PathBuf,
}

impl std::fmt::Display for OutsideProject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} leads to {}, outside the project; not written",
            self.path.display(),
            self.real.display()
        )
    }
}

impl std::error::Error for OutsideProject {}

/// Where the link at `link` points: the canonical path of an existing
/// target; for a dangling link its stored target, taken relative to the
/// link's folder, with `.` and `..` removed. The write goes to exactly this
/// path, so the check in [`resolve_within`] covers it.
fn link_target(link: &Path) -> std::io::Result<PathBuf> {
    if let Ok(real) = std::fs::canonicalize(link) {
        return Ok(real);
    }
    let stored = std::fs::read_link(link)?;
    let joined = if stored.is_absolute() {
        stored
    } else {
        link.parent().unwrap_or(Path::new("")).join(stored)
    };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    Ok(out)
}

/// The real location of a file that may not exist yet: its nearest
/// existing folder, canonical (so linked folders are resolved), plus the
/// missing parts. A missing part that is `..` cannot be placed and fails.
fn real_location(target: &Path) -> std::io::Result<PathBuf> {
    let name = target.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{}: not a file path", target.display()),
        )
    })?;
    let mut folder = target.parent().unwrap_or(Path::new("")).to_path_buf();
    if folder.as_os_str().is_empty() {
        folder = PathBuf::from(".");
    }
    let mut missing = vec![name.to_os_string()];
    loop {
        match std::fs::canonicalize(&folder) {
            Ok(real) => {
                let mut out = real;
                for part in missing.iter().rev() {
                    out.push(part);
                }
                return Ok(out);
            }
            Err(_) => {
                let last = folder.file_name().map(|n| n.to_os_string());
                match (last, folder.parent()) {
                    (Some(last), Some(parent)) => {
                        missing.push(last);
                        folder = parent.to_path_buf();
                    }
                    _ => {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            format!("{}: cannot be placed", target.display()),
                        ))
                    }
                }
            }
        }
    }
}

/// What [`refresh`] found and did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refresh {
    /// No well-formed block: the caller appends one.
    Absent,
    /// The block already is the current text with the current stamp.
    Current,
    /// The block was rewritten. `from`: the version it had, `None` for a
    /// block without a stamp. `forced`: it was modified and `force` was set.
    Updated { from: Option<u32>, forced: bool },
    /// The user changed the block (its body no longer has the recorded
    /// hash, or an unstamped body is no text ax wrote). Kept as it is.
    KeptModified { version: Option<u32> },
    /// The block is unmodified but a newer ax wrote it. Kept, so two ax
    /// versions on one machine do not rewrite it back and forth.
    KeptNewer { version: u32 },
}

impl Refresh {
    /// Whether the block was kept although its text differs from the
    /// current one; the caller reports it.
    pub fn kept(&self) -> bool {
        matches!(
            self,
            Refresh::KeptModified { .. } | Refresh::KeptNewer { .. }
        )
    }

    /// A short reason for a kept block, for reports.
    pub fn reason(&self) -> Option<String> {
        match self {
            Refresh::KeptModified { .. } => {
                Some("edited inside the ax block; kept until a forced refresh".to_string())
            }
            Refresh::KeptNewer { version } => Some(format!(
                "written by a newer ax (instructions v{version}); kept"
            )),
            _ => None,
        }
    }
}

/// The result of [`refresh`]: the state, and the new file content when the
/// block was rewritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshOutcome {
    pub state: Refresh,
    pub content: Option<String>,
    /// Further well-formed blocks after the first. Only the first is
    /// refreshed; the others are left as they are and reported, since they
    /// may hold text the user moved there.
    pub duplicates: usize,
}

/// Bring the managed block in `content` to `template` (an unstamped block:
/// start marker, line break, body, end marker).
///
/// - No well-formed block: [`Refresh::Absent`], nothing rewritten.
/// - Stamped block, body hash equal to the recorded hash: rewritten to the
///   current text and stamp (unless a newer version wrote it).
/// - Stamped block whose body changed: kept, [`Refresh::KeptModified`].
/// - Unstamped block whose inner text is the current template or has a
///   fingerprint in `legacy` (texts earlier ax versions wrote): rewritten.
///   Any other unstamped block: kept.
/// - `force` rewrites a kept block.
///
/// Bytes before the start marker and after the end marker are kept exactly.
/// Markers inside fenced code blocks are not a block; when the file holds
/// more than one block, only the first is refreshed and the others are
/// counted in [`RefreshOutcome::duplicates`].
pub fn refresh(
    content: &str,
    template: &str,
    markers: &Markers,
    legacy: &[u64],
    force: bool,
) -> RefreshOutcome {
    let ranges = block_ranges(content, markers);
    let Some(&(start, end)) = ranges.first() else {
        return RefreshOutcome {
            state: Refresh::Absent,
            content: None,
            duplicates: 0,
        };
    };
    let duplicates = ranges.len() - 1;
    let new_body = template_body(template, markers);
    let new_sha = content_hash(new_body);
    let inner = &content[start + markers.start.len()..end - markers.end.len()];

    let found = stamped_parts(inner);
    let state = match &found {
        Some((stamp, body)) => {
            let same_text = normalized(body) == normalized(new_body);
            if same_text && stamp.version == INSTRUCTIONS_VERSION && stamp.sha == new_sha {
                return RefreshOutcome {
                    state: Refresh::Current,
                    content: None,
                    duplicates,
                };
            }
            let unmodified = content_hash(body) == stamp.sha;
            if same_text {
                Refresh::Updated {
                    from: Some(stamp.version),
                    forced: false,
                }
            } else if !unmodified {
                Refresh::KeptModified {
                    version: Some(stamp.version),
                }
            } else if stamp.version > INSTRUCTIONS_VERSION {
                Refresh::KeptNewer {
                    version: stamp.version,
                }
            } else {
                Refresh::Updated {
                    from: Some(stamp.version),
                    forced: false,
                }
            }
        }
        None => {
            let known = normalized(inner) == normalized(template_inner(template, markers))
                || legacy.contains(&legacy_fingerprint(inner));
            if known {
                Refresh::Updated {
                    from: None,
                    forced: false,
                }
            } else {
                Refresh::KeptModified { version: None }
            }
        }
    };
    let state = match state {
        kept if kept.kept() && force => Refresh::Updated {
            from: found.as_ref().map(|(stamp, _)| stamp.version),
            forced: true,
        },
        other => other,
    };
    if state.kept() {
        return RefreshOutcome {
            state,
            content: None,
            duplicates,
        };
    }
    let rewritten = format!(
        "{}{}{}",
        &content[..start],
        stamped_block(template, markers),
        &content[end..]
    );
    RefreshOutcome {
        state,
        content: Some(rewritten),
        duplicates,
    }
}

/// The stamp and body of a block's inner text, when its first line is a
/// stamp.
fn stamped_parts(inner: &str) -> Option<(Stamp, &str)> {
    let rest = inner
        .strip_prefix("\r\n")
        .or_else(|| inner.strip_prefix('\n'))?;
    let (line, body) = match rest.find('\n') {
        Some(at) => (&rest[..at], &rest[at + 1..]),
        None => (rest, ""),
    };
    let stamp = parse_stamp(line.trim_end_matches('\r'))?;
    Some((stamp, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "<!-- AX_START -->\n## ax\n\nOld text.\n<!-- AX_END -->";
    const NEW: &str = "<!-- AX_START -->\n## ax\n\nNew text.\n<!-- AX_END -->";

    fn known_old() -> Vec<u64> {
        vec![legacy_fingerprint(template_inner(OLD, &AX_MARKERS))]
    }

    fn file(block: &str) -> String {
        format!("# Team notes\r\nkeep me  \n\n{block}\n\n## After\nkeep me too\n")
    }

    fn outside(content: &str) -> (String, String) {
        let (start, end) = block_range(content, &AX_MARKERS).unwrap();
        (content[..start].to_string(), content[end..].to_string())
    }

    #[test]
    fn a_stamp_round_trips_and_keeps_the_markers() {
        let block = stamped_block(NEW, &AX_MARKERS);
        assert!(block.starts_with("<!-- AX_START -->\n<!-- ax:instructions v="));
        assert!(block.ends_with("New text.\n<!-- AX_END -->"));
        let line = block.lines().nth(1).unwrap();
        let stamp = parse_stamp(line).unwrap();
        assert_eq!(stamp.version, INSTRUCTIONS_VERSION);
        assert_eq!(stamp.sha, content_hash("## ax\n\nNew text.\n"));
        assert_eq!(stamp.sha.len(), 16);
        assert_eq!(
            line,
            format!(
                "<!-- ax:instructions v={INSTRUCTIONS_VERSION} sha={} -->",
                stamp.sha
            )
        );
    }

    #[test]
    fn parse_stamp_refuses_anything_else() {
        for line in [
            "<!-- ax:instructions v=1 -->",
            "<!-- ax:instructions v=x sha=0123456789abcdef -->",
            "<!-- ax:instructions v=1 sha=0123 -->",
            "<!-- ax:instructions v=1 sha=0123456789abcdeg -->",
            "## ax",
        ] {
            assert_eq!(parse_stamp(line), None, "{line}");
        }
    }

    #[test]
    fn the_hash_ignores_line_endings_only() {
        assert_eq!(content_hash("a\r\nb\r\n"), content_hash("a\nb\n"));
        assert_ne!(content_hash("a\nb\n"), content_hash("a\nb \n"));
        assert_eq!(legacy_fingerprint("\na\r\n"), legacy_fingerprint("\na\n"));
    }

    #[test]
    fn an_unmodified_stamped_block_of_an_older_text_is_updated() {
        let content = file(&stamped_block(OLD, &AX_MARKERS));
        let out = refresh(&content, NEW, &AX_MARKERS, &[], false);
        assert_eq!(
            out.state,
            Refresh::Updated {
                from: Some(INSTRUCTIONS_VERSION),
                forced: false
            }
        );
        let written = out.content.unwrap();
        assert!(written.contains(&stamped_block(NEW, &AX_MARKERS)));
        assert_eq!(outside(&written), outside(&content));
    }

    #[test]
    fn a_stamped_block_the_user_edited_is_kept_and_reported() {
        let edited = stamped_block(OLD, &AX_MARKERS).replace("Old text.", "Our own text.");
        let content = file(&edited);
        let out = refresh(&content, NEW, &AX_MARKERS, &[], false);
        assert_eq!(
            out.state,
            Refresh::KeptModified {
                version: Some(INSTRUCTIONS_VERSION)
            }
        );
        assert!(out.state.kept());
        assert!(out.state.reason().unwrap().contains("forced refresh"));
        assert_eq!(out.content, None);

        let forced = refresh(&content, NEW, &AX_MARKERS, &[], true);
        assert_eq!(
            forced.state,
            Refresh::Updated {
                from: Some(INSTRUCTIONS_VERSION),
                forced: true
            }
        );
        let written = forced.content.unwrap();
        assert!(!written.contains("Our own text."));
        assert_eq!(outside(&written), outside(&content));
    }

    #[test]
    fn a_legacy_block_with_a_known_text_is_updated() {
        let content = file(OLD);
        let out = refresh(&content, NEW, &AX_MARKERS, &known_old(), false);
        assert_eq!(
            out.state,
            Refresh::Updated {
                from: None,
                forced: false
            }
        );
        let written = out.content.unwrap();
        assert!(written.contains(&stamped_block(NEW, &AX_MARKERS)));
        assert_eq!(outside(&written), outside(&content));
    }

    #[test]
    fn a_legacy_block_with_the_current_text_gets_its_stamp() {
        let out = refresh(&file(NEW), NEW, &AX_MARKERS, &[], false);
        assert_eq!(
            out.state,
            Refresh::Updated {
                from: None,
                forced: false
            }
        );
        assert!(out
            .content
            .unwrap()
            .contains(&stamped_block(NEW, &AX_MARKERS)));
    }

    #[test]
    fn a_legacy_block_with_an_unknown_text_is_kept_and_reported() {
        let content = file("<!-- AX_START -->\n## ax\n\nHand written.\n<!-- AX_END -->");
        let out = refresh(&content, NEW, &AX_MARKERS, &known_old(), false);
        assert_eq!(out.state, Refresh::KeptModified { version: None });
        assert_eq!(out.content, None);
        let forced = refresh(&content, NEW, &AX_MARKERS, &known_old(), true);
        assert_eq!(
            forced.state,
            Refresh::Updated {
                from: None,
                forced: true
            }
        );
    }

    #[test]
    fn a_second_refresh_changes_nothing() {
        for start in [file(OLD), file(&stamped_block(OLD, &AX_MARKERS))] {
            let first = refresh(&start, NEW, &AX_MARKERS, &known_old(), false)
                .content
                .unwrap();
            let second = refresh(&first, NEW, &AX_MARKERS, &known_old(), false);
            assert_eq!(second.state, Refresh::Current);
            assert_eq!(second.content, None);
        }
    }

    #[test]
    fn crlf_line_endings_do_not_count_as_an_edit() {
        let block = stamped_block(NEW, &AX_MARKERS).replace('\n', "\r\n");
        let out = refresh(&file(&block), NEW, &AX_MARKERS, &[], false);
        assert_eq!(out.state, Refresh::Current);
        let old = stamped_block(OLD, &AX_MARKERS).replace('\n', "\r\n");
        let out = refresh(&file(&old), NEW, &AX_MARKERS, &[], false);
        assert!(matches!(out.state, Refresh::Updated { forced: false, .. }));
    }

    #[test]
    fn a_block_from_a_newer_version_is_kept() {
        let body = "## ax\n\nNewer text.\n";
        let block = format!(
            "<!-- AX_START -->\n{}\n{body}<!-- AX_END -->",
            stamp_line(INSTRUCTIONS_VERSION + 1, body)
        );
        let out = refresh(&file(&block), NEW, &AX_MARKERS, &[], false);
        assert_eq!(
            out.state,
            Refresh::KeptNewer {
                version: INSTRUCTIONS_VERSION + 1
            }
        );
        assert_eq!(out.content, None);
    }

    #[test]
    fn no_block_or_reversed_markers_is_absent() {
        for content in [
            "# Only notes\n".to_string(),
            "<!-- AX_END -->\nnotes\n<!-- AX_START -->\n".to_string(),
        ] {
            let out = refresh(&content, NEW, &AX_MARKERS, &[], false);
            assert_eq!(out.state, Refresh::Absent);
            assert_eq!(out.content, None);
        }
    }

    #[test]
    fn a_stray_end_marker_before_the_block_is_skipped() {
        let content = format!(
            "<!-- AX_END --> quoted\n\n{}\n",
            stamped_block(OLD, &AX_MARKERS)
        );
        let out = refresh(&content, NEW, &AX_MARKERS, &[], false);
        let written = out.content.unwrap();
        assert!(written.starts_with("<!-- AX_END --> quoted\n\n"));
        assert!(written.contains("New text."));
    }

    #[test]
    fn append_keeps_the_trailing_whitespace_of_the_file() {
        // P03-R05-F14: the user's bytes stay; only the separator is added.
        assert_eq!(append_block("", "B"), "B\n");
        assert_eq!(append_block("notes  ", "B\n"), "notes  \n\nB\n");
        assert_eq!(append_block("notes \t\n", "B"), "notes \t\n\nB\n");
        assert_eq!(append_block("notes\n\n\n", "B"), "notes\n\n\nB\n");
        assert_eq!(append_block("notes\r\n\r\n", "B"), "notes\r\n\r\nB\n");
    }

    #[test]
    fn markers_inside_a_fenced_example_are_not_the_block() {
        for fence in ["```", "~~~", "````markdown"] {
            let close = &fence[..fence
                .find(|c: char| c.is_alphabetic())
                .unwrap_or(fence.len())];
            let example =
                format!("# How it looks\n\n{fence}\n<!-- AX_START -->\nexample\n<!-- AX_END -->\n{close}\n\n");
            assert_eq!(block_range(&example, &AX_MARKERS), None, "{fence}");
            assert_eq!(
                refresh(&example, NEW, &AX_MARKERS, &[], false).state,
                Refresh::Absent
            );

            let content = format!("{example}{}\n", stamped_block(OLD, &AX_MARKERS));
            let out = refresh(&content, NEW, &AX_MARKERS, &[], false);
            let written = out.content.unwrap();
            assert!(written.starts_with(&example), "{fence}: {written}");
            assert!(written.contains("New text."));
            assert_eq!(out.duplicates, 0);
        }
    }

    #[test]
    fn an_unclosed_fence_does_not_hide_the_block() {
        // Otherwise every run would append another block inside it.
        let content = format!("```\nnever closed\n\n{}\n", stamped_block(OLD, &AX_MARKERS));
        assert!(block_range(&content, &AX_MARKERS).is_some());
    }

    #[test]
    fn with_duplicate_blocks_only_the_first_is_refreshed_and_the_rest_counted() {
        let first = stamped_block(OLD, &AX_MARKERS);
        let second = "<!-- AX_START -->\nmy copy\n<!-- AX_END -->";
        let content = format!("top\n{first}\nmiddle\n{second}\nend\n{first}\n");
        assert_eq!(block_ranges(&content, &AX_MARKERS).len(), 3);
        let out = refresh(&content, NEW, &AX_MARKERS, &[], false);
        assert_eq!(out.duplicates, 2);
        let written = out.content.unwrap();
        let expected_tail = format!("\nmiddle\n{second}\nend\n{first}\n");
        assert!(written.ends_with(&expected_tail), "{written}");
        assert!(written.starts_with(&format!("top\n{}", stamped_block(NEW, &AX_MARKERS))));

        let current = format!("{}\n{second}\n", stamped_block(NEW, &AX_MARKERS));
        let out = refresh(&current, NEW, &AX_MARKERS, &[], false);
        assert_eq!((out.state, out.duplicates), (Refresh::Current, 1));
    }

    #[test]
    fn write_shared_replaces_the_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("AGENTS.md");
        write_shared(dir.path(), &path, "one\n").unwrap();
        write_shared(dir.path(), &path, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two\n");
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("AGENTS.md")]);
    }

    #[cfg(unix)]
    #[test]
    fn write_shared_writes_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("AGENTS.md");
        std::fs::write(&target, "old\n").unwrap();
        let link = dir.path().join("CLAUDE.md");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        write_shared(dir.path(), &link, "new\n").unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new\n");
    }

    /// P03-C01-F02: a link that leads outside the project is not followed;
    /// the file it points to is untouched and the error names it.
    #[cfg(unix)]
    #[test]
    fn a_link_outside_the_project_is_not_written_through() {
        let project = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let outside = elsewhere.path().join("CLAUDE.md");
        std::fs::write(&outside, "theirs\n").unwrap();
        let link = project.path().join("CLAUDE.md");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let err = write_shared(project.path(), &link, "ours\n").unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(err.to_string().contains("outside the project"), "{err}");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "theirs\n");

        // A dangling link outside: nothing is created there.
        let gone = elsewhere.path().join("missing.md");
        let dangling = project.path().join("AGENTS.md");
        std::os::unix::fs::symlink(&gone, &dangling).unwrap();
        let err = write_shared(project.path(), &dangling, "ours\n").unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(!gone.exists());

        // A linked folder that leads outside counts as well.
        let folder = project.path().join(".claude");
        std::os::unix::fs::symlink(elsewhere.path(), &folder).unwrap();
        let err = write_shared(project.path(), &folder.join("rules.md"), "ours\n").unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(!elsewhere.path().join("rules.md").exists());
    }

    /// A dangling link inside the project gets its target created, through
    /// the atomic write; the link stays a link.
    #[cfg(unix)]
    #[test]
    fn a_dangling_link_inside_the_project_creates_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join(".claude").join("CLAUDE.md");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("../AGENTS.md", &link).unwrap();
        write_shared(dir.path(), &link, "new\n").unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("AGENTS.md")).unwrap(),
            "new\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_the_original_whole() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("locked");
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("AGENTS.md");
        std::fs::write(&path, "# Team notes\n").unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        // A user who may write anyway (root) cannot simulate the failure.
        let writable = std::fs::File::create(folder.join("probe")).is_ok();
        let result = write_shared(dir.path(), &path, "half");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        if writable {
            return;
        }
        assert!(result.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Team notes\n");
        assert_eq!(
            std::fs::read_dir(&folder).unwrap().count(),
            1,
            "temp file left"
        );
    }

    #[test]
    fn the_cli_only_marker_family_works_the_same() {
        let old = "<!-- AX_CLI_START -->\n## AX CLI-only\nold\n<!-- AX_CLI_END -->";
        let new = "<!-- AX_CLI_START -->\n## AX CLI-only\nnew\n<!-- AX_CLI_END -->";
        let content = format!(
            "mine\n{}\n<!-- AX_START -->\nmcp\n<!-- AX_END -->\n",
            stamped_block(old, &AX_CLI_MARKERS)
        );
        let out = refresh(&content, new, &AX_CLI_MARKERS, &[], false);
        let written = out.content.unwrap();
        assert!(written.starts_with("mine\n<!-- AX_CLI_START -->\n<!-- ax:instructions"));
        assert!(written.ends_with("<!-- AX_START -->\nmcp\n<!-- AX_END -->\n"));
        assert!(written.contains("\nnew\n"));
    }
}
