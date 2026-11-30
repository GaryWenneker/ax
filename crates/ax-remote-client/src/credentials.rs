//! Credential secrets live only in the OS credential store. Disk holds URL/client metadata.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    pub url: String,
    pub client_id: String,
    pub issuer: String,
    pub resource: String,
    pub token_endpoint: String,
    pub revocation_endpoint: Option<String>,
    pub expires_at: u64,
    /// Who uses this sign-in ([`USER_AX`], [`USER_ADMIN`]). One entry per
    /// address is shared by all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub users: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
}

/// `ax mcp remote login` and the Command Center.
pub const USER_AX: &str = "ax";
/// The ax-admin application.
pub const USER_ADMIN: &str = "ax-admin";

/// What is left after one user lets go of a sign-in.
#[derive(Debug, PartialEq)]
enum Release {
    /// Nobody uses it any more: remove the tokens and revoke them.
    Revoke,
    /// Others still use it (or nothing was stored): keep it, with this list.
    Keep(Vec<Connection>),
}

/// Stands for the users of an entry stored before users were recorded. They
/// are unknown, so such an entry is never revoked on someone else's behalf.
const USER_UNKNOWN: &str = "unknown";

fn users_of(connection: &Connection) -> Vec<String> {
    if connection.users.is_empty() {
        vec![USER_UNKNOWN.to_string()]
    } else {
        connection.users.clone()
    }
}

/// The list after saving `connection`, which replaces the entry of its
/// address. The users of the old entry stay users of the new one.
fn merged(mut list: Vec<Connection>, mut connection: Connection) -> Vec<Connection> {
    if let Some(old) = list.iter().find(|c| c.url == connection.url) {
        for user in users_of(old) {
            if !connection.users.contains(&user) {
                connection.users.push(user);
            }
        }
    }
    list.retain(|c| c.url != connection.url);
    list.push(connection);
    list
}

/// What happens when `user` stops using the sign-in for `url`.
fn released(mut list: Vec<Connection>, url: &str, user: &str) -> Release {
    let Some(entry) = list.iter_mut().find(|c| c.url == url) else {
        return Release::Keep(list);
    };
    let mut users = users_of(entry);
    users.retain(|u| u != user);
    if users.is_empty() {
        return Release::Revoke;
    }
    entry.users = users;
    Release::Keep(list)
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn metadata_path() -> Result<PathBuf, String> {
    let home = ax_utils::paths::home_dir().ok_or("Home directory unavailable")?;
    Ok(home.join(".ax/remote-connections.json"))
}

fn entry(url: &str) -> Result<keyring::Entry, String> {
    let id = hex::encode(Sha256::digest(url.as_bytes()));
    keyring::Entry::new("io.wenneker.ax.remote-mcp", &id)
        .map_err(|_| "OS credential store unavailable".into())
}

pub fn load_tokens(url: &str) -> Result<Tokens, String> {
    let text = entry(url)?
        .get_password()
        .map_err(|_| "No credentials available; connect again or unlock the OS credential store")?;
    serde_json::from_str(&text).map_err(|_| "Stored credentials are invalid; reconnect".into())
}

pub fn connections() -> Result<Vec<Connection>, String> {
    let _lock = lock_file("remote-connections.lock")?;
    read_connections()
}

fn read_connections() -> Result<Vec<Connection>, String> {
    read_connections_at(&metadata_path()?)
}

fn read_connections_at(path: &std::path::Path) -> Result<Vec<Connection>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            serde_json::from_str(&text).map_err(|_| "Invalid remote connection metadata".into())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err("Cannot read remote connection metadata".into()),
    }
}

pub fn connection(url: &str) -> Result<Connection, String> {
    find_connection(url)?.ok_or_else(|| "Remote server is not connected".into())
}

/// The metadata entry of `url`, or `None` when there is none.
pub fn find_connection(url: &str) -> Result<Option<Connection>, String> {
    Ok(connections()?.into_iter().find(|c| c.url == url))
}

#[cfg(test)]
thread_local! {
    /// Makes `write_connections` fail on this thread, so a test can force a
    /// failed metadata write whatever the file permissions (root ignores them).
    static FAIL_METADATA_WRITE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn write_connections(connections: &[Connection]) -> Result<(), String> {
    #[cfg(test)]
    if FAIL_METADATA_WRITE.with(std::cell::Cell::get) {
        return Err("Cannot write connection metadata".into());
    }
    write_connections_at(&metadata_path()?, connections)
}

fn write_connections_at(path: &std::path::Path, connections: &[Connection]) -> Result<(), String> {
    let parent = path.parent().ok_or("Invalid metadata path")?;
    std::fs::create_dir_all(parent).map_err(|_| "Cannot create connection directory")?;
    let temp = parent.join(format!("remote-connections-{}.tmp", uuid::Uuid::new_v4()));
    let bytes =
        serde_json::to_vec_pretty(connections).map_err(|_| "Cannot encode connection metadata")?;
    let written = write_private(&temp, &bytes);
    // rename replaces an existing file on every platform (on Windows through
    // MoveFileExW with MOVEFILE_REPLACE_EXISTING), so the old file stays in
    // place until the new one takes over.
    let result = written.and_then(|()| {
        std::fs::rename(&temp, path).map_err(|_| "Cannot update connection metadata".to_string())
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Creates `path` (which must not exist) readable only by the owner, then
/// writes `bytes`. The mode is set at creation, so the content is never
/// readable by others, not even briefly.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|_| "Cannot write connection metadata")?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|_| "Cannot write connection metadata".to_string())
}

pub fn save(connection: Connection, tokens: &Tokens) -> Result<(), String> {
    let _lock = lock_file("remote-connections.lock")?;
    // Read the metadata first: a secret stored while the list cannot be read
    // or written would have no entry that lets a command find and remove it.
    let entry = entry(&connection.url)?;
    let existing = read_connections()?;
    let listed = existing.iter().any(|c| c.url == connection.url);
    let list = merged(existing, connection);
    write_tokens(&entry, tokens)?;
    let written = write_connections(&list);
    if written.is_err() && !listed {
        // No entry points to the new secret, so take it out again (best
        // effort). A listed address keeps its secret: logout still finds it.
        let _ = entry.delete_credential();
    }
    written
}

fn write_tokens(entry: &keyring::Entry, tokens: &Tokens) -> Result<(), String> {
    let text = serde_json::to_string(tokens).map_err(|_| "Cannot encode credentials")?;
    entry.set_password(&text).map_err(|_| {
        "Cannot save credentials in OS credential store; no plaintext fallback is used".into()
    })
}

pub fn remove(url: &str) -> Result<(), String> {
    let _lock = lock_file("remote-connections.lock")?;
    match entry(url)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(_) => return Err("Cannot remove credentials from OS credential store".into()),
    }
    let mut list = read_connections()?;
    list.retain(|c| c.url != url);
    write_connections(&list)
}

/// Lets `user` stop using the sign-in for `url`. Returns true when nobody
/// uses it any more, so the caller removes and revokes the tokens. Otherwise
/// only `user` is taken off the entry.
pub fn release(url: &str, user: &str) -> Result<bool, String> {
    let _lock = lock_file("remote-connections.lock")?;
    match released(read_connections()?, url, user) {
        Release::Revoke => Ok(true),
        Release::Keep(list) => write_connections(&list).map(|()| false),
    }
}

fn lock_file(name: &str) -> Result<std::fs::File, String> {
    use fs2::FileExt;
    let parent = metadata_path()?
        .parent()
        .ok_or("Invalid metadata path")?
        .to_path_buf();
    std::fs::create_dir_all(&parent).map_err(|_| "Cannot create connection directory")?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(parent.join(name))
        .map_err(|_| "Cannot open connection lock")?;
    file.lock_exclusive()
        .map_err(|_| "Cannot lock connection metadata")?;
    Ok(file)
}

pub fn lock_refresh(url: &str) -> Result<std::fs::File, String> {
    lock_file(&format!(
        "remote-refresh-{}.lock",
        hex::encode(Sha256::digest(url.as_bytes()))
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn secure_store_failure_has_no_plaintext_fallback_and_logout_removes_secret() {
        let entry =
            keyring::Entry::new_with_credential(Box::new(keyring::mock::MockCredential::default()));
        let mock: &keyring::mock::MockCredential = entry.get_credential().downcast_ref().unwrap();
        let tokens = Tokens {
            access_token: "private-access".into(),
            refresh_token: Some("private-refresh".into()),
        };
        mock.set_error(keyring::Error::Invalid("store".into(), "locked".into()));
        assert!(write_tokens(&entry, &tokens)
            .unwrap_err()
            .contains("no plaintext fallback"));
        assert!(matches!(entry.get_password(), Err(keyring::Error::NoEntry)));
        write_tokens(&entry, &tokens).unwrap();
        assert_eq!(
            serde_json::from_str::<Tokens>(&entry.get_password().unwrap())
                .unwrap()
                .access_token,
            "private-access"
        );
        entry.delete_credential().unwrap();
        assert!(matches!(entry.get_password(), Err(keyring::Error::NoEntry)));
        let connection = Connection {
            url: "https://ax.example/projects/demo/mcp".into(),
            client_id: "native".into(),
            issuer: "https://issuer.example/".into(),
            resource: "https://ax.example".into(),
            token_endpoint: "https://issuer.example/token".into(),
            revocation_endpoint: None,
            expires_at: 1,
            users: Vec::new(),
        };
        let metadata = serde_json::to_string(&connection).unwrap();
        assert!(!metadata.contains("private-access") && !metadata.contains("private-refresh"));
    }

    fn entry_for(url: &str, users: &[&str]) -> Connection {
        Connection {
            url: url.into(),
            client_id: "native".into(),
            issuer: "https://issuer.example/".into(),
            resource: "https://ax.example".into(),
            token_endpoint: "https://issuer.example/token".into(),
            revocation_endpoint: None,
            expires_at: 1,
            users: users.iter().map(|u| u.to_string()).collect(),
        }
    }

    const URL: &str = "https://ax.example/projects/app/mcp";

    #[test]
    fn connection_metadata_round_trips_privately_and_rejects_a_damaged_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".ax/remote-connections.json");
        assert_eq!(read_connections_at(&path).unwrap(), Vec::new());
        let other = "https://ax.example/projects/other/mcp";
        let list = merged(Vec::new(), entry_for(URL, &[USER_AX]));
        let list = merged(list, entry_for(other, &[USER_ADMIN]));
        write_connections_at(&path, &list).unwrap();
        assert_eq!(read_connections_at(&path).unwrap(), list);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // A save for an address replaces its entry and keeps its users.
        let mut renewed = entry_for(URL, &[]);
        renewed.expires_at = 99;
        let list = merged(read_connections_at(&path).unwrap(), renewed);
        write_connections_at(&path, &list).unwrap();
        let stored = read_connections_at(&path).unwrap();
        assert_eq!(stored.len(), 2);
        let entry = stored.iter().find(|c| c.url == URL).unwrap();
        assert_eq!(
            (entry.expires_at, entry.users.clone()),
            (99, vec![USER_AX.to_string()])
        );
        // A removal keeps the other entries.
        let mut list = stored;
        list.retain(|c| c.url != URL);
        write_connections_at(&path, &list).unwrap();
        assert_eq!(read_connections_at(&path).unwrap().len(), 1);
        // No temporary files are left behind.
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(
            names,
            vec![std::ffi::OsString::from("remote-connections.json")]
        );
        std::fs::write(&path, "{ not json").unwrap();
        assert!(read_connections_at(&path).unwrap_err().contains("Invalid"));
    }

    #[test]
    fn a_sign_in_used_by_the_cli_is_not_revoked_when_ax_admin_lets_go() {
        // The CLI signed in, then ax-admin signed in to the same address.
        let list = merged(
            vec![entry_for(URL, &[USER_AX])],
            entry_for(URL, &[USER_ADMIN]),
        );
        assert_eq!(list.len(), 1);
        match released(list, URL, USER_ADMIN) {
            Release::Keep(list) => assert_eq!(list[0].users, vec![USER_AX.to_string()]),
            Release::Revoke => panic!("ax-admin revoked the CLI's sign-in"),
        }
    }

    #[test]
    fn a_sign_in_stored_before_users_were_recorded_is_never_revoked_by_ax_admin() {
        let list = merged(vec![entry_for(URL, &[])], entry_for(URL, &[USER_ADMIN]));
        assert!(matches!(released(list, URL, USER_ADMIN), Release::Keep(_)));
        // A refresh keeps the users it found.
        let list = merged(vec![entry_for(URL, &[USER_ADMIN])], entry_for(URL, &[]));
        assert_eq!(list[0].users, vec![USER_ADMIN.to_string()]);
    }

    #[test]
    fn a_sign_in_only_ax_admin_uses_is_revoked_when_it_lets_go() {
        let other = "https://ax.example/projects/other/mcp";
        let list = vec![entry_for(URL, &[USER_ADMIN]), entry_for(other, &[USER_AX])];
        assert_eq!(released(list.clone(), URL, USER_ADMIN), Release::Revoke);
        // Nothing stored for the address: nothing to revoke.
        assert!(matches!(
            released(list, "https://ax.example/projects/none/mcp", USER_ADMIN),
            Release::Keep(_)
        ));
    }
}

/// Tests against a shared in-memory credential store and a temporary home.
#[cfg(test)]
pub(crate) mod store_tests {
    use super::*;
    use keyring::credential::{Credential, CredentialApi, CredentialBuilderApi};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};

    type Secrets = Arc<Mutex<HashMap<String, Vec<u8>>>>;

    #[derive(Debug)]
    struct Shared(Secrets, String);

    impl CredentialApi for Shared {
        fn set_secret(&self, secret: &[u8]) -> keyring::Result<()> {
            self.0
                .lock()
                .unwrap()
                .insert(self.1.clone(), secret.to_vec());
            Ok(())
        }
        fn get_secret(&self) -> keyring::Result<Vec<u8>> {
            self.0
                .lock()
                .unwrap()
                .get(&self.1)
                .cloned()
                .ok_or(keyring::Error::NoEntry)
        }
        fn delete_credential(&self) -> keyring::Result<()> {
            self.0
                .lock()
                .unwrap()
                .remove(&self.1)
                .map(|_| ())
                .ok_or(keyring::Error::NoEntry)
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    #[derive(Debug)]
    struct Builder(Secrets);

    impl CredentialBuilderApi for Builder {
        fn build(
            &self,
            _target: Option<&str>,
            service: &str,
            user: &str,
        ) -> keyring::Result<Box<Credential>> {
            Ok(Box::new(Shared(
                self.0.clone(),
                format!("{service}/{user}"),
            )))
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    /// The in-memory store, installed once as the default for this process.
    fn secrets() -> Secrets {
        static SECRETS: OnceLock<Secrets> = OnceLock::new();
        SECRETS
            .get_or_init(|| {
                let secrets = Secrets::default();
                keyring::set_default_credential_builder(Box::new(Builder(secrets.clone())));
                secrets
            })
            .clone()
    }

    /// Serializes the tests that point `AX_HOME_DIR` at a temporary home.
    pub(crate) fn temp_home() -> (std::sync::MutexGuard<'static, ()>, tempfile::TempDir) {
        static HOME: Mutex<()> = Mutex::new(());
        let guard = HOME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("AX_HOME_DIR", dir.path());
        secrets().lock().unwrap().clear();
        (guard, dir)
    }

    const URL: &str = "https://ax.example/projects/store/mcp";

    /// Runs `future` to completion; the home lock is a std mutex, which an
    /// async test must not hold across an await.
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    fn has_secret(url: &str) -> bool {
        entry(url).unwrap().get_password().is_ok()
    }

    fn tokens() -> Tokens {
        Tokens {
            access_token: "a".into(),
            refresh_token: Some("r".into()),
        }
    }

    fn connection() -> Connection {
        Connection {
            url: URL.into(),
            client_id: "native".into(),
            issuer: "https://issuer.example/".into(),
            resource: "https://ax.example".into(),
            token_endpoint: "https://issuer.example/token".into(),
            revocation_endpoint: None,
            expires_at: 1,
            users: vec![USER_AX.into()],
        }
    }

    #[test]
    fn save_checks_the_metadata_before_it_writes_the_secret() {
        let (_guard, _home) = temp_home();
        let path = metadata_path().unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ damaged").unwrap();
        assert!(save(connection(), &tokens()).is_err());
        assert!(
            !has_secret(URL),
            "a secret was stored that no command can find"
        );
        std::fs::remove_file(&path).unwrap();
        save(connection(), &tokens()).unwrap();
        assert!(has_secret(URL));
        assert_eq!(connections().unwrap().len(), 1);
    }

    #[test]
    fn save_removes_the_new_secret_again_when_the_metadata_write_fails() {
        let (_guard, _home) = temp_home();
        // A first save creates the metadata file and the lock file.
        save(connection(), &tokens()).unwrap();
        // The list can still be read, but writing it fails. This does not
        // rely on file modes, which a process running as root ignores.
        FAIL_METADATA_WRITE.with(|fail| fail.set(true));
        let other = "https://ax.example/projects/other-store/mcp";
        let mut second = connection();
        second.url = other.into();
        let result = save(second, &tokens());
        // A renewed sign-in for a known address keeps its secret: the entry
        // that lets logout find it is still there.
        let renewed = save(connection(), &tokens());
        FAIL_METADATA_WRITE.with(|fail| fail.set(false));
        assert!(result.is_err(), "the metadata write was expected to fail");
        assert!(
            !has_secret(other),
            "a secret was left that no metadata entry points to"
        );
        assert!(renewed.is_err());
        assert!(
            has_secret(URL),
            "the secret of a listed address was removed"
        );
        assert_eq!(connections().unwrap().len(), 1);
    }

    #[test]
    fn logout_removes_a_secret_whose_metadata_entry_is_missing() {
        let (_guard, _home) = temp_home();
        write_tokens(&entry(URL).unwrap(), &tokens()).unwrap();
        assert!(connections().unwrap().is_empty());
        block_on(crate::client::logout(URL)).unwrap();
        assert!(!has_secret(URL));
    }

    #[test]
    fn logout_removes_the_secret_and_the_metadata_entry() {
        let (_guard, _home) = temp_home();
        save(connection(), &tokens()).unwrap();
        block_on(crate::client::logout(URL)).unwrap();
        assert!(!has_secret(URL));
        assert!(connections().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_metadata_replace_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        // A directory in the way makes the rename fail.
        let path = dir.path().join("remote-connections.json");
        std::fs::create_dir_all(path.join("blocker")).unwrap();
        assert!(write_connections_at(&path, &[connection()]).is_err());
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(
            names,
            vec![std::ffi::OsString::from("remote-connections.json")]
        );
    }
}
