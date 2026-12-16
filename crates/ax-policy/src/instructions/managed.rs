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
//!
//! # Ownership (P05.F, decisions 5 and 7)
//!
//! - **Blocks.** [`refresh`] rewrites and [`remove_block`] removes a block
//!   only while ax owns it: a stamped block whose body still has the
//!   recorded hash, or an unstamped block whose text is one ax is known to
//!   have written. Anything else is kept and reported; `force` overrides.
//! - **Whole files** ax owns (`.cursor/rules/ax.mdc`, `.claude/rules/ax.md`,
//!   …) carry the same stamp line ([`stamped_file`]): the first line of a
//!   Markdown file, or the line right after its YAML front matter, so the
//!   front matter stays the first thing a vendor parser sees. The hash
//!   covers the whole file without the stamp line. [`refresh_file`] and
//!   [`remove_owned_file`] act on an unmodified file and keep (and report) a
//!   modified one. A format without comments (JSON, such as
//!   `.continue/mcpServers/ax.json`) is not stamped
//!   ([`CommentStyle::Unstamped`]): ownership there is "the text equals a
//!   text ax wrote" (the current template or a known fingerprint), and any
//!   other text counts as the user's. No sidecar file is written.
//! - **Newer versions** (decision 7). A block or file stamped with a version
//!   above [`INSTRUCTIONS_VERSION`] and otherwise unmodified is kept, and
//!   reported on every run ([`Refresh::KeptNewer`], [`Removal::KeptNewer`]),
//!   so two ax versions on one machine do not rewrite it back and forth.
//!   `force` replaces or removes it.
//! - **Line endings** (P03-C01-F07). [`append_block`], [`refresh`] and
//!   [`refresh_file_content`] write in the file's dominant line ending
//!   ([`line_ending`]).
//!
//! # Where writes land
//!
//! Every write and removal stays inside the project root: [`resolve_within`]
//! follows a link at the path (a chain of dangling links up to a small
//! limit, P03-C02-A-F03), resolves `..` in a dangling link's stored target
//! against the real folders as the OS does (P03-C02-A-F02), and refuses a
//! dangling linked folder (P03-C03-A-F03); [`prepare_parent`] creates
//! missing folders only inside the project. A refusal is an error
//! [`is_outside_project`] recognises, so callers keep and report the file
//! and go on. The folder is checked again right before the atomic rename
//! (P03-C02-A-F04); see [`write_shared`] for the window that remains.

use std::io::{self, Write as _};
use std::path::{Component, Path, PathBuf};

/// The version of the managed instruction text. Raise it when the meaning of
/// the seeded instructions changes; the hash covers every text change anyway.
///
/// - 1: P03/P05 managed blocks.
/// - 2: P12-R05: the Learned Memory section and the REST text are generated
///   from the registry (action table, deferred operations, generic route).
///   An unmodified v1 block or file is refreshed; an edited one is kept.
/// - 3: P13 (plan decision 10): the generated texts name the Learned Memory
///   `list` action and the admin-only `ax_admin` (admin log and governance
///   view; CLI `ax admin`, REST by the generic route), and the remote note
///   counts one more admin tool. An unmodified v2 block or file is
///   refreshed; an edited one is kept.
/// - 4: P14 (plan decision 4): the generated Learned Memory texts name the
///   admin actions `affected` and `sweep` (CLI `ax learned-memory affected
///   <source-id>` and `ax learned-memory sweep --dry-run`), with `sweep`
///   among the dry-run actions. An unmodified v3 block or file is
///   refreshed; an edited one is kept.
/// - 5: P15-C01b (the merge of main f0748efa): the seeded texts add main's
///   Capture, Topic notes and Answer model paragraphs, and the generated
///   tool references name main's tools (`ax_answer`,
///   `ax_project_memory`, `ax_artifact`, `ax_intel`, ...). Main's own
///   unstamped texts are known legacy texts. An unmodified v4 block or file
///   is refreshed; an edited one is kept.
pub const INSTRUCTIONS_VERSION: u32 = 5;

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

/// The line ending most lines of `content` use: `"\r\n"` when more lines
/// end in CRLF than in a bare LF, else `"\n"` (also for text without line
/// breaks).
pub fn line_ending(content: &str) -> &'static str {
    let crlf = content.matches("\r\n").count();
    let lf = content.matches('\n').count() - crlf;
    if crlf > lf {
        "\r\n"
    } else {
        "\n"
    }
}

/// `text` with every line break written as `eol` (`"\n"` or `"\r\n"`).
pub fn with_line_ending(text: &str, eol: &str) -> String {
    let lf = normalized(text);
    if eol == "\n" {
        lf.into_owned()
    } else {
        lf.replace('\n', eol)
    }
}

/// `content` with `block` appended. Every byte of `content` is kept,
/// trailing whitespace included; only the line breaks needed to put the
/// block after a blank line are added, and the result ends with a line
/// break. The separator and the block use the dominant line ending of
/// `content` ([`line_ending`], P03-C01-F07).
pub fn append_block(content: &str, block: &str) -> String {
    let eol = line_ending(content);
    let block = with_line_ending(block, eol);
    let sep = if content.is_empty() || content.ends_with("\n\n") || content.ends_with("\n\r\n") {
        String::new()
    } else if content.ends_with('\n') {
        eol.to_string()
    } else {
        format!("{eol}{eol}")
    };
    let end = if block.ends_with('\n') { "" } else { eol };
    format!("{content}{sep}{block}{end}")
}

/// Write `content` to a file the user shares with ax, atomically: a
/// temporary file in the same folder is renamed over it, so a failed write
/// leaves the old file whole (the permissions of the old file are kept). A
/// symbolic link is followed and its target written, so a link such as
/// `CLAUDE.md -> AGENTS.md` stays a link.
///
/// The written file must lie inside `root` (the project): a link, or a
/// linked folder, that leads outside it is not followed and the write fails
/// with an error [`is_outside_project`] recognises (P03-C01-F02). A dangling
/// link inside the project gets its target created, atomically as well;
/// missing folders are created only inside the project ([`prepare_parent`]).
///
/// P03-C02-A-F04: the temporary file is written into the canonical folder
/// that was checked, and that folder is resolved and checked again right
/// before the rename. What remains is the moment between that last check and
/// the rename itself: a concurrent local process that can replace a folder
/// of the project with a link at exactly that moment can still redirect the
/// write. Closing it needs folder handles (`openat`/`renameat` with
/// `O_NOFOLLOW`), which the standard library does not offer portably.
pub fn write_shared(root: &Path, path: &Path, content: &str) -> io::Result<()> {
    let target = resolve_within(root, path)?;
    prepare_parent(root, &target)?;
    write_within(root, &target, content.as_bytes())
}

/// The canonical folder of `target` and the file in it, when the folder
/// lies inside `root`.
fn placed(root: &Path, target: &Path) -> io::Result<(PathBuf, PathBuf)> {
    let root_real = std::fs::canonicalize(root)?;
    let name = target.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{}: not a file path", target.display()),
        )
    })?;
    let folder = std::fs::canonicalize(parent_or_dot(target))?;
    let dest = folder.join(name);
    if !folder.starts_with(&root_real) {
        return Err(outside(target, dest));
    }
    Ok((folder, dest))
}

fn parent_or_dot(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

/// Write `bytes` to `target` (already resolved, its folder present)
/// through a temporary file in the same canonical folder.
fn write_within(root: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    let (folder, dest) = placed(root, target)?;
    if is_link(&dest) {
        return Err(refused(target, "it became a link after it was checked"));
    }
    // Unique per process and per call, so threads writing the same file at
    // once do not share a temporary file.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let tmp = folder.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if let Ok(meta) = std::fs::metadata(&dest) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        // P03-C02-A-F04: the folder must still be the one that was checked.
        let (again, _) = placed(root, target)?;
        if again != folder || is_link(&dest) {
            return Err(refused(target, "its folder changed while it was written"));
        }
        ax_utils::fs_safe::replace_file(&tmp, &dest)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Delete `target` (already resolved, not a link) after checking that its
/// folder lies inside `root`.
fn remove_within(root: &Path, target: &Path) -> io::Result<()> {
    let (_, dest) = placed(root, target)?;
    if is_link(&dest) {
        return Err(refused(target, "it became a link after it was checked"));
    }
    std::fs::remove_file(&dest)
}

/// Create the missing folders above `path`, only inside `root`
/// (P03-C03-A-F03; use it instead of `create_dir_all`). An existing folder,
/// or a linked folder, that leads outside the project, and a linked folder
/// whose target is missing (a dangling link) or loops, are refused with an
/// error [`is_outside_project`] recognises, so the caller keeps and reports
/// the file instead of failing with "already exists".
pub fn prepare_parent(root: &Path, path: &Path) -> io::Result<()> {
    let root_real = std::fs::canonicalize(root)?;
    let mut folder = parent_or_dot(path).to_path_buf();
    let mut missing = Vec::new();
    let mut real = loop {
        match std::fs::symlink_metadata(&folder) {
            Ok(meta) => {
                let real = match std::fs::canonicalize(&folder) {
                    Ok(real) => real,
                    Err(_) if meta.file_type().is_symlink() => {
                        return Err(refused(
                            path,
                            &format!("the linked folder {} is dangling", folder.display()),
                        ))
                    }
                    Err(e) => return Err(e),
                };
                if !real.starts_with(&root_real) {
                    return Err(outside(path, real));
                }
                if !real.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("{}: {} is not a folder", path.display(), real.display()),
                    ));
                }
                break real;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let name = folder.file_name().map(|n| n.to_os_string());
                match name {
                    Some(name) => {
                        missing.push(name);
                        folder = parent_or_dot(&folder).to_path_buf();
                    }
                    None => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            format!("{}: cannot be placed", path.display()),
                        ))
                    }
                }
            }
            Err(e) => return Err(e),
        }
    };
    for name in missing.iter().rev() {
        real.push(name);
        match std::fs::create_dir(&real) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && real.is_dir() => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// The file a write to `path` lands on, when it lies inside `root`: `path`
/// itself, or the target of the link at `path` (for a chain of dangling
/// links, the last one's target). A target outside `root`, a dangling
/// linked folder, and a link chain that cannot be followed safely are
/// errors [`is_outside_project`] recognises.
pub fn resolve_within(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let target = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => link_target(path)?,
        _ => path.to_path_buf(),
    };
    let root_real = std::fs::canonicalize(root)?;
    let real = real_location(&target)?;
    if real.starts_with(&root_real) {
        Ok(target)
    } else {
        Err(outside(path, real))
    }
}

/// Why ax leaves `path` alone, when it lies outside the project or its link
/// chain cannot be followed safely ([`resolve_within`]); `None` otherwise
/// (other errors are left to the write itself).
pub fn outside_reason(root: &Path, path: &Path) -> Option<String> {
    match resolve_within(root, path) {
        Err(e) if is_outside_project(&e) => Some(e.to_string()),
        _ => None,
    }
}

/// Whether `err` is the refusal of [`write_shared`] / [`resolve_within`] /
/// [`prepare_parent`] to write outside the project, or through a link
/// chain it cannot follow safely. Callers keep and report such a file.
pub fn is_outside_project(err: &io::Error) -> bool {
    err.get_ref()
        .is_some_and(|inner| inner.downcast_ref::<OutsideProject>().is_some())
}

fn outside(path: &Path, real: PathBuf) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        OutsideProject {
            path: path.to_path_buf(),
            why: Why::Leads(real),
        },
    )
}

fn refused(path: &Path, detail: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        OutsideProject {
            path: path.to_path_buf(),
            why: Why::Unsafe(detail.to_string()),
        },
    )
}

#[derive(Debug)]
struct OutsideProject {
    path: PathBuf,
    why: Why,
}

#[derive(Debug)]
enum Why {
    /// The real location, outside the project.
    Leads(PathBuf),
    /// The link chain cannot be followed safely.
    Unsafe(String),
}

impl std::fmt::Display for OutsideProject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.why {
            Why::Leads(real) => write!(
                f,
                "{} leads to {}, outside the project; not written",
                self.path.display(),
                real.display()
            ),
            Why::Unsafe(detail) => write!(
                f,
                "{}: {detail}; ax does not follow it and treats it as outside the project; \
                 not written",
                self.path.display()
            ),
        }
    }
}

impl std::error::Error for OutsideProject {}

/// How many links a chain of dangling links may have before ax refuses it.
const MAX_LINK_HOPS: usize = 8;

/// Where the link at `link` points: the canonical path of an existing
/// target; for a dangling link see [`dangling_target`]. The write goes to
/// exactly this path, so the check in [`resolve_within`] covers it.
fn link_target(link: &Path) -> io::Result<PathBuf> {
    if let Ok(real) = std::fs::canonicalize(link) {
        return Ok(real);
    }
    dangling_target(link, 0)
}

/// The place a dangling link's stored target names, resolved as the OS
/// resolves it (P03-C02-A-F02): relative to the link's real folder, each
/// existing part canonical (so `..` after a linked folder goes to the
/// linked folder's real parent), the missing rest appended. A `..` after a
/// missing part, a `..` above the file system root and a dangling linked
/// folder on the way cannot be placed and are refused. When the target is
/// itself a dangling link (a chain, P03-C02-A-F03) the chain is followed up
/// to [`MAX_LINK_HOPS`] links, so the file is created at the end of the
/// chain and every link of it stays a link; a longer chain or a loop is
/// refused.
fn dangling_target(link: &Path, hops: usize) -> io::Result<PathBuf> {
    if hops >= MAX_LINK_HOPS {
        return Err(refused(link, "its chain of links is too long or loops"));
    }
    let stored = std::fs::read_link(link)?;
    let mut out = if stored.is_absolute() {
        PathBuf::new()
    } else {
        std::fs::canonicalize(parent_or_dot(link))?
    };
    let parts: Vec<Component<'_>> = stored.components().collect();
    let mut missing = false;
    for (index, part) in parts.iter().enumerate() {
        match part {
            Component::Prefix(_) | Component::RootDir => out.push(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if missing {
                    return Err(refused(
                        link,
                        "its target has a `..` after a missing folder, which cannot be placed",
                    ));
                }
                if !out.pop() {
                    return Err(refused(
                        link,
                        "its target climbs above the file system root",
                    ));
                }
            }
            Component::Normal(name) => {
                out.push(name);
                if missing {
                    continue;
                }
                match std::fs::symlink_metadata(&out) {
                    Ok(meta) => match std::fs::canonicalize(&out) {
                        Ok(real) => out = real,
                        Err(_) if meta.file_type().is_symlink() => {
                            if index + 1 == parts.len() {
                                return dangling_target(&out, hops + 1);
                            }
                            return Err(refused(
                                link,
                                &format!(
                                    "the linked folder {} in its target is dangling",
                                    out.display()
                                ),
                            ));
                        }
                        Err(e) => return Err(e),
                    },
                    Err(e) if e.kind() == io::ErrorKind::NotFound => missing = true,
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Ok(out)
}

/// The real location of a file that may not exist yet: its nearest
/// existing folder, canonical (so linked folders are resolved), plus the
/// missing parts. A missing part that is `..` cannot be placed and fails; a
/// folder that exists but cannot be resolved (a dangling linked folder, or
/// a loop) is refused (P03-C03-A-F03).
fn real_location(target: &Path) -> io::Result<PathBuf> {
    let name = target.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{}: not a file path", target.display()),
        )
    })?;
    let mut folder = parent_or_dot(target).to_path_buf();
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
            Err(e) => {
                if std::fs::symlink_metadata(&folder).is_ok() {
                    if is_link(&folder) {
                        return Err(refused(
                            target,
                            &format!("the linked folder {} is dangling", folder.display()),
                        ));
                    }
                    return Err(e);
                }
                let last = folder.file_name().map(|n| n.to_os_string());
                match last {
                    Some(last) => {
                        missing.push(last);
                        folder = parent_or_dot(&folder).to_path_buf();
                    }
                    None => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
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

    /// [`Refresh::reason`] for a whole file ax owns, which has no ax block
    /// to be edited inside (P05-R06-F12).
    pub fn file_reason(&self) -> Option<String> {
        match self {
            Refresh::KeptModified { .. } => {
                Some("edited by you; kept until a forced refresh (--force)".to_string())
            }
            other => other.reason(),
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
            stamped_state(stamp, body, same_text)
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
    let state = forced(state, force, found.as_ref().map(|(stamp, _)| stamp.version));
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
        with_line_ending(&stamped_block(template, markers), line_ending(content)),
        &content[end..]
    );
    RefreshOutcome {
        state,
        content: Some(rewritten),
        duplicates,
    }
}

/// The state of a stamped block or file. `same_text`: its body is the
/// current template text.
///
/// Decision 7: an unmodified body stamped by a newer ax is kept, also when
/// its text equals the current one, so an older ax never rewrites the
/// newer stamp back.
fn stamped_state(stamp: &Stamp, body: &str, same_text: bool) -> Refresh {
    let unmodified = content_hash(body) == stamp.sha;
    if unmodified && stamp.version > INSTRUCTIONS_VERSION {
        Refresh::KeptNewer {
            version: stamp.version,
        }
    } else if same_text || unmodified {
        Refresh::Updated {
            from: Some(stamp.version),
            forced: false,
        }
    } else {
        Refresh::KeptModified {
            version: Some(stamp.version),
        }
    }
}

/// `state`, with a kept state turned into a forced update when `force` is
/// set. `from`: the version of the stamp found, `None` when unstamped.
fn forced(state: Refresh, force: bool, from: Option<u32>) -> Refresh {
    if force && state.kept() {
        Refresh::Updated { from, forced: true }
    } else {
        state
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

/// Whether a stamp is present and what it says about the text it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StampState {
    /// No stamp (a block or file from before stamps, or the user's own).
    Unstamped,
    /// The text still has the recorded hash: ax wrote it as it is.
    Unmodified { version: u32 },
    /// The text changed after ax stamped it.
    Modified { version: u32 },
}

impl StampState {
    fn of(stamp: &Stamp, body: &str) -> Self {
        if content_hash(body) == stamp.sha {
            StampState::Unmodified {
                version: stamp.version,
            }
        } else {
            StampState::Modified {
                version: stamp.version,
            }
        }
    }
}

/// The stamp state of the first ax block in `content`; `None` when the
/// file has no well-formed block. Read-only (for `ax doctor`).
pub fn block_stamp_state(content: &str, markers: &Markers) -> Option<StampState> {
    let (start, end) = block_range(content, markers)?;
    let inner = &content[start + markers.start.len()..end - markers.end.len()];
    Some(match stamped_parts(inner) {
        Some((stamp, body)) => StampState::of(&stamp, body),
        None => StampState::Unstamped,
    })
}

/// The stamp state of a whole file ax owns ([`stamped_file`] with
/// [`CommentStyle::Html`]). Read-only (for `ax doctor`).
pub fn file_stamp_state(content: &str) -> StampState {
    match file_stamp_parts(content) {
        Some((stamp, body)) => StampState::of(&stamp, &body),
        None => StampState::Unstamped,
    }
}

/// How a whole file ax owns carries its stamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentStyle {
    /// Markdown or Cursor `.mdc`: the stamp is an HTML comment line, the
    /// first line of the file, or the line right after a leading YAML front
    /// matter block (`---` … `---`) so the front matter stays first.
    Html,
    /// A format without comments (JSON): no stamp is written. Ownership is
    /// the text itself: the current template, or a fingerprint in the
    /// caller's list of texts earlier ax versions wrote. Any other text is
    /// the user's (kept unless forced). No sidecar file is used, so nothing
    /// extra appears next to vendor config files.
    Unstamped,
}

/// Byte offset of the line after a leading YAML front matter block, `0`
/// when the text has none (or its closing `---` line has no line break).
fn stamp_offset(text: &str) -> usize {
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return 0;
    };
    if first.trim_end_matches(['\n', '\r']) != "---" || !first.ends_with('\n') {
        return 0;
    }
    let mut at = first.len();
    for line in lines {
        at += line.len();
        if line.trim_end_matches(['\n', '\r']) == "---" {
            return if line.ends_with('\n') { at } else { 0 };
        }
    }
    0
}

/// The whole file ax writes for `body` (its template): `body` with the
/// stamp of the current [`INSTRUCTIONS_VERSION`] placed per `style`. The
/// hash covers `body`, i.e. the file without the stamp line. The stamp line
/// ends in the body's own line ending.
pub fn stamped_file(body: &str, style: CommentStyle) -> String {
    match style {
        CommentStyle::Unstamped => body.to_string(),
        CommentStyle::Html => {
            let at = stamp_offset(body);
            format!(
                "{}{}{}{}",
                &body[..at],
                stamp_line(INSTRUCTIONS_VERSION, body),
                line_ending(body),
                &body[at..]
            )
        }
    }
}

/// The stamp of a whole file and the file without its stamp line, when the
/// first line, or the line after a leading front matter, is a stamp.
fn file_stamp_parts(content: &str) -> Option<(Stamp, String)> {
    // Without front matter both offsets are 0; the second look is a no-op.
    for at in [0, stamp_offset(content)] {
        let rest = &content[at..];
        let line_end = rest.find('\n').map_or(rest.len(), |i| i + 1);
        if let Some(stamp) = parse_stamp(rest[..line_end].trim_end_matches(['\n', '\r'])) {
            return Some((stamp, format!("{}{}", &content[..at], &rest[line_end..])));
        }
    }
    None
}

/// Whether `content` (unstamped) is a text ax wrote: `template`, or a text
/// whose fingerprint ([`legacy_fingerprint`] of the text without its
/// trailing whitespace) is in `legacy`.
fn known_file_text(content: &str, template: &str, legacy: &[u64]) -> bool {
    normalized(content).trim_end() == normalized(template).trim_end()
        || legacy.contains(&legacy_fingerprint(content.trim_end()))
}

/// The state of a whole ax file, without `force`.
fn file_state(content: &str, template: &str, style: CommentStyle, legacy: &[u64]) -> Refresh {
    let found = match style {
        CommentStyle::Html => file_stamp_parts(content),
        CommentStyle::Unstamped => None,
    };
    match found {
        Some((stamp, body)) => {
            let same_text = normalized(&body) == normalized(template);
            if same_text
                && stamp.version == INSTRUCTIONS_VERSION
                && stamp.sha == content_hash(template)
            {
                return Refresh::Current;
            }
            stamped_state(&stamp, &body, same_text)
        }
        None if style == CommentStyle::Unstamped
            && normalized(content).trim_end() == normalized(template).trim_end() =>
        {
            Refresh::Current
        }
        None if known_file_text(content, template, legacy) => Refresh::Updated {
            from: None,
            forced: false,
        },
        None => Refresh::KeptModified { version: None },
    }
}

/// Bring the content of a whole file ax owns to `template` (its text
/// without a stamp):
///
/// - stamped and current: [`Refresh::Current`];
/// - stamped, unmodified, older text or version: rewritten;
/// - stamped and modified: kept, [`Refresh::KeptModified`];
/// - stamped by a newer ax and unmodified: kept, [`Refresh::KeptNewer`];
/// - unstamped and equal to `template` or to a text in `legacy` (see
///   [`known_file_text`]): rewritten (it gets its stamp); any other
///   unstamped text: kept;
/// - [`CommentStyle::Unstamped`]: equal to `template` is current, a text
///   in `legacy` is rewritten, anything else is kept.
///
/// `force` rewrites a kept file. The new content uses the file's dominant
/// line ending. [`RefreshOutcome::duplicates`] is always 0.
pub fn refresh_file_content(
    content: &str,
    template: &str,
    style: CommentStyle,
    legacy: &[u64],
    force: bool,
) -> RefreshOutcome {
    let state = file_state(content, template, style, legacy);
    let from = match &state {
        Refresh::KeptModified { version } => *version,
        Refresh::KeptNewer { version } => Some(*version),
        _ => None,
    };
    let state = forced(state, force, from);
    let content = matches!(state, Refresh::Updated { .. })
        .then(|| with_line_ending(&stamped_file(template, style), line_ending(content)));
    RefreshOutcome {
        state,
        content,
        duplicates: 0,
    }
}

/// [`refresh_file_content`] on the file at `path`, written back atomically
/// ([`write_shared`]) when it changes. A missing file is
/// [`Refresh::Absent`] and is not created (the caller decides, for example
/// from the install history, and uses [`create_owned_file`]). A file
/// outside the project is an error [`is_outside_project`] recognises; the
/// caller keeps and reports it (its message is the reason).
pub fn refresh_file(
    root: &Path,
    path: &Path,
    template: &str,
    style: CommentStyle,
    legacy: &[u64],
    force: bool,
) -> io::Result<Refresh> {
    let target = resolve_within(root, path)?;
    let content = match std::fs::read_to_string(&target) {
        Ok(content) => content,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Refresh::Absent),
        Err(e) => return Err(e),
    };
    let outcome = refresh_file_content(&content, template, style, legacy, force);
    if let Some(written) = &outcome.content {
        write_shared(root, path, written)?;
    }
    Ok(outcome.state)
}

/// Create the whole file ax owns at `path` from `template`, stamped per
/// `style`, with its folders (only inside the project) and atomically.
pub fn create_owned_file(
    root: &Path,
    path: &Path,
    template: &str,
    style: CommentStyle,
) -> io::Result<()> {
    write_shared(root, path, &stamped_file(template, style))
}

/// What [`remove_block`] or [`remove_owned_file`] found and did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    /// The ax block was removed; the rest of the file was written back.
    Removed,
    /// The ax content was removed and the file deleted: a whole ax file,
    /// or a file ax created in which only whitespace remained.
    RemovedFile,
    /// Kept: the user changed the block or file (its text no longer has the
    /// recorded hash, or an unstamped text is no text ax wrote).
    /// `version`: the stamp's version, `None` when unstamped.
    KeptModified { version: Option<u32> },
    /// Kept: unmodified, but written by a newer ax (decision 7).
    KeptNewer { version: u32 },
    /// Kept: the whole file is a symbolic link; ax does not delete links.
    KeptLink,
    /// Nothing to remove: no file, or no well-formed block in it.
    Absent,
    /// Not touched: the file lies outside the project or its link chain
    /// cannot be followed safely. The reason, for reports.
    Outside(String),
}

impl Removal {
    /// Whether ax content was left in place; the caller reports it.
    pub fn kept(&self) -> bool {
        matches!(
            self,
            Removal::KeptModified { .. }
                | Removal::KeptNewer { .. }
                | Removal::KeptLink
                | Removal::Outside(_)
        )
    }

    /// A short reason for kept content, for reports.
    pub fn reason(&self) -> Option<String> {
        match self {
            Removal::KeptModified { .. } => {
                Some("edited after ax wrote it; kept (force removes it)".to_string())
            }
            Removal::KeptNewer { version } => Some(format!(
                "written by a newer ax (instructions v{version}); kept (force removes it)"
            )),
            Removal::KeptLink => {
                Some("a symbolic link; ax does not delete links, remove it by hand".to_string())
            }
            Removal::Outside(reason) => Some(reason.clone()),
            _ => None,
        }
    }
}

/// What may be removed, for [`remove_block`] / [`strip_block`].
#[derive(Debug, Clone, Copy, Default)]
pub struct RemoveOptions<'a> {
    /// The unstamped block (start marker, line break, body, end marker) of
    /// the current text: an unstamped block equal to it is ax's.
    pub template: Option<&'a str>,
    /// Fingerprints ([`legacy_fingerprint`] of the text between the
    /// markers) of unstamped blocks earlier ax versions wrote.
    pub legacy: &'a [u64],
    /// ax created the file (from the install history): the file is deleted
    /// when nothing but whitespace remains. Otherwise it is kept, even
    /// empty.
    pub created_by_ax: bool,
    /// Remove a block the user edited, or one a newer ax wrote.
    pub force: bool,
}

/// Whether ax may remove a text: `found` is its stamp and body (`None`
/// when unstamped), `known` whether an unstamped text is one ax wrote.
/// `None` when it may go, else the kept state.
fn removal_verdict(found: Option<(&Stamp, &str)>, known: bool, force: bool) -> Option<Removal> {
    if force {
        return None;
    }
    match found {
        Some((stamp, body)) => match StampState::of(stamp, body) {
            StampState::Modified { version } => Some(Removal::KeptModified {
                version: Some(version),
            }),
            StampState::Unmodified { version } if version > INSTRUCTIONS_VERSION => {
                Some(Removal::KeptNewer { version })
            }
            _ => None,
        },
        None => (!known).then_some(Removal::KeptModified { version: None }),
    }
}

/// Length of the line break `text` starts with (0, 1 or 2 bytes).
fn leading_eol(text: &str) -> usize {
    if text.starts_with("\r\n") {
        2
    } else if text.starts_with('\n') {
        1
    } else {
        0
    }
}

/// Length of the line break `text` ends with (0, 1 or 2 bytes).
fn trailing_eol(text: &str) -> usize {
    if text.ends_with("\r\n") {
        2
    } else if text.ends_with('\n') {
        1
    } else {
        0
    }
}

/// Whether `text` ends with an empty line (two line breaks).
fn ends_blank(text: &str) -> bool {
    let last = trailing_eol(text);
    last > 0 && trailing_eol(&text[..text.len() - last]) > 0
}

/// `content` without its first ax block, when ax may remove it (see
/// [`remove_block`]). Returns the state and, for [`Removal::Removed`], the
/// remaining text. Only the first block is removed; further copies stay.
///
/// Besides the block, only the separator [`append_block`] adds is taken
/// out: the block's own line break, and one blank line next to it (after
/// the block when it starts the file, before it when it ends the file,
/// after it when blank lines are on both sides). Every other byte stays.
/// The separator cannot always be told apart from a blank line the user
/// had at the end of the file: a file `X` with an appended block becomes
/// `X` plus one line break, as most files end.
pub fn strip_block(
    content: &str,
    markers: &Markers,
    options: &RemoveOptions<'_>,
) -> (Removal, Option<String>) {
    let Some((start, end)) = block_range(content, markers) else {
        return (Removal::Absent, None);
    };
    let inner = &content[start + markers.start.len()..end - markers.end.len()];
    let found = stamped_parts(inner);
    let known = options
        .template
        .is_some_and(|template| normalized(inner) == normalized(template_inner(template, markers)))
        || options.legacy.contains(&legacy_fingerprint(inner));
    if let Some(kept) = removal_verdict(
        found.as_ref().map(|(stamp, body)| (stamp, *body)),
        known,
        options.force,
    ) {
        return (kept, None);
    }

    let mut before = &content[..start];
    let mut after = &content[end..];
    after = &after[leading_eol(after)..];
    if before.is_empty() {
        after = &after[leading_eol(after)..];
    } else if after.is_empty() {
        if ends_blank(before) {
            before = &before[..before.len() - trailing_eol(before)];
        }
    } else if ends_blank(before) {
        after = &after[leading_eol(after)..];
    }
    (Removal::Removed, Some(format!("{before}{after}")))
}

/// Remove the first ax block (`markers`) from the file at `path`, only when
/// ax owns it (decision 5): a stamped block whose body still has its hash
/// (and was not stamped by a newer ax), or an unstamped block equal to
/// `options.template` or with a fingerprint in `options.legacy`. Anything
/// else is kept and reported unless `options.force`.
///
/// The rest of the file is kept byte for byte, but for the separator
/// [`strip_block`] describes, and written back atomically through
/// [`write_shared`] (through a link to its target, inside the project
/// only). The file is deleted only when nothing but whitespace remains,
/// `options.created_by_ax` is set and `path` is not a link. A file outside
/// the project is [`Removal::Outside`] and is not read.
pub fn remove_block(
    root: &Path,
    path: &Path,
    markers: &Markers,
    options: &RemoveOptions<'_>,
) -> io::Result<Removal> {
    let target = match resolve_within(root, path) {
        Ok(target) => target,
        Err(e) if is_outside_project(&e) => return Ok(Removal::Outside(e.to_string())),
        Err(e) => return Err(e),
    };
    let content = match std::fs::read_to_string(&target) {
        Ok(content) => content,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Removal::Absent),
        Err(e) => return Err(e),
    };
    let (state, remaining) = strip_block(&content, markers, options);
    let Some(remaining) = remaining else {
        return Ok(state);
    };
    if remaining.trim().is_empty() && options.created_by_ax && !is_link(path) {
        remove_within(root, &target)?;
        return Ok(Removal::RemovedFile);
    }
    match write_shared(root, path, &remaining) {
        Ok(()) => Ok(Removal::Removed),
        Err(e) if is_outside_project(&e) => Ok(Removal::Outside(e.to_string())),
        Err(e) => Err(e),
    }
}

/// Delete the whole file ax owns at `path`, only when it is still ax's
/// (decision 5): stamped ([`CommentStyle::Html`]) with its hash intact and
/// not by a newer ax, or unstamped and equal to `template` or to a text in
/// `legacy` (see [`known_file_text`]). A modified or newer file is kept
/// and reported unless `force`. A link is never deleted
/// ([`Removal::KeptLink`]), and a file outside the project is not touched
/// ([`Removal::Outside`]).
pub fn remove_owned_file(
    root: &Path,
    path: &Path,
    template: &str,
    style: CommentStyle,
    legacy: &[u64],
    force: bool,
) -> io::Result<Removal> {
    let target = match resolve_within(root, path) {
        Ok(target) => target,
        Err(e) if is_outside_project(&e) => return Ok(Removal::Outside(e.to_string())),
        Err(e) => return Err(e),
    };
    if is_link(path) {
        return Ok(Removal::KeptLink);
    }
    let content = match std::fs::read_to_string(&target) {
        Ok(content) => content,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Removal::Absent),
        Err(e) => return Err(e),
    };
    let found = match style {
        CommentStyle::Html => file_stamp_parts(&content),
        CommentStyle::Unstamped => None,
    };
    let known = known_file_text(&content, template, legacy);
    if let Some(kept) = removal_verdict(
        found.as_ref().map(|(stamp, body)| (stamp, body.as_str())),
        known,
        force,
    ) {
        return Ok(kept);
    }
    match remove_within(root, &target) {
        Ok(()) => Ok(Removal::RemovedFile),
        Err(e) if is_outside_project(&e) => Ok(Removal::Outside(e.to_string())),
        Err(e) => Err(e),
    }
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
        // P03-C01-F07: a CRLF file gets a CRLF separator and block.
        assert_eq!(append_block("notes\r\n\r\n", "B"), "notes\r\n\r\nB\r\n");
    }

    #[test]
    fn append_and_refresh_use_the_dominant_line_ending() {
        assert_eq!(line_ending(""), "\n");
        assert_eq!(line_ending("a\r\nb\r\nc\n"), "\r\n");
        assert_eq!(line_ending("a\r\nb\nc\n"), "\n");
        assert_eq!(
            append_block("one\r\ntwo", "<!-- AX_START -->\nx\n<!-- AX_END -->"),
            "one\r\ntwo\r\n\r\n<!-- AX_START -->\r\nx\r\n<!-- AX_END -->\r\n"
        );
        assert_eq!(
            append_block("one\r\n", "B\n"),
            "one\r\n\r\nB\r\n",
            "an LF block becomes CRLF"
        );

        let content =
            "# Notes\r\nkeep\r\n\r\n".to_string() + &stamped_block(OLD, &AX_MARKERS) + "\r\n";
        let content = content.replace("\r\n", "\n").replace('\n', "\r\n");
        let written = refresh(&content, NEW, &AX_MARKERS, &[], false)
            .content
            .unwrap();
        assert!(
            written.contains("New text.\r\n<!-- AX_END -->\r\n"),
            "{written:?}"
        );
        assert_eq!(
            written.matches('\n').count(),
            written.matches("\r\n").count()
        );
        assert_eq!(
            refresh(&written, NEW, &AX_MARKERS, &[], false).state,
            Refresh::Current
        );
    }

    #[test]
    fn a_newer_unmodified_block_is_kept_even_with_the_current_text() {
        // Decision 7: an older ax never writes its own stamp over a newer one.
        let body = template_body(NEW, &AX_MARKERS);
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
        assert!(out.state.reason().unwrap().contains("newer ax"));
        let forced = refresh(&file(&block), NEW, &AX_MARKERS, &[], true);
        assert_eq!(
            forced.state,
            Refresh::Updated {
                from: Some(INSTRUCTIONS_VERSION + 1),
                forced: true
            }
        );
        assert!(forced
            .content
            .unwrap()
            .contains(&stamped_block(NEW, &AX_MARKERS)));
    }

    // --- Whole files -----------------------------------------------------

    const RULE: &str = "# ax\n\nCall ax_preflight.\n";
    const MDC: &str = "---\ndescription: ax\nalwaysApply: true\n---\n# ax\n\nCall ax_preflight.\n";
    const JSON: &str = "{\n  \"name\": \"ax\"\n}\n";

    #[test]
    fn a_stamped_file_keeps_its_front_matter_first() {
        let plain = stamped_file(RULE, CommentStyle::Html);
        assert!(plain.starts_with("<!-- ax:instructions v="), "{plain}");
        assert!(plain.ends_with(RULE));
        assert_eq!(
            file_stamp_state(&plain),
            StampState::Unmodified {
                version: INSTRUCTIONS_VERSION
            }
        );

        let mdc = stamped_file(MDC, CommentStyle::Html);
        assert!(
            mdc.starts_with(
                "---\ndescription: ax\nalwaysApply: true\n---\n<!-- ax:instructions v="
            ),
            "{mdc}"
        );
        assert!(mdc.ends_with("-->\n# ax\n\nCall ax_preflight.\n"));
        assert_eq!(
            file_stamp_state(&mdc),
            StampState::Unmodified {
                version: INSTRUCTIONS_VERSION
            }
        );
        assert_eq!(
            file_stamp_state(&mdc.replace("Call", "Please call")),
            StampState::Modified {
                version: INSTRUCTIONS_VERSION
            }
        );
        assert_eq!(file_stamp_state(MDC), StampState::Unstamped);
        assert_eq!(stamped_file(JSON, CommentStyle::Unstamped), JSON);
    }

    #[test]
    fn whole_file_refresh_follows_ownership() {
        let old = "# ax\n\nAn older text.\n";
        let legacy = [legacy_fingerprint(old.trim_end())];
        let current = stamped_file(RULE, CommentStyle::Html);
        let cases = [
            (current.clone(), Refresh::Current),
            (
                stamped_file(old, CommentStyle::Html),
                Refresh::Updated {
                    from: Some(INSTRUCTIONS_VERSION),
                    forced: false,
                },
            ),
            (
                RULE.to_string(),
                Refresh::Updated {
                    from: None,
                    forced: false,
                },
            ),
            (
                old.to_string(),
                Refresh::Updated {
                    from: None,
                    forced: false,
                },
            ),
            (
                stamped_file(old, CommentStyle::Html).replace("older", "own"),
                Refresh::KeptModified {
                    version: Some(INSTRUCTIONS_VERSION),
                },
            ),
            (
                "# Our rules\n".to_string(),
                Refresh::KeptModified { version: None },
            ),
            (
                format!("{}\n{old}", stamp_line(INSTRUCTIONS_VERSION + 1, old)),
                Refresh::KeptNewer {
                    version: INSTRUCTIONS_VERSION + 1,
                },
            ),
        ];
        for (content, state) in cases {
            let out = refresh_file_content(&content, RULE, CommentStyle::Html, &legacy, false);
            assert_eq!(out.state, state, "{content}");
            if matches!(out.state, Refresh::Updated { .. }) {
                assert_eq!(out.content.as_deref(), Some(current.as_str()), "{content}");
            } else {
                assert_eq!(out.content, None, "{content}");
            }
            if out.state.kept() {
                assert!(out.state.reason().is_some());
                let forced =
                    refresh_file_content(&content, RULE, CommentStyle::Html, &legacy, true);
                assert!(
                    matches!(forced.state, Refresh::Updated { forced: true, .. }),
                    "{content}"
                );
                assert_eq!(forced.content.as_deref(), Some(current.as_str()));
            }
        }
    }

    #[test]
    fn a_whole_crlf_file_stays_crlf_and_unchanged_crlf_is_current() {
        let crlf = stamped_file(RULE, CommentStyle::Html).replace('\n', "\r\n");
        let out = refresh_file_content(&crlf, RULE, CommentStyle::Html, &[], false);
        assert_eq!(out.state, Refresh::Current);
        let old = stamped_file("# ax\n\nOld.\n", CommentStyle::Html).replace('\n', "\r\n");
        let out = refresh_file_content(&old, RULE, CommentStyle::Html, &[], false);
        let written = out.content.unwrap();
        assert_eq!(written, crlf);
    }

    #[test]
    fn an_unstamped_json_file_is_owned_by_its_text() {
        let old = "{\n  \"name\": \"ax-old\"\n}\n";
        let legacy = [legacy_fingerprint(old.trim_end())];
        let state = |content: &str| {
            refresh_file_content(content, JSON, CommentStyle::Unstamped, &legacy, false)
        };
        assert_eq!(state(JSON).state, Refresh::Current);
        assert_eq!(state(&JSON.replace('\n', "\r\n")).state, Refresh::Current);
        let updated = state(old);
        assert_eq!(
            updated.state,
            Refresh::Updated {
                from: None,
                forced: false
            }
        );
        assert_eq!(updated.content.as_deref(), Some(JSON));
        let edited = "{\n  \"name\": \"ax\",\n  \"args\": [\"--debug\"]\n}\n";
        assert_eq!(state(edited).state, Refresh::KeptModified { version: None });
        assert_eq!(state(edited).content, None);
    }

    #[test]
    fn refresh_file_writes_only_what_it_owns() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join(".claude").join("rules").join("ax.md");
        assert_eq!(
            refresh_file(root, &path, RULE, CommentStyle::Html, &[], false).unwrap(),
            Refresh::Absent
        );
        assert!(!path.exists(), "a missing file is not created");
        create_owned_file(root, &path, RULE, CommentStyle::Html).unwrap();
        assert_eq!(
            refresh_file(root, &path, RULE, CommentStyle::Html, &[], false).unwrap(),
            Refresh::Current
        );
        let edited = format!("{}Our line.\n", std::fs::read_to_string(&path).unwrap());
        std::fs::write(&path, &edited).unwrap();
        assert!(matches!(
            refresh_file(root, &path, RULE, CommentStyle::Html, &[], false).unwrap(),
            Refresh::KeptModified { .. }
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
        assert!(matches!(
            refresh_file(root, &path, RULE, CommentStyle::Html, &[], true).unwrap(),
            Refresh::Updated { forced: true, .. }
        ));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            stamped_file(RULE, CommentStyle::Html)
        );
    }

    // --- Removal ---------------------------------------------------------

    fn owned(template: Option<&str>) -> RemoveOptions<'_> {
        RemoveOptions {
            template,
            ..RemoveOptions::default()
        }
    }

    #[test]
    fn removing_an_appended_block_restores_the_file() {
        let block = stamped_block(NEW, &AX_MARKERS);
        for original in ["notes\n", "notes\r\n", "# A\n\nB  \n", "# A\r\nB\r\n"] {
            let appended = append_block(original, &block);
            let (state, rest) = strip_block(&appended, &AX_MARKERS, &owned(None));
            assert_eq!(state, Removal::Removed, "{original:?}");
            assert_eq!(rest.as_deref(), Some(original), "{original:?}");
        }
        // Without a line break at the end, one is left (the separator cannot
        // be told apart from the user's own last line break).
        let appended = append_block("notes", &block);
        let (_, rest) = strip_block(&appended, &AX_MARKERS, &owned(None));
        assert_eq!(rest.as_deref(), Some("notes\n"));
    }

    #[test]
    fn removing_a_block_keeps_the_text_around_it() {
        let block = stamped_block(NEW, &AX_MARKERS);
        let top = format!("{block}\n\n# Our notes\nkeep\n");
        let (_, rest) = strip_block(&top, &AX_MARKERS, &owned(None));
        assert_eq!(rest.as_deref(), Some("# Our notes\nkeep\n"));

        let middle = format!("# Before\n\n{block}\n\n# After\n");
        let (_, rest) = strip_block(&middle, &AX_MARKERS, &owned(None));
        assert_eq!(rest.as_deref(), Some("# Before\n\n# After\n"));

        let tight = format!("# Before\n{block}\n# After  \n");
        let (_, rest) = strip_block(&tight, &AX_MARKERS, &owned(None));
        assert_eq!(rest.as_deref(), Some("# Before\n# After  \n"));

        let only = format!("{block}\n");
        let (_, rest) = strip_block(&only, &AX_MARKERS, &owned(None));
        assert_eq!(rest.as_deref(), Some(""));

        // Only the first block goes; a second copy stays.
        let twice = format!("{block}\n\nmine\n\n{block}\n");
        let (_, rest) = strip_block(&twice, &AX_MARKERS, &owned(None));
        assert_eq!(rest, Some(format!("mine\n\n{block}\n")));
    }

    #[test]
    fn a_block_ax_does_not_own_is_kept_unless_forced() {
        let edited = stamped_block(NEW, &AX_MARKERS).replace("New text.", "Ours.");
        let body = "## ax\n\nNewer.\n";
        let newer = format!(
            "<!-- AX_START -->\n{}\n{body}<!-- AX_END -->",
            stamp_line(INSTRUCTIONS_VERSION + 1, body)
        );
        let hand = "<!-- AX_START -->\n## ax\n\nHand written.\n<!-- AX_END -->".to_string();
        let cases = [
            (
                edited,
                Removal::KeptModified {
                    version: Some(INSTRUCTIONS_VERSION),
                },
            ),
            (
                newer,
                Removal::KeptNewer {
                    version: INSTRUCTIONS_VERSION + 1,
                },
            ),
            (hand, Removal::KeptModified { version: None }),
        ];
        for (block, kept) in cases {
            let content = file(&block);
            let (state, rest) = strip_block(&content, &AX_MARKERS, &owned(Some(NEW)));
            assert_eq!(state, kept, "{block}");
            assert!(state.kept() && state.reason().is_some());
            assert_eq!(rest, None);
            let forced = RemoveOptions {
                force: true,
                ..owned(Some(NEW))
            };
            let (state, rest) = strip_block(&content, &AX_MARKERS, &forced);
            assert_eq!(state, Removal::Removed);
            assert!(!rest.unwrap().contains("AX_START"));
        }
    }

    #[test]
    fn an_unstamped_block_ax_wrote_is_removed() {
        let (state, _) = strip_block(&file(NEW), &AX_MARKERS, &owned(Some(NEW)));
        assert_eq!(state, Removal::Removed);
        let legacy = known_old();
        let options = RemoveOptions {
            legacy: &legacy,
            ..RemoveOptions::default()
        };
        let (state, rest) = strip_block(&file(OLD), &AX_MARKERS, &options);
        assert_eq!(state, Removal::Removed);
        let rest = rest.unwrap();
        assert!(rest.starts_with("# Team notes\r\nkeep me  \n"), "{rest:?}");
        assert!(rest.ends_with("## After\nkeep me too\n"), "{rest:?}");
        assert_eq!(
            strip_block("# none\n", &AX_MARKERS, &options),
            (Removal::Absent, None)
        );
    }

    #[test]
    fn remove_block_deletes_only_a_file_ax_created() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("AGENTS.md");
        let only = format!("{}\n", stamped_block(NEW, &AX_MARKERS));
        std::fs::write(&path, &only).unwrap();
        let created = RemoveOptions {
            created_by_ax: true,
            ..RemoveOptions::default()
        };
        assert_eq!(
            remove_block(root, &path, &AX_MARKERS, &created).unwrap(),
            Removal::RemovedFile
        );
        assert!(!path.exists());
        assert_eq!(
            remove_block(root, &path, &AX_MARKERS, &created).unwrap(),
            Removal::Absent
        );

        std::fs::write(&path, &only).unwrap();
        assert_eq!(
            remove_block(root, &path, &AX_MARKERS, &RemoveOptions::default()).unwrap(),
            Removal::Removed
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");

        std::fs::write(&path, format!("# Ours\n\n{only}")).unwrap();
        assert_eq!(
            remove_block(root, &path, &AX_MARKERS, &created).unwrap(),
            Removal::Removed
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# Ours\n");
    }

    #[cfg(unix)]
    #[test]
    fn removal_never_reaches_outside_the_project_or_deletes_a_link() {
        let project = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let root = project.path();
        let theirs = elsewhere.path().join("AGENTS.md");
        let only = format!("{}\n", stamped_block(NEW, &AX_MARKERS));
        std::fs::write(&theirs, &only).unwrap();
        let link = root.join("AGENTS.md");
        std::os::unix::fs::symlink(&theirs, &link).unwrap();
        let created = RemoveOptions {
            created_by_ax: true,
            ..RemoveOptions::default()
        };
        assert!(matches!(
            remove_block(root, &link, &AX_MARKERS, &created).unwrap(),
            Removal::Outside(_)
        ));
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), only);

        // A link inside the project: the block goes from the target, the
        // link and the (now empty) target stay.
        let target = root.join("SHARED.md");
        std::fs::write(&target, &only).unwrap();
        let inner = root.join("CLAUDE.md");
        std::os::unix::fs::symlink(&target, &inner).unwrap();
        assert_eq!(
            remove_block(root, &inner, &AX_MARKERS, &created).unwrap(),
            Removal::Removed
        );
        assert!(is_link(&inner));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "");

        // A whole ax file reached through a link is not deleted.
        let rule = root.join("rule.md");
        std::fs::write(&rule, stamped_file(RULE, CommentStyle::Html)).unwrap();
        let linked_rule = root.join("ax.md");
        std::os::unix::fs::symlink(&rule, &linked_rule).unwrap();
        assert_eq!(
            remove_owned_file(root, &linked_rule, RULE, CommentStyle::Html, &[], true).unwrap(),
            Removal::KeptLink
        );
        assert!(rule.exists() && is_link(&linked_rule));

        let outside_rule = elsewhere.path().join("ax.md");
        std::fs::write(&outside_rule, stamped_file(RULE, CommentStyle::Html)).unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), root.join(".cursor")).unwrap();
        assert!(matches!(
            remove_owned_file(
                root,
                &root.join(".cursor").join("ax.md"),
                RULE,
                CommentStyle::Html,
                &[],
                true
            )
            .unwrap(),
            Removal::Outside(_)
        ));
        assert!(outside_rule.exists());
    }

    #[test]
    fn remove_owned_file_removes_only_unmodified_ax_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("ax.mdc");
        let remove = |force| remove_owned_file(root, &path, MDC, CommentStyle::Html, &[], force);
        assert_eq!(remove(false).unwrap(), Removal::Absent);

        std::fs::write(&path, stamped_file(MDC, CommentStyle::Html)).unwrap();
        assert_eq!(remove(false).unwrap(), Removal::RemovedFile);
        assert!(!path.exists());

        // A legacy unstamped copy of the current text is ax's as well.
        std::fs::write(&path, MDC).unwrap();
        assert_eq!(remove(false).unwrap(), Removal::RemovedFile);

        let edited = stamped_file(MDC, CommentStyle::Html).replace("Call", "Always call");
        std::fs::write(&path, &edited).unwrap();
        assert_eq!(
            remove(false).unwrap(),
            Removal::KeptModified {
                version: Some(INSTRUCTIONS_VERSION)
            }
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
        assert_eq!(remove(true).unwrap(), Removal::RemovedFile);

        let body = "# ax\n\nNewer.\n";
        std::fs::write(
            &path,
            format!("{}\n{body}", stamp_line(INSTRUCTIONS_VERSION + 1, body)),
        )
        .unwrap();
        assert_eq!(
            remove(false).unwrap(),
            Removal::KeptNewer {
                version: INSTRUCTIONS_VERSION + 1
            }
        );
        assert!(path.exists());

        let json = root.join("ax.json");
        std::fs::write(&json, JSON).unwrap();
        assert_eq!(
            remove_owned_file(root, &json, JSON, CommentStyle::Unstamped, &[], false).unwrap(),
            Removal::RemovedFile
        );
        std::fs::write(&json, "{\"name\": \"mine\"}\n").unwrap();
        assert_eq!(
            remove_owned_file(root, &json, JSON, CommentStyle::Unstamped, &[], false).unwrap(),
            Removal::KeptModified { version: None }
        );
    }

    #[test]
    fn block_stamp_state_reads_without_writing() {
        assert_eq!(block_stamp_state("# none\n", &AX_MARKERS), None);
        assert_eq!(
            block_stamp_state(&file(OLD), &AX_MARKERS),
            Some(StampState::Unstamped)
        );
        assert_eq!(
            block_stamp_state(&file(&stamped_block(NEW, &AX_MARKERS)), &AX_MARKERS),
            Some(StampState::Unmodified {
                version: INSTRUCTIONS_VERSION
            })
        );
        let edited = stamped_block(NEW, &AX_MARKERS).replace("New", "Our");
        assert_eq!(
            block_stamp_state(&file(&edited), &AX_MARKERS),
            Some(StampState::Modified {
                version: INSTRUCTIONS_VERSION
            })
        );
    }

    // --- Links (P03-C02-A-F02, F03; P03-C03-A-F03) ------------------------

    /// `..` in a dangling link's target is resolved against the real folder
    /// of the link, as the OS does, not lexically.
    #[cfg(unix)]
    #[test]
    fn dot_dot_after_a_linked_folder_follows_the_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let inner = root.join("real").join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::os::unix::fs::symlink(&inner, root.join(".claude")).unwrap();
        let link = root.join(".claude").join("CLAUDE.md");
        std::os::unix::fs::symlink("../AGENTS.md", &link).unwrap();
        write_shared(root, &link, "new\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("real").join("AGENTS.md")).unwrap(),
            "new\n"
        );
        assert!(
            !root.join("AGENTS.md").exists(),
            "the lexical place is wrong"
        );
        assert!(is_link(&link));
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_link_that_cannot_be_placed_is_refused_not_dropped() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().join("proj");
        std::fs::create_dir_all(&root).unwrap();
        // A leading `..` that leaves the project.
        let up = root.join("AGENTS.md");
        std::os::unix::fs::symlink("../escaped.md", &up).unwrap();
        let err = write_shared(&root, &up, "x\n").unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(!project.path().join("escaped.md").exists());
        assert!(!root.join("escaped.md").exists(), "the `..` is not dropped");

        // A `..` after a missing folder.
        let odd = root.join("GEMINI.md");
        std::os::unix::fs::symlink("missing/../GEMINI-real.md", &odd).unwrap();
        let err = write_shared(&root, &odd, "x\n").unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(outside_reason(&root, &odd).is_some());
        assert!(!root.join("GEMINI-real.md").exists());
        assert!(!root.join("missing").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_chain_of_dangling_links_is_followed_and_every_link_kept() {
        let project = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let root = project.path();

        // A -> B -> C, all in the project, C missing: C is created.
        let a = root.join("A.md");
        let b = root.join("B.md");
        std::os::unix::fs::symlink("B.md", &a).unwrap();
        std::os::unix::fs::symlink("docs/C.md", &b).unwrap();
        write_shared(root, &a, "chained\n").unwrap();
        assert!(is_link(&a) && is_link(&b));
        assert_eq!(
            std::fs::read_to_string(root.join("docs").join("C.md")).unwrap(),
            "chained\n"
        );

        // A2 -> B2 (in the project) -> missing outside: refused, B2 stays a link.
        let a2 = root.join("A2.md");
        let b2 = root.join("B2.md");
        let gone = elsewhere.path().join("missing.md");
        std::os::unix::fs::symlink("B2.md", &a2).unwrap();
        std::os::unix::fs::symlink(&gone, &b2).unwrap();
        let err = write_shared(root, &a2, "x\n").unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(is_link(&b2), "the user's link B2 is not replaced");
        assert!(!gone.exists());

        // A loop is refused.
        let l1 = root.join("L1.md");
        let l2 = root.join("L2.md");
        std::os::unix::fs::symlink("L2.md", &l1).unwrap();
        std::os::unix::fs::symlink("L1.md", &l2).unwrap();
        let err = write_shared(root, &l1, "x\n").unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(is_link(&l1) && is_link(&l2));
    }

    /// P03-C03-A-F03: a dangling linked folder is kept and reported, not an
    /// "already exists" failure.
    #[cfg(unix)]
    #[test]
    fn a_dangling_linked_folder_is_refused_and_folders_are_created_inside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::os::unix::fs::symlink(root.join("gone"), root.join(".claude")).unwrap();
        let file = root.join(".claude").join("rules").join("ax.md");
        let err = prepare_parent(root, &file).unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(err.to_string().contains("dangling"), "{err}");
        let err = write_shared(root, &file, "x\n").unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(outside_reason(root, &file).is_some());
        assert!(!root.join("gone").exists());

        let nested = root.join(".cursor").join("rules").join("ax.mdc");
        prepare_parent(root, &nested).unwrap();
        assert!(root.join(".cursor").join("rules").is_dir());
        prepare_parent(root, &nested).unwrap();

        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), root.join(".continue")).unwrap();
        let err =
            prepare_parent(root, &root.join(".continue").join("rules").join("ax.md")).unwrap_err();
        assert!(is_outside_project(&err), "{err}");
        assert!(!elsewhere.path().join("rules").exists());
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
