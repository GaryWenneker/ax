//! `ax mcp remote init`: write a new remote MCP configuration for one project, with the
//! built-in sign-in and one API key, so `ax mcp remote serve` can start from it.
use super::config::{OAuthConfig, Project, RemoteConfig, DEFAULT_CLOCK_SKEW_SECONDS};
use super::keys::{generate, Grant, NewKey};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The public origin of a configuration that is only used on this computer. Clients on
/// this computer connect to the local address `serve` prints; behind a tunnel or proxy,
/// the HTTPS address of that tunnel replaces it.
pub const LOCAL_PUBLIC_URL: &str = "https://localhost";

/// The OAuth subject of the owner. The built-in sign-in needs at least one subject per
/// project; API keys do not use it.
const OWNER_SUBJECT: &str = "owner";

/// What `init` needs. `project_id` and `public_url` fall back to the folder name and
/// [`LOCAL_PUBLIC_URL`].
pub struct InitOptions<'a> {
    pub config: &'a Path,
    pub root: &'a Path,
    pub project_id: Option<&'a str>,
    pub public_url: Option<&'a str>,
    pub key_id: &'a str,
    pub grant: Grant,
}

/// What `init` wrote.
pub struct Initialized {
    pub project_id: String,
    pub root: PathBuf,
    pub public_url: String,
    /// The key, its token shown once. `urls` holds the project's public MCP address.
    pub key: NewKey,
}

/// A project ID from a folder name: lowercase letters, digits, `-` and `_`, at most 64.
pub fn project_id_from_folder(root: &Path) -> Option<String> {
    let name = root.file_name()?.to_string_lossy().to_lowercase();
    let mut id = String::new();
    for c in name.chars() {
        let keep = if c.is_ascii_alphanumeric() || c == '_' {
            c
        } else {
            '-'
        };
        if keep == '-' && (id.is_empty() || id.ends_with('-')) {
            continue;
        }
        id.push(keep);
    }
    let id: String = id.trim_end_matches('-').chars().take(64).collect();
    let id = id.trim_end_matches('-').to_string();
    (!id.is_empty()).then_some(id)
}

/// Write a new configuration for the project at `root`. It refuses to replace an existing
/// file and writes only a configuration that `ax mcp remote serve` accepts.
pub fn init(options: &InitOptions<'_>) -> Result<Initialized, String> {
    let path = options.config;
    if path.exists() {
        return Err(format!(
            "{} already exists and is left as it is. Add a key to it with `ax mcp remote key --config {}`, or pass another --config",
            path.display(),
            path.display()
        ));
    }
    let root = options
        .root
        .canonicalize()
        .map_err(|_| format!("Project folder {} does not exist", options.root.display()))?;
    if !root.join(".ax/ax.db").is_file() {
        return Err(format!(
            "{} has no Ax index yet. Run `ax init` and `ax index` in that folder first",
            root.display()
        ));
    }
    let project_id = match options.project_id {
        Some(id) => id.to_string(),
        None => project_id_from_folder(&root).ok_or_else(|| {
            format!(
                "Cannot make a project ID from the folder name of {}; pass --project",
                root.display()
            )
        })?,
    };
    let given = options.public_url.unwrap_or(LOCAL_PUBLIC_URL);
    let public_url = match super::config::https_url(given) {
        Ok(url) if url.path() == "/" => url.origin().ascii_serialization(),
        _ => {
            return Err(format!(
                "--public-url must be an HTTPS origin without a path, such as https://ax.example.com (got {given})"
            ))
        }
    };

    let mut key = generate(
        options.key_id,
        options.grant,
        std::slice::from_ref(&project_id),
    )?;
    let config = RemoteConfig {
        public_url: public_url.clone(),
        oauth: OAuthConfig {
            built_in: true,
            issuer: format!("{public_url}/oauth"),
            jwks_uri: format!("{public_url}/oauth/jwks"),
            clock_skew_seconds: DEFAULT_CLOCK_SKEW_SECONDS,
        },
        projects: vec![Project {
            id: project_id.clone(),
            root: root.clone(),
            subjects: vec![OWNER_SUBJECT.to_string()],
            write_subjects: vec![],
            admin_subjects: vec![],
        }],
        api_keys: vec![key.entry()],
        allowed_origins: vec![],
        client_address_header: None,
    };
    // The same check `serve` runs, on a copy: the file keeps the values as written.
    let mut checked = config.clone();
    checked.validate().map_err(|e| {
        if e == "Project IDs must be unique URL-safe identifiers" {
            format!(
                "Project ID '{project_id}' may only hold letters, digits, '-' and '_' (at most 64)"
            )
        } else {
            e
        }
    })?;
    key.urls = vec![format!("{}/projects/{project_id}/mcp", checked.public_url)];

    let json = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create {}: {e}", parent.display()))?;
    }
    write_new(path, &format!("{json}\n"))?;
    Ok(Initialized {
        project_id,
        root,
        public_url: checked.public_url,
        key,
    })
}

/// Create `path` with `text`, failing when it already exists (also when another process
/// created it after the check above). Readable by its owner only on Unix.
fn write_new(path: &Path, text: &str) -> Result<(), String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            format!("{} already exists and is left as it is", path.display())
        } else {
            format!("Cannot write {}: {e}", path.display())
        }
    })?;
    file.write_all(text.as_bytes())
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::keys::sha256_hex;

    fn project(dir: &Path, name: &str) -> PathBuf {
        let root = dir.join(name);
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        std::fs::write(root.join(".ax/ax.db"), "").unwrap();
        root
    }

    fn options<'a>(config: &'a Path, root: &'a Path) -> InitOptions<'a> {
        InitOptions {
            config,
            root,
            project_id: None,
            public_url: None,
            key_id: "admin",
            grant: Grant::Admin,
        }
    }

    #[test]
    fn writes_a_configuration_the_server_loads_with_one_admin_key() {
        let dir = tempfile::tempdir().unwrap();
        let root = project(dir.path(), "My Project.v2");
        let config = dir.path().join("conf/remote-mcp.json");
        let done = init(&options(&config, &root)).unwrap();

        assert_eq!(done.project_id, "my-project-v2");
        assert_eq!(done.public_url, LOCAL_PUBLIC_URL);
        assert_eq!(
            done.key.urls,
            ["https://localhost/projects/my-project-v2/mcp"]
        );
        let loaded = RemoteConfig::load(&config).unwrap();
        assert_eq!(loaded.projects.len(), 1);
        assert_eq!(loaded.projects[0].root, root.canonicalize().unwrap());
        assert!(loaded.oauth.built_in);
        let key = &loaded.api_keys[0];
        assert_eq!(
            (key.id.as_str(), key.write, key.admin),
            ("admin", true, true)
        );
        assert_eq!(key.projects, ["my-project-v2"]);
        assert_eq!(key.sha256, sha256_hex(&done.key.token));
        // Only the hash is stored, never the token.
        assert!(!std::fs::read_to_string(&config)
            .unwrap()
            .contains(&done.key.token));
    }

    #[test]
    fn an_existing_file_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let root = project(dir.path(), "p");
        let config = dir.path().join("remote-mcp.json");
        std::fs::write(&config, "{\"keep\":true}").unwrap();
        let err = init(&options(&config, &root)).err().unwrap();
        assert!(err.contains("already exists"), "{err}");
        assert!(err.contains("ax mcp remote key --config"), "{err}");
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "{\"keep\":true}");
    }

    #[test]
    fn a_folder_without_an_index_is_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("bare");
        std::fs::create_dir_all(&root).unwrap();
        let config = dir.path().join("remote-mcp.json");
        let err = init(&options(&config, &root)).err().unwrap();
        assert!(err.contains("Run `ax init`"), "{err}");
        assert!(!config.exists());
    }

    #[test]
    fn a_named_project_public_url_and_lower_grant_are_used() {
        let dir = tempfile::tempdir().unwrap();
        let root = project(dir.path(), "p");
        let config = dir.path().join("remote-mcp.json");
        let done = init(&InitOptions {
            project_id: Some("team_docs"),
            public_url: Some("https://Ax.Example.com/"),
            key_id: "laptop",
            grant: Grant::Read,
            ..options(&config, &root)
        })
        .unwrap();
        assert_eq!(
            done.key.urls,
            ["https://ax.example.com/projects/team_docs/mcp"]
        );
        let loaded = RemoteConfig::load(&config).unwrap();
        assert_eq!(loaded.oauth.issuer, "https://ax.example.com/oauth");
        let key = &loaded.api_keys[0];
        assert_eq!(
            (key.id.as_str(), key.write, key.admin),
            ("laptop", false, false)
        );
    }

    #[test]
    fn bad_input_is_explained_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = project(dir.path(), "p");
        let config = dir.path().join("remote-mcp.json");
        let bad_id = init(&InitOptions {
            project_id: Some("no spaces"),
            ..options(&config, &root)
        })
        .err()
        .unwrap();
        assert!(bad_id.contains("may only hold letters"), "{bad_id}");
        let bad_url = init(&InitOptions {
            public_url: Some("http://ax.example.com"),
            ..options(&config, &root)
        })
        .err()
        .unwrap();
        assert!(
            bad_url.contains("--public-url must be an HTTPS origin"),
            "{bad_url}"
        );
        assert!(!config.exists());
    }

    #[test]
    fn folder_names_become_url_safe_ids() {
        let id = |name: &str| project_id_from_folder(Path::new(name));
        assert_eq!(
            id("/work/vlk-ai-marketplace").as_deref(),
            Some("vlk-ai-marketplace")
        );
        assert_eq!(id("/work/My App (2)").as_deref(), Some("my-app-2"));
        assert_eq!(id("/work/__x__").as_deref(), Some("__x__"));
        assert_eq!(id("/work/---").as_deref(), None);
        assert_eq!(id(&format!("/w/{}", "a".repeat(80))).unwrap().len(), 64);
    }
}
