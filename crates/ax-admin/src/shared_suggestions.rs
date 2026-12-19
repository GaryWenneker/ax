//! Where a shared global location may already be on this computer, so that the
//! Shared sources blade can offer it instead of asking for a typed path: the
//! synced drives (Google Drive, OneDrive, Dropbox, iCloud Drive, Box) and the
//! folders on them, or in the home folder, that hold rules, skills or agents in
//! a layout `ax policy shared add` reads.
//!
//! The walk is bounded in depth, in folders read and in time, reads folder
//! names only (never a file's text) and skips hidden folders, so a slow
//! network drive cannot hold the blade up.

use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// At most this many folders are read in one walk, over all roots.
const MAX_VISITS: usize = 6_000;
/// At most this many found folders are offered.
const MAX_FOUND: usize = 25;
/// How long one walk may take.
const BUDGET: Duration = Duration::from_millis(2_500);
/// How deep the walk goes below a synced drive.
const DRIVE_DEPTH: usize = 4;
/// How deep the walk goes below the home folder.
const HOME_DEPTH: usize = 3;

/// Where rules, skills and agents of a shared location live, as `ax` reads them
/// (`ax_policy::shared::global_layout`): its own folders and the clients' folders.
const RULE_DIRS: &[&str] = &[
    "rules",
    ".agents/rules",
    ".cursor/rules",
    ".github/instructions",
];
const SKILL_DIRS: &[&str] = &[
    "skills",
    ".agents/skills",
    ".claude/skills",
    ".cursor/skills",
    ".github/skills",
];
const AGENT_DIRS: &[&str] = &[
    "agents",
    ".agents/agents",
    ".claude/agents",
    ".cursor/agents",
    ".github/agents",
    ".codex/agents",
];

/// Folders the walk never enters.
const SKIP: &[&str] = &[
    "node_modules",
    "target",
    "Library",
    "Applications",
    "Pictures",
    "Movies",
    "Music",
    "Photos",
    "vendor",
    "dist",
    "build",
];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// "Google Drive (me@example.com)", "iCloud Drive", "Dropbox".
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub name: String,
    pub path: String,
    /// The synced drive it is on; none for a folder in the home folder.
    pub drive: Option<String>,
    pub rules: usize,
    pub skills: usize,
    pub agents: usize,
    /// The folder is a git checkout: `ax policy shared add` reads it as a folder.
    pub git: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestions {
    pub drives: Vec<Drive>,
    pub folders: Vec<Found>,
    /// The walk stopped at its limit: there may be more.
    pub partial: bool,
}

/// The synced drives in `home`, in a fixed order.
pub fn drives(home: &Path) -> Vec<Drive> {
    let mut out = Vec::new();
    // macOS File Provider drives: ~/Library/CloudStorage/<Provider>-<account>.
    if let Ok(entries) = std::fs::read_dir(home.join("Library/CloudStorage")) {
        let mut found: Vec<Drive> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| {
                let raw = e.file_name().to_string_lossy().to_string();
                (!raw.starts_with('.')).then(|| Drive {
                    name: provider_name(&raw),
                    path: e.path().display().to_string(),
                })
            })
            .collect();
        found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        out.extend(found);
    }
    let icloud = home.join("Library/Mobile Documents/com~apple~CloudDocs");
    if icloud.is_dir() {
        out.push(Drive {
            name: "iCloud Drive".into(),
            path: icloud.display().to_string(),
        });
    }
    // Drives that sync into the home folder (Windows, Linux, older macOS clients).
    if let Ok(entries) = std::fs::read_dir(home) {
        let mut found: Vec<Drive> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| {
                let raw = e.file_name().to_string_lossy().to_string();
                home_drive_name(&raw).map(|name| Drive {
                    name,
                    path: e.path().display().to_string(),
                })
            })
            .collect();
        found.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        for d in found {
            if !out.iter().any(|o| o.path == d.path) {
                out.push(d);
            }
        }
    }
    out
}

/// "GoogleDrive-me@example.com" as "Google Drive (me@example.com)".
fn provider_name(raw: &str) -> String {
    let (provider, account) = match raw.split_once('-') {
        Some((p, a)) if !a.is_empty() => (p, Some(a)),
        _ => (raw, None),
    };
    let provider = match provider {
        "GoogleDrive" => "Google Drive",
        "OneDrive" => "OneDrive",
        "Dropbox" => "Dropbox",
        "Box" => "Box",
        "pCloud" => "pCloud",
        other => other,
    };
    match account {
        Some(a) => format!("{provider} ({a})"),
        None => provider.to_string(),
    }
}

/// A folder in the home folder that is a synced drive, by its name.
fn home_drive_name(raw: &str) -> Option<String> {
    match raw {
        "Dropbox" => Some("Dropbox".into()),
        "Google Drive" | "GoogleDrive" => Some("Google Drive".into()),
        "iCloudDrive" => Some("iCloud Drive".into()),
        "Box" | "Box Sync" => Some("Box".into()),
        "pCloud Drive" => Some("pCloud".into()),
        r if r == "OneDrive" => Some("OneDrive".into()),
        r if r.starts_with("OneDrive - ") || r.starts_with("OneDrive-") => Some(format!(
            "OneDrive ({})",
            r[8..].trim_start_matches([' ', '-'])
        )),
        r if r.starts_with("Dropbox (") => Some(r.to_string()),
        _ => None,
    }
}

/// Rules, skills and agents a folder holds in a layout `ax` reads; `None` when it holds none.
pub fn layout_counts(dir: &Path) -> Option<(usize, usize, usize)> {
    let files = |sub: &str| -> usize {
        std::fs::read_dir(dir.join(sub))
            .map(|it| {
                it.flatten()
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().to_lowercase();
                        e.path().is_file()
                            && (n.ends_with(".md") || n.ends_with(".mdc") || n.ends_with(".toml"))
                    })
                    .count()
            })
            .unwrap_or(0)
    };
    let skills = |sub: &str| -> usize {
        std::fs::read_dir(dir.join(sub))
            .map(|it| {
                it.flatten()
                    .filter(|e| e.path().join("SKILL.md").is_file())
                    .count()
            })
            .unwrap_or(0)
    };
    let rules: usize = RULE_DIRS.iter().map(|d| files(d)).sum();
    let skill_count: usize = SKILL_DIRS.iter().map(|d| skills(d)).sum();
    let agents: usize = AGENT_DIRS.iter().map(|d| files(d)).sum();
    (rules + skill_count + agents > 0).then_some((rules, skill_count, agents))
}

/// A folder name that says it is meant to be shared, for folders in the home
/// folder: there every project checkout has rules, so only these are offered.
fn sounds_shared(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "policy", "policies", "shared", "team", "rules", "skills", "agents",
    ]
    .iter()
    .any(|w| n.contains(w))
}

/// Walk the synced drives and the home folder for folders with a shared layout.
pub fn suggest(home: &Path) -> Suggestions {
    suggest_with(home, drives(home), BUDGET)
}

fn suggest_with(home: &Path, drives: Vec<Drive>, budget: Duration) -> Suggestions {
    let started = Instant::now();
    let mut visits = 0usize;
    let mut partial = false;
    let mut folders: Vec<Found> = Vec::new();
    let mut roots: Vec<(PathBuf, Option<String>, usize)> = drives
        .iter()
        .map(|d| (PathBuf::from(&d.path), Some(d.name.clone()), DRIVE_DEPTH))
        .collect();
    roots.push((home.to_path_buf(), None, HOME_DEPTH));
    let drive_paths: Vec<PathBuf> = drives.iter().map(|d| PathBuf::from(&d.path)).collect();

    'roots: for (root, drive, max_depth) in roots {
        let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::from([(root.clone(), 0)]);
        while let Some((dir, depth)) = queue.pop_front() {
            if visits >= MAX_VISITS || started.elapsed() > budget || folders.len() >= MAX_FOUND {
                partial = true;
                break 'roots;
            }
            visits += 1;
            if depth > 0 {
                let name = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let offered = drive.is_some() || sounds_shared(&name);
                if offered {
                    if let Some((rules, skills, agents)) = layout_counts(&dir) {
                        folders.push(Found {
                            name,
                            path: dir.display().to_string(),
                            drive: drive.clone(),
                            rules,
                            skills,
                            agents,
                            git: dir.join(".git").exists(),
                        });
                        // A shared location is one whole: its own rules/ are not offered again.
                        continue;
                    }
                }
            }
            if depth >= max_depth {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<PathBuf> = entries
                .flatten()
                .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    !n.starts_with('.') && !SKIP.contains(&n.as_str())
                })
                .map(|e| e.path())
                // The home walk leaves the drives to their own walk.
                .filter(|p| drive.is_some() || !drive_paths.iter().any(|d| p == d))
                .collect();
            children.sort();
            queue.extend(children.into_iter().map(|p| (p, depth + 1)));
        }
    }
    Suggestions {
        drives,
        folders,
        partial,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }

    #[test]
    fn provider_folders_get_readable_names() {
        assert_eq!(
            provider_name("GoogleDrive-me@example.com"),
            "Google Drive (me@example.com)"
        );
        assert_eq!(provider_name("OneDrive-Personal"), "OneDrive (Personal)");
        assert_eq!(provider_name("Dropbox"), "Dropbox");
        assert_eq!(
            home_drive_name("OneDrive - Contoso").as_deref(),
            Some("OneDrive (Contoso)")
        );
        assert_eq!(home_drive_name("Documents"), None);
    }

    #[test]
    fn drives_are_found_in_cloud_storage_icloud_and_home() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::create_dir_all(home.join("Library/CloudStorage/GoogleDrive-a@b.c")).unwrap();
        std::fs::create_dir_all(home.join("Library/Mobile Documents/com~apple~CloudDocs")).unwrap();
        std::fs::create_dir_all(home.join("Dropbox")).unwrap();
        std::fs::create_dir_all(home.join("Projects")).unwrap();
        let names: Vec<_> = drives(home).into_iter().map(|d| d.name).collect();
        assert_eq!(names, ["Google Drive (a@b.c)", "iCloud Drive", "Dropbox"]);
    }

    #[test]
    fn layout_counts_rules_skills_and_agents() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(layout_counts(root), None);
        touch(&root.join("rules/a.md"));
        touch(&root.join(".cursor/rules/b.mdc"));
        touch(&root.join("skills/deploy/SKILL.md"));
        std::fs::create_dir_all(root.join("skills/empty")).unwrap();
        touch(&root.join(".claude/agents/reviewer.md"));
        touch(&root.join("rules/notes.txt"));
        assert_eq!(layout_counts(root), Some((2, 1, 1)));
    }

    #[test]
    fn a_policy_folder_on_a_drive_is_found_and_a_project_in_home_only_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let drive = home.join("Library/CloudStorage/GoogleDrive-a@b.c");
        touch(&drive.join("My Drive/Team/ax/rules/style.md"));
        touch(&drive.join("My Drive/Team/ax/rules/nested/rules/x.md"));
        // A project checkout in home: has rules, but its name does not say "shared".
        touch(&home.join("code/app/.cursor/rules/a.mdc"));
        // A folder in home whose name says so.
        touch(&home.join("work/team-policy/skills/release/SKILL.md"));
        // Hidden and skipped folders are not entered.
        touch(&home.join(".config/team-policy/rules/a.md"));
        touch(&home.join("node_modules/policy/rules/a.md"));
        let s = suggest_with(home, drives(home), Duration::from_secs(10));
        let paths: Vec<_> = s.folders.iter().map(|f| f.path.clone()).collect();
        assert_eq!(
            paths,
            [
                drive.join("My Drive/Team/ax").display().to_string(),
                home.join("work/team-policy").display().to_string(),
            ],
            "{paths:?}"
        );
        assert_eq!(s.folders[0].drive.as_deref(), Some("Google Drive (a@b.c)"));
        assert_eq!(s.folders[0].rules, 1);
        assert_eq!(s.folders[1].drive, None);
        assert_eq!(s.folders[1].skills, 1);
        assert!(!s.partial);
    }

    #[test]
    fn the_walk_stops_at_its_budget() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        let s = suggest_with(dir.path(), Vec::new(), Duration::ZERO);
        assert!(s.partial);
    }
}
