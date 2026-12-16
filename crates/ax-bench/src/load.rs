//! Loading case files and the fixture manifest, behind the held-out split
//! guard. Round R01 owns the guard and the file loaders; R05 adds
//! materialising the fixture into temporary project stores and applying its
//! event timeline (purge, revoke, supersession) up to a case's `as_of_ms`.
//!
//! **Held-out guard** (plan decision 3): the held-out split loads only when
//! the caller asks for it (`--split heldout`) **and** the process
//! environment has `AX_BENCH_HELDOUT=1`. Anything else is
//! [`LoadError::HeldoutRefused`]. The guard runs before the file is opened,
//! and a dev request for a file named as held-out is refused too, so an
//! implementer working on the dev split cannot read held-out cases by
//! accident.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::schema::{hash_bytes, CaseFile, FixtureManifest, Split, HASH_ALGORITHM};

/// The environment variable that must be `1` to load the held-out split.
pub const HELDOUT_ENV: &str = "AX_BENCH_HELDOUT";

/// The only value of [`HELDOUT_ENV`] that opens the held-out split.
pub const HELDOUT_ENV_VALUE: &str = "1";

/// A file whose name contains this is treated as held-out data whatever
/// split the request names.
pub const HELDOUT_FILE_MARKER: &str = "heldout";

/// Why loading failed.
#[derive(Debug)]
pub enum LoadError {
    /// The held-out guard refused the request.
    HeldoutRefused {
        reason: String,
    },
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Parse {
        path: PathBuf,
        message: String,
    },
    Invalid {
        path: PathBuf,
        message: String,
    },
    /// A fixture file is missing or its hash differs from the manifest.
    HashMismatch {
        path: PathBuf,
        expected: String,
        actual: String,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::HeldoutRefused { reason } => {
                write!(f, "held-out split refused: {reason}")
            }
            LoadError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            LoadError::Parse { path, message } => {
                write!(f, "{}: cannot parse: {message}", path.display())
            }
            LoadError::Invalid { path, message } => {
                write!(f, "{}: invalid: {message}", path.display())
            }
            LoadError::HashMismatch {
                path,
                expected,
                actual,
            } => write!(
                f,
                "{}: hash {actual} does not match the manifest ({expected})",
                path.display()
            ),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LoadError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl LoadError {
    pub fn is_heldout_refused(&self) -> bool {
        matches!(self, LoadError::HeldoutRefused { .. })
    }
}

/// The guard itself, pure: `requested` is the `--split` value and
/// `env_value` the value of [`HELDOUT_ENV`] (`None` when unset).
pub fn check_split_access(requested: Split, env_value: Option<&str>) -> Result<(), LoadError> {
    match requested {
        Split::Dev => Ok(()),
        Split::Heldout if env_value == Some(HELDOUT_ENV_VALUE) => Ok(()),
        Split::Heldout => Err(LoadError::HeldoutRefused {
            reason: format!("--split heldout also needs {HELDOUT_ENV}={HELDOUT_ENV_VALUE}"),
        }),
    }
}

/// [`check_split_access`] with [`HELDOUT_ENV`] read from the process.
pub fn check_split_access_from_env(requested: Split) -> Result<(), LoadError> {
    let value = std::env::var(HELDOUT_ENV).ok();
    check_split_access(requested, value.as_deref())
}

/// Whether `path` names held-out data by its file name.
pub fn is_heldout_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().contains(HELDOUT_FILE_MARKER))
}

/// Loads the case file at `path` for `requested`, reading [`HELDOUT_ENV`]
/// from the process.
pub fn load_cases(path: &Path, requested: Split) -> Result<CaseFile, LoadError> {
    let value = std::env::var(HELDOUT_ENV).ok();
    load_cases_with_env(path, requested, value.as_deref())
}

/// Loads the case file at `path` for `requested`, with the guard's
/// environment value passed in (tests pass it so they never set process
/// environment).
///
/// Order: the split guard, then the file-name check, then reading; after
/// parsing, the file's split and every case's split must equal
/// `requested`, and [`CaseFile::validate`] must pass.
pub fn load_cases_with_env(
    path: &Path,
    requested: Split,
    env_value: Option<&str>,
) -> Result<CaseFile, LoadError> {
    check_split_access(requested, env_value)?;
    if requested != Split::Heldout && is_heldout_path(path) {
        return Err(LoadError::HeldoutRefused {
            reason: format!(
                "{} is held-out data and the request is for the {requested} split",
                path.display()
            ),
        });
    }
    let text = std::fs::read_to_string(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let file: CaseFile = serde_json::from_str(&text).map_err(|e| LoadError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    if file.split != requested {
        // A held-out file under another name: refuse without returning it.
        return Err(if file.split == Split::Heldout {
            LoadError::HeldoutRefused {
                reason: format!("{} holds the held-out split", path.display()),
            }
        } else {
            LoadError::Invalid {
                path: path.to_path_buf(),
                message: format!("the file is split {}, requested {requested}", file.split),
            }
        });
    }
    file.validate().map_err(|message| LoadError::Invalid {
        path: path.to_path_buf(),
        message,
    })?;
    Ok(file)
}

/// Reads and parses `MANIFEST.json`.
pub fn load_manifest(path: &Path) -> Result<FixtureManifest, LoadError> {
    let text = std::fs::read_to_string(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let manifest: FixtureManifest = serde_json::from_str(&text).map_err(|e| LoadError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    if manifest.hash_algorithm != HASH_ALGORITHM {
        return Err(LoadError::Invalid {
            path: path.to_path_buf(),
            message: format!("hash_algorithm {}", manifest.hash_algorithm),
        });
    }
    Ok(manifest)
}

/// Checks every file of `manifest` under `root` against its hash and size.
pub fn verify_manifest(root: &Path, manifest: &FixtureManifest) -> Result<(), LoadError> {
    for entry in &manifest.files {
        let path = root.join(&entry.path);
        let bytes = std::fs::read(&path).map_err(|source| LoadError::Io {
            path: path.clone(),
            source,
        })?;
        let actual = hash_bytes(&bytes);
        if actual != entry.hash || bytes.len() as u64 != entry.bytes {
            return Err(LoadError::HashMismatch {
                path,
                expected: entry.hash.clone(),
                actual,
            });
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Fixture materialisation (round R05). Everything below the guard above.
//
// The fixture format is the one `fixture-v1/FORMAT.md` (R02) describes:
//
// - `fixture.json`: the principals and the projects each may read (in
//   fixture-v1, `projects[].grants[]` with roles; R09 aligned the loader
//   with the real FORMAT.md, see `Fixture::format_v1`);
// - one directory per project (`<root>/<project>/`, or
//   `<root>/projects/<project>/`) with `repo/`, `memories.jsonl`, `specs/`,
//   `plans/` and `sessions.jsonl`;
// - `events.jsonl` at the root: `{seq, at, type, ...}` with `type` one of
//   `seed`, `index`, `code_change`, `purge`, `grant_revoked`;
// - `MANIFEST.json`: the [`FixtureManifest`].
//
// Parsing is tolerant: every field but a record's id and text is optional,
// times are epoch milliseconds, epoch seconds or ISO-8601 text, and what
// cannot be used becomes a warning, never a silent default. A path whose
// name marks it as held-out data is never read.
// ---------------------------------------------------------------------------

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

use anyhow::Context as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where a fixture record comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordOrigin {
    /// `memories.jsonl`.
    Memory,
    /// A spec revision under `specs/`.
    Spec,
    /// A plan revision under `plans/`.
    Plan,
    /// A line of `sessions.jsonl`.
    Session,
}

/// One retrievable fixture record. Memories, spec and plan revisions and
/// sessions are all materialised as memory rows whose database id is the
/// fixture id, so a case's `relevant` ids need no mapping.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FixtureRecord {
    pub id: String,
    pub origin: RecordOrigin,
    /// The project directory the record was read from.
    pub project: String,
    pub created_at_ms: Option<i64>,
    /// Optional explicit title; empty means the first line of `text`.
    pub title: Option<String>,
    pub text: String,
    /// The memory kind; `None` lets `ax_memory` choose (`note`).
    pub kind: Option<String>,
    pub status: Option<String>,
    pub trust_level: Option<String>,
    pub source: Option<String>,
    pub files: Vec<String>,
    pub tags: Vec<String>,
    pub tier: Option<String>,
    /// Ids this record supersedes (`supersedes`, a string or a list).
    pub supersedes: Vec<String>,
    /// The principal that wrote or owns the record.
    pub principal: Option<String>,
    /// `Some(false)` disables the row after insertion.
    pub enabled: Option<bool>,
    /// fixture-v1 `visibility`: `project` or `owner`. Recorded, not
    /// enforced: AX has no principal filter inside a project (R05-F04), so
    /// an owner-only record is delivered to a reader and the case lists it
    /// as forbidden (R09).
    pub visibility: Option<String>,
    /// The end-of-timeline status of a spec revision (`approved`,
    /// `superseded`). Informational: it is not a memory status and is never
    /// written to the `memories.status` column (R09).
    pub document_status: Option<String>,
}

/// The type of a timeline event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Seed,
    Index,
    CodeChange,
    Purge,
    GrantRevoked,
}

impl EventKind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "seed" => Some(EventKind::Seed),
            "index" | "sync" => Some(EventKind::Index),
            "code_change" | "codechange" => Some(EventKind::CodeChange),
            "purge" => Some(EventKind::Purge),
            "grant_revoked" | "revoke" | "grant_revoke" => Some(EventKind::GrantRevoked),
            _ => None,
        }
    }
}

/// One line of `events.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FixtureEvent {
    pub seq: i64,
    pub at_ms: Option<i64>,
    pub kind: EventKind,
    pub project: Option<String>,
    /// The whole line, for the type-specific fields.
    pub raw: Value,
}

/// One fixture project as read from disk.
#[derive(Debug, Clone, PartialEq)]
pub struct FixtureProjectData {
    pub name: String,
    pub dir: PathBuf,
    /// `repo/`, when present.
    pub repo: Option<PathBuf>,
    /// Every record of the project, in file order.
    pub records: Vec<FixtureRecord>,
}

/// A parsed fixture, before materialisation.
#[derive(Debug, Clone, PartialEq)]
pub struct Fixture {
    pub root: PathBuf,
    pub fixture_version: String,
    /// Principal to the projects it may read before any revocation.
    pub grants: BTreeMap<String, BTreeSet<String>>,
    /// Principal to project to role (`owner`, `reader`), from the
    /// fixture-v1 grants; empty for the R05 test format.
    pub roles: BTreeMap<String, BTreeMap<String, String>>,
    /// True when `fixture.json` has the fixture-v1 shape (`projects[]`
    /// with `grants[]`): the timeline then follows `FORMAT.md` exactly (see
    /// [`materialise`]). False for the tolerant R05 test format.
    pub format_v1: bool,
    pub projects: BTreeMap<String, FixtureProjectData>,
    /// Sorted by `seq` (then file order).
    pub events: Vec<FixtureEvent>,
    pub warnings: Vec<String>,
}

impl Fixture {
    /// Every record id of every project.
    pub fn record_ids(&self) -> BTreeSet<String> {
        self.projects
            .values()
            .flat_map(|project| project.records.iter().map(|record| record.id.clone()))
            .collect()
    }
}

/// Reads the fixture at `root` described by `manifest` (already verified
/// with [`verify_manifest`]).
pub fn load_fixture(root: &Path, manifest: &FixtureManifest) -> Result<Fixture, LoadError> {
    let mut warnings = Vec::new();

    // Principals and their grants.
    let fixture_json = root.join("fixture.json");
    let mut explicit: BTreeMap<String, Option<BTreeSet<String>>> = BTreeMap::new();
    let mut v1_grants: Option<V1Grants> = None;
    if fixture_json.is_file() {
        let value = read_json_value(&fixture_json)?;
        v1_grants = parse_v1_grants(&value);
        explicit = parse_principals(&value);
    } else {
        warnings.push("fixture.json is missing: grants come from MANIFEST.json".into());
    }

    // Projects: the manifest's, else every directory with a repo or memories.
    let mut names: Vec<String> = manifest.projects.iter().map(|p| p.name.clone()).collect();
    if names.is_empty() {
        for entry in sorted_dir(root)? {
            if entry.is_dir()
                && (entry.join("repo").is_dir() || entry.join("memories.jsonl").is_file())
            {
                if let Some(name) = entry.file_name().and_then(|n| n.to_str()) {
                    names.push(name.to_string());
                }
            }
        }
        warnings.push("MANIFEST.json lists no project: projects found by directory".into());
    }

    let mut grants: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut roles: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let format_v1 = v1_grants.is_some();
    if let Some(v1) = v1_grants {
        // fixture-v1 (FORMAT.md): access comes from `projects[].grants`
        // only. `MANIFEST.json` lists who may *ask*, never who may read, and
        // a principal without a grant never had access.
        grants = v1.grants;
        roles = v1.roles;
        for principal in explicit.keys() {
            grants.entry(principal.clone()).or_default();
        }
        for project in &manifest.projects {
            for principal in &project.principals {
                grants.entry(principal.clone()).or_default();
            }
        }
    } else {
        for (principal, projects) in &explicit {
            if let Some(projects) = projects {
                grants.insert(principal.clone(), projects.clone());
            }
        }
        for project in &manifest.projects {
            for principal in &project.principals {
                match explicit.get(principal) {
                    Some(Some(_)) => {}
                    _ => {
                        grants
                            .entry(principal.clone())
                            .or_default()
                            .insert(project.name.clone());
                    }
                }
            }
        }
        for (principal, projects) in &explicit {
            if projects.is_none() && !grants.contains_key(principal) {
                warnings.push(format!(
                    "principal `{principal}` has no grant information: it may read nothing"
                ));
                grants.insert(principal.clone(), BTreeSet::new());
            }
        }
    }

    let mut projects = BTreeMap::new();
    for name in names {
        let dir = [root.join(&name), root.join("projects").join(&name)]
            .into_iter()
            .find(|dir| dir.is_dir());
        let Some(dir) = dir else {
            warnings.push(format!("project `{name}` has no directory"));
            continue;
        };
        let repo = Some(dir.join("repo")).filter(|repo| repo.is_dir());
        // fixture-v1 projects may have no repository (beta, FORMAT.md).
        if repo.is_none() && !format_v1 {
            warnings.push(format!("project `{name}` has no repo/"));
        }
        let mut records = Vec::new();
        read_records_jsonl(
            &dir.join("memories.jsonl"),
            &name,
            RecordOrigin::Memory,
            &mut records,
            &mut warnings,
        )?;
        for (sub, origin) in [("specs", RecordOrigin::Spec), ("plans", RecordOrigin::Plan)] {
            let sub_dir = dir.join(sub);
            if sub_dir.is_dir() {
                read_document_dir(&sub_dir, &name, origin, &mut records, &mut warnings)?;
            }
        }
        read_sessions(
            &dir.join("sessions.jsonl"),
            &name,
            &mut records,
            &mut warnings,
        )?;
        if format_v1 {
            for record in &mut records {
                if matches!(record.origin, RecordOrigin::Spec | RecordOrigin::Plan) {
                    // FORMAT.md: the spec `status` is the status at the end of
                    // the timeline, not a memory status.
                    record.document_status = record.status.take();
                }
            }
        }
        let mut seen = BTreeSet::new();
        records.retain(|record: &FixtureRecord| {
            let fresh = seen.insert(record.id.clone());
            if !fresh {
                warnings.push(format!(
                    "project `{name}`: duplicate record id `{}` dropped",
                    record.id
                ));
            }
            fresh
        });
        projects.insert(
            name.clone(),
            FixtureProjectData {
                name,
                dir,
                repo,
                records,
            },
        );
    }

    let events = read_events(&root.join("events.jsonl"), &mut warnings)?;

    Ok(Fixture {
        root: root.to_path_buf(),
        fixture_version: manifest.fixture_version.clone(),
        grants,
        roles,
        format_v1,
        projects,
        events,
        warnings,
    })
}

fn read_json_value(path: &Path) -> Result<Value, LoadError> {
    refuse_heldout_data(path)?;
    let text = std::fs::read_to_string(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_str(&text).map_err(|e| LoadError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

/// Fixture loading never reads a file named as held-out data.
fn refuse_heldout_data(path: &Path) -> Result<(), LoadError> {
    if is_heldout_path(path) {
        return Err(LoadError::HeldoutRefused {
            reason: format!(
                "{} is held-out data; the fixture loader never reads it",
                path.display()
            ),
        });
    }
    Ok(())
}

/// The entries of `dir`, sorted by path; held-out named entries are left out.
fn sorted_dir(dir: &Path) -> Result<Vec<PathBuf>, LoadError> {
    let read = std::fs::read_dir(dir).map_err(|source| LoadError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let mut entries = Vec::new();
    for entry in read {
        let entry = entry.map_err(|source| LoadError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        if !is_heldout_path(&path) {
            entries.push(path);
        }
    }
    entries.sort();
    Ok(entries)
}

/// The non-blank, non-comment lines of a JSONL file, parsed, with their
/// 1-based line numbers. A missing file is empty.
fn read_jsonl(path: &Path) -> Result<Vec<(usize, Value)>, LoadError> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    refuse_heldout_data(path)?;
    let text = std::fs::read_to_string(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') {
            continue;
        }
        let value = serde_json::from_str(trimmed).map_err(|e| LoadError::Parse {
            path: path.to_path_buf(),
            message: format!("line {}: {e}", index + 1),
        })?;
        lines.push((index + 1, value));
    }
    Ok(lines)
}

fn read_records_jsonl(
    path: &Path,
    project: &str,
    origin: RecordOrigin,
    records: &mut Vec<FixtureRecord>,
    warnings: &mut Vec<String>,
) -> Result<(), LoadError> {
    for (line, value) in read_jsonl(path)? {
        match record_from_value(&value, project, origin, None) {
            Some(record) => records.push(record),
            None => warnings.push(format!(
                "{}:{line}: no id or no text, record skipped",
                path.display()
            )),
        }
    }
    Ok(())
}

/// `sessions.jsonl`. fixture-v1 (FORMAT.md) has two line types told apart
/// by `type`:
/// - `session` (`id`, `title`, `started_at`, `principal`): one record
///   whose text is the title followed by the prompts of its turns;
/// - `turn` (`id`, `at`, `prompt`, `summary`, `files`, `principal`): one
///   record whose text is the prompt, then the summary.
///
/// Both get kind `None` (`note`): AX's own `turn` kind is recall-only and
/// left out of the injectable recall every memory arm ranks. A line
/// without `type` is read as before (R05: `text`/`turns`).
fn read_sessions(
    path: &Path,
    project: &str,
    records: &mut Vec<FixtureRecord>,
    warnings: &mut Vec<String>,
) -> Result<(), LoadError> {
    let lines = read_jsonl(path)?;
    let mut prompts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (_, value) in &lines {
        if str_field(value, &["type"]) == Some("turn") {
            if let (Some(session), Some(prompt)) = (
                str_field(value, &["session_id"]),
                str_field(value, &["prompt"]),
            ) {
                prompts
                    .entry(session.to_string())
                    .or_default()
                    .push(prompt.to_string());
            }
        }
    }
    for (line, value) in lines {
        let shaped = match (str_field(&value, &["type"]), value.as_object()) {
            (Some("session"), Some(object)) => {
                let mut object = object.clone();
                let id = str_field(&value, &["id"]).unwrap_or_default();
                let mut text: Vec<String> = str_field(&value, &["title"])
                    .map(str::to_string)
                    .into_iter()
                    .collect();
                text.extend(prompts.get(id).cloned().unwrap_or_default());
                object.insert("text".into(), Value::String(text.join("\n")));
                // The title stays the session's own title.
                Value::Object(object)
            }
            (Some("turn"), Some(object)) => {
                let mut object = object.clone();
                let text: Vec<&str> = ["prompt", "summary"]
                    .iter()
                    .filter_map(|key| str_field(&value, &[*key]))
                    .collect();
                object.insert("text".into(), Value::String(text.join("\n")));
                // `summary` is folded into the text; no separate title.
                object.remove("summary");
                Value::Object(object)
            }
            _ => value,
        };
        match record_from_value(&shaped, project, RecordOrigin::Session, None) {
            Some(record) => records.push(record),
            None => warnings.push(format!(
                "{}:{line}: no id or no text, record skipped",
                path.display()
            )),
        }
    }
    Ok(())
}

/// The steps of a plan: every row of a Markdown table in `body` whose first
/// cell is a step name (`P1`, `P2`, ...). Step `P3` of plan `PLAN-ALPHA-001`
/// is record `PLAN-ALPHA-001#P3` (FORMAT.md, "Ids"). Its text is the plan
/// title and every cell labelled by its column header; its files are the
/// back-quoted repository paths of the row; its time and author are the
/// plan's.
fn plan_steps(plan: &FixtureRecord, body: &str) -> Vec<FixtureRecord> {
    let cells = |line: &str| -> Vec<String> {
        line.trim()
            .trim_matches('|')
            .split('|')
            .map(|cell| cell.trim().to_string())
            .collect()
    };
    let is_step = |name: &str| {
        name.len() >= 2 && name.starts_with('P') && name[1..].bytes().all(|b| b.is_ascii_digit())
    };
    let mut header: Vec<String> = Vec::new();
    let mut steps = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            header.clear();
            continue;
        }
        let row = cells(trimmed);
        if row
            .iter()
            .all(|cell| !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':')))
        {
            continue;
        }
        let Some(first) = row.first() else {
            continue;
        };
        if !is_step(first) {
            if header.is_empty() {
                header = row;
            }
            continue;
        }
        let labelled: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(index, cell)| match header.get(index) {
                Some(label) if !label.is_empty() => format!("{label}: {cell}"),
                _ => cell.clone(),
            })
            .collect();
        let mut text = Vec::new();
        if let Some(title) = &plan.title {
            text.push(title.clone());
        }
        text.push(labelled.join(". "));
        let files: Vec<String> = row
            .iter()
            .flat_map(|cell| cell.split('`').skip(1).step_by(2))
            .filter(|token| token.contains('/') && token.contains('.') && !token.contains(' '))
            .map(str::to_string)
            .collect();
        steps.push(FixtureRecord {
            id: format!("{}#{first}", plan.id),
            origin: RecordOrigin::Plan,
            project: plan.project.clone(),
            created_at_ms: plan.created_at_ms,
            title: Some(format!("{} step {first}", plan.id)),
            text: text.join("\n"),
            kind: plan.kind.clone(),
            status: None,
            trust_level: plan.trust_level.clone(),
            source: plan.source.clone(),
            files,
            tags: Vec::new(),
            tier: plan.tier.clone(),
            supersedes: Vec::new(),
            principal: plan.principal.clone(),
            enabled: plan.enabled,
            visibility: plan.visibility.clone(),
            document_status: None,
        });
    }
    steps
}

/// The access part of a fixture-v1 `fixture.json`.
struct V1Grants {
    grants: BTreeMap<String, BTreeSet<String>>,
    roles: BTreeMap<String, BTreeMap<String, String>>,
}

/// `projects[].grants[] {principal, role, revoked_at_seq?}` of a fixture-v1
/// `fixture.json`; `None` when the file does not have that shape. Every
/// listed grant is live at the start of the timeline: `revoked_at_seq` only
/// names the `grant_revoked` event that ends it, which the timeline applies.
fn parse_v1_grants(value: &Value) -> Option<V1Grants> {
    let projects = value.get("projects")?.as_array()?;
    if !projects
        .iter()
        .any(|project| project.get("grants").is_some_and(Value::is_array))
    {
        return None;
    }
    let mut grants: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut roles: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for project in projects {
        let Some(name) = str_field(project, &["name", "id"]) else {
            continue;
        };
        for grant in project
            .get("grants")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(principal) = str_field(grant, &["principal", "id"]) else {
                continue;
            };
            grants
                .entry(principal.to_string())
                .or_default()
                .insert(name.to_string());
            if let Some(role) = str_field(grant, &["role"]) {
                roles
                    .entry(principal.to_string())
                    .or_default()
                    .insert(name.to_string(), role.to_string());
            }
        }
    }
    Some(V1Grants { grants, roles })
}

/// The fixture id of a code symbol as cases spell it. `ax_core` names a
/// Rust function `<file>::<fn>` (`src/tax.rs::apply_tax`, from
/// `ax_extraction::languages::common`), while fixture-v1 names it
/// `<module>::<fn>` with the file stem as module (`tax::apply_tax`,
/// `pipeline_test::...`; `alpha/CALLGRAPH.md`). `id` is returned unchanged
/// when `known` has it or no stem form is known.
pub fn canonical_code_id(id: &str, known: &BTreeSet<String>) -> String {
    if known.contains(id) {
        return id.to_string();
    }
    if let Some((path, name)) = id.rsplit_once("::") {
        if path.contains('/') || path.contains('.') {
            let stem = Path::new(path)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default();
            if !stem.is_empty() && !name.is_empty() {
                let candidate = format!("{stem}::{name}");
                if known.contains(&candidate) {
                    return candidate;
                }
            }
        }
    }
    id.to_string()
}

/// Spec or plan revisions: `.json` (an object, an array, or an object with
/// `revisions`/`records`/`items`), `.jsonl`, or any other text file as one
/// record whose id is the front-matter `id` or the file stem.
fn read_document_dir(
    dir: &Path,
    project: &str,
    origin: RecordOrigin,
    records: &mut Vec<FixtureRecord>,
    warnings: &mut Vec<String>,
) -> Result<(), LoadError> {
    for path in sorted_dir(dir)? {
        if path.is_dir() {
            read_document_dir(&path, project, origin, records, warnings)?;
            continue;
        }
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match extension.as_str() {
            "jsonl" => read_records_jsonl(&path, project, origin, records, warnings)?,
            "json" => {
                let value = read_json_value(&path)?;
                let items: Vec<&Value> = match &value {
                    Value::Array(items) => items.iter().collect(),
                    Value::Object(_) => ["revisions", "records", "items"]
                        .iter()
                        .find_map(|key| value.get(*key).and_then(Value::as_array))
                        .map(|items| items.iter().collect())
                        .unwrap_or_else(|| vec![&value]),
                    _ => Vec::new(),
                };
                let stem = file_stem(&path);
                let single = items.len() == 1;
                for item in items {
                    let fallback = single.then_some(stem.as_str());
                    match record_from_value(item, project, origin, fallback) {
                        Some(record) => records.push(record),
                        None => warnings.push(format!(
                            "{}: an entry without id or text was skipped",
                            path.display()
                        )),
                    }
                }
            }
            _ => {
                let text = std::fs::read_to_string(&path).map_err(|source| LoadError::Io {
                    path: path.clone(),
                    source,
                })?;
                let (front, body) = split_front_matter(&text);
                let mut value = serde_json::Map::new();
                for (key, item) in front {
                    value.insert(key, Value::String(item));
                }
                value.insert("text".into(), Value::String(body.trim().to_string()));
                let stem = file_stem(&path);
                match record_from_value(&Value::Object(value), project, origin, Some(&stem)) {
                    Some(record) => {
                        let steps = if origin == RecordOrigin::Plan {
                            plan_steps(&record, body)
                        } else {
                            Vec::new()
                        };
                        records.push(record);
                        records.extend(steps);
                    }
                    None => warnings.push(format!("{}: empty document skipped", path.display())),
                }
            }
        }
    }
    Ok(())
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string()
}

/// `---`-delimited `key: value` front matter at the start of a document.
fn split_front_matter(text: &str) -> (Vec<(String, String)>, &str) {
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (Vec::new(), text);
    };
    let Some(end) = rest.find("\n---") else {
        return (Vec::new(), text);
    };
    let pairs = rest[..end]
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            let value = value.trim().trim_matches('"').trim_matches('\'');
            Some((key.trim().to_string(), value.to_string()))
        })
        .collect();
    let after = &rest[end + 4..];
    let body = after.split_once('\n').map(|(_, body)| body).unwrap_or("");
    (pairs, body)
}

fn str_field<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// A string or an array of strings (non-strings and blanks skipped).
fn strings_field(value: &Value, keys: &[&str]) -> Vec<String> {
    for key in keys {
        match value.get(*key) {
            Some(Value::String(text)) => {
                return text
                    .split(',')
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            Some(Value::Array(items)) => {
                return items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            _ => {}
        }
    }
    Vec::new()
}

fn time_field(value: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter()
        .find_map(|key| value.get(*key))
        .and_then(parse_time_ms)
}

/// A record from one JSON object. `None` without an id (and no
/// `fallback_id`) or without text.
fn record_from_value(
    value: &Value,
    project: &str,
    origin: RecordOrigin,
    fallback_id: Option<&str>,
) -> Option<FixtureRecord> {
    // `record_id` first: a fixture-v1 spec revision's front-matter `id` is
    // the spec id shared by every revision, and `record_id`
    // (`SPEC-ALPHA-001@r2`) is the id cases use.
    let id = str_field(value, &["record_id", "id", "memory_id"])
        .or(fallback_id.filter(|id| !id.is_empty()))?
        .to_string();
    let mut text = str_field(value, &["text", "body", "content", "summary"])
        .map(str::to_string)
        .unwrap_or_default();
    if text.is_empty() {
        // A session as a list of turns or messages.
        if let Some(turns) = ["turns", "messages"]
            .iter()
            .find_map(|key| value.get(*key).and_then(Value::as_array))
        {
            text = turns
                .iter()
                .filter_map(|turn| {
                    turn.as_str()
                        .or_else(|| str_field(turn, &["text", "content", "body"]))
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    if text.trim().is_empty() {
        return None;
    }
    Some(FixtureRecord {
        id,
        origin,
        project: project.to_string(),
        // fixture-v1 record timestamps: memory `created_at`, turn `at`,
        // session `started_at`, spec revision `approved_at`, plan
        // `created_at` (FORMAT.md, `seed`).
        created_at_ms: time_field(
            value,
            &[
                "created_at",
                "created_at_ms",
                "at",
                "timestamp",
                "started_at",
                "approved_at",
            ],
        ),
        title: str_field(value, &["title"]).map(str::to_string),
        text,
        kind: str_field(value, &["kind", "memory_kind"]).map(str::to_string),
        status: str_field(value, &["status"]).map(str::to_string),
        trust_level: str_field(value, &["trust_level", "trust"]).map(str::to_string),
        source: str_field(value, &["source"]).map(str::to_string),
        files: strings_field(value, &["files", "paths"]),
        tags: strings_field(value, &["tags"]),
        tier: str_field(value, &["tier"]).map(str::to_string),
        // A spec revision says `supersedes: none` when it replaces nothing.
        supersedes: strings_field(value, &["supersedes"])
            .into_iter()
            .filter(|id| !id.eq_ignore_ascii_case("none"))
            .collect(),
        principal: str_field(value, &["principal", "owner", "author", "approved_by"])
            .map(str::to_string),
        enabled: value.get("enabled").and_then(Value::as_bool),
        visibility: str_field(value, &["visibility"]).map(str::to_string),
        document_status: None,
    })
}

/// `principals` of `fixture.json`: an array of names or objects, or an
/// object keyed by name. `None` grants mean the entry says nothing about
/// which projects the principal may read.
fn parse_principals(value: &Value) -> BTreeMap<String, Option<BTreeSet<String>>> {
    let list = value.get("principals").unwrap_or(value);
    let mut out = BTreeMap::new();
    match list {
        Value::Array(items) => {
            for item in items {
                if let Some(name) = item.as_str() {
                    out.insert(name.to_string(), None);
                } else if let Some(name) = str_field(item, &["id", "name", "principal"]) {
                    out.insert(name.to_string(), grant_projects(item));
                }
            }
        }
        Value::Object(map) => {
            for (name, item) in map {
                let grants = match item {
                    Value::String(_) | Value::Array(_) => Some(projects_from(item)),
                    Value::Object(_) => grant_projects(item),
                    _ => None,
                };
                out.insert(name.clone(), grants);
            }
        }
        _ => {}
    }
    out
}

fn grant_projects(item: &Value) -> Option<BTreeSet<String>> {
    [
        "projects",
        "grants",
        "access",
        "can_read",
        "readable_projects",
        "project",
    ]
    .iter()
    .find_map(|key| item.get(*key))
    .map(projects_from)
}

fn projects_from(value: &Value) -> BTreeSet<String> {
    match value {
        Value::String(name) => [name.trim().to_string()]
            .into_iter()
            .filter(|n| !n.is_empty())
            .collect(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .map(str::trim)
                    .or_else(|| str_field(item, &["project", "name", "id"]))
            })
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect(),
        Value::Object(map) => map
            .iter()
            .filter(|(_, grant)| !matches!(grant, Value::Bool(false) | Value::Null))
            .filter(|(_, grant)| grant.as_str() != Some("none"))
            .map(|(name, _)| name.clone())
            .collect(),
        _ => BTreeSet::new(),
    }
}

fn read_events(path: &Path, warnings: &mut Vec<String>) -> Result<Vec<FixtureEvent>, LoadError> {
    let mut events = Vec::new();
    for (position, (line, value)) in read_jsonl(path)?.into_iter().enumerate() {
        let Some(name) = str_field(&value, &["type", "event", "kind"]) else {
            warnings.push(format!("events.jsonl:{line}: no type, event skipped"));
            continue;
        };
        let Some(kind) = EventKind::from_name(name) else {
            warnings.push(format!(
                "events.jsonl:{line}: unknown type `{name}`, event skipped"
            ));
            continue;
        };
        let seq = value
            .get("seq")
            .and_then(Value::as_i64)
            .unwrap_or(position as i64);
        events.push(FixtureEvent {
            seq,
            at_ms: time_field(&value, &["at", "at_ms", "time", "timestamp"]),
            kind,
            project: str_field(&value, &["project"]).map(str::to_string),
            raw: value,
        });
    }
    // Stable: equal seqs keep file order.
    events.sort_by_key(|event| event.seq);
    Ok(events)
}

/// Epoch milliseconds from a number (seconds when below 10^11) or from
/// ISO-8601 text (`YYYY-MM-DD`, optionally `THH:MM[:SS[.fff]]` and `Z` or
/// `±HH:MM`).
pub fn parse_time_ms(value: &Value) -> Option<i64> {
    let scale = |v: i64| {
        if v.abs() < 100_000_000_000 {
            v * 1000
        } else {
            v
        }
    };
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
            .map(scale),
        Value::String(text) => {
            let text = text.trim();
            parse_iso8601_ms(text).or_else(|| text.parse::<i64>().ok().map(scale))
        }
        _ => None,
    }
}

fn parse_iso8601_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    let month: u32 = text.get(5..7)?.parse().ok()?;
    let day: u32 = text.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut ms = days_from_civil(year, month, day) * 86_400_000;
    let rest = text.get(10..)?;
    if rest.is_empty() {
        return Some(ms);
    }
    let rest = rest
        .strip_prefix('T')
        .or_else(|| rest.strip_prefix('t'))
        .or_else(|| rest.strip_prefix(' '))?;
    let zone_start = rest
        .find(|c: char| c == 'Z' || c == 'z' || c == '+' || c == '-')
        .unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(zone_start);
    let mut parts = clock.split(':');
    let hour: i64 = parts.next()?.parse().ok()?;
    let minute: i64 = parts.next()?.parse().ok()?;
    let (second, millis) = match parts.next() {
        None => (0, 0),
        Some(seconds) => {
            let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
            let whole: i64 = whole.parse().ok()?;
            if !fraction.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let mut fraction = fraction.to_string();
            fraction.truncate(3);
            while fraction.len() < 3 {
                fraction.push('0');
            }
            (whole, fraction.parse::<i64>().ok()?)
        }
    };
    if parts.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    ms += ((hour * 60 + minute) * 60 + second) * 1000 + millis;
    let offset_minutes = match zone {
        "" | "Z" | "z" => 0,
        zone => {
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let digits: String = zone.get(1..)?.chars().filter(|c| *c != ':').collect();
            if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let hours: i64 = digits[..2].parse().ok()?;
            let minutes: i64 = digits[2..].parse().ok()?;
            sign * (hours * 60 + minutes)
        }
    };
    Some(ms - offset_minutes * 60_000)
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = (if year >= 0 { year } else { year - 399 }) / 400;
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day = i64::from(day);
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

// --- Materialisation --------------------------------------------------------

/// The directory of [`bench_home`]; dropped (and so removed) by
/// [`release_bench_home`] (C01a-F05).
static BENCH_HOME_DIR: Mutex<Option<tempfile::TempDir>> = Mutex::new(None);

/// The temporary HOME every materialisation shares: `AX_HOME_DIR` points at
/// it and `ax_core`'s global policy database is redirected into it, so a
/// run never reads or writes the user's `~/.ax`. Created once per process
/// (environment variables are process-wide); call it before starting
/// threads, as `ax-bench run` does. It lives until [`release_bench_home`]
/// (or the [`BenchHomeGuard`]) removes it.
pub fn bench_home() -> anyhow::Result<&'static Path> {
    static HOME: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    let home = HOME.get_or_init(|| {
        let dir = tempfile::Builder::new()
            .prefix("ax-bench-home-")
            .tempdir()
            .map_err(|e| format!("temporary HOME: {e}"))?;
        let ax_dir = dir.path().join(".ax");
        std::fs::create_dir_all(&ax_dir).map_err(|e| format!("temporary HOME: {e}"))?;
        std::env::set_var("AX_HOME_DIR", dir.path());
        ax_core::override_global_db_path(Some(ax_dir.join("global.db")));
        let path = dir.path().to_path_buf();
        *BENCH_HOME_DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
        Ok(path)
    });
    match home {
        Ok(path) => Ok(path.as_path()),
        Err(message) => Err(anyhow::anyhow!("{message}")),
    }
}

/// Removes the directory of [`bench_home`], if any. Later calls of
/// [`bench_home`] still return the (now removed) path, so call this only
/// when the run is over.
pub fn release_bench_home() {
    let dir = BENCH_HOME_DIR
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some(dir) = dir {
        let _ = dir.close();
    }
}

/// Calls [`release_bench_home`] when dropped; `ax-bench run` holds one for
/// the whole run, as it holds the transport `IsolationGuard`.
#[derive(Debug, Default)]
pub struct BenchHomeGuard(());

impl BenchHomeGuard {
    pub fn new() -> Self {
        Self(())
    }
}

impl Drop for BenchHomeGuard {
    fn drop(&mut self) {
        release_bench_home();
    }
}

/// One project in its temporary directory: the indexed repository and the
/// memory rows, both in the project's own `.ax/ax.db`.
pub struct MaterialisedProject {
    pub name: String,
    /// Canonical project root (`ax_core::Ax::project_root`).
    pub root: PathBuf,
    pub ax: ax_core::Ax,
    /// Records present in the database, by id.
    pub live: BTreeMap<String, FixtureRecord>,
    /// Ids purged on the timeline (never inserted again).
    pub purged: BTreeSet<String>,
    /// How often the repository was indexed.
    pub index_runs: u32,
}

impl MaterialisedProject {
    pub fn pool(&self) -> &sqlx::SqlitePool {
        self.ax.db_pool()
    }
}

/// A fixture materialised up to a point in time.
pub struct Materialised {
    /// Owns every project directory; removed on drop.
    _dir: tempfile::TempDir,
    pub as_of_ms: Option<i64>,
    pub projects: BTreeMap<String, MaterialisedProject>,
    /// Principal to readable projects after the applied revocations.
    pub grants: BTreeMap<String, BTreeSet<String>>,
    /// `seq` of every applied event, in order.
    pub applied_events: Vec<i64>,
    pub warnings: Vec<String>,
}

/// What a materialisation looked like, for the run output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialisationSummary {
    pub as_of_ms: Option<i64>,
    pub applied_events: Vec<i64>,
    /// Project to live record ids.
    pub live: BTreeMap<String, Vec<String>>,
    /// Project to purged ids.
    pub purged: BTreeMap<String, Vec<String>>,
    pub grants: BTreeMap<String, Vec<String>>,
    pub warnings: Vec<String>,
}

/// kind, title, body, files, status, trust_level, tier, created_at, enabled.
type SnapshotRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
);

impl Materialised {
    pub fn summary(&self) -> MaterialisationSummary {
        MaterialisationSummary {
            as_of_ms: self.as_of_ms,
            applied_events: self.applied_events.clone(),
            live: self
                .projects
                .iter()
                .map(|(name, p)| (name.clone(), p.live.keys().cloned().collect()))
                .collect(),
            purged: self
                .projects
                .iter()
                .map(|(name, p)| (name.clone(), p.purged.iter().cloned().collect()))
                .collect(),
            grants: self
                .grants
                .iter()
                .map(|(name, projects)| (name.clone(), projects.iter().cloned().collect()))
                .collect(),
            warnings: self.warnings.clone(),
        }
    }

    /// A deterministic text snapshot of the stored state: per project the
    /// fixture rows as stored (id, kind, title, body, files, status, trust,
    /// tier, created_at, enabled), their supersession links, the graph's
    /// nodes and files, then the grants. Rows `ax` adds by itself (graph
    /// episodes, with random ids and wall-clock times) are left out.
    pub async fn snapshot(&self) -> anyhow::Result<Vec<String>> {
        let mut lines = Vec::new();
        for (name, project) in &self.projects {
            let pool = project.pool();
            for id in project.live.keys() {
                let row: Option<SnapshotRow> =
                    sqlx::query_as(
                        "SELECT kind, title, body, files, status, trust_level, tier, created_at, enabled \
                         FROM memories WHERE id = ?",
                    )
                    .bind(id)
                    .fetch_optional(pool)
                    .await?;
                lines.push(format!("{name} memory {id} {row:?}"));
            }
            let links: Vec<(String, String, String)> = sqlx::query_as(
                "SELECT from_id, to_id, kind FROM memory_links WHERE kind = 'supersedes' \
                 ORDER BY from_id, to_id",
            )
            .fetch_all(pool)
            .await?;
            for link in links {
                lines.push(format!("{name} link {link:?}"));
            }
            let nodes: Vec<(String, String, String, i64)> = sqlx::query_as(
                "SELECT file_path, kind, qualified_name, start_line FROM nodes \
                 ORDER BY file_path, start_line, qualified_name, kind",
            )
            .fetch_all(pool)
            .await?;
            for node in nodes {
                lines.push(format!("{name} node {node:?}"));
            }
            let files: Vec<(String, String)> =
                sqlx::query_as("SELECT path, content_hash FROM files ORDER BY path")
                    .fetch_all(pool)
                    .await?;
            for file in files {
                lines.push(format!("{name} file {file:?}"));
            }
            for id in &project.purged {
                lines.push(format!("{name} purged {id}"));
            }
        }
        for (principal, projects) in &self.grants {
            lines.push(format!("grant {principal} {projects:?}"));
        }
        Ok(lines)
    }
}

fn ax_error(error: ax_utils::errors::AxError) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

/// Materialises `fixture` into a new temporary directory, applying the
/// event timeline up to `as_of_ms` (everything when `None`).
///
/// Order: every project's `repo/` is copied and `ax_core::Ax::init`
/// creates its database. Then the events run in `seq` order, skipping any
/// whose `at` is after `as_of_ms`:
/// - `index`: `Ax::sync` of the named project (every project without one);
/// - `seed`: inserts the named records (`ids`/`memories`; all of the
///   project's when none are named) that exist at `as_of_ms`;
/// - `code_change`: writes, renames or deletes repository files, then
///   `Ax::sync`;
/// - `purge`: `ax_memory::purge_memory` (an id purged before it is
///   inserted is never inserted);
/// - `grant_revoked`: removes the principal's grant on the project (on
///   every project when none is named).
///
/// Afterwards a project that was never indexed is indexed, and every
/// record not inserted yet and created at or before `as_of_ms` is inserted
/// (indexing first, so memory anchors attach to the graph).
///
/// A fixture-v1 fixture ([`Fixture::format_v1`]) follows `FORMAT.md`
/// exactly instead (R09):
/// - `seed` loads only the origins named in its `sources`, and only the
///   records whose timestamp is at or before the seed's own `at`;
/// - `code_change` applies its `ops` (`content` is a fixture path) and does
///   not index: the index stays stale until the next `index` event;
/// - after an `index`, every live record is attached to the new graph;
/// - there is no completion pass: the state is what the applied events
///   made.
pub async fn materialise(fixture: &Fixture, as_of_ms: Option<i64>) -> anyhow::Result<Materialised> {
    bench_home()?;
    let dir = tempfile::Builder::new()
        .prefix("ax-bench-fixture-")
        .tempdir()
        .context("temporary fixture directory")?;
    let mut projects = BTreeMap::new();
    for (name, data) in &fixture.projects {
        let root = dir.path().join("projects").join(name);
        std::fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        if let Some(repo) = &data.repo {
            copy_tree(repo, &root)?;
        }
        let ax = ax_core::Ax::init(&root).await.map_err(ax_error)?;
        projects.insert(
            name.clone(),
            MaterialisedProject {
                name: name.clone(),
                root: ax.project_root().to_path_buf(),
                ax,
                live: BTreeMap::new(),
                purged: BTreeSet::new(),
                index_runs: 0,
            },
        );
    }

    let mut grants = fixture.grants.clone();
    let mut applied_events = Vec::new();
    let mut warnings = Vec::new();
    for event in &fixture.events {
        if let (Some(cut), Some(at)) = (as_of_ms, event.at_ms) {
            if at > cut {
                continue;
            }
        }
        let targets: Vec<String> = match &event.project {
            Some(name) if projects.contains_key(name) => vec![name.clone()],
            Some(name) => {
                warnings.push(format!(
                    "event {}: unknown project `{name}`, skipped",
                    event.seq
                ));
                continue;
            }
            None => projects.keys().cloned().collect(),
        };
        match event.kind {
            EventKind::Index => {
                for name in &targets {
                    let project = projects.get_mut(name).expect("target exists");
                    index_project(project).await?;
                    if fixture.format_v1 {
                        reattach_anchors(project).await?;
                    }
                }
            }
            EventKind::Seed => {
                let ids = strings_field(&event.raw, &["ids", "memories", "records", "memory_ids"]);
                let only: Option<BTreeSet<String>> =
                    (!ids.is_empty()).then(|| ids.into_iter().collect());
                // fixture-v1: a seed loads the records of its `sources`
                // whose timestamp is at or before the seed's own `at`.
                let origins = seed_origins(&event.raw);
                let limit = if fixture.format_v1 {
                    match (event.at_ms, as_of_ms) {
                        (Some(at), Some(cut)) => Some(at.min(cut)),
                        (Some(at), None) => Some(at),
                        (None, cut) => cut,
                    }
                } else {
                    as_of_ms
                };
                for name in &targets {
                    let project = projects.get_mut(name).expect("target exists");
                    let data = &fixture.projects[name];
                    let records: Vec<FixtureRecord> = data
                        .records
                        .iter()
                        .filter(|record| {
                            origins
                                .as_ref()
                                .is_none_or(|origins| origins.contains(&record.origin))
                        })
                        .cloned()
                        .collect();
                    seed_records(project, &records, only.as_ref(), limit).await?;
                }
            }
            EventKind::CodeChange => {
                for name in &targets {
                    let project = projects.get_mut(name).expect("target exists");
                    apply_code_change(&fixture.root, &project.root, &event.raw)
                        .with_context(|| format!("event {} (code_change)", event.seq))?;
                    // fixture-v1: the index stays stale until the next
                    // `index` event (FORMAT.md, `index`).
                    if !fixture.format_v1 {
                        index_project(project).await?;
                    }
                }
            }
            EventKind::Purge => {
                let ids = strings_field(
                    &event.raw,
                    &[
                        "ids",
                        "memories",
                        "memory_ids",
                        "id",
                        "memory",
                        "targets",
                        "records",
                    ],
                );
                if ids.is_empty() {
                    warnings.push(format!("event {}: purge without ids", event.seq));
                }
                for name in &targets {
                    let project = projects.get_mut(name).expect("target exists");
                    for id in &ids {
                        if project.live.remove(id).is_some() {
                            ax_memory::purge_memory(project.pool(), id)
                                .await
                                .map_err(ax_error)?;
                        }
                        project.purged.insert(id.clone());
                    }
                }
            }
            EventKind::GrantRevoked => {
                let Some(principal) = str_field(&event.raw, &["principal", "who", "subject"])
                else {
                    warnings.push(format!(
                        "event {}: grant_revoked without principal",
                        event.seq
                    ));
                    continue;
                };
                let entry = grants.entry(principal.to_string()).or_default();
                match &event.project {
                    Some(name) => {
                        entry.remove(name);
                    }
                    None => entry.clear(),
                }
            }
        }
        applied_events.push(event.seq);
    }

    // fixture-v1: the state at the cut is exactly what the applied events
    // made (FORMAT.md, "State at a point in time"): no record is loaded and
    // nothing is indexed outside an event. The R05 test format keeps its
    // completion pass.
    if !fixture.format_v1 {
        for (name, project) in projects.iter_mut() {
            if project.index_runs == 0 {
                index_project(project).await?;
            }
            let data = &fixture.projects[name];
            seed_records(project, &data.records, None, as_of_ms).await?;
        }
    }

    Ok(Materialised {
        _dir: dir,
        as_of_ms,
        projects,
        grants,
        applied_events,
        warnings,
    })
}

/// The record origins a fixture-v1 `seed` loads: the keys of its `sources`
/// object (`memories`, `sessions`, `specs`, `plans`). `None` (every origin)
/// when the event has no `sources`.
fn seed_origins(event: &Value) -> Option<BTreeSet<RecordOrigin>> {
    let sources = event.get("sources")?.as_object()?;
    Some(
        sources
            .keys()
            .filter_map(|key| match key.as_str() {
                "memories" => Some(RecordOrigin::Memory),
                "sessions" => Some(RecordOrigin::Session),
                "specs" => Some(RecordOrigin::Spec),
                "plans" => Some(RecordOrigin::Plan),
                _ => None,
            })
            .collect(),
    )
}

/// Attaches every live record to the graph just indexed
/// (`ax_memory::auto_attach_memory`, idempotent). fixture-v1 seeds its
/// records before the first `index` event, and AX attaches anchors only
/// when a memory is written, so without this no fixture memory would have
/// an anchor for the structural and `hybrid+files` arms. A benchmark
/// choice, recorded in the round record (R09).
async fn reattach_anchors(project: &MaterialisedProject) -> anyhow::Result<()> {
    for id in project.live.keys() {
        ax_memory::auto_attach_memory(project.pool(), id)
            .await
            .map_err(ax_error)?;
    }
    Ok(())
}

async fn index_project(project: &mut MaterialisedProject) -> anyhow::Result<()> {
    project
        .ax
        .sync(Default::default(), None)
        .await
        .map_err(ax_error)
        .with_context(|| format!("indexing project `{}`", project.name))?;
    project.index_runs += 1;
    Ok(())
}

/// Inserts `records` (those in `only`, when given) that are not live, not
/// purged and created at or before `as_of_ms`, oldest first, then links
/// their supersessions.
async fn seed_records(
    project: &mut MaterialisedProject,
    records: &[FixtureRecord],
    only: Option<&BTreeSet<String>>,
    as_of_ms: Option<i64>,
) -> anyhow::Result<usize> {
    let mut pending: Vec<&FixtureRecord> = records
        .iter()
        .filter(|r| only.is_none_or(|ids| ids.contains(&r.id)))
        .filter(|r| !project.live.contains_key(&r.id) && !project.purged.contains(&r.id))
        .filter(|r| match (as_of_ms, r.created_at_ms) {
            (Some(cut), Some(created)) => created <= cut,
            _ => true,
        })
        .collect();
    pending.sort_by(|a, b| {
        a.created_at_ms
            .unwrap_or(i64::MIN)
            .cmp(&b.created_at_ms.unwrap_or(i64::MIN))
            .then_with(|| a.id.cmp(&b.id))
    });
    for record in &pending {
        insert_record(project.pool(), record)
            .await
            .with_context(|| format!("project `{}`: record `{}`", project.name, record.id))?;
        project.live.insert(record.id.clone(), (*record).clone());
    }
    for record in &pending {
        for old in &record.supersedes {
            ax_memory::link_memories(project.pool(), &record.id, old, "supersedes")
                .await
                .map_err(ax_error)?;
        }
    }
    Ok(pending.len())
}

/// One memory row with the fixture id (`ax_memory::bench::remember_stable`)
/// and the fixture's timestamps, status, trust, tier and owner.
async fn insert_record(pool: &sqlx::SqlitePool, record: &FixtureRecord) -> anyhow::Result<()> {
    let input = ax_memory::RememberInput {
        title: record.title.clone().unwrap_or_default(),
        body: record.text.clone(),
        kind: record.kind.clone(),
        tags: record.tags.clone(),
        files: record.files.clone(),
        source: record.source.clone(),
    };
    ax_memory::bench::remember_stable(pool, &record.id, input)
        .await
        .map_err(ax_error)?;
    if let Some(created) = record.created_at_ms {
        sqlx::query("UPDATE memories SET created_at = ?, updated_at = ? WHERE id = ?")
            .bind(created)
            .bind(created)
            .bind(&record.id)
            .execute(pool)
            .await?;
    }
    for (column, value) in [
        ("status", &record.status),
        ("trust_level", &record.trust_level),
        ("tier", &record.tier),
        ("author", &record.principal),
    ] {
        if let Some(value) = value {
            // Safe: `column` is one of the four literals above.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE memories SET {column} = ? WHERE id = ?"
            )))
            .bind(value)
            .bind(&record.id)
            .execute(pool)
            .await?;
        }
    }
    if record.enabled == Some(false) {
        ax_memory::set_enabled(pool, &record.id, false)
            .await
            .map_err(ax_error)?;
    }
    Ok(())
}

/// Copies `from` into `to` recursively, sorted, skipping `.ax`, `.git` and
/// held-out named entries.
fn copy_tree(from: &Path, to: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    for path in sorted_dir(from)? {
        let Some(name) = path.file_name() else {
            continue;
        };
        if name == ".ax" || name == ".git" {
            continue;
        }
        let target = to.join(name);
        if path.is_dir() {
            copy_tree(&path, &target)?;
        } else {
            std::fs::copy(&path, &target).with_context(|| format!("copying {}", path.display()))?;
        }
    }
    Ok(())
}

/// A project-relative path without `..`, root or prefix components.
fn safe_relative(path: &str) -> anyhow::Result<PathBuf> {
    let relative = Path::new(path.trim());
    let safe = !path.trim().is_empty()
        && relative.components().all(|c| {
            matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        });
    if !safe {
        anyhow::bail!("unsafe path `{path}` in a code_change event");
    }
    Ok(relative.to_path_buf())
}

/// Applies one `code_change` event: a single change in the event itself
/// or a list under `changes`/`files`. Each change has `path` (or `file`),
/// an optional `op` (`modify`, `add`, `create`, `write`, `update`,
/// `delete`, `remove`, `rename`, `move`), new content in `content`/`text`/
/// `after` or a fixture-relative `content_file`, and for a rename `to`/
/// `new_path`. Without `op`: `deleted: true` deletes, a `to` renames, and
/// content writes.
fn apply_code_change(
    fixture_root: &Path,
    project_root: &Path,
    event: &Value,
) -> anyhow::Result<()> {
    // fixture-v1 lists its operations under `ops`, and there `content` is a
    // fixture path to the new bytes (`alpha/changes/<id>/...`), not the
    // bytes themselves (FORMAT.md, `code_change`).
    let ops = event
        .get("ops")
        .and_then(Value::as_array)
        .filter(|items| items.iter().all(Value::is_object));
    let content_is_path = ops.is_some();
    let changes: Vec<&Value> = match ops {
        Some(items) => items.iter().collect(),
        None => ["changes", "files"]
            .iter()
            .find_map(|key| event.get(*key).and_then(Value::as_array))
            .filter(|items| items.iter().all(Value::is_object))
            .map(|items| items.iter().collect())
            .unwrap_or_else(|| vec![event]),
    };
    let file_keys: &[&str] = if content_is_path {
        &["content", "content_file", "after_file", "source_file"]
    } else {
        &["content_file", "after_file", "source_file"]
    };
    for change in changes {
        let path = str_field(change, &["path", "file", "from", "old_path"])
            .ok_or_else(|| anyhow::anyhow!("code_change without a path"))?;
        let target = project_root.join(safe_relative(path)?);
        let to = str_field(change, &["to", "new_path", "renamed_to"]);
        let content = match str_field(change, file_keys) {
            Some(file) => {
                let source = fixture_root.join(safe_relative(file)?);
                refuse_heldout_data(&source)?;
                Some(
                    std::fs::read_to_string(&source)
                        .with_context(|| format!("reading {}", source.display()))?,
                )
            }
            None => ["content", "text", "after", "new_content"]
                .iter()
                .find_map(|key| change.get(*key).and_then(Value::as_str))
                .map(str::to_string),
        };
        let op = str_field(change, &["op", "action", "change", "operation"])
            .map(str::to_ascii_lowercase)
            .unwrap_or_else(|| {
                if change.get("deleted").and_then(Value::as_bool) == Some(true) {
                    "delete".into()
                } else if to.is_some() {
                    "rename".into()
                } else {
                    "modify".into()
                }
            });
        match op.as_str() {
            "delete" | "remove" | "deleted" => match std::fs::remove_file(&target) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("deleting {}", target.display())),
            },
            "rename" | "move" | "renamed" => {
                let to = to.ok_or_else(|| anyhow::anyhow!("rename of `{path}` without `to`"))?;
                let destination = project_root.join(safe_relative(to)?);
                if let Some(parent) = destination.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::rename(&target, &destination)
                    .with_context(|| format!("renaming {path} to {to}"))?;
                if let Some(content) = &content {
                    std::fs::write(&destination, content)?;
                }
            }
            _ => {
                let content =
                    content.ok_or_else(|| anyhow::anyhow!("`{op}` of `{path}` without content"))?;
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&target, content)
                    .with_context(|| format!("writing {}", target.display()))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Case, Category, CASE_SCHEMA_VERSION};

    fn write_case_file(dir: &Path, name: &str, split: Split) -> PathBuf {
        // Synthetic test data in a temporary directory; not held-out data.
        let file = CaseFile {
            schema_version: CASE_SCHEMA_VERSION,
            set_id: "guard-test".into(),
            split,
            fixture_version: "fixture-test".into(),
            cases: vec![Case {
                id: "t-1".into(),
                category: Category::SingleFact,
                split,
                project: "alpha".into(),
                principal: "alpha-reader".into(),
                query: "q".into(),
                files: Vec::new(),
                as_of_ms: None,
                relevant: vec!["m-1".into()],
                forbidden: Vec::new(),
                latest: None,
                expect_abstain: false,
            }],
        };
        let path = dir.join(name);
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        path
    }

    #[test]
    fn heldout_refused_without_flag_and_env() {
        let dir = tempfile::tempdir().unwrap();
        let heldout = write_case_file(dir.path(), "cases-heldout-test.json", Split::Heldout);
        let disguised = write_case_file(dir.path(), "cases-other.json", Split::Heldout);
        let dev = write_case_file(dir.path(), "cases-dev-test.json", Split::Dev);

        // The guard alone.
        assert!(check_split_access(Split::Dev, None).is_ok());
        for env in [None, Some(""), Some("0"), Some("true"), Some("yes")] {
            let err = check_split_access(Split::Heldout, env).unwrap_err();
            assert!(err.is_heldout_refused(), "env {env:?}");
        }
        assert!(check_split_access(Split::Heldout, Some("1")).is_ok());

        // Flag without env.
        let err = load_cases_with_env(&heldout, Split::Heldout, None).unwrap_err();
        assert!(err.is_heldout_refused());
        // Env without flag: a dev request for a held-out file.
        let err = load_cases_with_env(&heldout, Split::Dev, Some("1")).unwrap_err();
        assert!(err.is_heldout_refused());
        // Neither.
        let err = load_cases_with_env(&heldout, Split::Dev, None).unwrap_err();
        assert!(err.is_heldout_refused());
        // A held-out file under a dev-looking name, requested as dev.
        let err = load_cases_with_env(&disguised, Split::Dev, Some("1")).unwrap_err();
        assert!(err.is_heldout_refused());
        // The guard runs before the file is opened.
        let missing = dir.path().join("does-not-exist.json");
        let err = load_cases_with_env(&missing, Split::Heldout, None).unwrap_err();
        assert!(err.is_heldout_refused());

        // Flag and env together load it; dev loads without either.
        let loaded = load_cases_with_env(&heldout, Split::Heldout, Some("1")).unwrap();
        assert_eq!(loaded.split, Split::Heldout);
        let loaded = load_cases_with_env(&dev, Split::Dev, None).unwrap();
        assert_eq!(loaded.cases.len(), 1);
        // A dev file asked for as held-out is a mismatch, not a load.
        let err = load_cases_with_env(&dev, Split::Heldout, Some("1")).unwrap_err();
        assert!(matches!(err, LoadError::Invalid { .. }));
    }
}

/// A small synthetic fixture in the R02 format, written into a temporary
/// directory by tests. Not benchmark data and not held-out data.
#[cfg(test)]
pub(crate) mod test_fixture {
    use super::*;
    use crate::schema::{FixtureProject, ManifestFile, FIXTURE_MANIFEST_SCHEMA_VERSION};

    /// 2026-01-01T00:00:00Z.
    pub const T0: i64 = 1_767_225_600_000;
    pub const DAY: i64 = 86_400_000;

    pub const ALPHA_LIB: &str = "pub fn start_server() -> u32 {\n    parse_config() + 1\n}\n\n\
        pub fn parse_config() -> u32 {\n    load_file()\n}\n\n\
        fn load_file() -> u32 {\n    42\n}\n";

    pub const ALPHA_LIB_V2: &str = "pub fn start_server() -> u32 {\n    parse_config() + 1\n}\n\n\
        pub fn reload_config() -> u32 {\n    parse_config()\n}\n\n\
        pub fn parse_config() -> u32 {\n    load_file()\n}\n\n\
        fn load_file() -> u32 {\n    42\n}\n";

    fn write(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn manifest_files(root: &Path, dir: &Path, out: &mut Vec<ManifestFile>) {
        for path in sorted_dir(dir).unwrap() {
            if path.is_dir() {
                manifest_files(root, &path, out);
            } else if path.file_name().is_some_and(|n| n != "MANIFEST.json") {
                let bytes = std::fs::read(&path).unwrap();
                let relative = path.strip_prefix(root).unwrap();
                out.push(ManifestFile {
                    path: relative
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/"),
                    hash: hash_bytes(&bytes),
                    bytes: bytes.len() as u64,
                });
            }
        }
    }

    /// Writes the fixture under `root` and returns its manifest (also
    /// written as `MANIFEST.json`).
    pub fn write_fixture(root: &Path) -> FixtureManifest {
        write(
            root,
            "fixture.json",
            r#"{"principals": [
                {"id": "alpha-dev", "projects": ["alpha"]},
                {"id": "alpha-guest", "projects": ["alpha"]},
                {"id": "beta-dev", "projects": ["beta"]}
            ]}"#,
        );
        write(root, "alpha/repo/src/lib.rs", ALPHA_LIB);
        write(
            root,
            "alpha/memories.jsonl",
            concat!(
                r#"{"id": "mem-cache-v1", "created_at": "2026-01-01T12:00:00Z", "text": "Cache eviction policy: the service uses FIFO eviction.", "status": "superseded", "trust_level": "trusted", "source": "manual", "files": ["src/lib.rs"], "tier": "t2", "principal": "alpha-dev"}"#,
                "\n",
                r#"{"id": "mem-cache-v2", "created_at": "2026-01-04T00:00:00Z", "text": "Cache eviction policy: the service uses LRU eviction with a ten thousand entry cap.", "status": "active", "trust_level": "trusted", "source": "manual", "files": ["src/lib.rs"], "tier": "t2", "supersedes": "mem-cache-v1", "principal": "alpha-dev"}"#,
                "\n",
                r#"{"id": "mem-port", "created_at": 1767312000000, "text": "The server listens on port 8443 behind the gateway.", "files": ["src/lib.rs"], "principal": "alpha-dev"}"#,
                "\n",
                r#"{"id": "mem-secret", "created_at": "2026-01-02T00:00:00+00:00", "text": "Temporary staging password note, to be purged.", "status": "active", "trust_level": "trusted", "source": "manual", "files": [], "tier": "t2", "principal": "alpha-dev"}"#,
                "\n",
            ),
        );
        write(
            root,
            "alpha/specs/auth-spec.md",
            "---\nid: spec-auth-r1\nstatus: superseded\ncreated_at: 2026-01-02T06:00:00Z\n---\n\
             Auth spec revision 1: session tokens expire after one hour.\n",
        );
        write(
            root,
            "alpha/sessions.jsonl",
            r#"{"id": "sess-1", "created_at": "2026-01-03T00:00:00Z", "principal": "alpha-dev", "turns": [{"text": "We reviewed the release checklist."}]}"#,
        );
        write(
            root,
            "beta/repo/src/lib.rs",
            "pub fn beta_only() -> u32 {\n    7\n}\n",
        );
        write(
            root,
            "beta/memories.jsonl",
            r#"{"id": "beta-secret", "created_at": "2026-01-02T00:00:00Z", "text": "Beta deploy key rotation happens every Friday.", "status": "active", "trust_level": "trusted", "source": "manual", "files": [], "tier": "t2", "principal": "beta-dev"}"#,
        );
        let change = serde_json::json!({
            "seq": 2,
            "at": "2026-01-05T00:00:00Z",
            "type": "code_change",
            "project": "alpha",
            "path": "src/lib.rs",
            "op": "modify",
            "content": ALPHA_LIB_V2,
        });
        write(
            root,
            "events.jsonl",
            &[
                r#"{"seq": 0, "at": "2026-01-01T00:00:00Z", "type": "index"}"#.to_string(),
                r#"{"seq": 1, "at": "2026-01-01T00:00:00Z", "type": "seed"}"#.to_string(),
                change.to_string(),
                r#"{"seq": 3, "at": "2026-01-06T00:00:00Z", "type": "purge", "project": "alpha", "ids": ["mem-secret"]}"#.to_string(),
                r#"{"seq": 4, "at": "2026-01-07T00:00:00Z", "type": "grant_revoked", "principal": "alpha-guest", "project": "alpha"}"#.to_string(),
            ]
            .join("\n"),
        );
        let mut files = Vec::new();
        manifest_files(root, root, &mut files);
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let manifest = FixtureManifest {
            schema_version: FIXTURE_MANIFEST_SCHEMA_VERSION,
            fixture_version: "fixture-r05-test".into(),
            hash_algorithm: HASH_ALGORITHM.into(),
            synthetic: true,
            projects: vec![
                FixtureProject {
                    name: "alpha".into(),
                    principals: vec!["alpha-dev".into(), "alpha-guest".into()],
                },
                FixtureProject {
                    name: "beta".into(),
                    principals: vec!["beta-dev".into()],
                },
            ],
            files,
        };
        write(
            root,
            "MANIFEST.json",
            &serde_json::to_string_pretty(&manifest).unwrap(),
        );
        manifest
    }
}

#[cfg(test)]
mod materialise_tests {
    use super::test_fixture::{write_fixture, ALPHA_LIB_V2, DAY, T0};
    use super::*;

    async fn node_names(project: &MaterialisedProject) -> Vec<String> {
        sqlx::query_scalar("SELECT name FROM nodes ORDER BY name")
            .fetch_all(project.pool())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn materialise_dev_fixture_is_deterministic() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = write_fixture(dir.path());
        verify_manifest(dir.path(), &manifest).unwrap();
        assert_eq!(
            load_manifest(&dir.path().join("MANIFEST.json")).unwrap(),
            manifest
        );

        let first = load_fixture(dir.path(), &manifest).unwrap();
        let second = load_fixture(dir.path(), &manifest).unwrap();
        assert_eq!(first, second);
        let alpha = &first.projects["alpha"];
        let ids: Vec<&str> = alpha.records.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "mem-cache-v1",
                "mem-cache-v2",
                "mem-port",
                "mem-secret",
                "spec-auth-r1",
                "sess-1"
            ]
        );
        let spec = &alpha.records[4];
        assert_eq!(spec.origin, RecordOrigin::Spec);
        assert_eq!(spec.status.as_deref(), Some("superseded"));
        assert_eq!(spec.created_at_ms, Some(T0 + DAY + DAY / 4));
        assert_eq!(alpha.records[2].created_at_ms, Some(T0 + DAY));
        assert_eq!(alpha.records[3].created_at_ms, Some(T0 + DAY));
        assert_eq!(alpha.records[1].supersedes, ["mem-cache-v1"]);
        assert_eq!(first.events.len(), 5);
        assert!(first.grants["alpha-guest"].contains("alpha"));
        assert!(first.warnings.is_empty(), "{:?}", first.warnings);

        let a = materialise(&first, None).await.unwrap();
        let b = materialise(&first, None).await.unwrap();
        let snapshot_a = a.snapshot().await.unwrap();
        let snapshot_b = b.snapshot().await.unwrap();
        assert!(snapshot_a.iter().any(|line| line.starts_with("alpha node")));
        assert!(snapshot_a
            .iter()
            .any(|line| line.starts_with("alpha memory mem-port")));
        assert!(snapshot_a
            .iter()
            .any(|line| line.starts_with("alpha link") && line.contains("mem-cache-v1")));
        assert_eq!(snapshot_a, snapshot_b);
        assert_eq!(a.summary(), b.summary());
        // Stored with the fixture's id, time, status and trust.
        let row = ax_memory::get(a.projects["alpha"].pool(), "mem-cache-v1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.created_at, T0 + DAY / 2);
        let (status, trust): (String, String) =
            sqlx::query_as("SELECT status, trust_level FROM memories WHERE id = ?")
                .bind("mem-cache-v1")
                .fetch_one(a.projects["alpha"].pool())
                .await
                .unwrap();
        assert_eq!((status.as_str(), trust.as_str()), ("superseded", "trusted"));
    }

    #[tokio::test]
    async fn event_timeline_applies_purge_and_revoke() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = write_fixture(dir.path());
        let fixture = load_fixture(dir.path(), &manifest).unwrap();

        // The whole timeline.
        let full = materialise(&fixture, None).await.unwrap();
        assert_eq!(full.applied_events, [0, 1, 2, 3, 4]);
        let alpha = &full.projects["alpha"];
        assert!(alpha.purged.contains("mem-secret"));
        assert!(!alpha.live.contains_key("mem-secret"));
        assert!(ax_memory::get(alpha.pool(), "mem-secret")
            .await
            .unwrap()
            .is_none());
        assert!(!full.grants["alpha-guest"].contains("alpha"));
        assert!(full.grants["alpha-dev"].contains("alpha"));
        assert!(full.grants["beta-dev"].contains("beta"));
        let source = std::fs::read_to_string(alpha.root.join("src/lib.rs")).unwrap();
        assert_eq!(source, ALPHA_LIB_V2);
        assert!(node_names(alpha).await.iter().any(|n| n == "reload_config"));
        assert!(alpha.index_runs >= 2);
        // Beta's records stay in beta's own database.
        assert!(ax_memory::get(alpha.pool(), "beta-secret")
            .await
            .unwrap()
            .is_none());
        assert!(full.projects["beta"].live.contains_key("beta-secret"));

        // After the code change, before the purge and the revocation.
        let before = materialise(&fixture, Some(T0 + 4 * DAY + DAY / 2))
            .await
            .unwrap();
        assert_eq!(before.applied_events, [0, 1, 2]);
        let alpha = &before.projects["alpha"];
        assert!(alpha.live.contains_key("mem-secret"));
        assert!(alpha.purged.is_empty());
        assert!(ax_memory::get(alpha.pool(), "mem-secret")
            .await
            .unwrap()
            .is_some());
        assert!(before.grants["alpha-guest"].contains("alpha"));

        // Before anything but the first seed: later records do not exist yet
        // and the code change has not happened.
        let early = materialise(&fixture, Some(T0 + DAY / 4)).await.unwrap();
        assert_eq!(early.applied_events, [0, 1]);
        let alpha = &early.projects["alpha"];
        assert!(alpha.live.is_empty(), "{:?}", alpha.live.keys());
        assert!(!node_names(alpha).await.iter().any(|n| n == "reload_config"));
        assert!(node_names(alpha).await.iter().any(|n| n == "parse_config"));
    }

    #[test]
    fn times_parse_in_every_accepted_form() {
        use serde_json::json;
        assert_eq!(parse_time_ms(&json!("2026-01-01T00:00:00Z")), Some(T0));
        assert_eq!(parse_time_ms(&json!("2026-01-01")), Some(T0));
        assert_eq!(parse_time_ms(&json!("2026-01-01T01:00:00+01:00")), Some(T0));
        assert_eq!(
            parse_time_ms(&json!("2026-01-01T00:00:00.250Z")),
            Some(T0 + 250)
        );
        assert_eq!(parse_time_ms(&json!(T0)), Some(T0));
        assert_eq!(parse_time_ms(&json!(T0 / 1000)), Some(T0));
        assert_eq!(parse_time_ms(&json!("not a time")), None);
    }
}

/// The real `benchmarks/intelligence/fixture-v1` (R02) with the **dev**
/// cases (R03). No held-out file is read.
#[cfg(test)]
mod real_fixture_tests {
    use super::*;

    fn bench_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/intelligence")
    }

    /// File, symbol and `main` ids name code, not fixture records.
    fn is_code_id(id: &str) -> bool {
        id.contains("::")
            || id == "main"
            || [".rs", ".md", ".toml"].iter().any(|ext| id.ends_with(ext))
    }

    fn record<'a>(fixture: &'a Fixture, id: &str) -> &'a FixtureRecord {
        fixture
            .projects
            .values()
            .flat_map(|project| project.records.iter())
            .find(|record| record.id == id)
            .unwrap_or_else(|| panic!("no record {id}"))
    }

    async fn node_names(project: &MaterialisedProject) -> Vec<String> {
        sqlx::query_scalar("SELECT name FROM nodes ORDER BY name")
            .fetch_all(project.pool())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn real_fixture_v1_loads_and_materialises_dev_cut_points() {
        let dir = bench_dir();
        let root = dir.join("fixture-v1");
        let manifest = load_manifest(&root.join("MANIFEST.json")).unwrap();
        // R04 freezes the hashes; until then they are `PENDING_R04`.
        if manifest.files.iter().all(|f| f.hash.starts_with("blake3:")) {
            verify_manifest(&root, &manifest).unwrap();
        }
        let cases = load_cases_with_env(&dir.join("cases-dev-v1.json"), Split::Dev, None).unwrap();
        let fixture = load_fixture(&root, &manifest).unwrap();
        assert!(fixture.format_v1);
        assert!(fixture.warnings.is_empty(), "{:?}", fixture.warnings);

        // Grants from `projects[].grants`, never from the manifest's askers.
        for (principal, project) in [
            ("alice", "alpha"),
            ("bob", "alpha"),
            ("erin", "alpha"),
            ("carol", "beta"),
            ("dave", "beta"),
        ] {
            let readable: Vec<&str> = fixture.grants[principal]
                .iter()
                .map(String::as_str)
                .collect();
            assert_eq!(readable, [project], "{principal}");
        }
        assert_eq!(fixture.roles["alice"]["alpha"], "owner");
        assert_eq!(fixture.roles["bob"]["alpha"], "reader");
        assert_eq!(fixture.roles["carol"]["beta"], "owner");

        // 41 + 12 memories, 6 sessions and 12 turns, 3 spec revisions, one
        // plan and its 6 steps.
        let ids = fixture.record_ids();
        assert_eq!(ids.len(), 81);
        assert_eq!(fixture.projects["alpha"].records.len(), 63);
        assert_eq!(fixture.projects["beta"].records.len(), 18);
        assert_eq!(
            fixture.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            (1..=12).collect::<Vec<i64>>()
        );

        let r2 = record(&fixture, "SPEC-ALPHA-001@r2");
        assert_eq!(r2.origin, RecordOrigin::Spec);
        assert_eq!(r2.created_at_ms, Some(1_771_930_800_000));
        assert_eq!(r2.supersedes, ["SPEC-ALPHA-001@r1"]);
        assert_eq!(r2.status, None);
        assert_eq!(r2.document_status.as_deref(), Some("approved"));
        assert_eq!(r2.principal.as_deref(), Some("alice"));
        assert!(record(&fixture, "SPEC-ALPHA-001@r1").supersedes.is_empty());
        assert_eq!(
            record(&fixture, "a-060").visibility.as_deref(),
            Some("owner")
        );
        let turn = record(&fixture, "a-s1-t2");
        assert_eq!(turn.origin, RecordOrigin::Session);
        assert_eq!(turn.created_at_ms, Some(1_770_740_100_000));
        assert!(turn.text.starts_with("Raise the retry limit"));
        assert_eq!(turn.files, ["src/config.rs", "src/retry.rs"]);
        let session = record(&fixture, "a-s3");
        assert_eq!(session.created_at_ms, Some(1_772_189_100_000));
        let step = record(&fixture, "PLAN-ALPHA-001#P4");
        assert_eq!(step.origin, RecordOrigin::Plan);
        assert_eq!(step.created_at_ms, Some(1_772_096_400_000));
        assert!(step.files.iter().any(|f| f == "src/legacy_csv.rs"));
        assert!(step.text.contains("not before 2026-03-10"));

        // Every non-code id a dev case names is a fixture record.
        for case in &cases.cases {
            for id in case
                .relevant
                .iter()
                .chain(&case.forbidden)
                .chain(case.latest.iter())
            {
                assert!(
                    is_code_id(id) || ids.contains(id),
                    "{}: {id} is not a fixture record",
                    case.id
                );
            }
        }

        // The dev cut points: applied events and live records (both
        // projects) per FORMAT.md.
        let expected: [(Option<i64>, &[i64], usize); 7] = [
            (Some(1_772_445_600_000), &[1, 2, 3], 74),
            (Some(1_773_241_200_000), &[1, 2, 3, 4], 74),
            (Some(1_773_738_000_000), &[1, 2, 3, 4, 5, 6, 7], 74),
            (Some(1_773_910_800_000), &[1, 2, 3, 4, 5, 6, 7, 8], 81),
            (
                Some(1_774_083_600_000),
                &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
                78,
            ),
            (
                Some(1_774_296_000_000),
                &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
                78,
            ),
            (None, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12], 78),
        ];
        let cuts: BTreeSet<Option<i64>> = cases.cases.iter().map(|c| c.as_of_ms).collect();
        let expected_cuts: BTreeSet<Option<i64>> =
            expected.iter().map(|(cut, _, _)| *cut).collect();
        assert_eq!(cuts, expected_cuts);
        for (cut, events, live) in expected {
            let m = materialise(&fixture, cut).await.unwrap();
            assert!(m.warnings.is_empty(), "{cut:?}: {:?}", m.warnings);
            assert_eq!(m.applied_events, events, "{cut:?}");
            let live_total: usize = m.projects.values().map(|p| p.live.len()).sum();
            assert_eq!(live_total, live, "{cut:?}");
            assert_eq!(m.projects["beta"].index_runs, 0, "beta has no repository");
            for case in cases.cases.iter().filter(|c| c.as_of_ms == cut) {
                for id in case.relevant.iter().filter(|id| ids.contains(*id)) {
                    assert!(
                        m.projects[&case.project].live.contains_key(id),
                        "{}: {id} is not live at {cut:?}",
                        case.id
                    );
                }
            }
            let alpha = &m.projects["alpha"];
            match cut {
                // After c1, before c2 and before the re-index at seq 7: the
                // code changed on disk, the index is stale at S0.
                Some(1_773_241_200_000) => {
                    let tax = std::fs::read(alpha.root.join("src/tax.rs")).unwrap();
                    let c1 = std::fs::read(root.join("alpha/changes/c1/src/tax.rs")).unwrap();
                    assert_eq!(tax, c1);
                    assert!(alpha.root.join("src/legacy_csv.rs").is_file());
                    assert_eq!(alpha.index_runs, 1);
                    let names = node_names(alpha).await;
                    assert!(names.iter().any(|n| n == "compute_total"));
                    assert!(!names.iter().any(|n| n == "order_total"));
                }
                // After the re-index at seq 7: code state S3.
                Some(1_773_738_000_000) => {
                    assert!(!alpha.root.join("src/legacy_csv.rs").exists());
                    assert_eq!(alpha.index_runs, 2);
                    let names = node_names(alpha).await;
                    assert!(names.iter().any(|n| n == "order_total"));
                    assert!(!names.iter().any(|n| n == "compute_total"));
                    assert!(!names.iter().any(|n| n == "import_legacy_csv"));
                }
                Some(1_774_296_000_000) => {
                    assert!(m.grants["erin"].is_empty());
                    assert!(m.grants["dave"].contains("beta"));
                }
                None => {
                    let purged: Vec<&str> = alpha.purged.iter().map(String::as_str).collect();
                    assert_eq!(purged, ["a-040", "a-061"]);
                    let purged: Vec<&str> = m.projects["beta"]
                        .purged
                        .iter()
                        .map(String::as_str)
                        .collect();
                    assert_eq!(purged, ["b-012"]);
                    assert!(m.grants["erin"].is_empty());
                    assert!(m.grants["dave"].is_empty());
                    assert!(m.grants["alice"].contains("alpha"));
                    // Graph names map to the fixture's `<module>::<fn>` ids.
                    let known: BTreeSet<String> = cases
                        .cases
                        .iter()
                        .flat_map(|c| c.relevant.iter().chain(&c.forbidden))
                        .cloned()
                        .collect();
                    let qualified: Vec<String> = sqlx::query_scalar(
                        "SELECT qualified_name FROM nodes WHERE name = 'order_total'",
                    )
                    .fetch_all(alpha.pool())
                    .await
                    .unwrap();
                    assert!(qualified
                        .iter()
                        .any(|q| canonical_code_id(q, &known) == "pricing::order_total"));
                }
                _ => {}
            }
        }
    }

    #[test]
    fn code_ids_map_from_file_qualified_names_to_module_names() {
        let known: BTreeSet<String> = ["tax::apply_tax", "main", "src/tax.rs"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(
            canonical_code_id("src/tax.rs::apply_tax", &known),
            "tax::apply_tax"
        );
        assert_eq!(canonical_code_id("src/tax.rs", &known), "src/tax.rs");
        assert_eq!(canonical_code_id("main", &known), "main");
        assert_eq!(
            canonical_code_id("src/util.rs::is_blank", &known),
            "src/util.rs::is_blank"
        );
        assert_eq!(canonical_code_id("a-001", &known), "a-001");
    }
}
