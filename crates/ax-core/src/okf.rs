//! Open Knowledge Format (OKF) bundle export, validate, and optional wiki publish.
//!
//! An OKF bundle is a deterministic tree of Markdown files with YAML frontmatter,
//! one page per code concept, cross-linked via relative links. SQLite (`.ax/ax.db`)
//! remains the source of truth; OKF is a portable projection.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use ax_types::{Edge, EdgeKind, Node, NodeKind};
use ax_utils::{contained_join, ensure_within, safe_relative};
use serde::Deserialize;

const DEFAULT_OUT_DIR: &str = ".ax/knowledge";
const DEFAULT_WIKI_LOCAL: &str = ".ax/wiki-okf";
const DEFAULT_WIKI_SUBDIR: &str = "okf";
const DEFAULT_COMMIT_MSG: &str = "chore: refresh Open Knowledge Format (OKF) bundle";

/// Project `ax.json` → `okf` section for Open Knowledge Format (OKF) export.
#[derive(Debug, Clone)]
pub struct OkfConfig {
    pub enabled: bool,
    /// Relative path from project root (stored as relative string).
    pub out_dir: String,
    pub auto_export_on_sync: bool,
    /// Empty = all non-File/Doc kinds. Otherwise kind strings (`function`, …).
    pub kinds: Vec<String>,
    pub azdo_wiki: OkfWikiConfig,
}

#[derive(Debug, Clone)]
pub struct OkfWikiConfig {
    pub enabled: bool,
    pub remote: String,
    /// Relative path for local wiki clone.
    pub local: String,
    pub subdir: String,
    pub commit_message: String,
}

impl Default for OkfConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            out_dir: DEFAULT_OUT_DIR.into(),
            auto_export_on_sync: false,
            kinds: Vec::new(),
            azdo_wiki: OkfWikiConfig::default(),
        }
    }
}

impl Default for OkfWikiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            remote: String::new(),
            local: DEFAULT_WIKI_LOCAL.into(),
            subdir: DEFAULT_WIKI_SUBDIR.into(),
            commit_message: DEFAULT_COMMIT_MSG.into(),
        }
    }
}

#[derive(Debug, Deserialize, Default)]
struct AxJsonRoot {
    okf: Option<OkfJson>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct OkfJson {
    enabled: Option<bool>,
    out_dir: Option<String>,
    auto_export_on_sync: Option<bool>,
    kinds: Option<Vec<String>>,
    azdo_wiki: Option<OkfWikiJson>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct OkfWikiJson {
    enabled: Option<bool>,
    remote: Option<String>,
    local: Option<String>,
    subdir: Option<String>,
    commit_message: Option<String>,
}

impl OkfConfig {
    pub fn load(project_root: &Path) -> Self {
        let mut cfg = Self::default();
        let Some(raw) = read_okf_section(project_root) else {
            return cfg;
        };
        if let Some(v) = raw.enabled {
            cfg.enabled = v;
        }
        if let Some(v) = raw.out_dir.filter(|s| !s.trim().is_empty()) {
            cfg.out_dir = normalize_rel(&v);
        }
        if let Some(v) = raw.auto_export_on_sync {
            cfg.auto_export_on_sync = v;
        }
        if let Some(v) = raw.kinds {
            cfg.kinds = v
                .into_iter()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(w) = raw.azdo_wiki {
            if let Some(v) = w.enabled {
                cfg.azdo_wiki.enabled = v;
            }
            if let Some(v) = w.remote {
                cfg.azdo_wiki.remote = v;
            }
            if let Some(v) = w.local.filter(|s| !s.trim().is_empty()) {
                cfg.azdo_wiki.local = normalize_rel(&v);
            }
            if let Some(v) = w.subdir.filter(|s| !s.trim().is_empty()) {
                cfg.azdo_wiki.subdir = normalize_rel(&v);
            }
            if let Some(v) = w.commit_message.filter(|s| !s.trim().is_empty()) {
                cfg.azdo_wiki.commit_message = v;
            }
        }
        cfg
    }

    /// `outDir` under the project root; refuses absolute paths, `..` and
    /// links that lead outside the project.
    pub fn out_dir_checked(&self, project_root: &Path) -> Result<PathBuf, String> {
        contained_join(project_root, &self.out_dir)
            .map_err(|e| format!("okf.outDir {:?} is not allowed: {e}", self.out_dir))
    }

    /// The wiki clone folder (`azdoWiki.local`) under the project root.
    pub fn wiki_local_checked(&self, project_root: &Path) -> Result<PathBuf, String> {
        contained_join(project_root, &self.azdo_wiki.local).map_err(|e| {
            format!(
                "okf.azdoWiki.local {:?} is not allowed: {e}",
                self.azdo_wiki.local
            )
        })
    }

    /// The folder inside the wiki clone that publish replaces. It must be a
    /// real subfolder: never the clone itself and never its `.git` folder.
    pub fn wiki_subdir_checked(&self, wiki_local: &Path) -> Result<PathBuf, String> {
        let bad = |e: String| {
            format!(
                "okf.azdoWiki.subdir {:?} is not allowed: {e}",
                self.azdo_wiki.subdir
            )
        };
        let rel = safe_relative(&self.azdo_wiki.subdir).map_err(|e| bad(e.to_string()))?;
        if rel
            .components()
            .next()
            .is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
        {
            return Err(bad("it points into the clone's .git folder".into()));
        }
        let dest = wiki_local.join(rel);
        ensure_within(wiki_local, &dest).map_err(|e| bad(e.to_string()))?;
        Ok(dest)
    }
}

fn read_okf_section(project_root: &Path) -> Option<OkfJson> {
    for name in ["ax.json", ".ax.json"] {
        let path = project_root.join(name);
        // A missing or unparseable file falls through to the alias.
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(root) = serde_json::from_str::<AxJsonRoot>(&content) else {
            tracing::warn!("ignoring {}: not valid JSON", path.display());
            continue;
        };
        if root.okf.is_some() {
            return root.okf;
        }
    }
    None
}

/// Swaps backslashes and drops trailing slashes. A leading slash is kept so
/// an absolute path is refused when the path is used, not silently made
/// relative.
fn normalize_rel(s: &str) -> String {
    s.replace('\\', "/").trim_end_matches('/').to_string()
}

/// Result of writing an Open Knowledge Format (OKF) bundle.
#[derive(Debug, Clone)]
pub struct OkfExportReport {
    pub out_dir: PathBuf,
    pub exported: usize,
    pub by_kind: BTreeMap<String, usize>,
}

/// Options for OKF export.
#[derive(Debug, Clone, Default)]
pub struct OkfExportOptions {
    /// Override config `outDir` (absolute or relative to project root).
    pub out: Option<PathBuf>,
    /// Max concepts (0 = all).
    pub limit: usize,
}

pub fn export_okf_bundle(
    project_root: &Path,
    nodes: &[Node],
    edges: &[Edge],
    opts: &OkfExportOptions,
) -> Result<OkfExportReport, String> {
    let cfg = OkfConfig::load(project_root);
    if !cfg.enabled {
        return Err(
            "Open Knowledge Format (OKF) export is disabled in ax.json (okf.enabled=false)".into(),
        );
    }

    let out_dir = match &opts.out {
        Some(p) if p.is_absolute() => p.clone(),
        Some(p) => project_root.join(p),
        None => cfg.out_dir_checked(project_root)?,
    };

    let by_id: HashMap<&str, &Node> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut calls: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut called_by: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in edges {
        if e.kind != EdgeKind::Calls {
            continue;
        }
        calls
            .entry(e.source.as_str())
            .or_default()
            .push(e.target.as_str());
        called_by
            .entry(e.target.as_str())
            .or_default()
            .push(e.source.as_str());
    }

    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;

    let kind_filter: HashSet<String> = cfg.kinds.iter().cloned().collect();
    let mut symbols: Vec<&Node> = nodes
        .iter()
        .filter(|n| !matches!(n.kind, NodeKind::File | NodeKind::Doc))
        .filter(|n| {
            kind_filter.is_empty() || kind_filter.contains(&n.kind.as_str().to_ascii_lowercase())
        })
        .collect();
    symbols.sort_by(|a, b| {
        a.kind
            .as_str()
            .cmp(b.kind.as_str())
            .then_with(|| a.qualified_name.cmp(&b.qualified_name))
            .then_with(|| a.id.cmp(&b.id))
    });
    if opts.limit > 0 {
        symbols.truncate(opts.limit);
    }
    let pages = page_paths(&symbols);

    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut exported = 0usize;

    let mut written: HashSet<PathBuf> = HashSet::new();
    for n in &symbols {
        let rel = &pages[n.id.as_str()];
        let dest = out_dir.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create OKF dir {}: {e}", parent.display()))?;
        }
        let body = render_concept(
            n,
            &by_id,
            &pages,
            calls.get(n.id.as_str()),
            called_by.get(n.id.as_str()),
        );
        std::fs::write(&dest, body)
            .map_err(|e| format!("write OKF page {}: {e}", dest.display()))?;
        written.insert(dest);
        *by_kind.entry(n.kind.as_str().to_string()).or_default() += 1;
        exported += 1;
    }

    remove_stale_pages(&out_dir, &written);

    let index = render_index(exported, &by_kind, &cfg.out_dir);
    std::fs::write(out_dir.join("index.md"), &index).map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join("README.md"), &index).map_err(|e| e.to_string())?;

    Ok(OkfExportReport {
        out_dir,
        exported,
        by_kind,
    })
}

fn render_index(exported: usize, by_kind: &BTreeMap<String, usize>, out_rel: &str) -> String {
    let mut out = String::from("# Open Knowledge Format (OKF) bundle\n\n");
    out.push_str(&format!(
        "Exported **{exported}** concepts into `{out_rel}`.\n\n"
    ));
    out.push_str("Generated by ax as a portable OKF Markdown projection of the indexed graph.\n\n");
    if !by_kind.is_empty() {
        out.push_str("## By kind\n\n");
        for (kind, count) in by_kind {
            out.push_str(&format!("- `{kind}`: {count}\n"));
        }
        out.push('\n');
    }
    out
}

/// The page of every exported symbol: `<kind>/<sanitized name>.md`. When
/// two symbols of one kind map to the same file name (overloads, names that
/// differ only in characters `sanitize` replaces, or only in case on a
/// case-insensitive disk), the first keeps the plain name and the others
/// get a short hash of their id appended. Should that name be taken too
/// (another symbol's plain name), a counter follows until the name is free,
/// so no two symbols ever share a page.
fn page_paths<'a>(symbols: &[&'a Node]) -> HashMap<&'a str, PathBuf> {
    let mut taken: HashSet<(String, String)> = HashSet::new();
    let mut out = HashMap::new();
    for n in symbols {
        let kind = n.kind.as_str().to_string();
        let plain = sanitize(&n.qualified_name);
        let mut stem = plain.clone();
        let mut attempt = 0usize;
        while !taken.insert((kind.clone(), stem.to_lowercase())) {
            stem = match attempt {
                0 => format!("{plain}_{}", short_hash(&n.id)),
                k => format!("{plain}_{}_{k}", short_hash(&n.id)),
            };
            attempt += 1;
        }
        out.insert(
            n.id.as_str(),
            PathBuf::from(kind).join(format!("{stem}.md")),
        );
    }
    out
}

/// Front matter line every page ax writes carries; only such pages are
/// ever deleted.
const OKF_PAGE_MARK: &str = "  format: Open Knowledge Format (OKF)\n";

/// Delete pages an earlier export wrote that this one did not (symbols
/// that were renamed or deleted). Files without ax's page mark stay.
fn remove_stale_pages(out_dir: &Path, written: &HashSet<PathBuf>) {
    let mut found = Vec::new();
    if collect_md_files(out_dir, &mut found).is_err() {
        return;
    }
    for page in found {
        if written.contains(&page) || page.parent() == Some(out_dir) {
            continue;
        }
        let ours = std::fs::read_to_string(&page)
            .is_ok_and(|text| text.starts_with("---\n") && text.contains(OKF_PAGE_MARK));
        if ours {
            let _ = std::fs::remove_file(&page);
        }
    }
}

/// Max stem length for concept filenames (Windows component limit is 255).
const MAX_CONCEPT_STEM: usize = 180;

fn sanitize(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '<' | '>' | '|' | '?' | '*' | '"' => '_',
            c if c.is_control() || c.is_whitespace() => '_',
            c => c,
        })
        .collect();
    while out.ends_with(['.', ' ', '_']) {
        out.pop();
    }
    if out.is_empty() {
        out = "unnamed".into();
    }
    if is_windows_reserved_stem(&out) {
        out = format!("_{out}");
    }
    if out.chars().count() > MAX_CONCEPT_STEM {
        let hash = short_hash(s);
        let keep = MAX_CONCEPT_STEM.saturating_sub(1 + hash.len());
        let prefix: String = out.chars().take(keep).collect();
        out = format!("{prefix}_{hash}");
    }
    out
}

/// Eight hex digits of a fixed hash, so file names stay the same across builds.
fn short_hash(s: &str) -> String {
    ax_utils::stable_node_id(s, "")[..8].to_string()
}

fn is_windows_reserved_stem(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn render_concept(
    n: &Node,
    by_id: &HashMap<&str, &Node>,
    pages: &HashMap<&str, PathBuf>,
    calls: Option<&Vec<&str>>,
    called_by: Option<&Vec<&str>>,
) -> String {
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("id: {}\n", yaml_escape(&n.id)));
    out.push_str(&format!("type: {}\n", n.kind.as_str()));
    out.push_str(&format!("title: {}\n", yaml_escape(&n.name)));
    out.push_str(&format!(
        "resource: {}#L{}-L{}\n",
        yaml_escape(&n.file_path),
        n.start_line,
        n.end_line
    ));
    out.push_str("generated:\n");
    out.push_str(&format!("  by: ax/{}\n", env!("CARGO_PKG_VERSION")));
    out.push_str(OKF_PAGE_MARK);

    let call_ids = unique_sorted_ids(calls);
    let caller_ids = unique_sorted_ids(called_by);
    if !call_ids.is_empty() || !caller_ids.is_empty() {
        out.push_str("relationships:\n");
        if !call_ids.is_empty() {
            out.push_str("  Calls:\n");
            for id in &call_ids {
                out.push_str(&format!("    - {}\n", yaml_escape(id)));
            }
        }
        if !caller_ids.is_empty() {
            out.push_str("  CalledBy:\n");
            for id in &caller_ids {
                out.push_str(&format!("    - {}\n", yaml_escape(id)));
            }
        }
    }
    out.push_str("---\n\n");

    if let Some(sig) = &n.signature {
        out.push_str("## Signature\n\n");
        out.push_str(&format!("`{sig}`\n\n"));
    }
    out.push_str("## Calls\n\n");
    append_link_list(&mut out, calls, by_id, pages);
    out.push('\n');
    out.push_str("## Called by\n\n");
    append_link_list(&mut out, called_by, by_id, pages);
    out.push('\n');
    out
}

fn unique_sorted_ids(ids: Option<&Vec<&str>>) -> Vec<String> {
    let Some(ids) = ids else {
        return Vec::new();
    };
    let mut v: Vec<String> = ids.iter().map(|s| (*s).to_string()).collect();
    v.sort();
    v.dedup();
    v
}

/// One link per related symbol, to the page `page_paths` gave it. The
/// target is wrapped in `<...>` so `(`, `)` or spaces in it cannot end the
/// link early, and `[`, `]` in the text are escaped. A symbol without a page
/// (filtered out or over the limit) is listed as plain text.
fn append_link_list(
    out: &mut String,
    ids: Option<&Vec<&str>>,
    by_id: &HashMap<&str, &Node>,
    pages: &HashMap<&str, PathBuf>,
) {
    match ids {
        Some(ids) if !ids.is_empty() => {
            let mut rows: Vec<(&str, &str)> = ids
                .iter()
                .filter_map(|id| {
                    by_id
                        .get(id)
                        .map(|n| (n.qualified_name.as_str(), n.id.as_str()))
                })
                .collect();
            rows.sort();
            rows.dedup();
            for (name, id) in rows {
                let text = name
                    .replace('\\', "\\\\")
                    .replace('[', "\\[")
                    .replace(']', "\\]");
                match pages.get(id) {
                    Some(page) => {
                        let target = page.to_string_lossy().replace('\\', "/");
                        out.push_str(&format!("- [{text}](<../{target}>)\n"));
                    }
                    None => out.push_str(&format!("- {text}\n")),
                }
            }
        }
        _ => out.push_str("_none_\n"),
    }
}

fn yaml_escape(s: &str) -> String {
    if s.chars().any(|c| {
        matches!(
            c,
            ':' | '#'
                | '{'
                | '}'
                | '['
                | ']'
                | ','
                | '&'
                | '*'
                | '?'
                | '|'
                | '>'
                | '!'
                | '%'
                | '@'
                | '`'
        )
    }) || s.contains('\n')
        || s.is_empty()
    {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        s.to_string()
    }
}

/// Validation report for an on-disk Open Knowledge Format (OKF) bundle.
#[derive(Debug, Clone, Default)]
pub struct OkfValidateReport {
    pub ok: bool,
    pub missing_index: bool,
    pub dangling_links: Vec<String>,
    pub pages: usize,
}

pub fn validate_okf_bundle(out_dir: &Path) -> Result<OkfValidateReport, String> {
    if !out_dir.is_dir() {
        return Err(format!(
            "OKF bundle directory missing: {}",
            out_dir.display()
        ));
    }
    let mut report = OkfValidateReport {
        missing_index: !out_dir.join("index.md").is_file(),
        ..OkfValidateReport::default()
    };

    let mut pages = Vec::new();
    collect_md_files(out_dir, &mut pages)?;
    report.pages = pages
        .iter()
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name != "index.md" && name != "README.md"
        })
        .count();

    for page in &pages {
        let rel = page
            .strip_prefix(out_dir)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let content = std::fs::read_to_string(page).map_err(|e| e.to_string())?;
        let from_dir = page.parent().unwrap_or(out_dir);
        for target in extract_md_links(&content) {
            if target.starts_with("http://")
                || target.starts_with("https://")
                || target.starts_with('#')
                || target.starts_with("mailto:")
            {
                continue;
            }
            let clean = target.split('#').next().unwrap_or(target.as_str());
            if clean.is_empty() {
                continue;
            }
            let resolved = from_dir.join(clean);
            if !resolved.is_file() {
                report.dangling_links.push(format!("{rel} → {target}"));
            }
        }
    }

    report.dangling_links.sort();
    report.dangling_links.dedup();
    if report.dangling_links.len() > 100 {
        report.dangling_links.truncate(100);
    }
    report.ok = !report.missing_index && report.dangling_links.is_empty();
    Ok(report)
}

/// Markdown files under `dir`. Symlinks are skipped, never followed: the
/// stale-page cleanup deletes what this returns, so a linked folder must
/// not reach outside `dir`, and a link loop must not recurse forever.
fn collect_md_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            collect_md_files(&path, out)?;
        } else if kind.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            out.push(path);
        }
    }
    Ok(())
}

/// Link targets in `content`: `](<target>)` (which may hold `)`) and
/// plain `](target)`.
fn extract_md_links(content: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut rest = content;
    while let Some(at) = rest.find("](") {
        let after = &rest[at + 2..];
        let (target, used) = if let Some(inner) = after.strip_prefix('<') {
            match inner.find(">)") {
                Some(end) => (&inner[..end], end + 3),
                None => break,
            }
        } else {
            match after.find(')') {
                Some(end) => (&after[..end], end + 1),
                None => break,
            }
        };
        links.push(target.to_string());
        rest = &after[used..];
    }
    links
}

/// Publish an OKF bundle into a git wiki clone (Azure DevOps Wiki or any git remote).
#[derive(Debug, Clone, Default)]
pub struct OkfPublishOptions {
    pub dry_run: bool,
    /// Skip git push (still commit locally when not dry_run).
    pub no_push: bool,
}

#[derive(Debug, Clone)]
pub struct OkfPublishReport {
    pub wiki_action: String,
    pub subdir: PathBuf,
    pub files_copied: usize,
    pub committed: bool,
    pub pushed: bool,
    pub dry_run: bool,
}

pub fn publish_okf_wiki(
    project_root: &Path,
    bundle_dir: &Path,
    opts: &OkfPublishOptions,
) -> Result<OkfPublishReport, String> {
    let cfg = OkfConfig::load(project_root);
    if !cfg.azdo_wiki.enabled && opts.dry_run {
        // allow dry-run preview even when disabled, but warn via action string
    } else if !cfg.azdo_wiki.enabled {
        return Err(
            "OKF wiki publish is disabled. Set ax.json okf.azdoWiki.enabled=true and okf.azdoWiki.remote"
                .into(),
        );
    }
    if cfg.azdo_wiki.remote.trim().is_empty() {
        return Err(
            "okf.azdoWiki.remote is empty — set a git URL for the Azure DevOps Wiki (or any wiki remote)"
                .into(),
        );
    }
    if !bundle_dir.is_dir() {
        return Err(format!(
            "OKF bundle missing at {} — run ax export okf first",
            bundle_dir.display()
        ));
    }

    let wiki_local = cfg.wiki_local_checked(project_root)?;
    let dest = cfg.wiki_subdir_checked(&wiki_local)?;
    check_remote(&cfg.azdo_wiki.remote)?;

    if opts.dry_run {
        let mut files_copied = 0usize;
        count_md_files(bundle_dir, &mut files_copied)?;
        return Ok(OkfPublishReport {
            wiki_action: "dry-run".into(),
            subdir: dest,
            files_copied,
            committed: false,
            pushed: false,
            dry_run: true,
        });
    }

    // Git for Windows cannot create or work in a `\\?\` path, which a
    // canonicalized project root carries; git gets the plain form.
    let git_dir = for_git(&wiki_local);
    let wiki_action = sync_wiki_repo(&cfg.azdo_wiki.remote, &git_dir)?;
    // The clone now exists; check again so a link inside it cannot redirect
    // the delete below.
    let dest = cfg.wiki_subdir_checked(&wiki_local)?;
    if dest.exists() {
        std::fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let files_copied = copy_dir_md(bundle_dir, &dest)?;

    let status = git()
        .current_dir(&git_dir)
        .args(["add", "-A", "--"])
        .arg(dest.strip_prefix(&wiki_local).map_err(|e| e.to_string())?)
        .status()
        .map_err(|e| format!("git add failed: {e}"))?;
    if !status.success() {
        return Err("git add failed for OKF wiki publish".into());
    }

    let diff = git()
        .current_dir(&git_dir)
        .args(["diff", "--cached", "--quiet"])
        .status()
        .map_err(|e| format!("git diff failed: {e}"))?;
    let has_changes = !diff.success();

    let mut committed = false;
    if has_changes {
        let status = git()
            .current_dir(&git_dir)
            .args(["commit", "-m", &cfg.azdo_wiki.commit_message])
            .status()
            .map_err(|e| format!("git commit failed: {e}"))?;
        if !status.success() {
            return Err("git commit failed for OKF wiki publish".into());
        }
        committed = true;
    }

    let mut pushed = false;
    if committed && !opts.no_push {
        let status = git()
            .current_dir(&git_dir)
            .args(["push"])
            .status()
            .map_err(|e| format!("git push failed: {e}"))?;
        if !status.success() {
            return Err(
                "git push failed — check credentials for the wiki remote (no secrets stored in ax)"
                    .into(),
            );
        }
        pushed = true;
    }

    Ok(OkfPublishReport {
        wiki_action,
        subdir: dest,
        files_copied,
        committed,
        pushed,
        dry_run: false,
    })
}

/// `path` without the Windows verbatim prefix (`\\?\C:\…` becomes `C:\…`,
/// `\\?\UNC\server\share` becomes `\\server\share`). Other paths are unchanged.
fn for_git(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// `git` with credential prompts off, so a missing login fails instead of
/// waiting for input that never comes.
fn git() -> Command {
    let mut cmd = Command::new("git");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd
}

/// The remote comes from the project's ax.json; a value that starts with `-`
/// would be read by git as an option.
fn check_remote(remote: &str) -> Result<(), String> {
    if remote.trim_start().starts_with('-') {
        return Err(format!(
            "okf.azdoWiki.remote {remote:?} is not allowed: it must not start with '-'"
        ));
    }
    Ok(())
}

fn sync_wiki_repo(remote: &str, local: &Path) -> Result<String, String> {
    check_remote(remote)?;
    if !local.exists() {
        if let Some(parent) = local.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let status = git()
            .args(["clone", "--", remote])
            .arg(local)
            .status()
            .map_err(|e| format!("git clone failed: {e}"))?;
        if !status.success() {
            return Err(format!("git clone failed for {remote}"));
        }
        return Ok("cloned".into());
    }
    let output = git()
        .current_dir(local)
        .args(["pull", "--ff-only"])
        .output()
        .map_err(|e| format!("git pull failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git pull failed: {stderr}"));
    }
    Ok("pulled".into())
}

fn copy_dir_md(src: &Path, dest: &Path) -> Result<usize, String> {
    let mut count = 0usize;
    for entry in walkdir_simple(src)? {
        let rel = entry
            .strip_prefix(src)
            .map_err(|e| e.to_string())?
            .to_path_buf();
        let target = dest.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::copy(&entry, &target).map_err(|e| e.to_string())?;
            count += 1;
        }
    }
    Ok(count)
}

fn count_md_files(dir: &Path, count: &mut usize) -> Result<(), String> {
    for entry in walkdir_simple(dir)? {
        if entry.is_file() {
            *count += 1;
        }
    }
    Ok(())
}

fn walkdir_simple(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            out.push(path.clone());
            if path.is_dir() {
                walk(&path, out)?;
            }
        }
        Ok(())
    }
    walk(root, &mut out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_gets_paths_without_the_windows_verbatim_prefix() {
        assert_eq!(
            for_git(Path::new(r"\\?\C:\proj\.ax\wiki-okf")),
            PathBuf::from(r"C:\proj\.ax\wiki-okf")
        );
        assert_eq!(
            for_git(Path::new(r"\\?\UNC\server\share\wiki")),
            PathBuf::from(r"\\server\share\wiki")
        );
        assert_eq!(
            for_git(Path::new("/home/me/proj/.ax/wiki-okf")),
            PathBuf::from("/home/me/proj/.ax/wiki-okf")
        );
    }
    use ax_types::Language;

    fn sample_node(id: &str, name: &str, kind: NodeKind) -> Node {
        Node {
            id: id.into(),
            kind,
            name: name.into(),
            qualified_name: format!("demo::{name}"),
            file_path: "src/demo.rs".into(),
            language: Language::Rust,
            start_line: 1,
            end_line: 10,
            start_column: 0,
            end_column: 0,
            docstring: None,
            signature: Some(format!("fn {name}()")),
            visibility: None,
            is_exported: Some(true),
            is_async: None,
            is_static: None,
            is_abstract: None,
            decorators: None,
            type_parameters: None,
            return_type: None,
            updated_at: 0,
        }
    }

    #[test]
    fn page_paths_never_share_a_page_when_a_hashed_name_is_already_taken() {
        let first = sample_node("id-a", "foo", NodeKind::Function);
        let dup = sample_node("id-b", "foo", NodeKind::Function);
        // A symbol whose plain name equals the hashed name `dup` would get.
        let generated = sample_node(
            "id-c",
            &format!("foo_{}", short_hash("id-b")),
            NodeKind::Function,
        );
        let symbols = [&first, &generated, &dup];
        let pages = page_paths(&symbols);
        let unique: HashSet<String> = pages
            .values()
            .map(|p| p.to_string_lossy().to_lowercase())
            .collect();
        assert_eq!(unique.len(), 3, "{pages:?}");
    }

    #[test]
    fn dot_ax_json_is_read_when_ax_json_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(".ax.json"), r#"{"okf":{"outDir":"kb"}}"#).unwrap();
        assert_eq!(OkfConfig::load(tmp.path()).out_dir, "kb");
    }

    #[test]
    fn dot_ax_json_is_read_when_ax_json_does_not_parse() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("ax.json"), "{ not json").unwrap();
        std::fs::write(tmp.path().join(".ax.json"), r#"{"okf":{"outDir":"kb"}}"#).unwrap();
        assert_eq!(OkfConfig::load(tmp.path()).out_dir, "kb");
    }

    #[test]
    fn export_and_validate_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join("ax.json"),
            r#"{"okf":{"outDir":"knowledge","enabled":true}}"#,
        )
        .unwrap();

        let a = sample_node("fn:a", "alpha", NodeKind::Function);
        let b = sample_node("fn:b", "beta", NodeKind::Function);
        let nodes = vec![a.clone(), b.clone()];
        let edges = vec![Edge {
            source: a.id.clone(),
            target: b.id.clone(),
            kind: EdgeKind::Calls,
            metadata: None,
            line: Some(2),
            column: None,
            provenance: None,
            confidence: None,
        }];

        let report = export_okf_bundle(root, &nodes, &edges, &OkfExportOptions::default()).unwrap();
        assert_eq!(report.exported, 2);
        assert!(report.out_dir.join("index.md").is_file());

        let v = validate_okf_bundle(&report.out_dir).unwrap();
        assert!(v.ok, "dangling={:?}", v.dangling_links);
        assert_eq!(v.pages, 2);
    }

    #[test]
    fn config_loads_relative_out_dir() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("ax.json"),
            r#"{"okf":{"outDir":"docs/okf","azdoWiki":{"enabled":false,"remote":""}}}"#,
        )
        .unwrap();
        let cfg = OkfConfig::load(tmp.path());
        assert_eq!(cfg.out_dir, "docs/okf");
        assert!(!cfg.azdo_wiki.enabled);
    }

    #[test]
    fn publish_dry_run_requires_remote() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("ax.json"),
            r#"{"okf":{"azdoWiki":{"enabled":true,"remote":""}}}"#,
        )
        .unwrap();
        let bundle = tmp.path().join("knowledge");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("index.md"), "# ok\n").unwrap();
        let err = publish_okf_wiki(
            tmp.path(),
            &bundle,
            &OkfPublishOptions {
                dry_run: true,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(err.contains("remote"));
    }

    #[test]
    fn sanitize_handles_multiline_and_long_names() {
        let long = format!("docs/examples/pipeline.yml::steps:\n{}\n", "x".repeat(400));
        let stem = sanitize(&long);
        assert!(stem.chars().count() <= MAX_CONCEPT_STEM);
        assert!(!stem.contains('\n'));
        assert!(!stem.contains('/'));
        assert_eq!(sanitize("CON"), "_CON");
        assert_eq!(sanitize("foo/bar:baz"), "foo_bar_baz");
        // Stable for the same input
        assert_eq!(sanitize(&long), stem);
    }

    #[test]
    fn export_survives_windows_hostile_qualified_names() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join("ax.json"),
            r#"{"okf":{"outDir":"knowledge","enabled":true}}"#,
        )
        .unwrap();

        let mut n = sample_node("var:yaml", "steps", NodeKind::Variable);
        n.qualified_name = format!(
            "docs/examples/azure-pipelines-ship.yml::steps:\n{}\n- bash: |\n    ax ship --ci",
            "  - checkout: self\n".repeat(30)
        );
        n.name = n.qualified_name.clone();
        let report = export_okf_bundle(root, &[n], &[], &OkfExportOptions::default()).unwrap();
        assert_eq!(report.exported, 1);
        let pages: Vec<_> = std::fs::read_dir(report.out_dir.join("variable"))
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(pages.len(), 1);
        let name = pages[0].file_name().to_string_lossy().into_owned();
        assert!(name.ends_with(".md"));
        assert!(name.len() < 255);
    }

    fn git_ok(args: &[&str], dir: &Path) {
        let st = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git runs");
        assert!(st.status.success(), "git {args:?}: {st:?}");
    }

    /// A project whose wiki remote is a local bare repository, plus a bundle.
    fn wiki_project(okf_wiki: &str) -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("proj");
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        std::fs::write(root.join(".ax/ax.db"), "keep").unwrap();
        let remote = tmp.path().join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        git_ok(&["init", "--bare", "-q"], &remote);
        let wiki = okf_wiki.replace("REMOTE", &remote.display().to_string().replace('\\', "/"));
        std::fs::write(
            root.join("ax.json"),
            format!(r#"{{"okf":{{"azdoWiki":{wiki}}}}}"#),
        )
        .unwrap();
        let bundle = root.join(".ax/knowledge");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("index.md"), "# ok\n").unwrap();
        (tmp, root)
    }

    #[test]
    fn publish_refuses_subdir_that_climbs_out_of_the_wiki_clone() {
        for subdir in ["..", "../..", ".", "a/../..", ".git", "/etc"] {
            let (_tmp, root) = wiki_project(&format!(
                r#"{{"enabled":true,"remote":"REMOTE","subdir":"{subdir}"}}"#
            ));
            let opts = OkfPublishOptions {
                dry_run: false,
                no_push: true,
            };
            let res = publish_okf_wiki(&root, &root.join(".ax/knowledge"), &opts);
            assert!(res.is_err(), "subdir {subdir:?} must be refused");
            assert!(
                root.join(".ax/ax.db").is_file(),
                "subdir {subdir:?} deleted .ax"
            );
        }
    }

    #[test]
    fn publish_refuses_local_clone_outside_the_project() {
        let (tmp, root) =
            wiki_project(r#"{"enabled":true,"remote":"REMOTE","local":"../outside"}"#);
        let opts = OkfPublishOptions {
            dry_run: false,
            no_push: true,
        };
        assert!(publish_okf_wiki(&root, &root.join(".ax/knowledge"), &opts).is_err());
        assert!(!tmp.path().join("outside").exists());
    }

    #[test]
    fn export_refuses_out_dir_outside_the_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("proj");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("ax.json"), r#"{"okf":{"outDir":"../escaped"}}"#).unwrap();
        let n = sample_node("fn:a", "a", NodeKind::Function);
        assert!(export_okf_bundle(&root, &[n], &[], &OkfExportOptions::default()).is_err());
        assert!(!tmp.path().join("escaped").exists());
    }

    #[test]
    fn out_dir_checked_refuses_absolute_and_parent_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("proj");
        std::fs::create_dir_all(&root).unwrap();
        for bad in ["/abs/okf", "../x", "a/../../x"] {
            let body = serde_json::json!({ "okf": { "outDir": bad } }).to_string();
            std::fs::write(root.join("ax.json"), body).unwrap();
            let cfg = OkfConfig::load(&root);
            assert!(cfg.out_dir_checked(&root).is_err(), "{bad} was accepted");
        }
        std::fs::write(root.join("ax.json"), r#"{"okf":{"outDir":"docs/okf"}}"#).unwrap();
        let cfg = OkfConfig::load(&root);
        assert_eq!(cfg.out_dir_checked(&root).unwrap(), root.join("docs/okf"));
    }

    #[test]
    fn publish_refuses_remote_that_looks_like_a_git_option() {
        let (tmp, root) = wiki_project(
            r#"{"enabled":true,"remote":"--upload-pack=touch pwned","local":".ax/wiki"}"#,
        );
        let opts = OkfPublishOptions {
            dry_run: false,
            no_push: true,
        };
        let err = publish_okf_wiki(&root, &root.join(".ax/knowledge"), &opts).unwrap_err();
        assert!(err.contains("must not start with '-'"), "{err}");
        assert!(!root.join(".ax/wiki").exists());
        assert!(!tmp.path().join("pwned").exists());
    }

    #[test]
    fn publish_clones_a_valid_remote_into_the_configured_subdir() {
        let (_tmp, root) =
            wiki_project(r#"{"enabled":true,"remote":"REMOTE","subdir":"docs/okf"}"#);
        let opts = OkfPublishOptions {
            dry_run: false,
            no_push: true,
        };
        // The commit may fail without a git identity; the copy happens first.
        let _ = publish_okf_wiki(&root, &root.join(".ax/knowledge"), &opts);
        assert!(root.join(".ax/wiki-okf/docs/okf/index.md").is_file());
        assert!(root.join(".ax/wiki-okf/.git").is_dir());
        assert!(root.join(".ax/ax.db").is_file());
    }

    fn enabled_project() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("ax.json"),
            r#"{"okf":{"outDir":"knowledge","enabled":true}}"#,
        )
        .unwrap();
        tmp
    }

    fn calls(source: &str, target: &str) -> Edge {
        Edge {
            source: source.into(),
            target: target.into(),
            kind: EdgeKind::Calls,
            metadata: None,
            line: None,
            column: None,
            provenance: None,
            confidence: None,
        }
    }

    #[test]
    fn same_named_symbols_get_their_own_pages_and_links() {
        let tmp = enabled_project();
        let a = sample_node("fn:a", "new", NodeKind::Function);
        let b = sample_node("fn:b", "new", NodeKind::Function);
        let mut c = sample_node("fn:c", "Run", NodeKind::Function);
        let mut d = sample_node("fn:d", "run", NodeKind::Function);
        c.qualified_name = "demo::Run".into();
        d.qualified_name = "demo::run".into();
        let caller = sample_node("fn:caller", "caller", NodeKind::Function);
        let nodes = vec![a, b, c, d, caller];
        let edges = vec![calls("fn:caller", "fn:a"), calls("fn:caller", "fn:b")];
        let report =
            export_okf_bundle(tmp.path(), &nodes, &edges, &OkfExportOptions::default()).unwrap();
        assert_eq!(report.exported, 5);
        let v = validate_okf_bundle(&report.out_dir).unwrap();
        assert_eq!(v.pages, 5, "every exported symbol needs its own page");
        assert!(v.ok, "dangling={:?}", v.dangling_links);
        let caller_page =
            std::fs::read_to_string(report.out_dir.join("function").join("demo__caller.md"))
                .unwrap();
        assert_eq!(caller_page.matches("](").count(), 2, "{caller_page}");
    }

    #[test]
    fn a_new_export_removes_pages_of_deleted_symbols_only() {
        let tmp = enabled_project();
        let a = sample_node("fn:a", "alpha", NodeKind::Function);
        let b = sample_node("fn:b", "beta", NodeKind::Function);
        let report = export_okf_bundle(
            tmp.path(),
            &[a.clone(), b],
            &[],
            &OkfExportOptions::default(),
        )
        .unwrap();
        let mine = report.out_dir.join("function").join("notes.md");
        std::fs::write(&mine, "my own notes\n").unwrap();
        let report =
            export_okf_bundle(tmp.path(), &[a], &[], &OkfExportOptions::default()).unwrap();
        let v = validate_okf_bundle(&report.out_dir).unwrap();
        assert!(!report
            .out_dir
            .join("function")
            .join("demo__beta.md")
            .exists());
        assert!(mine.exists(), "a file ax did not write must stay");
        assert_eq!(v.pages, 2);
    }

    #[test]
    fn links_survive_parentheses_and_brackets_in_names() {
        let tmp = enabled_project();
        let mut route = sample_node("route:shop", "page", NodeKind::Route);
        route.qualified_name = "app/(shop)/page [id]".into();
        let caller = sample_node("fn:caller", "caller", NodeKind::Function);
        let report = export_okf_bundle(
            tmp.path(),
            &[route, caller],
            &[calls("fn:caller", "route:shop")],
            &OkfExportOptions::default(),
        )
        .unwrap();
        let v = validate_okf_bundle(&report.out_dir).unwrap();
        assert!(v.ok, "dangling={:?}", v.dangling_links);
    }

    #[cfg(unix)]
    #[test]
    fn stale_page_cleanup_never_follows_a_symlinked_folder() {
        let outside = tempfile::tempdir().unwrap();
        let page = format!("---\n{OKF_PAGE_MARK}---\nold\n");
        let foreign = outside.path().join("concepts").join("x.md");
        std::fs::create_dir_all(foreign.parent().unwrap()).unwrap();
        std::fs::write(&foreign, &page).unwrap();
        let out = tempfile::tempdir().unwrap();
        let out_dir = out.path().to_path_buf();
        std::os::unix::fs::symlink(outside.path(), out_dir.join("linked")).unwrap();
        // A loop back to the output folder must not recurse forever.
        std::os::unix::fs::symlink(&out_dir, out_dir.join("loop")).unwrap();
        let stale = out_dir.join("concepts").join("gone.md");
        std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
        std::fs::write(&stale, &page).unwrap();
        remove_stale_pages(&out_dir, &HashSet::new());
        assert!(foreign.exists(), "deleted a page outside the output folder");
        assert!(!stale.exists(), "a stale page inside the folder stays");
    }
}
