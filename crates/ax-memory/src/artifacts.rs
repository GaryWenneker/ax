//! Artifacts: versioned documents (plans, reports, overviews) an agent or ax
//! writes for a project. Each lives in `.ax/artifacts/<slug>/` of the project:
//!
//! ```text
//! .ax/artifacts/release-plan/
//!   meta.json   title, kind, topic, session, created, updated, versions
//!   v1.md       the first version
//!   v2.md       the next one; a version is never changed after it is written
//! ```
//!
//! A version may carry attachments (screenshots, HTML sheets, data files).
//! Their bytes are stored once by content hash in `blobs/<sha256>`; each
//! version lists the attachments it has (name, sha256, size, mime) in
//! `meta.json`, so a later version keeps, replaces or drops them and a restore
//! brings back the set of the version it restores. Delete removes only what ax
//! wrote (`meta.json`, the `v<N>.md` files and `blobs/`): a folder made by hand
//! next to them, such as `assets/`, is left where it is.
//!
//! The folder is outside git (`.ax/` is git-ignored, and it carries its own
//! `.gitignore`), so artifacts belong to the person who works in this checkout,
//! like their history and project notes. A restore writes the old text as a new
//! version, so nothing is ever lost.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The folder of the artifacts, relative to the project.
pub const ARTIFACTS_DIR: &str = ".ax/artifacts";
/// The most characters one version holds.
pub const VERSION_MAX_CHARS: usize = 400_000;
/// The kinds an artifact can have; anything else is stored as `document`.
pub const KINDS: &[&str] = &[
    "plan", "report", "overview", "spec", "review", "notes", "document",
];
/// The most bytes one attachment holds.
pub const ATTACHMENT_MAX_BYTES: u64 = 25 * 1024 * 1024;
/// The most bytes the attachments of one version hold together.
pub const VERSION_ATTACHMENTS_MAX_BYTES: u64 = 200 * 1024 * 1024;
/// The most attachments one version has.
pub const ATTACHMENTS_MAX: usize = 200;
/// Where the attachment bytes are kept, by content hash.
const BLOBS_DIR: &str = "blobs";
/// Lines a diff keeps around each change.
const DIFF_CONTEXT: usize = 3;
/// Above this many lines per side a diff is a plain replace (no line matching).
const DIFF_MAX_LINES: usize = 5_000;

/// One version of an artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactVersion {
    pub version: u32,
    /// RFC 3339, local time.
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What changed, in a few words (`restored v2` for a restore).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub chars: usize,
    /// The attachments of this version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

/// One attachment of a version. The bytes are in `blobs/<sha256>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    /// The file name it is listed and fetched by (no folders).
    pub name: String,
    pub sha256: String,
    pub size: u64,
    pub mime: String,
}

/// An attachment to add: a file to copy, or bytes (remote callers send these).
#[derive(Debug, Clone)]
pub enum AttachmentSource {
    Path(PathBuf),
    Bytes(Vec<u8>),
}

/// What `create` and `update` take for one attachment.
#[derive(Debug, Clone)]
pub struct NewAttachment {
    /// The name to list it by; default the file name of the path.
    pub name: Option<String>,
    pub source: AttachmentSource,
}

/// `meta.json` of an artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactMeta {
    pub slug: String,
    pub title: String,
    pub kind: String,
    /// The topic it belongs to, as a project note topic (`release-flow`); may be empty.
    #[serde(default)]
    pub topic: String,
    /// The session that created it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub created: String,
    pub updated: String,
    /// The newest version number.
    pub latest: u32,
    #[serde(default)]
    pub versions: Vec<ArtifactVersion>,
}

/// An artifact with the text of one version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactText {
    pub meta: ArtifactMeta,
    pub version: u32,
    pub body: String,
    /// The attachments of this version.
    pub attachments: Vec<Attachment>,
}

/// What `create` needs.
#[derive(Debug, Clone, Default)]
pub struct NewArtifact {
    pub title: String,
    pub kind: String,
    pub topic: String,
    pub body: String,
    pub session: Option<String>,
    /// A slug of the caller's choice; left empty, it comes from the title.
    pub slug: String,
    pub attachments: Vec<NewAttachment>,
}

/// The folder of a project's artifacts.
pub fn artifacts_dir(root: &Path) -> PathBuf {
    root.join(ARTIFACTS_DIR)
}

fn now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// A title as a folder name: lower case, `-` between words, no path parts.
pub fn slug_of(text: &str) -> Result<String, String> {
    let mut slug = String::new();
    for c in text.trim().chars() {
        if c.is_alphanumeric() {
            slug.extend(c.to_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_end_matches('-').chars().take(64).collect();
    let slug = slug.trim_end_matches('-').to_string();
    if slug.is_empty() {
        return Err(format!("\"{text}\" gives no artifact name"));
    }
    Ok(slug)
}

fn normalize_kind(kind: &str) -> String {
    let kind = kind.trim().to_ascii_lowercase();
    if KINDS.contains(&kind.as_str()) {
        kind
    } else {
        "document".to_string()
    }
}

fn topic_of(topic: &str) -> String {
    if topic.trim().is_empty() {
        return String::new();
    }
    crate::project_notes::topic_slug(topic).unwrap_or_default()
}

fn check_body(body: &str) -> Result<(), String> {
    if body.trim().is_empty() {
        return Err("give body: the text of the artifact".into());
    }
    if body.chars().count() > VERSION_MAX_CHARS {
        return Err(format!(
            "a version holds at most {VERSION_MAX_CHARS} characters"
        ));
    }
    Ok(())
}

fn ensure_dir(root: &Path) -> Result<PathBuf, String> {
    let dir = artifacts_dir(root);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(ignore, "*\n");
    }
    Ok(dir)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{name}.tmp"));
    std::fs::write(&tmp, text).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not write {}: {e}", path.display())
    })
}

fn write_meta(dir: &Path, meta: &ArtifactMeta) -> Result<(), String> {
    let text = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    write_atomic(&dir.join("meta.json"), &text)
}

fn read_meta(dir: &Path) -> Option<ArtifactMeta> {
    let text = std::fs::read_to_string(dir.join("meta.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// The folder of one artifact; the slug is checked so it cannot leave `.ax/artifacts`.
fn artifact_dir(root: &Path, slug: &str) -> Result<PathBuf, String> {
    let clean = slug_of(slug)?;
    if clean != slug.trim() {
        return Err(format!("no artifact \"{slug}\""));
    }
    Ok(artifacts_dir(root).join(clean))
}

/// A new artifact, with its text as version 1.
pub fn create(root: &Path, new: NewArtifact) -> Result<ArtifactMeta, String> {
    let title = new.title.trim().to_string();
    if title.is_empty() {
        return Err("give title".into());
    }
    check_body(&new.body)?;
    let dir = ensure_dir(root)?;
    let base = slug_of(if new.slug.trim().is_empty() {
        &title
    } else {
        &new.slug
    })?;
    let mut slug = base.clone();
    let mut n = 2;
    while dir.join(&slug).exists() {
        slug = format!("{base}-{n}");
        n += 1;
    }
    let folder = dir.join(&slug);
    // Attachments are read before the folder exists, so a bad one leaves nothing behind.
    let staged = stage_attachments(&new.attachments)?;
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("could not create {}: {e}", folder.display()))?;
    let attachments = store_attachments(&folder, staged, Vec::new(), &[])?;
    let at = now();
    let meta = ArtifactMeta {
        slug,
        title,
        kind: normalize_kind(&new.kind),
        topic: topic_of(&new.topic),
        session: new.session.clone().filter(|s| !s.trim().is_empty()),
        created: at.clone(),
        updated: at.clone(),
        latest: 1,
        versions: vec![ArtifactVersion {
            version: 1,
            at,
            session: new.session.filter(|s| !s.trim().is_empty()),
            note: "created".into(),
            chars: new.body.chars().count(),
            attachments,
        }],
    };
    write_atomic(&folder.join("v1.md"), &new.body)?;
    write_meta(&folder, &meta)?;
    Ok(meta)
}

/// What `update` may change besides the text.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub body: String,
    pub session: Option<String>,
    pub note: String,
    pub title: Option<String>,
    pub topic: Option<String>,
    pub kind: Option<String>,
    /// Attachments to add; one with the name of an existing one replaces it.
    pub attachments: Vec<NewAttachment>,
    /// Names of attachments the new version no longer has.
    pub remove_attachments: Vec<String>,
}

/// A new version. Text and attachments equal to the newest version write no
/// version; the title, topic and kind still change. An empty body keeps the
/// text when the change adds or removes attachments.
pub fn update(root: &Path, slug: &str, change: Change) -> Result<ArtifactMeta, String> {
    update_with(root, slug, change, None)
}

fn update_with(
    root: &Path,
    slug: &str,
    mut change: Change,
    set_attachments: Option<Vec<Attachment>>,
) -> Result<ArtifactMeta, String> {
    let dir = artifact_dir(root, slug)?;
    let mut meta = read_meta(&dir).ok_or_else(|| format!("no artifact \"{slug}\""))?;
    let current =
        std::fs::read_to_string(dir.join(format!("v{}.md", meta.latest))).unwrap_or_default();
    let touches_files = !change.attachments.is_empty() || !change.remove_attachments.is_empty();
    if change.body.trim().is_empty() && touches_files {
        change.body = current.clone();
    }
    check_body(&change.body)?;
    let previous = meta
        .versions
        .iter()
        .find(|v| v.version == meta.latest)
        .map(|v| v.attachments.clone())
        .unwrap_or_default();
    let attachments = match set_attachments {
        Some(set) => set,
        None => {
            for name in &change.remove_attachments {
                if !previous.iter().any(|a| a.name == *name) {
                    return Err(format!("artifact \"{slug}\" has no attachment \"{name}\""));
                }
            }
            let staged = stage_attachments(&change.attachments)?;
            store_attachments(&dir, staged, previous.clone(), &change.remove_attachments)?
        }
    };
    if let Some(title) = change.title.filter(|t| !t.trim().is_empty()) {
        meta.title = title.trim().to_string();
    }
    if let Some(topic) = change.topic {
        meta.topic = topic_of(&topic);
    }
    if let Some(kind) = change.kind.filter(|k| !k.trim().is_empty()) {
        meta.kind = normalize_kind(&kind);
    }
    let at = now();
    if current != change.body || attachments != previous {
        let version = meta.latest + 1;
        write_atomic(&dir.join(format!("v{version}.md")), &change.body)?;
        meta.latest = version;
        meta.versions.push(ArtifactVersion {
            version,
            at: at.clone(),
            session: change.session.filter(|s| !s.trim().is_empty()),
            note: change.note.trim().to_string(),
            chars: change.body.chars().count(),
            attachments,
        });
    }
    meta.updated = at;
    write_meta(&dir, &meta)?;
    Ok(meta)
}

/// Every artifact, the most recently updated first.
pub fn list(root: &Path) -> Vec<ArtifactMeta> {
    let Ok(entries) = std::fs::read_dir(artifacts_dir(root)) else {
        return Vec::new();
    };
    let mut all: Vec<ArtifactMeta> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| read_meta(&e.path()))
        .collect();
    all.sort_by(|a, b| b.updated.cmp(&a.updated).then(a.slug.cmp(&b.slug)));
    all
}

/// One version of an artifact; `None` is the newest.
pub fn get(root: &Path, slug: &str, version: Option<u32>) -> Result<ArtifactText, String> {
    let dir = artifact_dir(root, slug)?;
    let meta = read_meta(&dir).ok_or_else(|| format!("no artifact \"{slug}\""))?;
    let version = version.unwrap_or(meta.latest);
    let path = dir.join(format!("v{version}.md"));
    let body = std::fs::read_to_string(&path)
        .map_err(|_| format!("artifact \"{slug}\" has no version {version}"))?;
    let attachments = meta
        .versions
        .iter()
        .find(|v| v.version == version)
        .map(|v| v.attachments.clone())
        .unwrap_or_default();
    Ok(ArtifactText {
        meta,
        version,
        body,
        attachments,
    })
}

/// Writes the text of `version` as a new version.
pub fn restore(
    root: &Path,
    slug: &str,
    version: u32,
    session: Option<String>,
) -> Result<ArtifactMeta, String> {
    let old = get(root, slug, Some(version))?;
    if version == old.meta.latest {
        return Ok(old.meta);
    }
    // The text and the attachments of the restored version.
    update_with(
        root,
        slug,
        Change {
            body: old.body,
            session,
            note: format!("restored v{version}"),
            ..Change::default()
        },
        Some(old.attachments),
    )
}

/// What [`delete_report`] removed and what it left.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Deleted {
    pub deleted: bool,
    /// Files and folders in the artifact's folder that ax did not write, kept
    /// (a hand-made `assets/` folder, for example).
    pub kept: Vec<String>,
}

/// Removes an artifact with every version. True when there was one.
pub fn delete(root: &Path, slug: &str) -> Result<bool, String> {
    delete_report(root, slug).map(|d| d.deleted)
}

/// Whether ax wrote this entry of an artifact folder: `meta.json`, a version
/// `v<N>.md`, the `blobs/` folder or one of its own temporary files.
fn ax_owned(name: &str) -> bool {
    if name == "meta.json" || name == BLOBS_DIR {
        return true;
    }
    if let Some(n) = name.strip_prefix('v').and_then(|r| r.strip_suffix(".md")) {
        return !n.is_empty() && n.chars().all(|c| c.is_ascii_digit());
    }
    name.starts_with('.') && name.ends_with(".tmp")
}

/// Removes what ax wrote of an artifact (versions, meta, blobs) and the folder
/// when nothing else is left in it.
pub fn delete_report(root: &Path, slug: &str) -> Result<Deleted, String> {
    let dir = artifact_dir(root, slug)?;
    if read_meta(&dir).is_none() {
        return Ok(Deleted::default());
    }
    let mut kept = Vec::new();
    let entries = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
    // meta.json goes last: until then the artifact is still listed.
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "meta.json" {
            continue;
        }
        if !ax_owned(&name) {
            kept.push(name);
            continue;
        }
        let path = entry.path();
        let removed = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        removed.map_err(|e| format!("could not remove {}: {e}", path.display()))?;
    }
    std::fs::remove_file(dir.join("meta.json")).map_err(|e| e.to_string())?;
    if kept.is_empty() {
        let _ = std::fs::remove_dir(&dir);
    }
    kept.sort();
    Ok(Deleted {
        deleted: true,
        kept,
    })
}

/// An attachment read and hashed, not stored yet.
struct Staged {
    name: String,
    bytes: Vec<u8>,
    sha256: String,
}

/// A file name to list an attachment by: no folders, no leading dot, at most
/// 120 characters.
pub fn attachment_name(text: &str) -> Result<String, String> {
    let base = text
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches('.');
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .take(120)
        .collect();
    if clean.trim().is_empty() {
        return Err(format!("\"{text}\" gives no attachment name"));
    }
    Ok(clean)
}

fn stage_attachments(new: &[NewAttachment]) -> Result<Vec<Staged>, String> {
    use sha2::{Digest, Sha256};
    if new.len() > ATTACHMENTS_MAX {
        return Err(format!(
            "a version has at most {ATTACHMENTS_MAX} attachments"
        ));
    }
    let mut out: Vec<Staged> = Vec::new();
    for a in new {
        let (name, bytes) = match &a.source {
            AttachmentSource::Path(path) => {
                let meta = std::fs::metadata(path)
                    .map_err(|e| format!("attachment {}: {e}", path.display()))?;
                if !meta.is_file() {
                    return Err(format!("attachment {} is not a file", path.display()));
                }
                if meta.len() > ATTACHMENT_MAX_BYTES {
                    return Err(format!(
                        "attachment {} is {} bytes; one attachment holds at most {ATTACHMENT_MAX_BYTES}",
                        path.display(),
                        meta.len()
                    ));
                }
                let bytes = std::fs::read(path)
                    .map_err(|e| format!("attachment {}: {e}", path.display()))?;
                let name = a
                    .name
                    .clone()
                    .unwrap_or_else(|| path.to_string_lossy().into_owned());
                (name, bytes)
            }
            AttachmentSource::Bytes(bytes) => {
                let name = a
                    .name
                    .clone()
                    .ok_or("an attachment sent as data needs a name")?;
                (name, bytes.clone())
            }
        };
        if bytes.len() as u64 > ATTACHMENT_MAX_BYTES {
            return Err(format!(
                "attachment {name} is {} bytes; one attachment holds at most {ATTACHMENT_MAX_BYTES}",
                bytes.len()
            ));
        }
        let name = attachment_name(&name)?;
        let sha256 = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        out.retain(|s: &Staged| s.name != name);
        out.push(Staged {
            name,
            bytes,
            sha256,
        });
    }
    Ok(out)
}

/// Writes the staged bytes into `blobs/` (once per hash) and returns the
/// attachment list of the new version: `previous` without `remove`, with the
/// staged ones added or replacing those of the same name, sorted by name.
fn store_attachments(
    folder: &Path,
    staged: Vec<Staged>,
    previous: Vec<Attachment>,
    remove: &[String],
) -> Result<Vec<Attachment>, String> {
    let mut list: Vec<Attachment> = previous
        .into_iter()
        .filter(|a| !remove.contains(&a.name) && !staged.iter().any(|s| s.name == a.name))
        .collect();
    let total: u64 = list.iter().map(|a| a.size).sum::<u64>()
        + staged.iter().map(|s| s.bytes.len() as u64).sum::<u64>();
    if total > VERSION_ATTACHMENTS_MAX_BYTES {
        return Err(format!(
            "the attachments of a version hold at most {VERSION_ATTACHMENTS_MAX_BYTES} bytes together ({total} given)"
        ));
    }
    if list.len() + staged.len() > ATTACHMENTS_MAX {
        return Err(format!(
            "a version has at most {ATTACHMENTS_MAX} attachments"
        ));
    }
    if !staged.is_empty() {
        let blobs = folder.join(BLOBS_DIR);
        std::fs::create_dir_all(&blobs)
            .map_err(|e| format!("could not create {}: {e}", blobs.display()))?;
        for s in staged {
            let path = blobs.join(&s.sha256);
            if !path.is_file() {
                let tmp = blobs.join(format!(".{}.tmp", s.sha256));
                std::fs::write(&tmp, &s.bytes)
                    .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
                std::fs::rename(&tmp, &path).map_err(|e| {
                    let _ = std::fs::remove_file(&tmp);
                    format!("could not write {}: {e}", path.display())
                })?;
            }
            list.push(Attachment {
                mime: mime_of(&s.name).to_string(),
                size: s.bytes.len() as u64,
                name: s.name,
                sha256: s.sha256,
            });
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

/// The media type of a file name, by its extension.
pub fn mime_of(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "html" | "htm" => "text/html",
        "md" => "text/markdown",
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "zip" => "application/zip",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// One attachment of a version (`None`: the newest) and the path of its bytes.
pub fn attachment(
    root: &Path,
    slug: &str,
    name: &str,
    version: Option<u32>,
) -> Result<(Attachment, PathBuf), String> {
    let got = get(root, slug, version)?;
    let found = got
        .attachments
        .into_iter()
        .find(|a| a.name == name)
        .ok_or_else(|| format!("v{} of {slug} has no attachment \"{name}\"", got.version))?;
    let path = artifact_dir(root, slug)?
        .join(BLOBS_DIR)
        .join(&found.sha256);
    if !path.is_file() {
        return Err(format!(
            "the bytes of {name} are missing ({})",
            path.display()
        ));
    }
    Ok((found, path))
}

/// A unified diff of two versions (`from` → `to`), with three lines of context.
pub fn diff(root: &Path, slug: &str, from: u32, to: u32) -> Result<String, String> {
    let a = get(root, slug, Some(from))?;
    let b = get(root, slug, Some(to))?;
    Ok(unified_diff(
        &a.body,
        &b.body,
        &format!("{slug} v{from}"),
        &format!("{slug} v{to}"),
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Same,
    Del,
    Add,
}

fn line_ops<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<(Op, &'a str)> {
    if a.len() > DIFF_MAX_LINES || b.len() > DIFF_MAX_LINES {
        let mut ops: Vec<(Op, &str)> = a.iter().map(|l| (Op::Del, *l)).collect();
        ops.extend(b.iter().map(|l| (Op::Add, *l)));
        return ops;
    }
    // Longest common subsequence, from the end, then walked from the start.
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[at(i, j)] = if a[i] == b[j] {
                lcs[at(i + 1, j + 1)] + 1
            } else {
                lcs[at(i + 1, j)].max(lcs[at(i, j + 1)])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut ops = Vec::with_capacity(n + m);
    while i < n && j < m {
        if a[i] == b[j] {
            ops.push((Op::Same, a[i]));
            i += 1;
            j += 1;
        } else if lcs[at(i + 1, j)] >= lcs[at(i, j + 1)] {
            ops.push((Op::Del, a[i]));
            i += 1;
        } else {
            ops.push((Op::Add, b[j]));
            j += 1;
        }
    }
    ops.extend(a[i..].iter().map(|l| (Op::Del, *l)));
    ops.extend(b[j..].iter().map(|l| (Op::Add, *l)));
    ops
}

/// A unified diff of two texts. Empty when they are equal.
pub fn unified_diff(old: &str, new: &str, old_name: &str, new_name: &str) -> String {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let ops = line_ops(&a, &b);
    if ops.iter().all(|(op, _)| *op == Op::Same) {
        return String::new();
    }
    // Which ops are shown: every change and its context.
    let mut show = vec![false; ops.len()];
    for (k, (op, _)) in ops.iter().enumerate() {
        if *op != Op::Same {
            let start = k.saturating_sub(DIFF_CONTEXT);
            let end = (k + DIFF_CONTEXT + 1).min(ops.len());
            for s in &mut show[start..end] {
                *s = true;
            }
        }
    }
    let mut out = format!("--- {old_name}\n+++ {new_name}\n");
    let (mut line_a, mut line_b) = (1usize, 1usize);
    let mut k = 0;
    while k < ops.len() {
        if !show[k] {
            match ops[k].0 {
                Op::Same => {
                    line_a += 1;
                    line_b += 1;
                }
                Op::Del => line_a += 1,
                Op::Add => line_b += 1,
            }
            k += 1;
            continue;
        }
        let end = (k..ops.len()).find(|&e| !show[e]).unwrap_or(ops.len());
        let count_a = ops[k..end].iter().filter(|(op, _)| *op != Op::Add).count();
        let count_b = ops[k..end].iter().filter(|(op, _)| *op != Op::Del).count();
        out.push_str(&format!(
            "@@ -{},{count_a} +{},{count_b} @@\n",
            if count_a == 0 { line_a - 1 } else { line_a },
            if count_b == 0 { line_b - 1 } else { line_b }
        ));
        for (op, line) in &ops[k..end] {
            let sign = match op {
                Op::Same => ' ',
                Op::Del => '-',
                Op::Add => '+',
            };
            out.push(sign);
            out.push_str(line);
            out.push('\n');
        }
        line_a += count_a;
        line_b += count_b;
        k = end;
    }
    out
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .collect()
}

/// One search hit.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactHit {
    pub meta: ArtifactMeta,
    pub score: usize,
    /// The first line of the newest version that holds a query word.
    pub snippet: String,
}

/// Artifacts about `query`: title and topic words count three times, kind
/// twice, the newest text once per word. Best first; ties newest first.
pub fn search(root: &Path, query: &str, limit: usize) -> Vec<ArtifactHit> {
    let terms = words(query);
    if terms.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<ArtifactHit> = list(root)
        .into_iter()
        .filter_map(|meta| {
            let head = words(&format!("{} {}", meta.title, meta.topic.replace('-', " ")));
            let body = std::fs::read_to_string(
                artifacts_dir(root)
                    .join(&meta.slug)
                    .join(format!("v{}.md", meta.latest)),
            )
            .unwrap_or_default();
            let lower = body.to_lowercase();
            let mut score = 0;
            for t in &terms {
                if head
                    .iter()
                    .any(|h| h.starts_with(t.as_str()) || t.starts_with(h.as_str()))
                {
                    score += 3;
                }
                if meta.kind == *t {
                    score += 2;
                }
                if lower.contains(t.as_str()) {
                    score += 1;
                }
            }
            if score == 0 {
                return None;
            }
            let snippet = body
                .lines()
                .map(str::trim)
                .find(|l| {
                    let l = l.to_lowercase();
                    !l.is_empty() && terms.iter().any(|t| l.contains(t.as_str()))
                })
                .unwrap_or("")
                .chars()
                .take(160)
                .collect();
            Some(ArtifactHit {
                meta,
                score,
                snippet,
            })
        })
        .collect();
    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.meta.updated.cmp(&a.meta.updated))
    });
    hits.truncate(limit.max(1));
    hits
}

/// Artifacts filed under `topic` (exact topic), newest first.
pub fn for_topic(root: &Path, topic: &str) -> Vec<ArtifactMeta> {
    let topic = topic_of(topic);
    if topic.is_empty() {
        return Vec::new();
    }
    list(root)
        .into_iter()
        .filter(|m| m.topic == topic)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(root: &Path, title: &str, body: &str) -> ArtifactMeta {
        create(
            root,
            NewArtifact {
                title: title.into(),
                kind: "plan".into(),
                topic: "Release flow".into(),
                body: body.into(),
                session: Some("s-1".into()),
                slug: String::new(),
                attachments: Vec::new(),
            },
        )
        .unwrap()
    }

    #[test]
    fn create_update_restore_keep_every_version() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let meta = plan(root, "Release plan", "# Plan\n\n1. Tag\n2. Publish\n");
        assert_eq!(meta.slug, "release-plan");
        assert_eq!(meta.topic, "release-flow");
        assert_eq!(meta.latest, 1);
        let folder = artifacts_dir(root).join("release-plan");
        assert!(folder.join("v1.md").is_file() && folder.join("meta.json").is_file());
        assert_eq!(
            std::fs::read_to_string(artifacts_dir(root).join(".gitignore")).unwrap(),
            "*\n"
        );

        let next = update(
            root,
            "release-plan",
            Change {
                body: "# Plan\n\n1. Tag\n2. Build\n3. Publish\n".into(),
                note: "add a build step".into(),
                ..Change::default()
            },
        )
        .unwrap();
        assert_eq!(next.latest, 2);
        // The same text again writes no version.
        let same = update(
            root,
            "release-plan",
            Change {
                body: "# Plan\n\n1. Tag\n2. Build\n3. Publish\n".into(),
                ..Change::default()
            },
        )
        .unwrap();
        assert_eq!(same.latest, 2);

        let d = diff(root, "release-plan", 1, 2).unwrap();
        assert!(
            d.starts_with("--- release-plan v1\n+++ release-plan v2\n"),
            "{d}"
        );
        assert!(
            d.contains("-2. Publish\n") && d.contains("+2. Build\n+3. Publish\n"),
            "{d}"
        );

        let restored = restore(root, "release-plan", 1, None).unwrap();
        assert_eq!(restored.latest, 3);
        assert_eq!(restored.versions[2].note, "restored v1");
        assert_eq!(
            get(root, "release-plan", None).unwrap().body,
            get(root, "release-plan", Some(1)).unwrap().body
        );
        // v2 is still there.
        assert!(get(root, "release-plan", Some(2))
            .unwrap()
            .body
            .contains("Build"));
    }

    #[test]
    fn titles_that_repeat_get_their_own_folder_and_slugs_cannot_escape() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(plan(root, "Overview", "a").slug, "overview");
        assert_eq!(plan(root, "Overview", "b").slug, "overview-2");
        assert!(get(root, "../../etc", None).is_err());
        assert!(get(root, "nope", None).is_err());
        assert!(create(
            root,
            NewArtifact {
                title: "x".into(),
                body: " ".into(),
                ..NewArtifact::default()
            }
        )
        .is_err());
        assert!(delete(root, "overview-2").unwrap());
        assert!(!delete(root, "overview-2").unwrap());
        assert_eq!(list(root).len(), 1);
    }

    #[test]
    fn search_ranks_title_and_topic_over_text() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        plan(root, "Release plan", "Steps for shipping.");
        create(
            root,
            NewArtifact {
                title: "Database report".into(),
                kind: "report".into(),
                body: "The release made the lock errors go away.".into(),
                ..NewArtifact::default()
            },
        )
        .unwrap();
        let hits = search(root, "release", 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].meta.slug, "release-plan");
        assert_eq!(hits[1].snippet, "The release made the lock errors go away.");
        assert!(search(root, "zz", 10).is_empty());
        assert_eq!(for_topic(root, "release flow").len(), 1);
    }

    #[test]
    fn diff_of_equal_texts_is_empty_and_hunks_count_lines() {
        assert_eq!(unified_diff("a\nb\n", "a\nb\n", "x", "y"), "");
        let old: String = (1..=20).map(|n| format!("line {n}\n")).collect();
        let new = old.replace("line 10\n", "line ten\n");
        let d = unified_diff(&old, &new, "x", "y");
        assert!(d.contains("@@ -7,7 +7,7 @@"), "{d}");
        assert!(!d.contains("line 1\n"), "{d}");
    }

    fn file(dir: &Path, name: &str, bytes: &[u8]) -> NewAttachment {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        NewAttachment {
            name: None,
            source: AttachmentSource::Path(path),
        }
    }

    #[test]
    fn attachments_are_copied_hashed_versioned_and_listed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let src = tempfile::tempdir().unwrap();
        let meta = create(
            root,
            NewArtifact {
                title: "Visual proof".into(),
                body: "# Proof".into(),
                attachments: vec![
                    file(src.path(), "home.png", b"PNG-1"),
                    file(src.path(), "sheet.html", b"<p>"),
                ],
                ..Default::default()
            },
        )
        .unwrap();
        let v1 = &meta.versions[0].attachments;
        assert_eq!(
            v1.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            vec!["home.png", "sheet.html"]
        );
        assert_eq!(v1[0].mime, "image/png");
        assert_eq!(v1[0].size, 5);
        assert_eq!(v1[0].sha256.len(), 64);
        // The source file can go: ax holds a copy.
        std::fs::remove_file(src.path().join("home.png")).unwrap();
        let (a, path) = attachment(root, &meta.slug, "home.png", None).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"PNG-1");
        assert_eq!(a.name, "home.png");

        // Replacing one attachment with the same text is a new version that keeps the other.
        let meta = update(
            root,
            &meta.slug,
            Change {
                attachments: vec![file(src.path(), "home.png", b"PNG-2")],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(meta.latest, 2);
        let v2 = get(root, &meta.slug, None).unwrap();
        assert_eq!(v2.body, "# Proof");
        assert_eq!(v2.attachments.len(), 2);
        let (_, path) = attachment(root, &meta.slug, "home.png", Some(1)).unwrap();
        assert_eq!(
            std::fs::read(path).unwrap(),
            b"PNG-1",
            "v1 keeps its own bytes"
        );
        let (_, path) = attachment(root, &meta.slug, "home.png", None).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"PNG-2");

        // The same attachments again write no version.
        let same = update(
            root,
            &meta.slug,
            Change {
                attachments: vec![file(src.path(), "home.png", b"PNG-2")],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(same.latest, 2);

        // Removing one, then restoring v1, brings back the v1 set.
        let meta = update(
            root,
            &meta.slug,
            Change {
                remove_attachments: vec!["sheet.html".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(get(root, &meta.slug, None).unwrap().attachments.len(), 1);
        let meta = restore(root, &meta.slug, 1, None).unwrap();
        let restored = get(root, &meta.slug, None).unwrap();
        assert_eq!(
            restored.attachments,
            get(root, &meta.slug, Some(1)).unwrap().attachments
        );
        assert!(update(
            root,
            &meta.slug,
            Change {
                remove_attachments: vec!["nope.png".into()],
                ..Default::default()
            },
        )
        .is_err());
    }

    #[test]
    fn attachments_over_the_limit_and_bad_names_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let big = NewAttachment {
            name: Some("big.bin".into()),
            source: AttachmentSource::Bytes(vec![0; (ATTACHMENT_MAX_BYTES + 1) as usize]),
        };
        let err = create(
            dir.path(),
            NewArtifact {
                title: "Big".into(),
                body: "x".into(),
                attachments: vec![big],
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.contains("at most"), "{err}");
        assert!(
            list(dir.path()).is_empty(),
            "a refused create leaves nothing"
        );
        assert_eq!(attachment_name("../../etc/passwd").unwrap(), "passwd");
        assert_eq!(attachment_name("..").ok(), None);
        assert!(NewAttachment {
            name: None,
            source: AttachmentSource::Bytes(vec![1])
        }
        .name
        .is_none());
        let err = create(
            dir.path(),
            NewArtifact {
                title: "Nameless".into(),
                body: "x".into(),
                attachments: vec![NewAttachment {
                    name: None,
                    source: AttachmentSource::Bytes(vec![1]),
                }],
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.contains("needs a name"), "{err}");
    }

    #[test]
    fn delete_keeps_a_hand_made_assets_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let src = tempfile::tempdir().unwrap();
        let meta = create(
            root,
            NewArtifact {
                title: "Proof".into(),
                body: "x".into(),
                attachments: vec![file(src.path(), "a.png", b"A")],
                ..Default::default()
            },
        )
        .unwrap();
        update(
            root,
            &meta.slug,
            Change {
                body: "y".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let folder = artifacts_dir(root).join(&meta.slug);
        std::fs::create_dir_all(folder.join("assets")).unwrap();
        std::fs::write(folder.join("assets").join("shot.png"), b"hand").unwrap();
        let gone = delete_report(root, &meta.slug).unwrap();
        assert!(gone.deleted);
        assert_eq!(gone.kept, vec!["assets".to_string()]);
        assert!(folder.join("assets").join("shot.png").is_file());
        assert!(!folder.join("meta.json").exists());
        assert!(!folder.join("v1.md").exists() && !folder.join("v2.md").exists());
        assert!(!folder.join(BLOBS_DIR).exists());
        assert!(list(root).is_empty());
        // Without hand-made files the folder goes too.
        let meta = create(
            root,
            NewArtifact {
                title: "Plain".into(),
                body: "x".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(delete(root, &meta.slug).unwrap());
        assert!(!artifacts_dir(root).join(&meta.slug).exists());
    }
}
