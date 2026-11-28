//! Save and restore Cursor IDE auth sessions (state.vscdb + auth.json).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

const AUTH_KEYS: &[&str] = &[
    "cursorAuth/accessToken",
    "cursorAuth/refreshToken",
    "cursorAuth/stripeMembershipType",
    "cursorAuth/stripeSubscriptionStatus",
    "cursorAuth/cachedEmail",
    "cursorAuth/cachedSignUpType",
    "cursorAuth/cachedScopedProfile",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthJsonFile {
    pub access_token: String,
    pub refresh_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CursorAuthSnapshot {
    pub version: u32,
    pub saved_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub email: String,
    pub membership: String,
    pub subscription_status: String,
    pub sign_up_type: String,
    pub scoped_profile: String,
    pub auth_json: AuthJsonFile,
    #[serde(default)]
    pub vscdb_keys: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedProfileMeta {
    pub name: String,
    pub label: String,
    pub email: String,
    pub membership: String,
    pub saved_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Manifest {
    #[serde(default)]
    active: Option<String>,
    #[serde(default)]
    profiles: Vec<String>,
}

pub fn cursor_roaming_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("Cursor"))
}

pub fn auth_json_path() -> Option<PathBuf> {
    cursor_roaming_dir().map(|d| d.join("auth.json"))
}

pub fn state_vscdb_path() -> Option<PathBuf> {
    cursor_roaming_dir().map(|d| d.join("User").join("globalStorage").join("state.vscdb"))
}

pub fn profiles_dir() -> Option<PathBuf> {
    ax_utils::paths::home_dir().map(|h| h.join(".ax").join("cursor-auth"))
}

fn manifest_path() -> Option<PathBuf> {
    profiles_dir().map(|d| d.join("manifest.json"))
}

fn profile_path(name: &str) -> Result<PathBuf, String> {
    validate_name(name)?;
    profiles_dir()
        .map(|d| d.join(format!("{name}.json")))
        .ok_or_else(|| "no home directory".into())
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("profile name cannot be empty".into());
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(
            "profile name may only contain letters, numbers, hyphens, and underscores".into(),
        );
    }
    Ok(())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn cursor_process_running() -> bool {
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", "IMAGENAME eq Cursor.exe", "/NH"])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .any(|l| l.to_ascii_lowercase().contains("cursor.exe"))
            })
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("pgrep")
            .arg("-x")
            .arg("Cursor")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}

fn open_vscdb(path: &Path) -> Result<Connection, String> {
    Connection::open(path).map_err(|e| format!("open state.vscdb: {e}"))
}

fn read_vscdb_keys(conn: &Connection) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    for key in AUTH_KEYS {
        let val: Result<String, rusqlite::Error> = conn.query_row(
            "SELECT value FROM ItemTable WHERE key = ?1",
            params![key],
            |row| row.get(0),
        );
        match val {
            // A missing or empty key is left out, so the fallbacks see it as
            // missing and a restore does not blank the live value.
            Ok(v) if !v.is_empty() => {
                out.insert((*key).into(), v);
            }
            Ok(_) | Err(rusqlite::Error::QueryReturnedNoRows) => {}
            Err(e) => return Err(format!("read {key}: {e}")),
        }
    }
    Ok(out)
}

/// Replaces the auth keys with one account's keys, in one transaction, so a
/// failure (or Cursor holding the database) never leaves a mix of two
/// accounts. A key the profile does not carry (missing or empty) is removed,
/// not left at the previous account's value. A profile without an access
/// token is refused and changes nothing.
fn write_vscdb_keys(conn: &mut Connection, keys: &HashMap<String, String>) -> Result<(), String> {
    let present = |key: &str| keys.get(key).filter(|v| !v.is_empty());
    if present("cursorAuth/accessToken").is_none() {
        return Err("the profile has no access token; nothing was changed".into());
    }
    conn.busy_timeout(std::time::Duration::from_secs(10))
        .map_err(|e| format!("state.vscdb busy timeout: {e}"))?;
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| format!("lock state.vscdb: {e}"))?;
    for key in AUTH_KEYS {
        match present(key) {
            Some(val) => tx.execute(
                "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, val],
            ),
            None => tx.execute("DELETE FROM ItemTable WHERE key = ?1", params![key]),
        }
        .map_err(|e| format!("write {key}: {e}"))?;
    }
    tx.commit().map_err(|e| format!("commit state.vscdb: {e}"))
}

fn read_auth_json(path: &Path) -> Result<AuthJsonFile, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read auth.json: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("parse auth.json: {e}"))
}

fn write_auth_json(path: &Path, auth: &AuthJsonFile) -> Result<(), String> {
    let text = serde_json::to_string_pretty(auth).map_err(|e| e.to_string())? + "\n";
    write_secret(path, text.as_bytes()).map_err(|e| format!("write auth.json: {e}"))
}

/// Creates `~/.ax/cursor-auth` readable only by the user (0700 on Unix), and
/// tightens a folder an older version created with default permissions.
fn private_profiles_dir() -> Result<PathBuf, String> {
    let dir = profiles_dir().ok_or("no home directory")?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("protect {}: {e}", dir.display()))?;
    }
    Ok(dir)
}

/// Writes a file holding tokens: atomically, and readable only by the user
/// (0600 on Unix) whatever the umask or the old file's mode was. The
/// temporary file is created with mode 0600 before any token byte is
/// written, so no copy of the tokens is ever readable by others, even in a
/// shared folder such as Cursor's own config folder.
fn write_secret(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_private(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "secret".into());
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| {
        let mut f = options.open(&tmp)?;
        #[cfg(unix)]
        {
            // `mode` is masked by the umask; it can only remove bits, but make
            // the file exactly 0600 before the tokens go in.
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn decode_jwt_payload(token: &str) -> Option<serde_json::Value> {
    let payload = token.split('.').nth(1)?;
    let mut padded = payload.replace('-', "+").replace('_', "/");
    match padded.len() % 4 {
        2 => padded.push_str("=="),
        3 => padded.push('='),
        _ => {}
    }
    let bytes = base64_decode(&padded).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    // Minimal base64 decoder — avoids extra dependency.
    const TABLE: [i8; 128] = {
        let mut t = [-1i8; 128];
        let mut i = 0u8;
        while i < 26 {
            t[(b'A' + i) as usize] = i as i8;
            i += 1;
        }
        let mut j = 0u8;
        while j < 26 {
            t[(b'a' + j) as usize] = (26 + j) as i8;
            j += 1;
        }
        let mut k = 0u8;
        while k < 10 {
            t[(b'0' + k) as usize] = (52 + k) as i8;
            k += 1;
        }
        t[b'+' as usize] = 62;
        t[b'/' as usize] = 63;
        t
    };

    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for &b in bytes {
        if b == b'=' {
            break;
        }
        let val = if b < 128 { TABLE[b as usize] } else { -1 };
        if val < 0 {
            continue;
        }
        buf = (buf << 6) | val as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

pub fn jwt_subject(token: &str) -> Option<String> {
    decode_jwt_payload(token)
        .and_then(|v| v.get("sub").and_then(|s| s.as_str()).map(str::to_string))
}

pub fn jwt_issued_at(token: &str) -> Option<u64> {
    decode_jwt_payload(token).and_then(|v| {
        v.get("time")
            .and_then(|t| t.as_str())
            .and_then(|s| s.parse().ok())
    })
}

fn snapshot_from_parts(
    vscdb_keys: HashMap<String, String>,
    auth_json: AuthJsonFile,
    label: Option<String>,
) -> CursorAuthSnapshot {
    CursorAuthSnapshot {
        version: 1,
        saved_at: now_unix(),
        label,
        email: vscdb_keys
            .get("cursorAuth/cachedEmail")
            .cloned()
            .unwrap_or_default(),
        membership: vscdb_keys
            .get("cursorAuth/stripeMembershipType")
            .cloned()
            .unwrap_or_default(),
        subscription_status: vscdb_keys
            .get("cursorAuth/stripeSubscriptionStatus")
            .cloned()
            .unwrap_or_default(),
        sign_up_type: vscdb_keys
            .get("cursorAuth/cachedSignUpType")
            .cloned()
            .unwrap_or_default(),
        scoped_profile: vscdb_keys
            .get("cursorAuth/cachedScopedProfile")
            .cloned()
            .unwrap_or_default(),
        auth_json,
        vscdb_keys,
    }
}

pub fn read_live_snapshot() -> Result<CursorAuthSnapshot, String> {
    let vscdb = state_vscdb_path().ok_or("no Cursor data directory")?;
    if !vscdb.exists() {
        return Err(format!("state.vscdb not found: {}", vscdb.display()));
    }
    let conn = open_vscdb(&vscdb)?;
    let vscdb_keys = read_vscdb_keys(&conn)?;

    let auth_path = auth_json_path().ok_or("no Cursor data directory")?;
    let auth_json = if auth_path.exists() {
        read_auth_json(&auth_path)?
    } else {
        auth_json_from_keys(&vscdb_keys)?
    };

    Ok(snapshot_from_parts(vscdb_keys, auth_json, None))
}

/// auth.json contents rebuilt from the state.vscdb keys when Cursor has no
/// auth.json.
fn auth_json_from_keys(vscdb_keys: &HashMap<String, String>) -> Result<AuthJsonFile, String> {
    let present = |key: &str| vscdb_keys.get(key).filter(|v| !v.is_empty()).cloned();
    let access =
        present("cursorAuth/accessToken").ok_or("no access token in state.vscdb or auth.json")?;
    let refresh = present("cursorAuth/refreshToken").unwrap_or_else(|| access.clone());
    Ok(AuthJsonFile {
        access_token: access,
        refresh_token: refresh,
    })
}

pub fn read_legacy_auth_json_snapshot(label: Option<String>) -> Result<CursorAuthSnapshot, String> {
    let auth_path = auth_json_path().ok_or("no Cursor data directory")?;
    let auth_json = read_auth_json(&auth_path)?;
    let mut vscdb_keys = HashMap::new();
    vscdb_keys.insert(
        "cursorAuth/accessToken".into(),
        auth_json.access_token.clone(),
    );
    vscdb_keys.insert(
        "cursorAuth/refreshToken".into(),
        auth_json.refresh_token.clone(),
    );

    if let Some(sub) = jwt_subject(&auth_json.access_token) {
        if sub.starts_with("github|") {
            vscdb_keys.insert("cursorAuth/cachedSignUpType".into(), "Github".into());
        } else if sub.starts_with("auth0|") {
            vscdb_keys.insert("cursorAuth/cachedSignUpType".into(), "Auth_0".into());
        }
    }

    Ok(snapshot_from_parts(vscdb_keys, auth_json, label))
}

/// The state.vscdb keys a restore writes. A token the saved keys lack comes
/// from the profile's own auth.json, so the access and refresh tokens always
/// belong to the same account.
fn vscdb_keys_for_restore(snapshot: &CursorAuthSnapshot) -> HashMap<String, String> {
    let mut keys = snapshot.vscdb_keys.clone();
    for (key, from_auth_json) in [
        ("cursorAuth/accessToken", &snapshot.auth_json.access_token),
        ("cursorAuth/refreshToken", &snapshot.auth_json.refresh_token),
    ] {
        let saved = keys.get(key).is_some_and(|v| !v.is_empty());
        if !saved && !from_auth_json.is_empty() {
            keys.insert(key.to_string(), from_auth_json.clone());
        }
    }
    keys
}

pub fn write_live_snapshot(snapshot: &CursorAuthSnapshot) -> Result<(), String> {
    let vscdb = state_vscdb_path().ok_or("no Cursor data directory")?;
    if !vscdb.exists() {
        return Err(format!("state.vscdb not found: {}", vscdb.display()));
    }
    let mut conn = open_vscdb(&vscdb)?;
    write_vscdb_keys(&mut conn, &vscdb_keys_for_restore(snapshot))?;

    // Only after the keys committed, so a failed switch leaves auth.json alone.
    if let Some(path) = auth_json_path() {
        write_auth_json(&path, &snapshot.auth_json)?;
    }
    Ok(())
}

fn load_manifest() -> Manifest {
    let Some(path) = manifest_path() else {
        return Manifest::default();
    };
    if !path.exists() {
        return Manifest::default();
    }
    fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_manifest(manifest: &Manifest) -> Result<(), String> {
    private_profiles_dir()?;
    let path = manifest_path().ok_or("no home directory")?;
    let text = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())? + "\n";
    write_secret(&path, text.as_bytes())
}

pub fn save_profile(
    name: &str,
    mut snapshot: CursorAuthSnapshot,
) -> Result<SavedProfileMeta, String> {
    validate_name(name)?;
    private_profiles_dir()?;

    snapshot.saved_at = now_unix();
    let path = profile_path(name)?;
    let text = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())? + "\n";
    write_secret(&path, text.as_bytes())?;

    let mut manifest = load_manifest();
    if !manifest.profiles.iter().any(|p| p == name) {
        manifest.profiles.push(name.to_string());
        manifest.profiles.sort();
    }
    manifest.active = Some(name.to_string());
    save_manifest(&manifest)?;

    Ok(SavedProfileMeta {
        name: name.to_string(),
        label: snapshot.label.clone().unwrap_or_else(|| name.to_string()),
        email: snapshot.email.clone(),
        membership: snapshot.membership.clone(),
        saved_at: snapshot.saved_at,
    })
}

pub fn load_profile(name: &str) -> Result<CursorAuthSnapshot, String> {
    validate_name(name)?;
    let path = profile_path(name)?;
    if !path.exists() {
        return Err(format!(
            "profile '{name}' not found — run `ax cursor auth save {name}` first"
        ));
    }
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("parse profile: {e}"))
}

pub fn list_profiles() -> Result<Vec<SavedProfileMeta>, String> {
    let manifest = load_manifest();
    let mut out = Vec::new();
    for name in &manifest.profiles {
        if let Ok(snapshot) = load_profile(name) {
            out.push(SavedProfileMeta {
                name: name.clone(),
                label: snapshot.label.clone().unwrap_or_else(|| name.clone()),
                email: snapshot.email,
                membership: snapshot.membership,
                saved_at: snapshot.saved_at,
            });
        }
    }
    Ok(out)
}

pub fn active_profile_name() -> Option<String> {
    load_manifest().active
}

pub fn use_profile(name: &str, force: bool) -> Result<CursorAuthSnapshot, String> {
    validate_name(name)?;
    if cursor_process_running() && !force {
        return Err(
            "Cursor is running — close Cursor first, or pass --force (restart Cursor after switch)"
                .into(),
        );
    }
    let snapshot = load_profile(name)?;
    write_live_snapshot(&snapshot)?;

    let mut manifest = load_manifest();
    manifest.active = Some(name.to_string());
    save_manifest(&manifest)?;

    Ok(snapshot)
}

pub fn enrich_snapshot_metadata(
    snapshot: &mut CursorAuthSnapshot,
    email: Option<&str>,
    membership: Option<&str>,
    subscription_status: Option<&str>,
    sign_up_type: Option<&str>,
) {
    if let Some(v) = email {
        snapshot.email = v.to_string();
        snapshot
            .vscdb_keys
            .insert("cursorAuth/cachedEmail".into(), v.to_string());
    }
    if let Some(v) = membership {
        snapshot.membership = v.to_string();
        snapshot
            .vscdb_keys
            .insert("cursorAuth/stripeMembershipType".into(), v.to_string());
    }
    if let Some(v) = subscription_status {
        snapshot.subscription_status = v.to_string();
        snapshot
            .vscdb_keys
            .insert("cursorAuth/stripeSubscriptionStatus".into(), v.to_string());
    }
    if let Some(v) = sign_up_type {
        snapshot.sign_up_type = v.to_string();
        snapshot
            .vscdb_keys
            .insert("cursorAuth/cachedSignUpType".into(), v.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_sample_jwt_payload() {
        let token = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiJnaXRodWJ8dGVzdCIsInRpbWUiOiIxMjM0NTY3ODkifQ.sig";
        let payload = decode_jwt_payload(token).expect("payload");
        assert_eq!(payload["sub"], "github|test");
        assert_eq!(payload["time"], "123456789");
    }

    #[test]
    fn validate_profile_names() {
        assert!(validate_name("enterprise").is_ok());
        assert!(validate_name("pro-plus").is_ok());
        assert!(validate_name("bad name").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn saved_tokens_are_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let _home = crate::test_home::fresh("cursor-auth-perms");
        let dir = profiles_dir().unwrap();
        // A folder left world-readable by an older version is tightened too.
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let snapshot = CursorAuthSnapshot {
            version: 1,
            saved_at: 0,
            label: None,
            email: "a@b.c".into(),
            membership: "pro".into(),
            subscription_status: "active".into(),
            sign_up_type: "x".into(),
            scoped_profile: "x".into(),
            auth_json: AuthJsonFile {
                access_token: "secret-access".into(),
                refresh_token: "secret-refresh".into(),
            },
            vscdb_keys: HashMap::new(),
        };
        save_profile("work", snapshot).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700, "cursor-auth folder");
        assert_eq!(mode(&profile_path("work").unwrap()), 0o600, "profile file");
        assert_eq!(mode(&manifest_path().unwrap()), 0o600, "manifest");

        let auth = dir.join("cursor-roaming").join("auth.json");
        write_auth_json(
            &auth,
            &AuthJsonFile {
                access_token: "a".into(),
                refresh_token: "r".into(),
            },
        )
        .unwrap();
        assert_eq!(mode(&auth), 0o600, "auth.json");
    }

    #[cfg(unix)]
    #[test]
    fn secrets_replace_a_readable_file_without_leaving_temp_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ax-secret-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let path = dir.join("auth.json");
        fs::write(&path, "old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

        write_secret(&path, b"new-token").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read_to_string(&path).unwrap(), "new-token");

        // A failed write (target is a non-empty folder) leaves no temp copy.
        let blocked = dir.join("blocked");
        fs::create_dir_all(blocked.join("x")).unwrap();
        assert!(write_secret(&blocked, b"token").is_err());
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().all(|n| !n.ends_with(".tmp")),
            "temp file left behind: {names:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    fn vscdb(dir: &Path) -> Connection {
        let conn = Connection::open(dir.join("state.vscdb")).unwrap();
        conn.execute_batch(
            "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB
                 CHECK (value <> 'reject-me'));
             INSERT INTO ItemTable VALUES ('cursorAuth/accessToken', 'live-access');
             INSERT INTO ItemTable VALUES ('cursorAuth/cachedEmail', 'live@example.com');",
        )
        .unwrap();
        conn
    }

    fn value(conn: &Connection, key: &str) -> Option<String> {
        conn.query_row(
            "SELECT value FROM ItemTable WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .ok()
    }

    #[test]
    fn missing_vscdb_keys_are_left_out_not_blank() {
        let dir = tempfile::tempdir().unwrap();
        let conn = vscdb(dir.path());
        let keys = read_vscdb_keys(&conn).unwrap();
        assert_eq!(keys.get("cursorAuth/accessToken").unwrap(), "live-access");
        assert!(
            !keys.contains_key("cursorAuth/refreshToken"),
            "a missing key became an empty value: {keys:?}"
        );
    }

    #[test]
    fn an_empty_access_token_counts_as_missing() {
        let mut keys = HashMap::new();
        keys.insert("cursorAuth/accessToken".to_string(), String::new());
        assert!(auth_json_from_keys(&keys).is_err());
        keys.insert("cursorAuth/accessToken".to_string(), "a".to_string());
        keys.insert("cursorAuth/refreshToken".to_string(), String::new());
        let auth = auth_json_from_keys(&keys).unwrap();
        assert_eq!(auth.refresh_token, "a", "an empty refresh token falls back");
    }

    /// A restored profile is one identity: a key the profile does not carry
    /// is removed, never left at the other account's value.
    #[test]
    fn restoring_a_profile_never_mixes_two_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = vscdb(dir.path());
        conn.execute(
            "INSERT INTO ItemTable VALUES ('cursorAuth/refreshToken', 'live-refresh')",
            [],
        )
        .unwrap();
        let mut keys = HashMap::new();
        keys.insert(
            "cursorAuth/accessToken".to_string(),
            "saved-access".to_string(),
        );
        keys.insert(
            "cursorAuth/refreshToken".to_string(),
            "saved-refresh".to_string(),
        );
        keys.insert("cursorAuth/cachedEmail".to_string(), String::new());
        write_vscdb_keys(&mut conn, &keys).unwrap();
        assert_eq!(
            value(&conn, "cursorAuth/accessToken").unwrap(),
            "saved-access"
        );
        assert_eq!(
            value(&conn, "cursorAuth/refreshToken").unwrap(),
            "saved-refresh"
        );
        assert_eq!(
            value(&conn, "cursorAuth/cachedEmail"),
            None,
            "the other account's email stayed next to the restored token"
        );
    }

    /// A profile without an access token cannot be an identity; switching to
    /// it would leave only the other account's leftovers.
    #[test]
    fn a_profile_without_an_access_token_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = vscdb(dir.path());
        let mut keys = HashMap::new();
        keys.insert("cursorAuth/cachedEmail".to_string(), "a@example.com".into());
        assert!(write_vscdb_keys(&mut conn, &keys).is_err());
        assert_eq!(
            value(&conn, "cursorAuth/accessToken").unwrap(),
            "live-access"
        );
        assert_eq!(
            value(&conn, "cursorAuth/cachedEmail").unwrap(),
            "live@example.com"
        );
    }

    /// The refresh token belongs to the access token. A profile whose
    /// state.vscdb keys lack it restores the one from its own auth.json.
    #[test]
    fn a_restore_takes_the_tokens_from_the_profiles_auth_json() {
        let mut keys = HashMap::new();
        keys.insert("cursorAuth/cachedEmail".to_string(), "a@example.com".into());
        let snapshot = snapshot_from_parts(
            keys,
            AuthJsonFile {
                access_token: "a-access".into(),
                refresh_token: "a-refresh".into(),
            },
            None,
        );
        let restored = vscdb_keys_for_restore(&snapshot);
        assert_eq!(restored["cursorAuth/accessToken"], "a-access");
        assert_eq!(restored["cursorAuth/refreshToken"], "a-refresh");
        assert_eq!(restored["cursorAuth/cachedEmail"], "a@example.com");
    }

    #[test]
    fn a_failed_key_write_leaves_every_key_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = vscdb(dir.path());
        let mut keys = HashMap::new();
        keys.insert(
            "cursorAuth/accessToken".to_string(),
            "saved-access".to_string(),
        );
        keys.insert(
            "cursorAuth/cachedEmail".to_string(),
            "reject-me".to_string(),
        );
        assert!(write_vscdb_keys(&mut conn, &keys).is_err());
        assert_eq!(
            value(&conn, "cursorAuth/accessToken").unwrap(),
            "live-access",
            "a half-written profile switch"
        );
    }
}
