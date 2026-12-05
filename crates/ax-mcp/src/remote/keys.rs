//! API keys for the remote MCP server: generate one, and add its hash to a configuration.
use super::config::{ApiKey, RemoteConfig};
use sha2::{Digest, Sha256};
use std::path::Path;

/// What an API key may do. Each grant includes the ones before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grant {
    /// Context only.
    Read,
    /// Context, and memory and policy writes.
    Write,
    /// Write, and the remote admin tools (what `ax-admin` needs for Operations and Logging).
    Admin,
}

impl Grant {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Admin => "admin",
        }
    }
}

impl std::str::FromStr for Grant {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, String> {
        match value {
            "read" => Ok(Self::Read),
            "write" => Ok(Self::Write),
            "admin" => Ok(Self::Admin),
            other => Err(format!(
                "Unknown grant '{other}' (use read, write or admin)"
            )),
        }
    }
}

/// A new key. `token` is what the client sends; only `sha256` belongs in a configuration.
#[derive(Clone, Debug)]
pub struct NewKey {
    pub id: String,
    pub token: String,
    pub sha256: String,
    pub grant: Grant,
    /// Project IDs the key is granted. Empty when no configuration named them.
    pub projects: Vec<String>,
    /// The MCP address of each granted project. Empty without a configuration.
    pub urls: Vec<String>,
}

impl NewKey {
    /// The entry for the `api_keys` list of a remote MCP configuration.
    pub fn entry(&self) -> ApiKey {
        ApiKey {
            id: self.id.clone(),
            sha256: self.sha256.clone(),
            projects: self.projects.clone(),
            write: self.grant != Grant::Read,
            admin: self.grant == Grant::Admin,
        }
    }
}

/// 64 hexadecimal characters from two random UUIDs (244 random bits).
pub fn generate_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// The hash the server compares a presented key against.
pub fn sha256_hex(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c == b'.')
}

/// Generate a key without touching a configuration.
pub fn generate(id: &str, grant: Grant, projects: &[String]) -> Result<NewKey, String> {
    if !valid_id(id) {
        return Err("Key ID must be 1-64 letters, digits, '-', '_' or '.'".into());
    }
    let token = generate_token();
    Ok(NewKey {
        id: id.to_string(),
        sha256: sha256_hex(&token),
        token,
        grant,
        projects: projects.to_vec(),
        urls: vec![],
    })
}

/// Generate a key and add its hash to the configuration at `path`. With no `projects`
/// the key is granted every project in the configuration. The file is replaced only when
/// the result is a configuration `ax mcp remote serve` accepts.
pub fn add_to_config(
    path: &Path,
    id: &str,
    grant: Grant,
    projects: &[String],
) -> Result<NewKey, String> {
    let resolved = super::config::resolve_config_path(path);
    let path = resolved.as_path();
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let mut config: RemoteConfig =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if config.api_keys.iter().any(|key| key.id == id) {
        return Err(format!(
            "The configuration already has an API key with ID '{id}'; pass another --id"
        ));
    }
    let known: Vec<String> = config.projects.iter().map(|p| p.id.clone()).collect();
    if let Some(unknown) = projects.iter().find(|p| !known.contains(*p)) {
        return Err(format!(
            "Project '{unknown}' is not in the configuration (it has: {})",
            known.join(", ")
        ));
    }
    let granted = if projects.is_empty() {
        known
    } else {
        projects.to_vec()
    };
    let mut key = generate(id, grant, &granted)?;
    config.api_keys.push(key.entry());

    // Validation canonicalizes paths and origins, so it runs on a copy: the file keeps
    // the values its author wrote.
    let mut checked = config.clone();
    checked.validate()?;
    key.urls = granted
        .iter()
        .map(|project| format!("{}/projects/{project}/mcp", checked.public_url))
        .collect();

    let json = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
    let staged = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    let write = || -> std::io::Result<()> {
        std::fs::write(&staged, format!("{json}\n"))?;
        std::fs::set_permissions(&staged, std::fs::metadata(path)?.permissions())?;
        std::fs::rename(&staged, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&staged);
        format!("Cannot write {}: {e}", path.display())
    })?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn project(dir: &Path) {
        std::fs::create_dir_all(dir.join(".ax")).unwrap();
        std::fs::write(dir.join(".ax/ax.db"), "").unwrap();
    }

    fn config_file(dir: &Path, projects: &[&str]) -> std::path::PathBuf {
        let entries: Vec<_> = projects
            .iter()
            .map(|id| {
                let root = dir.join(id);
                project(&root);
                serde_json::json!({"id": id, "root": root, "subjects": ["api-key-only"]})
            })
            .collect();
        let path = dir.join("remote-mcp.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "public_url": "https://ax.example.com",
                "oauth": {"built_in": true, "issuer": "https://ax.example.com/oauth", "jwks_uri": "https://ax.example.com/oauth/jwks"},
                "projects": entries,
            })
            .to_string(),
        )
        .unwrap();
        path
    }

    #[test]
    fn tokens_are_64_hex_characters_and_differ() {
        let tokens: HashSet<String> = (0..50).map(|_| generate_token()).collect();
        assert_eq!(tokens.len(), 50);
        for token in &tokens {
            assert_eq!(token.len(), 64);
            assert!(token.bytes().all(|c| c.is_ascii_hexdigit()));
        }
    }

    #[test]
    fn the_hash_is_the_sha256_of_the_token() {
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let key = generate("laptop", Grant::Admin, &[]).unwrap();
        assert_eq!(key.sha256, sha256_hex(&key.token));
    }

    #[test]
    fn grants_map_to_write_and_admin() {
        for (grant, write, admin) in [
            (Grant::Read, false, false),
            (Grant::Write, true, false),
            (Grant::Admin, true, true),
        ] {
            let entry = generate("k", grant, &[]).unwrap().entry();
            assert_eq!((entry.write, entry.admin), (write, admin));
            assert_eq!(grant.as_str().parse::<Grant>().unwrap(), grant);
        }
        assert!("root".parse::<Grant>().is_err());
    }

    #[test]
    fn a_key_added_to_a_configuration_is_one_the_server_loads() {
        let temp = tempfile::tempdir().unwrap();
        let path = config_file(temp.path(), &["one", "two"]);
        let key = add_to_config(&path, "admin", Grant::Admin, &[]).unwrap();
        assert_eq!(key.projects, ["one", "two"]);
        assert_eq!(
            key.urls,
            [
                "https://ax.example.com/projects/one/mcp",
                "https://ax.example.com/projects/two/mcp"
            ]
        );
        let loaded = RemoteConfig::load(&path).unwrap();
        assert_eq!(loaded.api_keys.len(), 1);
        let stored = &loaded.api_keys[0];
        assert_eq!(stored.id, "admin");
        assert_eq!(stored.sha256, sha256_hex(&key.token));
        assert!(stored.write && stored.admin);
        // The token itself is never written.
        assert!(!std::fs::read_to_string(&path).unwrap().contains(&key.token));
    }

    #[test]
    fn a_key_can_be_limited_to_named_projects_and_a_lower_grant() {
        let temp = tempfile::tempdir().unwrap();
        let path = config_file(temp.path(), &["one", "two"]);
        let key = add_to_config(&path, "reader", Grant::Read, &["two".to_string()]).unwrap();
        assert_eq!(key.urls, ["https://ax.example.com/projects/two/mcp"]);
        let stored = RemoteConfig::load(&path).unwrap().api_keys.remove(0);
        assert_eq!(stored.projects, ["two"]);
        assert!(!stored.write && !stored.admin);
    }

    #[test]
    fn a_refused_key_leaves_the_configuration_as_it_was() {
        let temp = tempfile::tempdir().unwrap();
        let path = config_file(temp.path(), &["one"]);
        add_to_config(&path, "admin", Grant::Admin, &[]).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        let duplicate = add_to_config(&path, "admin", Grant::Admin, &[]).unwrap_err();
        assert!(duplicate.contains("already has an API key"), "{duplicate}");
        let unknown = add_to_config(&path, "b", Grant::Admin, &["nope".to_string()]).unwrap_err();
        assert!(unknown.contains("is not in the configuration"), "{unknown}");
        let bad_id = add_to_config(&path, "has space", Grant::Admin, &[]).unwrap_err();
        assert!(bad_id.contains("Key ID"), "{bad_id}");
        // A configuration the server would refuse is not written either.
        std::fs::remove_file(temp.path().join("one/.ax/ax.db")).unwrap();
        let invalid = add_to_config(&path, "c", Grant::Admin, &[]).unwrap_err();
        assert!(invalid.contains("needs ax init"), "{invalid}");

        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        let leftovers: Vec<_> = std::fs::read_dir(temp.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("tmp-"))
            .collect();
        assert!(leftovers.is_empty());
    }
}
