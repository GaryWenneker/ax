//! Opening AX Admin at a public HTTPS address.
//!
//! AX Admin listens on loopback only. A tunnel or reverse proxy on the same
//! computer (Cloudflare Tunnel, for example) can forward an HTTPS address to
//! that port. Requests for that address are refused unless the address was
//! turned on with `ax-admin public enable --origin https://…`, and then they
//! need a session: the visitor signs in once with the access key that command
//! printed, and a secure cookie keeps the browser signed in.
//!
//! `<home>/public-access.json` holds the address and the SHA-256 of the key,
//! never the key itself. `<home>/public-sessions.json` holds the SHA-256 of
//! each session cookie with its expiry, so a restart keeps browsers signed in.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;

const CONFIG_FILE: &str = "public-access.json";
const SESSIONS_FILE: &str = "public-sessions.json";
/// The session cookie. `__Host-` makes the browser keep it to this exact
/// origin, over HTTPS, for every path.
pub const COOKIE: &str = "__Host-ax-admin";
/// How long a browser stays signed in.
pub const SESSION_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
/// Wrong keys allowed in [`FAILURE_WINDOW`] before sign-in pauses.
const MAX_FAILURES: usize = 10;
const FAILURE_WINDOW: Duration = Duration::from_secs(600);
/// At most this many sessions are kept; the oldest go first.
const MAX_SESSIONS: usize = 64;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    origin: String,
    key_sha256: String,
}

#[derive(Serialize, Deserialize, Default)]
struct SessionsFile {
    sessions: Vec<Session>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Session {
    sha256: String,
    /// Unix seconds.
    expires: u64,
}

/// What `enable` made: the address and the key, which is shown only once.
pub struct Enabled {
    pub origin: String,
    pub key: String,
}

/// The public address of a running AX Admin.
pub struct Public {
    origin: String,
    host: String,
    key_sha256: [u8; 32],
    sessions_path: PathBuf,
    sessions: Mutex<Vec<Session>>,
    failures: Mutex<Vec<Instant>>,
}

/// The sign-in outcome, for the login handler.
pub enum SignIn {
    /// The cookie value of the new session.
    Ok(String),
    Wrong,
    Paused,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sha256(value: &str) -> [u8; 32] {
    Sha256::digest(value.as_bytes()).into()
}

fn random_secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Writes `bytes` to `path` through a private temporary file and a rename,
/// so the file is never readable by others and never half written.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("No folder for the file")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4().simple()));
    let result = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

/// Checks an address given to `enable`: an HTTPS origin, with no path,
/// query or credentials. Returns it in its canonical form.
pub fn check_origin(given: &str) -> Result<String, String> {
    let url = url::Url::parse(given.trim()).map_err(|_| format!("Not an address: {given}"))?;
    if url.scheme() != "https" {
        return Err("The public address must start with https://".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("The public address needs a host name".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("The public address cannot hold a user name or password".into());
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err(
            "Give only the address, such as https://admin.example.com, without a path".into(),
        );
    }
    Ok(url.origin().ascii_serialization())
}

/// Turns the public address on (or replaces it) with a new access key, and
/// signs out every browser. The key is returned once and never stored.
pub fn enable(home: &Path, origin: &str) -> Result<Enabled, String> {
    let origin = check_origin(origin)?;
    let key = random_secret();
    let config = Config {
        origin: origin.clone(),
        key_sha256: hex::encode(sha256(&key)),
    };
    let bytes = serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?;
    write_private(&home.join(CONFIG_FILE), &bytes)?;
    let _ = std::fs::remove_file(home.join(SESSIONS_FILE));
    Ok(Enabled { origin, key })
}

/// Turns the public address off and forgets every session. Returns whether
/// it was on.
pub fn disable(home: &Path) -> Result<bool, String> {
    let _ = std::fs::remove_file(home.join(SESSIONS_FILE));
    match std::fs::remove_file(home.join(CONFIG_FILE)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("Cannot remove {CONFIG_FILE}: {e}")),
    }
}

impl Public {
    /// The public address configured in `home`, if one is on. A file that
    /// cannot be read is an error: AX Admin does not start half protected.
    pub fn load(home: &Path) -> Result<Option<Self>, String> {
        let path = home.join(CONFIG_FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
        };
        let config: Config = serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} is not valid: {e}", path.display()))?;
        let origin = check_origin(&config.origin)?;
        let host = url::Url::parse(&origin)
            .ok()
            .and_then(|url| {
                let host = url.host_str()?.to_owned();
                Some(match url.port() {
                    Some(port) => format!("{host}:{port}"),
                    None => host,
                })
            })
            .ok_or("The public address has no host")?;
        let key_sha256: [u8; 32] = hex::decode(&config.key_sha256)
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| format!("{} holds no valid key hash", path.display()))?;
        let sessions_path = home.join(SESSIONS_FILE);
        let sessions = std::fs::read(&sessions_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<SessionsFile>(&bytes).ok())
            .unwrap_or_default()
            .sessions;
        Ok(Some(Self {
            origin,
            host,
            key_sha256,
            sessions_path,
            sessions: Mutex::new(sessions),
            failures: Mutex::new(Vec::new()),
        }))
    }

    /// `https://host[:port]`, as the browser sends it in `Origin`.
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Whether a `Host` header names the public address.
    pub fn is_host(&self, host: &str) -> bool {
        host.eq_ignore_ascii_case(&self.host)
            || host
                .strip_suffix(":443")
                .is_some_and(|h| h.eq_ignore_ascii_case(&self.host))
    }

    /// Checks a key typed on the sign-in page and opens a session for it.
    pub fn sign_in(&self, key: &str) -> SignIn {
        let mut failures = self.failures.lock().unwrap_or_else(|e| e.into_inner());
        failures.retain(|at| at.elapsed() < FAILURE_WINDOW);
        if failures.len() >= MAX_FAILURES {
            return SignIn::Paused;
        }
        let given = sha256(key.trim());
        if !bool::from(given.ct_eq(&self.key_sha256)) {
            failures.push(Instant::now());
            return SignIn::Wrong;
        }
        drop(failures);
        let token = random_secret();
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let now = now();
        sessions.retain(|s| s.expires > now);
        sessions.push(Session {
            sha256: hex::encode(sha256(&token)),
            expires: now + SESSION_TTL.as_secs(),
        });
        if sessions.len() > MAX_SESSIONS {
            let extra = sessions.len() - MAX_SESSIONS;
            sessions.drain(..extra);
        }
        self.save(&sessions);
        SignIn::Ok(token)
    }

    /// Whether a cookie value belongs to a session that has not expired.
    pub fn is_signed_in(&self, token: &str) -> bool {
        if token.is_empty() {
            return false;
        }
        let hash = hex::encode(sha256(token));
        let now = now();
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions
            .iter()
            .any(|s| s.expires > now && bool::from(s.sha256.as_bytes().ct_eq(hash.as_bytes())))
    }

    /// Ends the session of a cookie value.
    pub fn sign_out(&self, token: &str) {
        let hash = hex::encode(sha256(token));
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let before = sessions.len();
        sessions.retain(|s| s.sha256 != hash);
        if sessions.len() != before {
            self.save(&sessions);
        }
    }

    fn save(&self, sessions: &[Session]) {
        let file = SessionsFile {
            sessions: sessions.to_vec(),
        };
        match serde_json::to_vec_pretty(&file) {
            Ok(bytes) => {
                if let Err(e) = write_private(&self.sessions_path, &bytes) {
                    tracing::warn!("public sessions: {e}");
                }
            }
            Err(e) => tracing::warn!("public sessions: {e}"),
        }
    }
}

/// The value of the session cookie in a `Cookie` header.
pub fn cookie_value(header: &str) -> Option<&str> {
    header.split(';').find_map(|part| {
        let (name, value) = part.trim().split_once('=')?;
        (name == COOKIE).then_some(value)
    })
}

/// The `Set-Cookie` value for a new session.
pub fn session_cookie(token: &str) -> String {
    format!(
        "{COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age={}",
        SESSION_TTL.as_secs()
    )
}

/// The `Set-Cookie` value that removes the session cookie.
pub fn cleared_cookie() -> String {
    format!("{COOKIE}=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0")
}

/// The sign-in page, shown at the public address until the browser has a
/// session. Self-contained: no script, no outside resources.
pub fn login_page(message: Option<&str>) -> String {
    let message = message
        .map(|m| format!("<p class=\"error\" role=\"alert\">{}</p>", escape(m)))
        .unwrap_or_default();
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex, nofollow">
<title>AX Admin — sign in</title>
<style>
:root {{ color-scheme: light dark; font-family: system-ui, -apple-system, "Segoe UI", sans-serif; }}
body {{ margin: 0; min-height: 100vh; display: grid; place-items: center; background: Canvas; color: CanvasText; }}
form {{ width: min(360px, calc(100vw - 48px)); display: grid; gap: 12px; }}
h1 {{ font-size: 18px; margin: 0; }}
p {{ margin: 0; font-size: 14px; line-height: 1.45; }}
label {{ font-size: 13px; font-weight: 600; }}
input {{ font: inherit; font-family: ui-monospace, Menlo, monospace; padding: 8px 10px; border: 1px solid GrayText; border-radius: 4px; background: Field; color: FieldText; }}
button {{ font: inherit; font-weight: 600; padding: 8px 12px; border: 0; border-radius: 4px; background: #1f5fbf; color: #fff; cursor: pointer; }}
.error {{ color: #c62828; font-weight: 600; }}
@media (prefers-color-scheme: dark) {{ .error {{ color: #ff8a80; }} button {{ background: #3d7be0; }} }}
</style>
</head>
<body>
<form method="post" action="/api/public/login">
<h1>AX Admin</h1>
<p>This AX Admin is reached through its public address. Sign in with the access key that <code>ax-admin public enable</code> printed.</p>
{message}
<label for="key">Access key</label>
<input id="key" name="key" type="password" autocomplete="current-password" required autofocus>
<button type="submit">Sign in</button>
</form>
</body>
</html>
"#
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_must_be_bare_https_addresses() {
        assert_eq!(
            check_origin("https://Admin.Example.com/").unwrap(),
            "https://admin.example.com"
        );
        assert_eq!(
            check_origin("https://admin.example.com:8443").unwrap(),
            "https://admin.example.com:8443"
        );
        assert!(check_origin("http://admin.example.com").is_err());
        assert!(check_origin("https://admin.example.com/admin").is_err());
        assert!(check_origin("https://user:pw@admin.example.com").is_err());
        assert!(check_origin("admin.example.com").is_err());
    }

    #[test]
    fn the_key_is_stored_only_as_a_hash_and_opens_a_lasting_session() {
        let home = tempfile::tempdir().unwrap();
        assert!(Public::load(home.path()).unwrap().is_none());
        let enabled = enable(home.path(), "https://admin.example.com").unwrap();
        let config = std::fs::read_to_string(home.path().join(CONFIG_FILE)).unwrap();
        assert!(!config.contains(&enabled.key));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(home.path().join(CONFIG_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let public = Public::load(home.path()).unwrap().unwrap();
        assert!(public.is_host("admin.example.com"));
        assert!(public.is_host("ADMIN.example.com:443"));
        assert!(!public.is_host("admin.example.com.evil"));
        assert!(matches!(public.sign_in("wrong"), SignIn::Wrong));
        let SignIn::Ok(token) = public.sign_in(&enabled.key) else {
            panic!("the printed key was refused");
        };
        assert!(public.is_signed_in(&token));
        assert!(!public.is_signed_in("other"));
        assert!(!public.is_signed_in(""));
        // A restart keeps the session; the cookie itself is not on disk.
        let restarted = Public::load(home.path()).unwrap().unwrap();
        assert!(restarted.is_signed_in(&token));
        let sessions = std::fs::read_to_string(home.path().join(SESSIONS_FILE)).unwrap();
        assert!(!sessions.contains(&token));
        restarted.sign_out(&token);
        assert!(!restarted.is_signed_in(&token));
    }

    #[test]
    fn a_new_key_signs_out_every_browser_and_disable_turns_it_off() {
        let home = tempfile::tempdir().unwrap();
        let first = enable(home.path(), "https://admin.example.com").unwrap();
        let public = Public::load(home.path()).unwrap().unwrap();
        let SignIn::Ok(token) = public.sign_in(&first.key) else {
            panic!("refused");
        };
        let second = enable(home.path(), "https://admin.example.com").unwrap();
        let public = Public::load(home.path()).unwrap().unwrap();
        assert!(!public.is_signed_in(&token));
        assert!(matches!(public.sign_in(&first.key), SignIn::Wrong));
        assert!(matches!(public.sign_in(&second.key), SignIn::Ok(_)));
        assert!(disable(home.path()).unwrap());
        assert!(Public::load(home.path()).unwrap().is_none());
        assert!(!disable(home.path()).unwrap());
    }

    #[test]
    fn repeated_wrong_keys_pause_sign_in() {
        let home = tempfile::tempdir().unwrap();
        let enabled = enable(home.path(), "https://admin.example.com").unwrap();
        let public = Public::load(home.path()).unwrap().unwrap();
        for _ in 0..MAX_FAILURES {
            assert!(matches!(public.sign_in("guess"), SignIn::Wrong));
        }
        assert!(matches!(public.sign_in(&enabled.key), SignIn::Paused));
    }

    #[test]
    fn the_cookie_is_found_among_others() {
        assert_eq!(
            cookie_value(&format!("a=1; {COOKIE}=abc; b=2")),
            Some("abc")
        );
        assert_eq!(cookie_value("a=1"), None);
        assert!(session_cookie("t").contains("Secure; HttpOnly"));
        assert!(login_page(Some("<x>")).contains("&lt;x&gt;"));
    }
}
