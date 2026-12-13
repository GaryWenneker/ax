//! The folders of this computer, one level at a time, for the folder picker of
//! Initialize a project: a browser page cannot learn a folder's full path, so
//! AX Admin (which runs here) lists them.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// At most this many folders are listed for one folder.
pub const MAX_ENTRIES: usize = 5_000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub name: String,
    pub path: String,
    /// The folder is an ax project already (it has `.ax`).
    pub ax: bool,
    /// The folder is a git checkout (it has `.git`).
    pub git: bool,
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub path: String,
    pub parent: Option<String>,
    pub home: Option<String>,
    /// Where a path can start: `/` here, the drives on Windows.
    pub roots: Vec<String>,
    pub ax: bool,
    pub git: bool,
    pub folders: Vec<Folder>,
    /// More folders than `MAX_ENTRIES`: the rest were left out.
    pub truncated: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ListError {
    NotAbsolute(String),
    NotFound(String),
    NotAFolder(String),
    Denied(String),
    Other(String),
}

impl ListError {
    pub fn message(&self) -> String {
        match self {
            ListError::NotAbsolute(p) => format!("{p} is not a full path"),
            ListError::NotFound(p) => format!("{p} does not exist"),
            ListError::NotAFolder(p) => format!("{p} is not a folder"),
            ListError::Denied(p) => format!("This computer does not let AX Admin read {p}"),
            ListError::Other(m) => m.clone(),
        }
    }
}

/// `~` and `~/…` as the home folder.
pub fn expand(raw: &str, home: Option<&Path>) -> PathBuf {
    let raw = raw.trim();
    match (raw, home) {
        ("~", Some(h)) => h.to_path_buf(),
        (r, Some(h)) if r.starts_with("~/") || r.starts_with("~\\") => h.join(&r[2..]),
        (r, _) => PathBuf::from(r),
    }
}

/// The folders directly inside `dir`, sorted by name; hidden ones (a name starting
/// with `.`) only when `hidden`.
pub fn list(dir: &Path, hidden: bool, home: Option<&Path>) -> Result<Listing, ListError> {
    let shown = dir.display().to_string();
    if !dir.is_absolute() {
        return Err(ListError::NotAbsolute(shown));
    }
    let meta = std::fs::metadata(dir).map_err(|e| io_error(e, &shown))?;
    if !meta.is_dir() {
        return Err(ListError::NotAFolder(shown));
    }
    let mut folders = Vec::new();
    let mut truncated = false;
    for entry in std::fs::read_dir(dir).map_err(|e| io_error(e, &shown))? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        // Follows links: a link to a folder is a folder to choose.
        if !std::fs::metadata(&path)
            .map(|m| m.is_dir())
            .unwrap_or(false)
        {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let is_hidden = name.starts_with('.');
        if is_hidden && !hidden {
            continue;
        }
        if folders.len() >= MAX_ENTRIES {
            truncated = true;
            break;
        }
        folders.push(Folder {
            ax: path.join(".ax").is_dir(),
            git: path.join(".git").exists(),
            path: path.display().to_string(),
            name,
            hidden: is_hidden,
        });
    }
    folders.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(Listing {
        path: shown,
        parent: dir.parent().map(|p| p.display().to_string()),
        home: home.map(|h| h.display().to_string()),
        roots: roots(),
        ax: dir.join(".ax").is_dir(),
        git: dir.join(".git").exists(),
        folders,
        truncated,
    })
}

fn io_error(e: std::io::Error, shown: &str) -> ListError {
    match e.kind() {
        std::io::ErrorKind::NotFound => ListError::NotFound(shown.to_string()),
        std::io::ErrorKind::PermissionDenied => ListError::Denied(shown.to_string()),
        _ => ListError::Other(format!("{shown}: {e}")),
    }
}

#[cfg(windows)]
fn roots() -> Vec<String> {
    (b'A'..=b'Z')
        .map(|d| format!("{}:\\", d as char))
        .filter(|r| Path::new(r).exists())
        .collect()
}

#[cfg(not(windows))]
fn roots() -> Vec<String> {
    vec!["/".into()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_listed_sorted_with_their_marks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("beta/.ax")).unwrap();
        std::fs::create_dir_all(root.join("Alpha/.git")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();
        std::fs::write(root.join("file.txt"), "x").unwrap();
        let l = list(root, false, None).unwrap();
        let names: Vec<_> = l.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            ["Alpha", "beta"],
            "files and hidden folders are left out"
        );
        assert!(l.folders[0].git && !l.folders[0].ax);
        assert!(l.folders[1].ax && !l.folders[1].git);
        assert_eq!(
            l.parent.as_deref(),
            root.parent().map(|p| p.display().to_string()).as_deref()
        );
        let with_hidden = list(root, true, None).unwrap();
        assert!(with_hidden
            .folders
            .iter()
            .any(|f| f.name == ".hidden" && f.hidden));
    }

    #[test]
    fn a_wrong_path_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, "x").unwrap();
        assert!(matches!(
            list(&file, false, None),
            Err(ListError::NotAFolder(_))
        ));
        assert!(matches!(
            list(&dir.path().join("nope"), false, None),
            Err(ListError::NotFound(_))
        ));
        assert!(matches!(
            list(Path::new("relative/dir"), false, None),
            Err(ListError::NotAbsolute(_))
        ));
    }

    #[test]
    fn a_tilde_is_the_home_folder() {
        let home = Path::new("/home/me");
        assert_eq!(expand("~", Some(home)), PathBuf::from("/home/me"));
        assert_eq!(
            expand("~/io/ax", Some(home)),
            PathBuf::from("/home/me/io/ax")
        );
        assert_eq!(expand(" /tmp ", Some(home)), PathBuf::from("/tmp"));
    }
}
