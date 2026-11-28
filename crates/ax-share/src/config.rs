//! Remote policy share configuration — per-project `ax.json` only.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const CONFIG_FILENAME: &str = "ax.json";

/// No default OneDrive share folder: set `share.onedrive.shareUrl` in ax.json.
pub const DEFAULT_ONEDRIVE_SHARE_URL: &str = "";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareProvider {
    #[default]
    Onedrive,
    Github,
}

impl ShareProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Onedrive => "onedrive",
            Self::Github => "github",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "onedrive" | "one_drive" | "sharepoint" => Some(Self::Onedrive),
            "github" | "git" => Some(Self::Github),
            _ => None,
        }
    }
}

/// Maps to `(require_review, force)` for pack import — mirrors ax-web Policy Sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareImportMode {
    #[default]
    Review,
    Merge,
    Force,
}

impl ShareImportMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Review => "review",
            Self::Merge => "merge",
            Self::Force => "force",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "review" => Some(Self::Review),
            "merge" => Some(Self::Merge),
            "force" | "overwrite" => Some(Self::Force),
            _ => None,
        }
    }

    pub fn import_flags(self) -> (bool, bool) {
        match self {
            Self::Review => (true, false),
            Self::Merge => (false, false),
            Self::Force => (false, true),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareContentConfig {
    #[serde(default = "default_true")]
    pub rules: bool,
    #[serde(default = "default_true")]
    pub skills: bool,
    #[serde(default)]
    pub memory: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OneDriveShareConfig {
    #[serde(default = "default_onedrive_url")]
    pub share_url: String,
}

impl Default for OneDriveShareConfig {
    fn default() -> Self {
        Self {
            share_url: default_onedrive_url(),
        }
    }
}

fn default_onedrive_url() -> String {
    DEFAULT_ONEDRIVE_SHARE_URL.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubShareConfig {
    #[serde(default)]
    pub repo_url: String,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default = "default_subpath")]
    pub subpath: String,
    /// Optional API token (e.g. GitLab personal/project access token). When
    /// set and `repo_url` is an http(s) URL, sync uses that host's REST API
    /// instead of the raw git protocol — needed for instances that gate
    /// SSH/git-smart-HTTP behind an SSO proxy but expose a scoped `/api/v4`
    /// surface for automation (common on locked-down self-hosted GitLab).
    ///
    /// Accepted on input (settings API, or an older `ax.json`), but never
    /// serialized: it is kept in the OS credential store per project and
    /// repo URL, and filled in when the config is loaded. An empty token on
    /// save keeps the stored one.
    #[serde(default, skip_serializing)]
    pub token: String,
    /// Output only: a token is stored for `repo_url`.
    #[serde(default, skip_deserializing)]
    pub has_token: bool,
    /// Output only: same as `has_token`, under the name the settings API
    /// documents.
    #[serde(default, skip_deserializing)]
    pub token_set: bool,
    /// Input only: remove the stored token for `repo_url` on save.
    #[serde(default, skip_serializing)]
    pub clear_token: bool,
}

impl Default for GithubShareConfig {
    fn default() -> Self {
        Self {
            repo_url: String::new(),
            branch: default_branch(),
            subpath: default_subpath(),
            token: String::new(),
            has_token: false,
            token_set: false,
            clear_token: false,
        }
    }
}

fn default_branch() -> String {
    "main".to_string()
}

fn default_subpath() -> String {
    ".ax".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareConfig {
    #[serde(default)]
    pub provider: ShareProvider,
    #[serde(default)]
    pub content: ShareContentConfig,
    #[serde(default)]
    pub import_mode: ShareImportMode,
    #[serde(default = "default_auto_sync")]
    pub auto_sync_minutes: u32,
    #[serde(default)]
    pub onedrive: OneDriveShareConfig,
    #[serde(default)]
    pub github: GithubShareConfig,
}

fn default_auto_sync() -> u32 {
    15
}

impl Default for ShareConfig {
    fn default() -> Self {
        Self {
            provider: ShareProvider::Onedrive,
            content: ShareContentConfig {
                rules: true,
                skills: true,
                memory: false,
            },
            import_mode: ShareImportMode::Review,
            auto_sync_minutes: 15,
            onedrive: OneDriveShareConfig::default(),
            github: GithubShareConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShareConfigPatch {
    provider: Option<ShareProvider>,
    content: Option<ShareContentConfig>,
    import_mode: Option<ShareImportMode>,
    auto_sync_minutes: Option<u32>,
    onedrive: Option<OneDriveShareConfig>,
    github: Option<GithubShareConfig>,
}

fn merge_share(base: ShareConfig, patch: ShareConfigPatch) -> ShareConfig {
    ShareConfig {
        provider: patch.provider.unwrap_or(base.provider),
        content: patch.content.unwrap_or(base.content),
        import_mode: patch.import_mode.unwrap_or(base.import_mode),
        auto_sync_minutes: patch.auto_sync_minutes.unwrap_or(base.auto_sync_minutes),
        onedrive: patch.onedrive.unwrap_or(base.onedrive),
        github: patch.github.unwrap_or(base.github),
    }
}

fn read_share_section(path: &Path) -> Option<ShareConfigPatch> {
    let content = std::fs::read_to_string(path).ok()?;
    let root: serde_json::Value = serde_json::from_str(&content).ok()?;
    root.get("share")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// Load share config from project `ax.json` (defaults when missing), with the
/// git API token from the OS credential store.
pub fn load_share_config(project_root: &Path) -> ShareConfig {
    load_share_config_in(project_root, &KeyringVault, &git_token_store_path())
}

/// Where git API tokens are kept: the OS credential store in production.
pub trait TokenVault {
    /// `Ok(None)` when no token is stored; `Err` when the store is unavailable.
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, token: &str) -> Result<(), String>;
    /// Removing a token that is not there is not an error.
    fn delete(&self, key: &str) -> Result<(), String>;
}

/// The OS credential store (macOS Keychain, Windows Credential Manager,
/// Linux Secret Service).
pub struct KeyringVault;

const KEYRING_SERVICE: &str = "io.wenneker.ax.share";

impl KeyringVault {
    fn entry(key: &str) -> Result<keyring::Entry, String> {
        let id = blake3::hash(key.as_bytes()).to_hex().to_string();
        keyring::Entry::new(KEYRING_SERVICE, &id)
            .map_err(|e| format!("OS credential store unavailable: {e}"))
    }
}

impl TokenVault for KeyringVault {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        match Self::entry(key)?.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("OS credential store unavailable: {e}")),
        }
    }
    fn set(&self, key: &str, token: &str) -> Result<(), String> {
        Self::entry(key)?
            .set_password(token)
            .map_err(|e| format!("OS credential store unavailable: {e}"))
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("OS credential store unavailable: {e}")),
        }
    }
}

/// In-memory vault for tests; `unavailable: true` behaves like a locked or
/// missing OS credential store.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct MemoryVault {
    pub tokens: std::sync::Mutex<std::collections::HashMap<String, String>>,
    pub unavailable: bool,
}

#[cfg(test)]
impl TokenVault for MemoryVault {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        if self.unavailable {
            return Err("credential store unavailable".into());
        }
        Ok(self.tokens.lock().unwrap().get(key).cloned())
    }
    fn set(&self, key: &str, token: &str) -> Result<(), String> {
        if self.unavailable {
            return Err("credential store unavailable".into());
        }
        self.tokens
            .lock()
            .unwrap()
            .insert(key.to_string(), token.to_string());
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        if self.unavailable {
            return Err("credential store unavailable".into());
        }
        self.tokens.lock().unwrap().remove(key);
        Ok(())
    }
}

/// The vault key for the token of `repo_url` in `project_root`.
pub fn vault_key(project_root: &Path, repo_url: &str) -> String {
    let root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    format!("{}\n{}", root.display(), repo_url.trim())
}

/// The vault key of a marker that this project no longer takes the token of
/// `repo_url` from the older per-user token file. That file is shared by
/// every project on the machine, so clearing the token marks this project
/// instead of removing the shared entry.
fn legacy_skip_key(project_root: &Path, repo_url: &str) -> String {
    format!("{}\nno-older-token", vault_key(project_root, repo_url))
}

/// Whether this project has cleared the token of `repo_url` (see
/// [`legacy_skip_key`]).
fn legacy_skipped(vault: &dyn TokenVault, project_root: &Path, repo_url: &str) -> bool {
    matches!(
        vault.get(&legacy_skip_key(project_root, repo_url)),
        Ok(Some(_))
    )
}

/// The older token file's token for `repo_url`, unless this project
/// cleared it.
fn legacy_token_for(
    vault: &dyn TokenVault,
    project_root: &Path,
    legacy_store: &Path,
    repo_url: &str,
) -> Option<String> {
    let token = read_git_token(legacy_store, repo_url)?;
    (!legacy_skipped(vault, project_root, repo_url)).then_some(token)
}

fn warn_vault_unavailable(error: &str) {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        tracing::warn!(
            "{error}; git share tokens are read from older plain-text settings and new tokens cannot be saved"
        );
    });
}

/// [`load_share_config`] with an explicit vault and older token file.
///
/// Read-only: it never writes `ax.json` or the credential store, so a
/// settings page or `ax policy share config` has no side effects. The token
/// comes from, in order: `ax.json` (older versions kept it there), the
/// credential store, and the older per-user token file. Moving those older
/// tokens into the store is [`migrate_share_token_in`], done on save and
/// sync.
pub fn load_share_config_in(
    project_root: &Path,
    vault: &dyn TokenVault,
    legacy_store: &Path,
) -> ShareConfig {
    let config_path = project_root.join(CONFIG_FILENAME);
    let mut cfg = match read_share_section(&config_path) {
        Some(local) => merge_share(ShareConfig::default(), local),
        None => ShareConfig::default(),
    };
    cfg.github.clear_token = false;
    let from_ax_json = std::mem::take(&mut cfg.github.token).trim().to_string();
    let repo_url = cfg.github.repo_url.trim().to_string();
    if !repo_url.is_empty() {
        cfg.github.token = if !from_ax_json.is_empty() {
            from_ax_json
        } else {
            let stored = match vault.get(&vault_key(project_root, &repo_url)) {
                Ok(stored) => stored.filter(|t| !t.trim().is_empty()),
                Err(e) => {
                    warn_vault_unavailable(&e);
                    None
                }
            };
            stored
                .or_else(|| legacy_token_for(vault, project_root, legacy_store, &repo_url))
                .unwrap_or_default()
        };
    }
    cfg.github.has_token = !cfg.github.token.trim().is_empty();
    cfg.github.token_set = cfg.github.has_token;
    cfg
}

/// The share config for a sync: older tokens are moved into the credential
/// store first ([`migrate_share_token_in`]). Makes blocking credential-store
/// calls; async callers run it on a blocking thread.
pub fn load_share_config_for_sync(project_root: &Path) -> ShareConfig {
    let legacy = git_token_store_path();
    migrate_share_token_in(project_root, &KeyringVault, &legacy);
    load_share_config_in(project_root, &KeyringVault, &legacy)
}

/// Moves an older git share token into the credential store: one still in
/// `ax.json` is stored and then removed from `ax.json`; one in the older
/// per-user token file is copied when the store has none. When the store is
/// unavailable nothing changes, so the older token keeps working.
pub fn migrate_share_token_in(project_root: &Path, vault: &dyn TokenVault, legacy_store: &Path) {
    let config_path = project_root.join(CONFIG_FILENAME);
    let Some(github) = read_share_section(&config_path).and_then(|s| s.github) else {
        return;
    };
    let repo_url = github.repo_url.trim();
    if repo_url.is_empty() {
        return;
    }
    let key = vault_key(project_root, repo_url);
    let from_ax_json = github.token.trim();
    if !from_ax_json.is_empty() {
        match vault.set(&key, from_ax_json) {
            Ok(()) => {
                if let Err(e) = remove_token_from_ax_json(&config_path) {
                    tracing::warn!(
                        "could not remove the git share token from {}: {e}",
                        config_path.display()
                    );
                }
            }
            Err(e) => warn_vault_unavailable(&e),
        }
        return;
    }
    if let Ok(None) = vault.get(&key) {
        if let Some(token) = legacy_token_for(vault, project_root, legacy_store, repo_url) {
            if let Err(e) = vault.set(&key, &token) {
                warn_vault_unavailable(&e);
            }
        }
    }
}

/// `share.github.token` in `ax.json`, if any (older versions kept it there).
fn ax_json_token(path: &Path) -> Option<String> {
    read_share_section(path)?
        .github
        .map(|g| g.token.trim().to_string())
        .filter(|t| !t.is_empty())
}

/// Removes `share.github.token` from `ax.json`, keeping everything else.
fn remove_token_from_ax_json(path: &Path) -> Result<(), String> {
    let current = std::fs::read(path).map_err(|e| e.to_string())?;
    let next = edited_json_object(path, Some(current), |obj| {
        if let Some(github) = obj
            .get_mut("share")
            .and_then(|s| s.get_mut("github"))
            .and_then(|g| g.as_object_mut())
        {
            github.remove("token");
        }
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    ax_utils::atomic_write(path, &next).map_err(|e| e.to_string())
}

/// Path to the project share config file (`ax.json`).
pub fn project_config_path(project_root: &Path) -> PathBuf {
    project_root.join(CONFIG_FILENAME)
}

/// The older per-user token file (`~/.ax/auth/git-share.json`), keyed by
/// repo URL. ax reads it as input and copies its tokens into the credential
/// store; it never writes a token to it.
pub fn git_token_store_path() -> PathBuf {
    crate::paths::auth_dir().join("git-share.json")
}

fn token_key(repo_url: &str) -> String {
    repo_url.trim().to_string()
}

fn read_git_token(store: &Path, repo_url: &str) -> Option<String> {
    let text = std::fs::read_to_string(store).ok()?;
    let root: serde_json::Value = serde_json::from_str(&text).ok()?;
    root.get("tokens")?
        .get(token_key(repo_url))?
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// Stops this project from using the older token file's token for
/// `repo_url`. The file itself is left alone: other projects that use the
/// same URL may still need their copy.
fn skip_legacy_git_token(
    vault: &dyn TokenVault,
    project_root: &Path,
    legacy_store: &Path,
    repo_url: &str,
) -> Result<(), String> {
    if read_git_token(legacy_store, repo_url).is_none() {
        return Ok(());
    }
    vault
        .set(&legacy_skip_key(project_root, repo_url), "1")
        .map_err(|e| {
            format!(
                "{e}; {} still holds a token for {repo_url} that other projects may use; remove it there",
                legacy_store.display()
            )
        })
}

/// Save share config to project `ax.json`. A git API token goes to the OS
/// credential store instead, never into `ax.json` or another plain file.
pub fn write_project_share_config(
    project_root: &Path,
    config: &ShareConfig,
) -> Result<PathBuf, String> {
    write_project_share_config_in(project_root, config, &KeyringVault, &git_token_store_path())
}

/// [`write_project_share_config`] with an explicit vault and older token file.
pub fn write_project_share_config_in(
    project_root: &Path,
    config: &ShareConfig,
    vault: &dyn TokenVault,
    legacy_store: &Path,
) -> Result<PathBuf, String> {
    let path = project_config_path(project_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let github = &config.github;
    let repo_url = github.repo_url.trim();
    let new_token = github.token.trim();
    let mut keep_token = None;
    let mut store_error = None;
    if github.clear_token {
        if !repo_url.is_empty() {
            // ax.json is cleared even when the store cannot be reached; that
            // is reported after the save. The shared older token file is
            // not edited: this project is marked to stop using it.
            let deleted = vault.delete(&vault_key(project_root, repo_url));
            let skipped = skip_legacy_git_token(vault, project_root, legacy_store, repo_url);
            store_error = skipped.err().or(deleted.err());
        }
    } else if !new_token.is_empty() {
        if repo_url.is_empty() {
            return Err("set the repository URL before its API token".into());
        }
        vault
            .set(&vault_key(project_root, repo_url), new_token)
            .map_err(|e| {
                format!("{e}; the token was not saved (ax never stores it in plain text)")
            })?;
    } else {
        // A save without a token (the Command Center sends an empty one)
        // moves an older ax.json token into the store. When the store is
        // unavailable the token stays in ax.json, where it already was,
        // as long as it is still for the same repository.
        migrate_share_token_in(project_root, vault, legacy_store);
        let same_repo = read_share_section(&path)
            .and_then(|s| s.github)
            .is_some_and(|g| !repo_url.is_empty() && g.repo_url.trim() == repo_url);
        if same_repo {
            keep_token = ax_json_token(&path);
        }
    }
    // The token of the repository on disk is keyed on its URL. When this
    // save clears or changes that URL, the entry would stay in the
    // credential store where the settings can no longer show or remove it,
    // so it goes too (after any migration above, which keys on that URL).
    let old_url = read_share_section(&path)
        .and_then(|s| s.github)
        .map(|g| g.repo_url.trim().to_string())
        .filter(|old| !old.is_empty() && old != repo_url);
    if let Some(old_url) = old_url {
        // Only this project's entries go. The older token file is shared
        // by every project on the machine and stays as it is.
        let removed = vault.delete(&vault_key(project_root, &old_url));
        let _ = vault.delete(&legacy_skip_key(project_root, &old_url));
        match removed {
            Err(e) if github.clear_token => store_error = store_error.or(Some(e)),
            Err(e) => {
                tracing::warn!("{e}; the token of the previous repository may still be stored")
            }
            Ok(()) => {}
        }
    }
    write_share_at(&path, config, keep_token.as_deref())?;
    if let Some(e) = store_error {
        return Err(format!(
            "{e}; the token was removed from {} but may still be in the credential store",
            path.display()
        ));
    }
    Ok(path)
}

/// Writes `config` as the `share` section of `path`. `keep_token` is an
/// older plain-text token already in `ax.json` that has nowhere else to go
/// (no credential store); a new token is never written here.
fn write_share_at(
    path: &Path,
    config: &ShareConfig,
    keep_token: Option<&str>,
) -> Result<(), String> {
    let mut share = serde_json::to_value(config).map_err(|e| e.to_string())?;
    if let Some(github) = share.get_mut("github").and_then(|g| g.as_object_mut()) {
        github.remove("hasToken");
        github.remove("tokenSet");
        if let Some(token) = keep_token {
            github.insert("token".into(), token.into());
        }
    }
    // The project's ax.json sits in the repository root next to committed
    // files, so it is written atomically without the sibling `.lock` file
    // that `update_json_object` leaves behind.
    let current = match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    let next = edited_json_object(path, current, |obj| {
        obj.insert("share".into(), share);
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    ax_utils::atomic_write(path, &next).map_err(|e| e.to_string())
}

/// Read-modify-write of a JSON config object under the shared file lock
/// (`<path>.lock`, which stays next to the file; use it for files under
/// `~/.ax`). A missing (or empty) file starts from `{}`. A file that does
/// not parse, or whose root is not an object, is left untouched and
/// reported, so a typo in a hand-edited config never costs the user their
/// other settings.
pub(crate) fn update_json_object(
    path: &Path,
    edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> Result<(), String>,
) -> Result<(), String> {
    ax_utils::update_locked(path, |current| {
        edited_json_object(path, current, edit).map(Some)
    })
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// The new bytes of the JSON object at `path` (current content `current`)
/// after `edit`; see [`update_json_object`] for the rules.
fn edited_json_object(
    path: &Path,
    current: Option<Vec<u8>>,
    edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> Result<(), String>,
) -> std::io::Result<Vec<u8>> {
    use std::io;
    let mut root = match current {
        Some(bytes) if !bytes.iter().all(u8::is_ascii_whitespace) => {
            match serde_json::from_slice::<serde_json::Value>(&bytes) {
                Ok(value) if value.is_object() => value,
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "{} is not a JSON object; fix it and try again (it was not changed)",
                            path.display()
                        ),
                    ))
                }
                Err(error) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                        "{} is not valid JSON ({error}); fix it and try again (it was not changed)",
                        path.display()
                    ),
                    ))
                }
            }
        }
        _ => serde_json::json!({}),
    };
    let obj = root.as_object_mut().expect("root is an object");
    edit(obj).map_err(io::Error::other)?;
    let text = serde_json::to_string_pretty(&root).map_err(io::Error::other)? + "\n";
    Ok(text.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn load_from_project(project: &Path) -> ShareConfig {
        load_share_config(project)
    }

    fn write_share_json(path: &Path, share: serde_json::Value) {
        let root = serde_json::json!({ "share": share });
        fs::write(path, serde_json::to_string_pretty(&root).unwrap() + "\n").unwrap();
    }

    #[test]
    fn share_settings_never_replace_an_unparsable_project_config() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join(CONFIG_FILENAME);
        let broken = "{\"index\": {\"exclude\": [\"target\"],},}\n";
        fs::write(&path, broken).unwrap();
        let error = write_project_share_config(tmp.path(), &ShareConfig::default()).unwrap_err();
        assert!(error.contains(CONFIG_FILENAME), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
    }

    #[test]
    fn share_settings_keep_the_other_project_keys() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join(CONFIG_FILENAME);
        fs::write(&path, r#"{"index":{"exclude":["target"]}}"#).unwrap();
        write_project_share_config(tmp.path(), &ShareConfig::default()).unwrap();
        let root: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["index"]["exclude"][0], "target");
        assert!(root["share"].is_object());
    }

    #[test]
    fn share_settings_leave_no_lock_file_in_the_project() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let store = home.path().join("git-share.json");
        let vault = MemoryVault::default();
        fs::write(project.path().join(CONFIG_FILENAME), "{}").unwrap();
        write_project_share_config_in(project.path(), &ShareConfig::default(), &vault, &store)
            .unwrap();
        write_project_share_config_in(project.path(), &ShareConfig::default(), &vault, &store)
            .unwrap();
        let names: Vec<String> = fs::read_dir(project.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![CONFIG_FILENAME.to_string()], "{names:?}");
    }

    #[test]
    fn import_mode_flags() {
        assert_eq!(ShareImportMode::Review.import_flags(), (true, false));
        assert_eq!(ShareImportMode::Merge.import_flags(), (false, false));
        assert_eq!(ShareImportMode::Force.import_flags(), (false, true));
    }

    #[test]
    fn import_mode_parse_and_as_str() {
        assert_eq!(
            ShareImportMode::parse("review"),
            Some(ShareImportMode::Review)
        );
        assert_eq!(
            ShareImportMode::parse("merge"),
            Some(ShareImportMode::Merge)
        );
        assert_eq!(
            ShareImportMode::parse("force"),
            Some(ShareImportMode::Force)
        );
        assert_eq!(
            ShareImportMode::parse("overwrite"),
            Some(ShareImportMode::Force)
        );
        assert_eq!(ShareImportMode::parse("invalid"), None);
        assert_eq!(ShareImportMode::Review.as_str(), "review");
        assert_eq!(ShareImportMode::Merge.as_str(), "merge");
        assert_eq!(ShareImportMode::Force.as_str(), "force");
    }

    #[test]
    fn share_provider_parse() {
        assert_eq!(
            ShareProvider::parse("onedrive"),
            Some(ShareProvider::Onedrive)
        );
        assert_eq!(
            ShareProvider::parse("sharepoint"),
            Some(ShareProvider::Onedrive)
        );
        assert_eq!(ShareProvider::parse("github"), Some(ShareProvider::Github));
        assert_eq!(ShareProvider::parse("git"), Some(ShareProvider::Github));
        assert_eq!(ShareProvider::parse("dropbox"), None);
    }

    #[test]
    fn default_onedrive_url_is_empty() {
        assert_eq!(ShareConfig::default().onedrive.share_url, "");
        let project_dir = TempDir::new().unwrap();
        write_share_json(
            &project_dir.path().join(CONFIG_FILENAME),
            serde_json::json!({ "provider": "onedrive", "onedrive": { "shareUrl": "  " } }),
        );
        assert_eq!(
            load_from_project(project_dir.path())
                .onedrive
                .share_url
                .trim(),
            ""
        );
    }

    #[test]
    fn project_config_overrides_defaults() {
        let project_dir = TempDir::new().unwrap();
        write_share_json(
            &project_dir.path().join(CONFIG_FILENAME),
            serde_json::json!({
                "provider": "onedrive",
                "importMode": "merge",
                "autoSyncMinutes": 5,
                "onedrive": { "shareUrl": "https://contoso.sharepoint.com/team" }
            }),
        );

        let cfg = load_from_project(project_dir.path());
        assert_eq!(cfg.provider, ShareProvider::Onedrive);
        assert_eq!(cfg.import_mode, ShareImportMode::Merge);
        assert_eq!(cfg.auto_sync_minutes, 5);
        assert_eq!(
            cfg.onedrive.share_url,
            "https://contoso.sharepoint.com/team"
        );
    }

    #[test]
    fn global_config_is_ignored() {
        let global_dir = TempDir::new().unwrap();
        let global_path = global_dir.path().join("config.json");
        write_share_json(
            &global_path,
            serde_json::json!({
                "importMode": "force",
                "autoSyncMinutes": 99
            }),
        );

        let project_dir = TempDir::new().unwrap();
        write_share_json(
            &project_dir.path().join(CONFIG_FILENAME),
            serde_json::json!({
                "importMode": "review",
                "autoSyncMinutes": 15
            }),
        );

        let cfg = load_from_project(project_dir.path());
        assert_eq!(cfg.import_mode, ShareImportMode::Review);
        assert_eq!(cfg.auto_sync_minutes, 15);
    }

    #[test]
    fn merge_global_then_project_override() {
        let project_dir = TempDir::new().unwrap();
        write_share_json(
            &project_dir.path().join(CONFIG_FILENAME),
            serde_json::json!({
                "provider": "onedrive",
                "importMode": "merge",
                "autoSyncMinutes": 5,
                "onedrive": { "shareUrl": "https://contoso.sharepoint.com/global" },
                "github": {
                    "repoUrl": "https://github.com/acme/ax-policy.git",
                    "branch": "develop"
                }
            }),
        );

        let cfg = load_from_project(project_dir.path());
        assert_eq!(cfg.provider, ShareProvider::Onedrive);
        assert_eq!(cfg.import_mode, ShareImportMode::Merge);
        assert_eq!(cfg.auto_sync_minutes, 5);
        assert_eq!(
            cfg.onedrive.share_url,
            "https://contoso.sharepoint.com/global"
        );
        assert_eq!(cfg.github.repo_url, "https://github.com/acme/ax-policy.git");
        assert_eq!(cfg.github.branch, "develop");
    }

    #[test]
    fn project_can_switch_provider() {
        let project_dir = TempDir::new().unwrap();
        write_share_json(
            &project_dir.path().join(CONFIG_FILENAME),
            serde_json::json!({
                "provider": "github",
                "github": {
                    "repoUrl": "https://github.com/team/policy-pack.git",
                    "subpath": "packs/default"
                }
            }),
        );

        let cfg = load_from_project(project_dir.path());
        assert_eq!(cfg.provider, ShareProvider::Github);
        assert_eq!(
            cfg.github.repo_url,
            "https://github.com/team/policy-pack.git"
        );
        assert_eq!(cfg.github.subpath, "packs/default");
    }

    #[test]
    fn content_config_from_project() {
        let project_dir = TempDir::new().unwrap();
        write_share_json(
            &project_dir.path().join(CONFIG_FILENAME),
            serde_json::json!({
                "content": { "rules": false, "skills": true, "memory": false }
            }),
        );

        let cfg = load_from_project(project_dir.path());
        assert!(!cfg.content.rules);
        assert!(cfg.content.skills);
        assert!(!cfg.content.memory);
    }

    fn github_with_token(token: &str) -> ShareConfig {
        let mut config = ShareConfig {
            provider: ShareProvider::Github,
            ..Default::default()
        };
        config.github.repo_url = "https://gitlab.example.com/team/policy.git".into();
        config.github.token = token.into();
        config
    }

    #[test]
    fn the_git_token_is_never_written_to_ax_json_nor_returned_by_the_api() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let store = home.path().join("auth/git-share.json");
        let vault = MemoryVault::default();
        write_project_share_config_in(
            project.path(),
            &github_with_token("glpat-secret-1"),
            &vault,
            &store,
        )
        .unwrap();
        let on_disk = fs::read_to_string(project.path().join(CONFIG_FILENAME)).unwrap();
        assert!(!on_disk.contains("glpat-secret-1"), "{on_disk}");
        assert!(!on_disk.contains("hasToken"), "{on_disk}");
        let api =
            serde_json::to_value(load_share_config_in(project.path(), &vault, &store)).unwrap();
        assert!(!api.to_string().contains("glpat-secret-1"), "{api}");
        assert_eq!(api["github"]["hasToken"], true, "{api}");
        // Sync still gets the token.
        assert_eq!(
            load_share_config_in(project.path(), &vault, &store)
                .github
                .token,
            "glpat-secret-1"
        );
        assert!(!store.exists(), "no plain-text token file is written");
    }

    #[test]
    fn an_empty_token_keeps_the_stored_one_and_clear_token_removes_it() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let store = home.path().join("auth/git-share.json");
        let vault = MemoryVault::default();
        write_project_share_config_in(
            project.path(),
            &github_with_token("glpat-2"),
            &vault,
            &store,
        )
        .unwrap();
        // The UI saves other settings without a token.
        write_project_share_config_in(project.path(), &github_with_token(""), &vault, &store)
            .unwrap();
        assert_eq!(
            load_share_config_in(project.path(), &vault, &store)
                .github
                .token,
            "glpat-2"
        );

        let mut clear = github_with_token("");
        clear.github.clear_token = true;
        write_project_share_config_in(project.path(), &clear, &vault, &store).unwrap();
        let cfg = load_share_config_in(project.path(), &vault, &store);
        assert_eq!(cfg.github.token, "");
        assert!(!cfg.github.has_token);
    }

    #[test]
    fn a_token_left_in_an_older_ax_json_moves_to_the_store_on_save() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let store = home.path().join("auth/git-share.json");
        let vault = MemoryVault::default();
        write_share_json(
            &project.path().join(CONFIG_FILENAME),
            serde_json::json!({
                "provider": "github",
                "github": { "repoUrl": "https://gitlab.example.com/team/policy.git", "token": "glpat-old" }
            }),
        );
        let cfg = load_share_config_in(project.path(), &vault, &store);
        assert_eq!(cfg.github.token, "glpat-old");
        write_project_share_config_in(project.path(), &cfg, &vault, &store).unwrap();
        let on_disk = fs::read_to_string(project.path().join(CONFIG_FILENAME)).unwrap();
        assert!(!on_disk.contains("glpat-old"), "{on_disk}");
        assert_eq!(
            load_share_config_in(project.path(), &vault, &store)
                .github
                .token,
            "glpat-old"
        );
    }

    const REPO: &str = "https://gitlab.example.com/team/policy.git";

    #[test]
    fn a_saved_token_goes_to_the_credential_store_only() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("auth/git-share.json");
        let vault = MemoryVault::default();
        write_project_share_config_in(
            project.path(),
            &github_with_token("glpat-k1"),
            &vault,
            &legacy,
        )
        .unwrap();
        assert!(!legacy.exists(), "a plain-text token file was written");
        let on_disk = fs::read_to_string(project.path().join(CONFIG_FILENAME)).unwrap();
        assert!(!on_disk.contains("glpat-k1"), "{on_disk}");
        assert_eq!(
            vault
                .get(&vault_key(project.path(), REPO))
                .unwrap()
                .as_deref(),
            Some("glpat-k1")
        );
        let cfg = load_share_config_in(project.path(), &vault, &legacy);
        assert_eq!(cfg.github.token, "glpat-k1");
        let api = serde_json::to_value(crate::sync::redacted_for_api(cfg)).unwrap();
        assert_eq!(api["github"]["tokenSet"], true, "{api}");
        assert!(!api.to_string().contains("glpat-k1"), "{api}");
    }

    #[test]
    fn tokens_are_kept_per_project_and_repo() {
        let one = TempDir::new().unwrap();
        let two = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        let vault = MemoryVault::default();
        write_project_share_config_in(one.path(), &github_with_token("glpat-one"), &vault, &legacy)
            .unwrap();
        write_project_share_config_in(two.path(), &github_with_token(""), &vault, &legacy).unwrap();
        assert_eq!(
            load_share_config_in(two.path(), &vault, &legacy)
                .github
                .token,
            ""
        );
    }

    #[test]
    fn a_token_in_ax_json_moves_to_the_credential_store_on_sync() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        let path = project.path().join(CONFIG_FILENAME);
        fs::write(
            &path,
            serde_json::to_string_pretty(&serde_json::json!({
                "index": {"exclude": ["target"]},
                "share": {"provider": "github", "github": {"repoUrl": REPO, "token": "glpat-old"}}
            }))
            .unwrap(),
        )
        .unwrap();
        let vault = MemoryVault::default();
        migrate_share_token_in(project.path(), &vault, &legacy);
        let cfg = load_share_config_in(project.path(), &vault, &legacy);
        assert_eq!(cfg.github.token, "glpat-old");
        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains("glpat-old"), "{on_disk}");
        assert!(on_disk.contains("target"), "other keys are kept: {on_disk}");
        assert_eq!(
            vault
                .get(&vault_key(project.path(), REPO))
                .unwrap()
                .as_deref(),
            Some("glpat-old")
        );
    }

    #[test]
    fn a_token_in_the_old_token_file_is_copied_to_the_credential_store() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        fs::write(
            &legacy,
            serde_json::json!({"tokens": {REPO: "glpat-file"}}).to_string(),
        )
        .unwrap();
        write_share_json(
            &project.path().join(CONFIG_FILENAME),
            serde_json::json!({"provider": "github", "github": {"repoUrl": REPO}}),
        );
        let vault = MemoryVault::default();
        migrate_share_token_in(project.path(), &vault, &legacy);
        assert_eq!(
            load_share_config_in(project.path(), &vault, &legacy)
                .github
                .token,
            "glpat-file"
        );
        assert_eq!(
            vault
                .get(&vault_key(project.path(), REPO))
                .unwrap()
                .as_deref(),
            Some("glpat-file")
        );
    }

    #[test]
    fn without_a_credential_store_tokens_are_read_but_never_written_in_plain_text() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        let path = project.path().join(CONFIG_FILENAME);
        write_share_json(
            &path,
            serde_json::json!({"provider": "github", "github": {"repoUrl": REPO, "token": "glpat-old"}}),
        );
        let vault = MemoryVault {
            unavailable: true,
            ..Default::default()
        };
        let cfg = load_share_config_in(project.path(), &vault, &legacy);
        assert_eq!(cfg.github.token, "glpat-old", "the old token keeps working");
        assert!(fs::read_to_string(&path).unwrap().contains("glpat-old"));

        let err = write_project_share_config_in(
            project.path(),
            &github_with_token("glpat-new"),
            &vault,
            &legacy,
        )
        .unwrap_err();
        assert!(err.contains("credential store"), "{err}");
        assert!(!legacy.exists());
        assert!(!fs::read_to_string(&path).unwrap().contains("glpat-new"));
    }

    /// Reading the config (settings page GET, `ax policy share config`, a
    /// read-only server) never writes `ax.json` or the credential store.
    #[test]
    fn reading_the_config_writes_nothing() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        let path = project.path().join(CONFIG_FILENAME);
        write_share_json(
            &path,
            serde_json::json!({"provider": "github", "github": {"repoUrl": REPO, "token": "glpat-old"}}),
        );
        let before = fs::read(&path).unwrap();
        let vault = MemoryVault::default();
        let cfg = load_share_config_in(project.path(), &vault, &legacy);
        assert_eq!(cfg.github.token, "glpat-old");
        assert!(cfg.github.has_token);
        assert_eq!(fs::read(&path).unwrap(), before, "ax.json was rewritten");
        assert!(
            vault.tokens.lock().unwrap().is_empty(),
            "the store was written"
        );

        // The same for a token in the older per-user token file.
        write_share_json(
            &path,
            serde_json::json!({"provider": "github", "github": {"repoUrl": REPO}}),
        );
        fs::write(
            &legacy,
            serde_json::json!({"tokens": {REPO: "glpat-file"}}).to_string(),
        )
        .unwrap();
        let cfg = load_share_config_in(project.path(), &vault, &legacy);
        assert_eq!(cfg.github.token, "glpat-file");
        assert!(
            vault.tokens.lock().unwrap().is_empty(),
            "the store was written"
        );
    }

    /// Without a credential store, a settings save (the Command Center sends
    /// an empty token) keeps the older token in `ax.json`: there is nowhere
    /// else to keep it, and sync would silently lose its API access.
    #[test]
    fn saving_other_settings_without_a_store_keeps_the_older_token() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        let path = project.path().join(CONFIG_FILENAME);
        write_share_json(
            &path,
            serde_json::json!({"provider": "github", "github": {"repoUrl": REPO, "token": "glpat-old"}}),
        );
        let vault = MemoryVault {
            unavailable: true,
            ..Default::default()
        };
        let mut other = github_with_token("");
        other.github.branch = "release".into();
        write_project_share_config_in(project.path(), &other, &vault, &legacy).unwrap();
        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(on_disk.contains("release"), "{on_disk}");
        let cfg = load_share_config_in(project.path(), &vault, &legacy);
        assert_eq!(cfg.github.token, "glpat-old", "the older token was lost");

        // Clearing it still removes it.
        let mut clear = github_with_token("");
        clear.github.clear_token = true;
        let _ = write_project_share_config_in(project.path(), &clear, &vault, &legacy);
        assert!(!fs::read_to_string(&path).unwrap().contains("glpat-old"));
    }

    /// With a credential store, a settings save moves an older `ax.json`
    /// token into the store instead of dropping it.
    #[test]
    fn saving_other_settings_moves_the_older_token_to_the_store() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        let path = project.path().join(CONFIG_FILENAME);
        write_share_json(
            &path,
            serde_json::json!({"provider": "github", "github": {"repoUrl": REPO, "token": "glpat-old"}}),
        );
        let vault = MemoryVault::default();
        write_project_share_config_in(project.path(), &github_with_token(""), &vault, &legacy)
            .unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("glpat-old"));
        assert_eq!(
            vault
                .get(&vault_key(project.path(), REPO))
                .unwrap()
                .as_deref(),
            Some("glpat-old")
        );
    }

    /// Clearing the token in the same save that clears or changes the
    /// repository URL must still remove the token stored for the old URL;
    /// otherwise it stays in the credential store where nobody can see it.
    #[test]
    fn clear_token_with_a_new_or_empty_url_removes_the_old_urls_token() {
        for new_url in ["", "https://gitlab.example.com/team/other.git"] {
            let project = TempDir::new().unwrap();
            let home = TempDir::new().unwrap();
            let legacy = home.path().join("git-share.json");
            let vault = MemoryVault::default();
            write_project_share_config_in(
                project.path(),
                &github_with_token("glpat-v"),
                &vault,
                &legacy,
            )
            .unwrap();
            let mut clear = github_with_token("");
            clear.github.repo_url = new_url.into();
            clear.github.clear_token = true;
            write_project_share_config_in(project.path(), &clear, &vault, &legacy).unwrap();
            assert!(
                vault.tokens.lock().unwrap().is_empty(),
                "a token for {REPO} stayed after clearing with url {new_url:?}"
            );
        }
    }

    /// Moving to another repository drops the token of the old one: it is
    /// for a repository ax no longer syncs, and the settings no longer show it.
    #[test]
    fn changing_the_repo_url_removes_the_old_urls_token() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        let vault = MemoryVault::default();
        write_project_share_config_in(
            project.path(),
            &github_with_token("glpat-v"),
            &vault,
            &legacy,
        )
        .unwrap();
        let other = "https://gitlab.example.com/team/other.git";
        let mut moved = github_with_token("glpat-new");
        moved.github.repo_url = other.into();
        write_project_share_config_in(project.path(), &moved, &vault, &legacy).unwrap();
        let tokens = vault.tokens.lock().unwrap().clone();
        assert_eq!(tokens.len(), 1, "{tokens:?}");
        assert_eq!(
            tokens
                .get(&vault_key(project.path(), other))
                .map(String::as_str),
            Some("glpat-new")
        );
    }

    #[test]
    fn clear_token_removes_it_everywhere() {
        let project = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        fs::write(
            &legacy,
            serde_json::json!({"tokens": {REPO: "glpat-file"}}).to_string(),
        )
        .unwrap();
        let vault = MemoryVault::default();
        write_project_share_config_in(
            project.path(),
            &github_with_token("glpat-v"),
            &vault,
            &legacy,
        )
        .unwrap();
        let mut clear = github_with_token("");
        clear.github.clear_token = true;
        write_project_share_config_in(project.path(), &clear, &vault, &legacy).unwrap();
        let cfg = load_share_config_in(project.path(), &vault, &legacy);
        assert_eq!(cfg.github.token, "");
        assert!(!cfg.github.has_token);
        // A sync does not bring the older token back either.
        migrate_share_token_in(project.path(), &vault, &legacy);
        let cfg = load_share_config_in(project.path(), &vault, &legacy);
        assert_eq!(cfg.github.token, "", "the older token came back");
    }

    /// The older token file is shared by every project on the machine. A
    /// project that clears its token must not take the token away from
    /// another project that has not synced since the upgrade.
    #[test]
    fn clearing_the_token_leaves_the_shared_older_token_file_alone() {
        let one = TempDir::new().unwrap();
        let two = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        fs::write(
            &legacy,
            serde_json::json!({"tokens": {REPO: "glpat-file"}}).to_string(),
        )
        .unwrap();
        write_share_json(
            &two.path().join(CONFIG_FILENAME),
            serde_json::json!({"provider": "github", "github": {"repoUrl": REPO}}),
        );
        let vault = MemoryVault::default();
        let mut clear = github_with_token("");
        clear.github.clear_token = true;
        write_project_share_config_in(one.path(), &clear, &vault, &legacy).unwrap();
        assert_eq!(
            load_share_config_in(one.path(), &vault, &legacy)
                .github
                .token,
            ""
        );
        assert_eq!(
            load_share_config_in(two.path(), &vault, &legacy)
                .github
                .token,
            "glpat-file",
            "another project lost its older token"
        );
    }

    /// The same when a project moves to another repository URL.
    #[test]
    fn changing_the_repo_url_leaves_the_shared_older_token_file_alone() {
        let one = TempDir::new().unwrap();
        let two = TempDir::new().unwrap();
        let home = TempDir::new().unwrap();
        let legacy = home.path().join("git-share.json");
        fs::write(
            &legacy,
            serde_json::json!({"tokens": {REPO: "glpat-file"}}).to_string(),
        )
        .unwrap();
        write_share_json(
            &two.path().join(CONFIG_FILENAME),
            serde_json::json!({"provider": "github", "github": {"repoUrl": REPO}}),
        );
        let vault = MemoryVault::default();
        write_project_share_config_in(one.path(), &github_with_token(""), &vault, &legacy).unwrap();
        let mut moved = github_with_token("");
        moved.github.repo_url = "https://gitlab.example.com/team/other.git".into();
        write_project_share_config_in(one.path(), &moved, &vault, &legacy).unwrap();
        assert_eq!(
            load_share_config_in(two.path(), &vault, &legacy)
                .github
                .token,
            "glpat-file",
            "another project lost its older token"
        );
        // The moved project's own copy of the old URL's token is gone.
        assert!(vault.get(&vault_key(one.path(), REPO)).unwrap().is_none());
    }
}
