//! Shared global locations: a folder (a synced drive) or a git repository
//! (a team policy repo cloned under `~/.ax/shared`) where colleagues put
//! agents, skills and rules for everyone, next to the policy in `~/.ax`.
//!
//! The list lives in `~/.ax/shared-sources.json`: names, folders and git
//! addresses only, never a credential. An address with a password or token in
//! it is refused. A git location is pulled (fast-forward only, no prompts) at
//! most every 15 minutes, or at once on request; when the pull fails, the
//! clone as it is keeps being read, so it works offline.
//!
//! Private and inactive policy (`policy-private`, `policy-inactive`) is never
//! opened, as in the repository route.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::shared::{Origin, SharedItem};

const FILE: &str = "shared-sources.json";
const PULL_EVERY_MS: i64 = 15 * 60 * 1000;
const GIT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_SOURCES: usize = 20;

/// One registered location.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SharedSource {
    pub id: String,
    pub name: String,
    /// `folder` or `git`.
    pub kind: String,
    /// The folder that is read: the folder itself, or the clone of a git location.
    pub path: PathBuf,
    /// For git: the address it is cloned from (no credentials).
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub added_at: i64,
    #[serde(default)]
    pub last_synced: Option<i64>,
    #[serde(default)]
    pub last_error: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SourcesFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    sources: Vec<SharedSource>,
}

/// A source as the catalogue shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceView {
    #[serde(flatten)]
    pub source: SharedSource,
    pub items: usize,
    pub exists: bool,
}

/// What `scan_all` found.
#[derive(Debug, Default)]
pub struct Scanned {
    pub items: Vec<SharedItem>,
    pub sources: Vec<SourceView>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn ax_home() -> Option<PathBuf> {
    ax_utils::paths::home_dir().map(|h| h.join(".ax"))
}

/// `~/.ax/shared-sources.json`.
pub fn sources_file() -> Option<PathBuf> {
    ax_home().map(|d| d.join(FILE))
}

fn load_from(file: &Path) -> SourcesFile {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_to(file: &Path, data: &SourcesFile) -> Result<(), String> {
    let dir = file.parent().ok_or("no folder for the sources file")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(data).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Every registered location.
pub fn list() -> Vec<SharedSource> {
    sources_file()
        .map(|f| load_from(&f).sources)
        .unwrap_or_default()
}

/// Refuse an address that carries a credential: `https://user:token@host`,
/// or a query with a token.
pub fn check_no_secret(location: &str) -> Result<(), String> {
    let lower = location.to_ascii_lowercase();
    if let Some(rest) = lower.split_once("://").map(|(_, r)| r) {
        let authority = rest.split('/').next().unwrap_or("");
        if let Some((user, _)) = authority.rsplit_once('@') {
            if user.contains(':') || user.len() > 20 {
                return Err(
                    "The address carries a password or token. Register it without one; git asks its own credential helper."
                        .into(),
                );
            }
        }
    }
    if ["token=", "access_token=", "private_token=", "password="]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Err("The address carries a token. Register it without one.".into());
    }
    Ok(())
}

/// A git address rather than a folder: a URL, `user@host:path`, or a folder
/// that is a bare repository.
fn is_git_address(location: &str) -> bool {
    if location.contains("://") {
        return true;
    }
    if let Some((left, right)) = location.split_once(':') {
        if left.contains('@') && !right.is_empty() && !location.starts_with('/') {
            return true;
        }
    }
    let p = Path::new(location);
    p.join("HEAD").is_file() && p.join("objects").is_dir() && !p.join(".git").exists()
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "shared".into()
    } else {
        out.chars().take(40).collect()
    }
}

fn name_from(location: &str) -> String {
    let last = location
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\', ':'])
        .next()
        .unwrap_or(location);
    last.trim_end_matches(".git").to_string()
}

/// Run git with no prompts and a time limit. Returns the error text on failure.
fn git_run(args: &[&str], dir: Option<&Path>) -> Result<(), String> {
    let mut cmd = Command::new("git");
    if let Some(d) = dir {
        cmd.arg("-C").arg(d);
    }
    cmd.args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "echo")
        .env("SSH_ASKPASS", "echo")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("git did not start: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                let mut err = String::new();
                if let Some(mut e) = child.stderr.take() {
                    use std::io::Read;
                    let _ = e.read_to_string(&mut err);
                }
                let line = err
                    .lines()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("git failed")
                    .trim()
                    .to_string();
                return Err(line);
            }
            Ok(None) if started.elapsed() > GIT_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("git took longer than 30 seconds".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Register a folder or a git address. A git address is cloned into
/// `~/.ax/shared/<id>`. Registering the same place twice returns the entry
/// that is there.
pub fn add(location: &str, name: Option<&str>) -> Result<SharedSource, String> {
    let file = sources_file().ok_or("no home folder")?;
    let home = ax_home().ok_or("no home folder")?;
    add_in(&file, &home.join("shared"), location, name)
}

fn add_in(
    file: &Path,
    clones: &Path,
    location: &str,
    name: Option<&str>,
) -> Result<SharedSource, String> {
    let location = location.trim();
    if location.is_empty() {
        return Err("Give a folder or a git address".into());
    }
    check_no_secret(location)?;
    let mut data = load_from(file);
    let git = is_git_address(location);
    let folder = if git {
        None
    } else {
        let p = Path::new(location);
        if !p.is_absolute() {
            return Err("Give the full path of the folder".into());
        }
        if !p.is_dir() {
            return Err(format!("{location} is not a folder"));
        }
        let canon = p.canonicalize().map_err(|e| e.to_string())?;
        if canon.parent().is_none() {
            return Err("The root of the disk is not a shared location".into());
        }
        if let Some(h) = ax_utils::paths::home_dir() {
            if h.canonicalize().ok().as_deref() == Some(canon.as_path()) {
                return Err("Your home folder is not a shared location".into());
            }
        }
        Some(canon)
    };
    if let Some(existing) = data.sources.iter().find(|s| match &folder {
        Some(f) => s.kind == "folder" && &s.path == f,
        None => s.remote.as_deref() == Some(location),
    }) {
        return Ok(existing.clone());
    }
    if data.sources.len() >= MAX_SOURCES {
        return Err(format!("At most {MAX_SOURCES} shared locations"));
    }
    let display = name
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| name_from(location));
    let mut id = slug(&display);
    let base = id.clone();
    let mut n = 2;
    while data.sources.iter().any(|s| s.id == id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    let now = now_ms();
    let source = if let Some(path) = folder {
        SharedSource {
            id,
            name: display,
            kind: "folder".into(),
            path,
            remote: None,
            added_at: now,
            last_synced: Some(now),
            last_error: None,
        }
    } else {
        let target = clones.join(&id);
        if target.exists() {
            return Err(format!(
                "{} is already there; remove it or choose another name",
                target.display()
            ));
        }
        std::fs::create_dir_all(clones).map_err(|e| e.to_string())?;
        let target_text = target.to_string_lossy().to_string();
        git_run(&["clone", "--quiet", "--", location, &target_text], None)
            .map_err(|e| format!("Could not clone {location}: {e}"))?;
        SharedSource {
            id,
            name: display,
            kind: "git".into(),
            path: target,
            remote: Some(location.to_string()),
            added_at: now,
            last_synced: Some(now),
            last_error: None,
        }
    };
    data.version = 1;
    data.sources.push(source.clone());
    save_to(file, &data)?;
    Ok(source)
}

/// Forget a location. Its files and any clone stay on disk.
pub fn remove(id: &str) -> Result<SharedSource, String> {
    let file = sources_file().ok_or("no home folder")?;
    let mut data = load_from(&file);
    let pos = data
        .sources
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| format!("No shared location `{id}`"))?;
    let gone = data.sources.remove(pos);
    save_to(&file, &data)?;
    Ok(gone)
}

/// Pull the git locations that are due (or all with `force`); a folder is
/// read as it is. Returns the updated list.
pub fn sync(force: bool) -> Vec<SharedSource> {
    let Some(file) = sources_file() else {
        return Vec::new();
    };
    sync_in(&file, force, None)
}

/// Sync one location now.
pub fn sync_one(id: &str) -> Result<SharedSource, String> {
    let file = sources_file().ok_or("no home folder")?;
    sync_in(&file, true, Some(id))
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("No shared location `{id}`"))
}

fn sync_in(file: &Path, force: bool, only: Option<&str>) -> Vec<SharedSource> {
    let mut data = load_from(file);
    let now = now_ms();
    let mut changed = false;
    for s in data.sources.iter_mut() {
        if only.is_some_and(|id| id != s.id) {
            continue;
        }
        let due = force || s.last_synced.is_none_or(|t| now - t >= PULL_EVERY_MS);
        if !due {
            continue;
        }
        changed = true;
        if s.kind == "git" {
            match git_run(&["pull", "--ff-only", "--quiet"], Some(&s.path)) {
                Ok(()) => {
                    s.last_synced = Some(now);
                    s.last_error = None;
                }
                Err(e) => s.last_error = Some(e),
            }
        } else if s.path.is_dir() {
            s.last_synced = Some(now);
            s.last_error = None;
        } else {
            s.last_error = Some("The folder is not there (not mounted or not synced yet)".into());
        }
    }
    if changed {
        let _ = save_to(file, &data);
    }
    data.sources
}

/// Read every registered location (pulling the git ones that are due).
pub fn scan_all(force: bool) -> Scanned {
    let mut out = Scanned::default();
    for s in sync(force) {
        let exists = s.path.is_dir();
        let items = if exists {
            crate::shared::scan_global(
                &s.path,
                &Origin {
                    route: "global".into(),
                    source_id: Some(s.id.clone()),
                    source_name: Some(s.name.clone()),
                    source_location: Some(s.path.to_string_lossy().to_string()),
                    synced_at: s.last_synced,
                },
            )
        } else {
            Vec::new()
        };
        out.sources.push(SourceView {
            items: items.len(),
            exists,
            source: s,
        });
        out.items.extend(items);
    }
    out
}

/// The raw text of a file in a registered location, for adopting it.
pub fn file_text(id: &str, rel: &str) -> Result<String, String> {
    let source = list()
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("No shared location `{id}`"))?;
    crate::shared::global_file(&source.path, rel)
        .ok_or_else(|| format!("{rel} cannot be read in {}", source.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_in_an_address_are_refused() {
        assert!(check_no_secret("https://user:tok@git.example.com/team/policy.git").is_err());
        assert!(check_no_secret(&format!(
            "https://{}@github.com/a/b",
            concat!("gh", "p_", "abcdefghijklmnopqrstuvwxyz")
        ))
        .is_err());
        assert!(check_no_secret("https://git.example.com/a.git?private_token=x").is_err());
        assert!(check_no_secret("https://git.example.com/team/policy.git").is_ok());
        assert!(check_no_secret("git@github.com:team/policy.git").is_ok());
        assert!(check_no_secret("/Volumes/Team/ax-policy").is_ok());
    }

    #[test]
    fn git_addresses_and_folders_are_told_apart() {
        assert!(is_git_address("https://github.com/team/policy.git"));
        assert!(is_git_address("git@github.com:team/policy.git"));
        assert!(!is_git_address("/Users/me/Drive/policy"));
        assert!(!is_git_address("C:\\Team\\policy"));
    }

    #[test]
    fn a_folder_is_registered_once_and_read_with_its_source() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("home/.ax").join(FILE);
        let shared = dir.path().join("drive/team");
        std::fs::create_dir_all(shared.join("rules")).unwrap();
        std::fs::write(
            shared.join("rules/tabs.md"),
            "---\nid: tabs\nlevel: WARNING\n---\nUse tabs.\n",
        )
        .unwrap();
        std::fs::create_dir_all(shared.join("policy-private")).unwrap();
        std::fs::write(shared.join("policy-private/secret.md"), "no").unwrap();
        let clones = dir.path().join("clones");
        let a = add_in(&file, &clones, shared.to_str().unwrap(), Some("Team drive")).unwrap();
        let b = add_in(&file, &clones, shared.to_str().unwrap(), None).unwrap();
        assert_eq!(a.id, "team-drive");
        assert_eq!(a, b);
        assert_eq!(load_from(&file).sources.len(), 1);
        let items = crate::shared::scan_global(
            &a.path,
            &Origin {
                route: "global".into(),
                source_id: Some(a.id.clone()),
                source_name: Some(a.name.clone()),
                ..Origin::default()
            },
        );
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "tabs");
        assert_eq!(items[0].route, "global");
        assert!(items[0].shared);
        assert!(crate::shared::global_file(&a.path, "policy-private/secret.md").is_none());
        assert!(crate::shared::global_file(&a.path, "../x").is_none());
        assert!(crate::shared::global_file(&a.path, "rules/tabs.md").is_some());
        assert!(add_in(&file, &clones, "relative/path", None).is_err());
        assert!(add_in(&file, &clones, "/", None).is_err());
    }

    #[test]
    fn a_git_location_is_cloned_and_pulled() {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin");
        std::fs::create_dir_all(origin.join("skills/deploy")).unwrap();
        std::fs::write(
            origin.join("skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: Ship it\n---\nRun the deploy.\n",
        )
        .unwrap();
        let git = |args: &[&str]| {
            assert!(Command::new("git")
                .arg("-C")
                .arg(&origin)
                .args([
                    "-c",
                    "user.name=Colleague",
                    "-c",
                    "user.email=c@example.com",
                    "-c",
                    "commit.gpgsign=false"
                ])
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .status()
                .unwrap()
                .success());
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "deploy skill"]);
        let file = dir.path().join("home/.ax").join(FILE);
        let clones = dir.path().join("home/.ax/shared");
        let s = add_in(&file, &clones, origin.to_str().unwrap(), Some("Team")).unwrap();
        // A plain checkout is a folder, not a git address: register the bare form.
        assert_eq!(s.kind, "folder");
        let bare = dir.path().join("team.git");
        assert!(Command::new("git")
            .args(["clone", "-q", "--bare"])
            .arg(&origin)
            .arg(&bare)
            .status()
            .unwrap()
            .success());
        let g = add_in(&file, &clones, bare.to_str().unwrap(), Some("Team repo")).unwrap();
        assert_eq!(g.kind, "git");
        assert!(g.path.join("skills/deploy/SKILL.md").is_file());
        let synced = sync_in(&file, true, Some(&g.id));
        let after = synced.iter().find(|x| x.id == g.id).unwrap();
        assert!(after.last_error.is_none(), "{:?}", after.last_error);
        let items = crate::shared::scan_global(
            &g.path,
            &Origin {
                route: "global".into(),
                source_id: Some(g.id.clone()),
                ..Origin::default()
            },
        );
        assert_eq!(items[0].id, "deploy");
        assert_eq!(items[0].author.as_deref(), Some("Colleague"));
    }
}
