//! The business-domain overlay ax builds itself from the code index, so the
//! Architecture map's Domain view needs no agent. Deterministic: no LLM, and
//! the same index gives the same overlay.
//!
//! - Domains are the areas of the code: the first folder of a path that says
//!   what the code is (`crates/ax-mcp/src/x.rs` → `ax-mcp`).
//! - Flows are a domain's entry points: functions nothing in the index calls
//!   that call at least two others, and API routes, ranked by how much code
//!   they reach.
//! - Steps are what a flow calls directly, in the order of the call sites,
//!   leaving out helpers called all over the code (`len`, `map`, `ok`).
//! - Tests are never flows, and their calls do not hide an entry point. Rust
//!   tests inside source files are found by `#[test]` or `#[cfg(test)]`.
//! - A cross-domain edge links two domains when a step of one lies in the other.
//!
//! An overlay an agent or a person saved in `.ax/domain-graph.json` with flows
//! in it wins over this one (see `graph_view::tool`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use sqlx::SqlitePool;

use super::domain::{DomainEdge, DomainGraph, DomainNode};

/// Folder names that say nothing about what the code is.
const NOISE: &[&str] = &[
    "crates", "packages", "src", "lib", "app", "apps", "source", "internal", "pkg", "web-ui", "ui",
    ".", "",
];
const MAX_DOMAINS: usize = 12;
const FLOWS_PER_DOMAIN: usize = 4;
const STEPS_PER_FLOW: usize = 6;
/// Reach is counted up to this many nodes; past it a root is "big enough".
const REACH_CAP: usize = 400;
const REACH_DEPTH: usize = 6;
/// A name defined this often says nothing as a step.
const COMMON_NAME: usize = 6;
/// Nor does a function called from this many places: `is_empty`, `map`,
/// `db_pool`, an icon component. Those are building blocks, not steps.
const HELPER_CALLS: usize = 30;

/// The area a file belongs to: its first meaningful folder, or `root`.
pub fn area_of(file_path: &str) -> String {
    let path = file_path.replace('\\', "/");
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    parts
        .into_iter()
        .find(|p| !NOISE.contains(&p.to_ascii_lowercase().as_str()))
        .unwrap_or("root")
        .to_string()
}

fn is_test(name: &str, file_path: &str) -> bool {
    let p = file_path.replace('\\', "/").to_ascii_lowercase();
    name.starts_with("test_")
        || p.contains("/tests/")
        || p.starts_with("tests/")
        || p.contains("/test/")
        || p.contains(".test.")
        || p.contains(".spec.")
        || p.contains("_test.")
        || p.contains("_tests.")
        || p.contains("/e2e/")
}

/// Where Rust tests sit in one source file: the line of `#[cfg(test)]` (tests
/// follow it by convention) and the lines holding a test attribute.
#[derive(Default)]
struct RustTests {
    cfg_test: Option<i64>,
    attrs: HashSet<i64>,
}

fn rust_tests(root: &Path, files: &BTreeSet<String>) -> HashMap<String, RustTests> {
    files
        .iter()
        .filter_map(|f| {
            let text = std::fs::read_to_string(root.join(f)).ok()?;
            let mut found = RustTests::default();
            for (i, line) in text.lines().enumerate() {
                let t = line.trim_start();
                let n = i as i64 + 1;
                if found.cfg_test.is_none() && t.starts_with("#[cfg(test)]") {
                    found.cfg_test = Some(n);
                }
                if t.starts_with("#[test]") || (t.starts_with("#[") && t.contains("::test")) {
                    found.attrs.insert(n);
                }
            }
            Some((f.clone(), found))
        })
        .collect()
}

impl RustTests {
    fn covers(&self, start_line: i64) -> bool {
        self.cfg_test.is_some_and(|c| start_line > c)
            || (1..=3).any(|d| self.attrs.contains(&(start_line - d)))
    }
}

struct Fn {
    name: String,
    kind: String,
    file_path: String,
    line: i64,
    area: String,
}

/// Build the overlay from the index behind `pool` for the project at `root`.
pub async fn generate(pool: &SqlitePool, root: &Path) -> anyhow::Result<DomainGraph> {
    let rows = sqlx::query_as::<_, (String, String, String, String, i64)>(
        "SELECT id, name, kind, file_path, start_line FROM nodes \
         WHERE kind IN ('function', 'method', 'route')",
    )
    .fetch_all(pool)
    .await?;
    let rust_files: BTreeSet<String> = rows
        .iter()
        .filter(|r| r.3.ends_with(".rs") && !is_test(&r.1, &r.3))
        .map(|r| r.3.clone())
        .collect();
    let root: PathBuf = root.to_path_buf();
    let rust = tokio::task::spawn_blocking(move || rust_tests(&root, &rust_files)).await?;
    let mut fns: HashMap<String, Fn> = HashMap::with_capacity(rows.len());
    let mut name_count: HashMap<String, usize> = HashMap::new();
    for (id, name, kind, file_path, line) in rows {
        *name_count.entry(name.clone()).or_default() += 1;
        if is_test(&name, &file_path) || rust.get(&file_path).is_some_and(|t| t.covers(line)) {
            continue;
        }
        let area = area_of(&file_path);
        fns.insert(
            id,
            Fn {
                name,
                kind,
                file_path,
                line,
                area,
            },
        );
    }

    let calls = sqlx::query_as::<_, (String, String, Option<i64>, Option<i64>)>(
        "SELECT source, target, line, col FROM edges WHERE kind = 'calls'",
    )
    .fetch_all(pool)
    .await?;
    let mut out: HashMap<&str, Vec<(i64, i64, &str)>> = HashMap::new();
    let mut called: HashSet<&str> = HashSet::new();
    for (source, target, line, col) in &calls {
        if source == target {
            continue;
        }
        let (Some((s, _)), Some((t, _))) = (fns.get_key_value(source), fns.get_key_value(target))
        else {
            continue;
        };
        out.entry(s.as_str())
            .or_default()
            .push((line.unwrap_or(0), col.unwrap_or(0), t.as_str()));
        called.insert(t.as_str());
    }
    for list in out.values_mut() {
        list.sort();
    }
    let mut calls_to: HashMap<&str, usize> = HashMap::new();
    for list in out.values() {
        for (_, _, t) in list {
            *calls_to.entry(*t).or_default() += 1;
        }
    }
    let helper = |id: &str| {
        name_count.get(fns[id].name.as_str()).copied().unwrap_or(0) >= COMMON_NAME
            || calls_to.get(id).copied().unwrap_or(0) >= HELPER_CALLS
    };

    // Entry points and the code they reach.
    let reach = |root: &str| -> usize {
        let mut seen: HashSet<&str> = HashSet::from([root]);
        let mut queue = VecDeque::from([(root, 0usize)]);
        while let Some((id, depth)) = queue.pop_front() {
            if depth >= REACH_DEPTH || seen.len() >= REACH_CAP {
                break;
            }
            for (_, _, next) in out.get(id).map(Vec::as_slice).unwrap_or_default() {
                if seen.insert(next) {
                    queue.push_back((next, depth + 1));
                }
            }
        }
        seen.len() - 1
    };
    let mut roots: BTreeMap<&str, Vec<(usize, &str)>> = BTreeMap::new();
    for (id, f) in &fns {
        let fan_out = out.get(id.as_str()).map_or(0, Vec::len);
        let entry = f.kind == "route" || (!called.contains(id.as_str()) && fan_out >= 2);
        if entry {
            roots
                .entry(f.area.as_str())
                .or_default()
                .push((reach(id), id.as_str()));
        }
    }

    // Domains: the areas with the most code reached from their entry points.
    let mut domains: Vec<(&str, Vec<(usize, &str)>)> = roots.into_iter().collect();
    for (_, list) in domains.iter_mut() {
        list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    }
    domains.sort_by(|a, b| {
        let weight =
            |l: &[(usize, &str)]| l.iter().take(FLOWS_PER_DOMAIN).map(|r| r.0).sum::<usize>();
        weight(&b.1).cmp(&weight(&a.1)).then_with(|| a.0.cmp(b.0))
    });
    domains.truncate(MAX_DOMAINS);
    let domain_ids: HashMap<&str, String> = domains
        .iter()
        .map(|(area, _)| (*area, format!("domain:{area}")))
        .collect();

    let mut graph = DomainGraph::empty();
    let mut cross: BTreeSet<(String, String)> = BTreeSet::new();
    for (area, list) in &domains {
        let domain_id = domain_ids[area].clone();
        let flows: Vec<&(usize, &str)> = list.iter().take(FLOWS_PER_DOMAIN).collect();
        let mut flow_names: HashMap<&str, usize> = HashMap::new();
        for (_, root) in &flows {
            *flow_names.entry(fns[*root].name.as_str()).or_default() += 1;
        }
        graph.nodes.push(DomainNode {
            id: domain_id.clone(),
            kind: "domain".into(),
            name: (*area).to_string(),
            summary: Some(format!(
                "{} entry point{} found in the call graph.",
                list.len(),
                if list.len() == 1 { "" } else { "s" }
            )),
            code_node_ids: Vec::new(),
        });
        for (reached, root) in flows {
            let f = &fns[*root];
            let flow_id = format!("flow:{root}");
            graph.nodes.push(DomainNode {
                id: flow_id.clone(),
                kind: "flow".into(),
                // Two flows named `run` read apart by their file.
                name: if flow_names[f.name.as_str()] > 1 {
                    let file = f
                        .file_path
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(&f.file_path);
                    format!("{} · {file}", f.name)
                } else {
                    f.name.clone()
                },
                summary: Some(format!(
                    "{}:{} · reaches {reached} functions",
                    f.file_path, f.line
                )),
                code_node_ids: vec![(*root).to_string()],
            });
            graph.edges.push(DomainEdge {
                source: domain_id.clone(),
                target: flow_id.clone(),
                kind: "contains_flow".into(),
                order: None,
            });
            let mut seen = HashSet::new();
            let steps = out
                .get(*root)
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .filter(|(_, _, t)| !helper(t) && seen.insert(*t))
                .take(STEPS_PER_FLOW);
            for (order, (_, _, callee)) in steps.enumerate() {
                let c = &fns[*callee];
                let step_id = format!("step:{root}>{callee}");
                graph.nodes.push(DomainNode {
                    id: step_id.clone(),
                    kind: "step".into(),
                    name: c.name.clone(),
                    summary: Some(format!("{}:{}", c.file_path, c.line)),
                    code_node_ids: vec![(*callee).to_string()],
                });
                graph.edges.push(DomainEdge {
                    source: flow_id.clone(),
                    target: step_id,
                    kind: "flow_step".into(),
                    order: Some((order + 1) as f64),
                });
                if c.area != *area {
                    if let Some(other) = domain_ids.get(c.area.as_str()) {
                        cross.insert((domain_id.clone(), other.clone()));
                    }
                }
            }
        }
    }
    for (source, target) in cross {
        graph.edges.push(DomainEdge {
            source,
            target,
            kind: "cross_domain".into(),
            order: None,
        });
    }
    graph.generated = true;
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_skips_folders_that_say_nothing() {
        assert_eq!(area_of("crates/ax-mcp/src/remote/server.rs"), "ax-mcp");
        assert_eq!(area_of("src/billing/invoice.ts"), "billing");
        assert_eq!(area_of("main.rs"), "root");
        assert_eq!(area_of("packages\\web\\src\\app.tsx"), "web");
    }

    #[test]
    fn rust_tests_inside_source_files_are_found() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("lib.rs"),
            "pub fn run() {}\n\n#[tokio::test]\nasync fn checks() {}\n\n#[cfg(test)]\nmod tests {\n    fn helper() {}\n}\n",
        )
        .unwrap();
        let found = rust_tests(dir.path(), &BTreeSet::from(["lib.rs".to_string()]));
        let t = &found["lib.rs"];
        assert!(!t.covers(1), "run");
        assert!(t.covers(4), "#[tokio::test] fn");
        assert!(t.covers(8), "after #[cfg(test)]");
    }

    #[test]
    fn tests_are_not_entry_points() {
        assert!(is_test("test_login", "src/auth.rs"));
        assert!(is_test("run", "crates/ax-cli/tests/cli.rs"));
        assert!(is_test("it", "web/src/a.test.ts"));
        assert!(!is_test("run", "src/main.rs"));
    }
}
