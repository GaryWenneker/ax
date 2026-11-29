//! Bring your own key. Configuration holds a reference; the value is read at
//! call time and lives only inside a [`Secret`], which prints as a mask and
//! clears its memory on drop. ax writes a credential to one place only: the
//! OS credential store. There is no plaintext fallback.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use zeroize::Zeroizing;

use crate::error::IntelligenceError;

pub const SERVICE: &str = "io.wenneker.ax.intelligence";
pub const MASK: &str = "****";
const MAX_FILE_BYTES: u64 = 16 * 1024;

/// A credential value. `Debug` and `Display` print [`MASK`].
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    /// The value, for the one place that puts it into a request header.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(MASK)
    }
}

impl std::fmt::Display for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(MASK)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialRef {
    Env(String),
    Keychain(String),
    File(PathBuf),
}

fn bad_reference() -> IntelligenceError {
    IntelligenceError::ConfigInvalid {
        key: "credentialRef".into(),
        reason: "must be env:NAME, keychain:NAME or file:/absolute/path; a literal credential is not accepted".into(),
    }
}

fn store_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

impl CredentialRef {
    /// The text is never put into the error: a pasted key would land there.
    pub fn parse(reference: &str) -> Result<Self, IntelligenceError> {
        if let Some(name) = reference.strip_prefix("env:") {
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Ok(Self::Env(name.to_string()));
            }
        } else if let Some(name) = reference.strip_prefix("keychain:") {
            if store_name(name) {
                return Ok(Self::Keychain(name.to_string()));
            }
        } else if let Some(path) = reference.strip_prefix("file:") {
            if path.starts_with('/') && path.len() > 1 && !path.contains("..") {
                return Ok(Self::File(PathBuf::from(path)));
            }
        }
        Err(bad_reference())
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Env(_) => "env",
            Self::Keychain(_) => "keychain",
            Self::File(_) => "file",
        }
    }
}

pub trait SecretStore: Send + Sync {
    fn get(&self, id: &str) -> Result<Option<Secret>, IntelligenceError>;
    fn set(&self, id: &str, secret: &Secret) -> Result<(), IntelligenceError>;
    /// True when an entry existed and the store confirmed its removal.
    fn delete(&self, id: &str) -> Result<bool, IntelligenceError>;
}

/// macOS Keychain, Windows Credential Manager or the Linux Secret Service.
pub struct KeychainStore;

fn entry(id: &str) -> Result<keyring::Entry, IntelligenceError> {
    keyring::Entry::new(SERVICE, id).map_err(|_| IntelligenceError::CredentialStoreUnavailable)
}

impl SecretStore for KeychainStore {
    fn get(&self, id: &str) -> Result<Option<Secret>, IntelligenceError> {
        match entry(id)?.get_password() {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(IntelligenceError::CredentialStoreUnavailable),
        }
    }

    fn set(&self, id: &str, secret: &Secret) -> Result<(), IntelligenceError> {
        entry(id)?
            .set_password(secret.expose())
            .map_err(|_| IntelligenceError::CredentialStoreUnavailable)
    }

    fn delete(&self, id: &str) -> Result<bool, IntelligenceError> {
        match entry(id)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(_) => Err(IntelligenceError::CredentialStoreUnavailable),
        }
    }
}

/// Keeps secrets in memory and writes nothing. For tests.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl MemoryStore {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.map().keys().cloned().collect();
        ids.sort();
        ids
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, id: &str) -> Result<Option<Secret>, IntelligenceError> {
        Ok(self.map().get(id).map(|value| Secret::new(value.clone())))
    }

    fn set(&self, id: &str, secret: &Secret) -> Result<(), IntelligenceError> {
        self.map()
            .insert(id.to_string(), secret.expose().to_string());
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<bool, IntelligenceError> {
        Ok(self.map().remove(id).is_some())
    }
}

/// A machine with no credential store: every call fails closed.
pub struct NoStore;

impl SecretStore for NoStore {
    fn get(&self, _id: &str) -> Result<Option<Secret>, IntelligenceError> {
        Err(IntelligenceError::CredentialStoreUnavailable)
    }

    fn set(&self, _id: &str, _secret: &Secret) -> Result<(), IntelligenceError> {
        Err(IntelligenceError::CredentialStoreUnavailable)
    }

    fn delete(&self, _id: &str) -> Result<bool, IntelligenceError> {
        Err(IntelligenceError::CredentialStoreUnavailable)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialScope<'a> {
    User,
    Project(&'a str),
}

fn store_id(name: &str, scope: CredentialScope<'_>) -> String {
    match scope {
        CredentialScope::User => format!("user/{name}"),
        CredentialScope::Project(project) => {
            format!(
                "project/{}/{name}",
                blake3::hash(project.as_bytes()).to_hex()
            )
        }
    }
}

/// Reads credential values. `env` is injected so that a test never touches
/// the process environment.
pub struct Credentials<'a> {
    pub store: &'a dyn SecretStore,
    pub env: &'a (dyn Fn(&str) -> Option<String> + Send + Sync),
    /// Canonical root of the project the request belongs to, when it has one.
    pub project_root: Option<&'a Path>,
    pub project_id: Option<&'a str>,
}

fn name_checked(name: &str) -> Result<(), IntelligenceError> {
    if store_name(name) {
        Ok(())
    } else {
        Err(IntelligenceError::ConfigInvalid {
            key: "credential".into(),
            reason: "a credential name is 1 to 128 letters, digits, '_', '-' or '.'".into(),
        })
    }
}

impl Credentials<'_> {
    /// The value behind `reference`, read now. A keychain reference uses the
    /// project's own entry inside that project and the user's entry otherwise.
    pub fn resolve(&self, reference: &CredentialRef) -> Result<Secret, IntelligenceError> {
        match reference {
            CredentialRef::Env(name) => (self.env)(name)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .map(Secret::new)
                .ok_or(IntelligenceError::CredentialMissing),
            CredentialRef::Keychain(name) => {
                if let Some(project) = self.project_id {
                    if let Some(secret) = self
                        .store
                        .get(&store_id(name, CredentialScope::Project(project)))?
                    {
                        return Ok(secret);
                    }
                }
                self.store
                    .get(&store_id(name, CredentialScope::User))?
                    .ok_or(IntelligenceError::CredentialMissing)
            }
            CredentialRef::File(path) => self.read_file(path),
        }
    }

    fn read_file(&self, path: &Path) -> Result<Secret, IntelligenceError> {
        if !path.is_absolute() {
            return Err(IntelligenceError::CredentialUnsafe(
                "the path is not absolute",
            ));
        }
        let real = match std::fs::canonicalize(path) {
            Ok(real) => real,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(IntelligenceError::CredentialMissing)
            }
            Err(_) => {
                return Err(IntelligenceError::CredentialUnsafe(
                    "the file cannot be read",
                ))
            }
        };
        if let Some(root) = self.project_root {
            let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
            if real.starts_with(&root) {
                return Err(IntelligenceError::CredentialUnsafe(
                    "the file is inside the project",
                ));
            }
        }
        let meta = std::fs::metadata(&real)
            .map_err(|_| IntelligenceError::CredentialUnsafe("the file cannot be read"))?;
        if !meta.is_file() {
            return Err(IntelligenceError::CredentialUnsafe(
                "the path is not a regular file",
            ));
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err(IntelligenceError::CredentialUnsafe(
                "the file is larger than 16 KiB",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err(IntelligenceError::CredentialUnsafe(
                    "the file is readable by group or others",
                ));
            }
        }
        let text = Zeroizing::new(
            std::fs::read_to_string(&real)
                .map_err(|_| IntelligenceError::CredentialUnsafe("the file cannot be read"))?,
        );
        let value = text.trim();
        if value.is_empty() {
            return Err(IntelligenceError::CredentialMissing);
        }
        Ok(Secret::new(value))
    }

    /// Store a value in the OS credential store. Returns the mask to print.
    pub fn set(
        &self,
        name: &str,
        scope: CredentialScope<'_>,
        secret: &Secret,
    ) -> Result<&'static str, IntelligenceError> {
        name_checked(name)?;
        if secret.expose().trim().is_empty() {
            return Err(IntelligenceError::CredentialMissing);
        }
        self.store.set(&store_id(name, scope), secret)?;
        Ok(MASK)
    }

    /// Remove a stored value. True when the store confirmed a deletion.
    pub fn remove(
        &self,
        name: &str,
        scope: CredentialScope<'_>,
    ) -> Result<bool, IntelligenceError> {
        name_checked(name)?;
        self.store.delete(&store_id(name, scope))
    }

    /// Whether `reference` points at a value right now, without returning it.
    pub fn present(&self, reference: &CredentialRef) -> Result<bool, IntelligenceError> {
        match self.resolve(reference) {
            Ok(_) => Ok(true),
            Err(IntelligenceError::CredentialMissing) => Ok(false),
            Err(error) => Err(error),
        }
    }
}
