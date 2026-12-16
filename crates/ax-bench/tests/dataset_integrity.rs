//! Dataset integrity (round P15-C01a, SV-F02 and S10): the frozen fixture
//! and case files are what `FROZEN.json` says, every cited id exists, the
//! splits are disjoint, the per-category counts are the documented ones
//! (OD-39), every adjudicated id is present, and no held-out id or query
//! leaked into the bench's source, the scripts or the README.
//!
//! The held-out file is read only here, at test time, through the guarded
//! loader with the guard's value passed in (`load_cases_with_env`); no
//! process environment is set. The adjudication record is parsed at test
//! time for its case ids only. Nothing of either is printed: failures
//! report counts and ids, never queries.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ax_bench::frozen::{self, Frozen};
use ax_bench::load::{self, HELDOUT_ENV_VALUE};
use ax_bench::schema::{hash_bytes, Case, CaseFile, Split};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("the repository root")
}

fn bench_dir() -> PathBuf {
    repo_root().join("benchmarks").join("intelligence")
}

fn fixture_dir() -> PathBuf {
    bench_dir().join("fixture-v1")
}

fn frozen_file() -> Frozen {
    Frozen::load(&repo_root().join(frozen::FROZEN_FILE)).expect("FROZEN.json loads")
}

fn dev_cases() -> CaseFile {
    load::load_cases_with_env(&bench_dir().join("cases-dev-v1.json"), Split::Dev, None)
        .expect("the dev cases load")
}

/// The held-out cases, through the guard, with the guard's value passed in.
fn heldout_cases() -> CaseFile {
    load::load_cases_with_env(
        &bench_dir().join("cases-heldout-v1.json"),
        Split::Heldout,
        Some(HELDOUT_ENV_VALUE),
    )
    .expect("the held-out cases load through the guard")
}

fn hash_of(path: &Path) -> String {
    hash_bytes(&std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
}

/// Every file under `dir` (recursive), sorted.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => stack.push(path),
                Ok(kind) if kind.is_file() => out.push(path),
                _ => {}
            }
        }
    }
    out.sort();
    out
}

/// Text files only (anything that is not UTF-8 is skipped).
fn read_texts(paths: &[PathBuf]) -> Vec<(PathBuf, String)> {
    paths
        .iter()
        .filter_map(|path| {
            std::fs::read_to_string(path)
                .ok()
                .map(|text| (path.clone(), text))
        })
        .collect()
}

/// Lower case, whitespace collapsed, trailing punctuation dropped.
fn normalise_query(query: &str) -> String {
    query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .trim_end_matches(|c: char| c.is_ascii_punctuation())
        .to_string()
}

/// Every id a case cites: relevant, forbidden and latest.
fn cited(case: &Case) -> BTreeSet<&str> {
    case.relevant
        .iter()
        .chain(case.forbidden.iter())
        .chain(case.latest.iter())
        .map(String::as_str)
        .collect()
}

/// The fixture's code and file ids: every project's `repo/` and each
/// `changes/<c>/` directory hold files; an id exists when it is
/// - a path relative to one of those roots (`src/cli.rs`, `Cargo.toml`);
/// - `stem::name` where a `<stem>.rs` under a root declares the item
///   `name` (`fn`, `const`, `static`, `struct`, `enum`, `trait`, `type`,
///   `mod`), as a whole word;
/// - a bare `fn name` declared in a `.rs` file (`main`);
/// - or a whole token of a fixture text (`CALLGRAPH.md`, the record files),
///   never of `MANIFEST.json` or `FORMAT.md`: an id that is a substring of
///   the manifest, or a prefix of another id, is refused (C01a-F08).
struct CodeIndex {
    roots: Vec<PathBuf>,
    rust: Vec<(String, String)>,
    texts: Vec<String>,
}

impl CodeIndex {
    fn build(fixture: &Path) -> Self {
        let mut roots = Vec::new();
        let Ok(projects) = std::fs::read_dir(fixture) else {
            panic!("{} is not readable", fixture.display());
        };
        for project in projects.flatten() {
            let dir = project.path();
            if !dir.is_dir() {
                continue;
            }
            let repo = dir.join("repo");
            if repo.is_dir() {
                roots.push(repo);
            }
            if let Ok(changes) = std::fs::read_dir(dir.join("changes")) {
                for change in changes.flatten() {
                    if change.path().is_dir() {
                        roots.push(change.path());
                    }
                }
            }
        }
        let mut rust = Vec::new();
        for root in &roots {
            for path in files_under(root) {
                if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                    if let (Some(stem), Ok(text)) = (
                        path.file_stem().and_then(|s| s.to_str()),
                        std::fs::read_to_string(&path),
                    ) {
                        rust.push((stem.to_string(), text));
                    }
                }
            }
        }
        let texts = read_texts(&files_under(fixture))
            .into_iter()
            .filter(|(path, _)| {
                let name = path.file_name().and_then(|n| n.to_str());
                !name.is_some_and(|name| DESCRIBES_THE_FIXTURE.contains(&name))
            })
            .map(|(_, text)| text)
            .collect();
        Self { roots, rust, texts }
    }

    fn contains(&self, id: &str) -> bool {
        if id.trim().is_empty() {
            return false;
        }
        if self.roots.iter().any(|root| root.join(id).is_file()) {
            return true;
        }
        if let Some((stem, name)) = id.split_once("::") {
            if self
                .rust
                .iter()
                .any(|(s, text)| s == stem && declares(text, ITEM_KEYWORDS, name))
            {
                return true;
            }
        }
        if self
            .rust
            .iter()
            .any(|(_, text)| declares(text, &["fn"], id))
        {
            return true;
        }
        self.texts.iter().any(|text| has_token(text, id))
    }
}

/// Fixture files that describe the fixture rather than hold its records.
const DESCRIBES_THE_FIXTURE: [&str; 2] = ["MANIFEST.json", "FORMAT.md"];

/// The item keywords a `stem::name` id may name.
const ITEM_KEYWORDS: &[&str] = &[
    "fn", "const", "static", "struct", "enum", "trait", "type", "mod",
];

/// Whether `c` may be part of a cited id.
fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '#' | '@' | '.' | '/')
}

/// Whether `c` may be part of a Rust identifier.
fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `text` holds `id` as a whole token: no id character right
/// before it, and none right after it, except a `.` or `:` that ends a
/// sentence or a label (followed by a non-id character or the end).
fn has_token(text: &str, id: &str) -> bool {
    text.match_indices(id).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let mut after = text[at + id.len()..].chars();
        let next = after.next();
        let following = after.next();
        let before_ok = before.is_none_or(|c| !is_id_char(c));
        let after_ok = match next {
            None => true,
            Some(c) if !is_id_char(c) => true,
            Some('.' | ':') => following.is_none_or(|c| !is_id_char(c)),
            Some(_) => false,
        };
        before_ok && after_ok
    })
}

/// Whether `text` declares `name` after one of `keywords`: the keyword as
/// a whole word, whitespace, then `name` as a whole identifier.
fn declares(text: &str, keywords: &[&str], name: &str) -> bool {
    if name.is_empty() || !name.chars().all(is_ident_char) {
        return false;
    }
    text.match_indices(name).any(|(at, _)| {
        let after_ok = text[at + name.len()..]
            .chars()
            .next()
            .is_none_or(|c| !is_ident_char(c));
        let head = text[..at].trim_end_matches([' ', '\t']);
        let separated = head.len() < at;
        after_ok
            && separated
            && keywords.iter().any(|keyword| {
                head.ends_with(keyword)
                    && head[..head.len() - keyword.len()]
                        .chars()
                        .next_back()
                        .is_none_or(|c| !is_ident_char(c))
            })
    })
}

#[test]
fn cited_ids_match_whole_tokens_only() {
    let text = "see alpha-a-01 and `src/cli.rs`. Then run_once: done";
    assert!(has_token(text, "alpha-a-01"));
    assert!(has_token(text, "src/cli.rs"));
    assert!(has_token(text, "run_once"));
    // A prefix of another id, or a part of one, is refused.
    assert!(!has_token(text, "alpha-a-0"));
    assert!(!has_token(text, "a-01"));
    assert!(!has_token(text, "src/cli"));
    assert!(!has_token(text, "run"));
    let code = "pub fn run_once() {}\nconst LIMIT: u32 = 1;\nstruct Parser;";
    assert!(declares(code, &["fn"], "run_once"));
    assert!(!declares(code, &["fn"], "run"));
    assert!(declares(code, ITEM_KEYWORDS, "LIMIT"));
    assert!(declares(code, ITEM_KEYWORDS, "Parser"));
    assert!(!declares(code, ITEM_KEYWORDS, "Pars"));
    assert!(!declares("fun run_once", &["fn"], "run_once"));
}

#[test]
fn a_manifest_only_id_is_not_a_fixture_id() {
    let code = CodeIndex::build(&fixture_dir());
    // MANIFEST.json and FORMAT.md describe the fixture; their text never
    // makes an id exist.
    // `hash_algorithm` is a key of MANIFEST.json only.
    assert!(!code.contains("hash_algorithm"));
    assert!(!code.contains(""));
}

#[test]
fn fixture_manifest_hashes_verify() {
    let root = fixture_dir();
    let manifest = load::load_manifest(&root.join("MANIFEST.json")).expect("the manifest loads");
    load::verify_manifest(&root, &manifest).expect("every manifest hash verifies");
    assert!(manifest.synthetic);
}

#[test]
fn case_and_manifest_hashes_equal_the_freeze() {
    let frozen = frozen_file();
    for (what, path, expected) in [
        (
            "fixture manifest",
            fixture_dir().join("MANIFEST.json"),
            &frozen.fixture_manifest,
        ),
        (
            "dev cases",
            bench_dir().join("cases-dev-v1.json"),
            &frozen.cases_dev_v1,
        ),
        (
            "held-out cases",
            bench_dir().join("cases-heldout-v1.json"),
            &frozen.cases_heldout_v1,
        ),
    ] {
        let computed = hash_of(&path);
        assert!(
            frozen::hashes_equal(&computed, expected),
            "{what}: computed {computed}, frozen {expected}"
        );
    }
    // The gate file: checked once its hash is filled in at integration.
    if !frozen.gates_pending() {
        let computed = hash_of(&bench_dir().join("gates-v1.json"));
        assert!(
            frozen::hashes_equal(&computed, &frozen.gates_v1),
            "gates-v1.json: computed {computed}, frozen {}",
            frozen.gates_v1
        );
    }
}

#[test]
fn every_cited_id_exists_in_the_fixture() {
    let root = fixture_dir();
    let manifest = load::load_manifest(&root.join("MANIFEST.json")).unwrap();
    let fixture = load::load_fixture(&root, &manifest).expect("the fixture loads");
    let records = fixture.record_ids();
    let code = CodeIndex::build(&root);
    for (split, file) in [("dev", dev_cases()), ("held-out", heldout_cases())] {
        let mut missing: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for case in &file.cases {
            for id in cited(case) {
                if !records.contains(id) && !code.contains(id) {
                    missing
                        .entry(case.id.clone())
                        .or_default()
                        .push(id.to_string());
                }
            }
        }
        assert!(
            missing.is_empty(),
            "{split}: cited ids missing from the fixture: {missing:?}"
        );
    }
}

#[test]
fn dev_and_heldout_are_disjoint() {
    let dev = dev_cases();
    let heldout = heldout_cases();
    let dev_ids: BTreeSet<&str> = dev.cases.iter().map(|c| c.id.as_str()).collect();
    let shared_ids: Vec<&str> = heldout
        .cases
        .iter()
        .map(|c| c.id.as_str())
        .filter(|id| dev_ids.contains(id))
        .collect();
    assert!(shared_ids.is_empty(), "ids in both splits: {shared_ids:?}");
    let dev_queries: BTreeSet<String> = dev
        .cases
        .iter()
        .map(|c| normalise_query(&c.query))
        .collect();
    let shared_queries: Vec<&str> = heldout
        .cases
        .iter()
        .filter(|c| dev_queries.contains(&normalise_query(&c.query)))
        .map(|c| c.id.as_str())
        .collect();
    assert!(
        shared_queries.is_empty(),
        "held-out cases whose query is a dev query: {shared_queries:?}"
    );
}

#[test]
fn per_category_counts_match_the_documented_ones() {
    let dev = dev_cases();
    assert_eq!(dev.cases.len(), frozen::DEV_TOTAL);
    let heldout = heldout_cases();
    assert_eq!(heldout.cases.len(), frozen::HELDOUT_TOTAL);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for case in &heldout.cases {
        *counts.entry(case.category.as_str()).or_default() += 1;
    }
    for (category, documented) in frozen::HELDOUT_COUNTS {
        assert_eq!(
            counts.get(category).copied().unwrap_or(0),
            documented,
            "held-out category {category} (OD-39)"
        );
    }
    let documented: BTreeSet<&str> = frozen::HELDOUT_COUNTS.iter().map(|(c, _)| *c).collect();
    let unknown: Vec<&&str> = counts
        .keys()
        .filter(|c| !documented.contains(**c))
        .collect();
    assert!(unknown.is_empty(), "undocumented categories: {unknown:?}");
}

/// Whether `text` has the shape of a held-out case id: `h-<letters>-<digits>`.
fn is_heldout_id(text: &str) -> bool {
    let mut parts = text.split('-');
    let (Some(h), Some(kind), Some(number), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    h == "h"
        && !kind.is_empty()
        && kind.chars().all(|c| c.is_ascii_lowercase())
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
}

fn collect_heldout_ids(value: &serde_json::Value, out: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::String(text) if is_heldout_id(text) => {
            out.insert(text.clone());
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_heldout_ids(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                if is_heldout_id(key) {
                    out.insert(key.clone());
                }
                collect_heldout_ids(item, out);
            }
        }
        _ => {}
    }
}

#[test]
fn every_adjudicated_id_is_present_except_the_dropped_one() {
    let path = bench_dir().join("cases-heldout-v1.adjudication.json");
    let text = std::fs::read_to_string(&path).expect("the adjudication record is readable");
    let value: serde_json::Value =
        serde_json::from_str(&text).expect("the adjudication record is JSON");
    let mut adjudicated = BTreeSet::new();
    collect_heldout_ids(&value, &mut adjudicated);
    assert!(
        !adjudicated.is_empty(),
        "no case id in the adjudication record"
    );
    let heldout = heldout_cases();
    let present: BTreeSet<&str> = heldout.cases.iter().map(|c| c.id.as_str()).collect();
    let missing: Vec<&String> = adjudicated
        .iter()
        .filter(|id| !present.contains(id.as_str()))
        .filter(|id| !frozen::DROPPED_HELDOUT_IDS.contains(&id.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "adjudicated ids not in the held-out file: {missing:?}"
    );
    for dropped in frozen::DROPPED_HELDOUT_IDS {
        assert!(
            !present.contains(dropped),
            "{dropped} was dropped but is still in the held-out file"
        );
    }
}

#[test]
fn no_heldout_id_or_query_leaks_into_source_scripts_or_readme() {
    let root = repo_root();
    let mut files = files_under(&root.join("crates").join("ax-bench").join("src"));
    files.extend(files_under(&root.join("scripts")));
    files.push(bench_dir().join("README.md"));
    // Lower case, whitespace collapsed, once per file.
    let texts: Vec<(PathBuf, String)> = read_texts(&files)
        .into_iter()
        .map(|(path, text)| {
            let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
            (path, collapsed.to_lowercase())
        })
        .collect();
    assert!(!texts.is_empty());
    let heldout = heldout_cases();
    let mut leaks: Vec<String> = Vec::new();
    for case in &heldout.cases {
        let id = case.id.to_lowercase();
        let query = normalise_query(&case.query);
        for (path, text) in &texts {
            let id_hit = text.contains(&id);
            // Short queries could match ordinary prose; long ones cannot.
            let query_hit = query.len() >= 24 && text.contains(&query);
            if id_hit || query_hit {
                let what = if id_hit { "id" } else { "query" };
                // The case id is safe to name; the query never is.
                leaks.push(format!(
                    "{} ({what}) in {}",
                    case.id,
                    path.strip_prefix(&root).unwrap_or(path).display()
                ));
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "held-out data outside the case file: {leaks:?}"
    );
}
