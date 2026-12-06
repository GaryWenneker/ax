use super::config::{Project, RemoteConfig};
use axum::http::{header, HeaderMap};
use jsonwebtoken::{decode, decode_header, jwk::JwkSet, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::RwLock;

/// Extract a bearer token from `Authorization`. A present but non-Bearer header is malformed,
/// not "missing", so callers must not treat it as an unauthenticated request.
pub(crate) fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix("Bearer ")?;
    if token.is_empty() || token.bytes().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    Some(token)
}

pub const CONTEXT_SCOPE: &str = "ax:context";
pub const WRITE_SCOPE: &str = "ax:write";
pub const ADMIN_SCOPE: &str = "ax:admin";

#[derive(Clone, Debug)]
pub struct Principal {
    pub id: String,
    pub subject: Option<String>,
    pub scopes: HashSet<String>,
    pub key_projects: Vec<String>,
    pub key_write: bool,
    pub key_admin: bool,
    /// For an API key: [`key_fingerprint`] of the key that matched, so an
    /// offline upload names this key and not a later key with the same id
    /// (P05-R06-F13). `None` for every other caller.
    pub key_fingerprint: Option<String>,
}

/// Length of a key fingerprint in hex characters.
const KEY_FINGERPRINT_LEN: usize = 16;

/// A short, stable name of one API key: the first 16 hex characters of the
/// SHA-256 of its stored hash (`ApiKey::sha256`). It reveals nothing usable
/// about the key, and a key re-created under the same id has another one.
pub fn key_fingerprint(stored_sha256: &str) -> String {
    let digest = Sha256::digest(stored_sha256.trim().to_ascii_lowercase().as_bytes());
    hex::encode(digest.as_slice())[..KEY_FINGERPRINT_LEN].to_string()
}

/// Whether the API key an offline event was uploaded with is still among
/// `keys`. `rest` is the principal after `key:`:
/// - `<id>:<fingerprint>` (P05-R06-F13): active only while a key with that
///   id and that fingerprint exists; a key removed, or re-created under
///   the same id, is revoked;
/// - `<id>` (recorded before the fingerprint): revoked when no key has that
///   id; otherwise unverifiable, since nothing tells whether that key is
///   the one that uploaded the event or a later one with the same id.
pub fn key_status(
    rest: &str,
    keys: &[super::config::ApiKey],
) -> ax_memory::offline::PrincipalStatus {
    use ax_memory::offline::PrincipalStatus;
    if let Some((id, fingerprint)) = rest.rsplit_once(':') {
        let is_fingerprint = fingerprint.len() == KEY_FINGERPRINT_LEN
            && fingerprint
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if is_fingerprint {
            return if keys
                .iter()
                .any(|key| key.id == id && key_fingerprint(&key.sha256) == fingerprint)
            {
                PrincipalStatus::Active
            } else {
                PrincipalStatus::Revoked
            };
        }
    }
    if keys.iter().any(|key| key.id == rest) {
        PrincipalStatus::Unavailable
    } else {
        PrincipalStatus::Revoked
    }
}

impl Principal {
    pub fn permits(&self, project: &Project) -> bool {
        self.scopes.contains(CONTEXT_SCOPE)
            && match &self.subject {
                Some(sub) => project.subjects.contains(sub),
                None => self.key_projects.contains(&project.id),
            }
    }
    pub fn can_write(&self, project: &Project) -> bool {
        self.permits(project)
            && self.scopes.contains(WRITE_SCOPE)
            && match &self.subject {
                Some(sub) => project.write_subjects.contains(sub),
                None => self.key_write,
            }
    }
    /// Admin tools need write access, the admin scope and an explicit admin grant.
    pub fn can_admin(&self, project: &Project) -> bool {
        self.can_write(project)
            && self.scopes.contains(ADMIN_SCOPE)
            && match &self.subject {
                Some(sub) => project.admin_subjects.contains(sub),
                None => self.key_admin,
            }
    }

    /// The stable name of this caller that an offline upload records with
    /// each event (P04-C01-F02), so an import after a revocation can deny it:
    /// - `key:<api key id>:<fingerprint>`: an API key of the server
    ///   configuration, bound to that key ([`key_fingerprint`], P05-R06-F13);
    /// - `client:<client id>`: an `axc_` client of the global database;
    /// - `oauth:<grant id>`: a sign-in of the built-in authorization server;
    /// - `oidc:<subject>`: a token of an external identity provider. It can
    ///   only be revoked at that provider; an import does not check it.
    pub fn offline_principal(&self) -> String {
        match (&self.subject, &self.key_fingerprint) {
            // Only a token of an external provider has an `oauth:` id and a
            // subject; a built-in grant has no subject.
            (Some(subject), _) if self.id.starts_with("oauth:") => format!("oidc:{subject}"),
            (None, Some(fingerprint)) if self.id.starts_with("key:") => {
                format!("{}:{fingerprint}", self.id)
            }
            _ => self.id.clone(),
        }
    }
}

/// Whether the `axc_` client `client_id` still holds its access: the client
/// and its team member are both active. A client that is revoked, removed or
/// whose member is disabled is revoked; a database error is unverifiable.
pub async fn client_status(
    pool: &sqlx::SqlitePool,
    client_id: &str,
) -> ax_memory::offline::PrincipalStatus {
    use ax_memory::offline::PrincipalStatus;
    let row: Result<Option<(String, String)>, sqlx::Error> = sqlx::query_as(
        "SELECT c.status, tm.status FROM clients c
         JOIN team_members tm ON tm.id = c.member_id
         WHERE c.id = ?",
    )
    .bind(client_id)
    .fetch_optional(pool)
    .await;
    match row {
        Ok(Some((client, member))) if client == "active" && member == "active" => {
            PrincipalStatus::Active
        }
        Ok(_) => PrincipalStatus::Revoked,
        Err(_) => PrincipalStatus::Unavailable,
    }
}

/// Where a process that runs no remote server looks up uploading principals
/// (P05-R06-F02): the global database (clients and built-in sign-ins) and
/// the configuration files of the remote servers announced on this computer
/// (API keys). Built by [`LocalPrincipals::from_environment`]; used by
/// `ax offline sync` and the stdio MCP server through
/// [`local_principal_check`].
#[derive(Clone)]
pub struct LocalPrincipals {
    global_db: Option<std::path::PathBuf>,
    runtime_dir: Option<std::path::PathBuf>,
    pool: Arc<tokio::sync::OnceCell<sqlx::SqlitePool>>,
}

impl LocalPrincipals {
    /// The stores of this computer: the global database ax uses
    /// (`AX_GLOBAL_DB` or its default place) and the folder where running
    /// remote servers announce themselves.
    pub fn from_environment() -> Self {
        Self::new(
            ax_global_db::global_db_path().ok(),
            ax_utils::paths::remote_runtime_dir(),
        )
    }

    /// Explicit stores, for tests and embedders. `None` means that store is
    /// not available, so what it would answer is unverifiable.
    pub fn new(
        global_db: Option<std::path::PathBuf>,
        runtime_dir: Option<std::path::PathBuf>,
    ) -> Self {
        Self {
            global_db,
            runtime_dir,
            pool: Arc::default(),
        }
    }

    async fn pool(&self) -> Option<&sqlx::SqlitePool> {
        let path = self.global_db.as_ref()?;
        // Never create a global database only to look a principal up.
        if !path.exists() {
            return None;
        }
        self.pool
            .get_or_try_init(|| async { ax_global_db::open_and_init(path).await })
            .await
            .ok()
    }

    /// The API keys of every remote server configuration announced on this
    /// computer, or `None` when one of them (or the folder) cannot be read,
    /// so a missing key cannot be told apart from an unreadable file.
    fn announced_keys(&self) -> Option<Vec<super::config::ApiKey>> {
        let dir = self.runtime_dir.as_ref()?;
        let entries = std::fs::read_dir(dir).ok()?;
        let mut keys = Vec::new();
        let mut configs = 0usize;
        for entry in entries {
            let path = entry.ok()?.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            let value: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            // A server started without a configuration file announces no
            // path; its keys are known only to its own process.
            let config = value
                .get("start")
                .and_then(|start| start.get("configPath"))
                .and_then(|p| p.as_str())?;
            let loaded = super::config::RemoteConfig::load(std::path::Path::new(config)).ok()?;
            keys.extend(loaded.api_keys);
            configs += 1;
        }
        (configs > 0).then_some(keys)
    }

    /// Whether `principal` (a [`Principal::offline_principal`]) still holds
    /// its access, from this computer's stores:
    /// - `client:`: the client and its member are active in the global
    ///   database ([`client_status`]);
    /// - `oauth:`: the built-in sign-in is not revoked or removed in the
    ///   global database;
    /// - `key:`: the key is in the configuration of a remote server announced
    ///   on this computer ([`key_status`]); with no readable configuration it
    ///   is unverifiable;
    /// - `oidc:`: active (revocable only at the identity provider);
    /// - anything else, or a store that cannot be read: unverifiable.
    pub async fn status(&self, principal: &str) -> ax_memory::offline::PrincipalStatus {
        use ax_memory::offline::PrincipalStatus;
        if let Some(id) = principal.strip_prefix("client:") {
            return match self.pool().await {
                Some(pool) => client_status(pool, id).await,
                None => PrincipalStatus::Unavailable,
            };
        }
        if let Some(id) = principal.strip_prefix("oauth:") {
            let Some(pool) = self.pool().await else {
                return PrincipalStatus::Unavailable;
            };
            return match super::oauth::grant_revoked_on_host(pool, id).await {
                Ok(Some(false)) => PrincipalStatus::Active,
                Ok(Some(true) | None) => PrincipalStatus::Revoked,
                Err(_) => PrincipalStatus::Unavailable,
            };
        }
        if let Some(rest) = principal.strip_prefix("key:") {
            return match self.announced_keys() {
                Some(keys) => key_status(rest, &keys),
                None => PrincipalStatus::Unavailable,
            };
        }
        if principal.starts_with("oidc:") {
            return PrincipalStatus::Active;
        }
        PrincipalStatus::Unavailable
    }

    /// This lookup as a check for [`ax_memory::offline::set_principal_check`].
    pub fn check(&self) -> ax_memory::offline::PrincipalCheck {
        let lookup = self.clone();
        Arc::new(
            move |principal: String| -> std::pin::Pin<
                Box<dyn std::future::Future<Output = ax_memory::offline::PrincipalStatus> + Send>,
            > {
                let lookup = lookup.clone();
                Box::pin(async move { lookup.status(&principal).await })
            },
        )
    }
}

/// The principal check of a process that runs no remote server: reads the
/// global database and the announced remote server configurations
/// ([`LocalPrincipals`]). It needs no running server.
pub fn local_principal_check() -> ax_memory::offline::PrincipalCheck {
    LocalPrincipals::from_environment().check()
}

/// Register [`local_principal_check`] for every offline import in this
/// process, unless a check is registered already (a remote server in the
/// same process keeps its own). Called by `ax offline` and the stdio MCP
/// server (P05-R06-F02).
pub fn register_local_principal_check() {
    ax_memory::offline::set_principal_check_if_absent(local_principal_check());
}

/// Age after which the cached JWKS is refreshed in the background.
const KEY_MAX_AGE: Duration = Duration::from_secs(300);
/// Least time between two JWKS fetches, so a failing or unknown-`kid` storm does
/// not hammer the identity provider.
const KEY_REFRESH_BACKOFF: Duration = Duration::from_secs(30);
/// Longest a token with an unknown signing key ID waits for the key fetch it
/// started. The fetch itself goes on in the background.
const UNKNOWN_KEY_WAIT: Duration = Duration::from_secs(1);

/// The identity provider's signing keys and when they were last fetched.
struct KeyCache {
    set: JwkSet,
    fetched: Instant,
}

/// One JWKS fetch at a time, and when the last one started.
#[derive(Default)]
struct RefreshState {
    last_attempt: Option<Instant>,
}

#[derive(Clone)]
pub struct TokenVerifier {
    config: Arc<RemoteConfig>,
    /// The API keys in use. They can change while the server runs (`ax_api_keys`);
    /// the rest of the configuration cannot.
    api_keys: super::api_keys::ApiKeyStore,
    keys: Arc<RwLock<KeyCache>>,
    refresh: Arc<tokio::sync::Mutex<RefreshState>>,
    client: reqwest::Client,
    built_in: Option<super::oauth::OAuthStore>,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    #[serde(default)]
    scope: String,
}

impl TokenVerifier {
    pub async fn discover(config: Arc<RemoteConfig>) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())?;
        if config.oauth.built_in {
            let store = super::oauth::OAuthStore::open(&config.public_url).await?;
            store.native_client().await?;
            let mut verifier = Self::with_keys(config, JwkSet { keys: vec![] }, client);
            verifier.built_in = Some(store);
            return Ok(verifier);
        }
        let keys = fetch_keys(&client, &config.oauth.jwks_uri).await?;
        Ok(Self::with_keys(config, keys, client))
    }
    pub fn with_keys(config: Arc<RemoteConfig>, keys: JwkSet, client: reqwest::Client) -> Self {
        Self {
            api_keys: super::api_keys::ApiKeyStore::fixed(config.api_keys.clone()),
            config,
            keys: Arc::new(RwLock::new(KeyCache {
                set: keys,
                fetched: Instant::now(),
            })),
            refresh: Arc::default(),
            client,
            built_in: None,
        }
    }
    /// Names the file the configuration was loaded from, so API key changes
    /// can be saved to it. Without it the keys are fixed.
    pub fn with_api_key_file(mut self, path: std::path::PathBuf) -> Self {
        self.api_keys = super::api_keys::ApiKeyStore::from_file(self.config.api_keys.clone(), path);
        self
    }
    pub fn api_keys(&self) -> &super::api_keys::ApiKeyStore {
        &self.api_keys
    }
    /// Uses `store` as the built-in authorization server's store, as
    /// [`Self::discover`] does for a configuration with the built-in sign-in.
    pub fn with_oauth_store(mut self, store: super::oauth::OAuthStore) -> Self {
        self.built_in = Some(store);
        self
    }
    pub fn oauth_store(&self) -> Option<super::oauth::OAuthStore> {
        self.built_in.clone()
    }
    /// Whether the caller an offline event was uploaded by still holds its
    /// access, from the store of record (P04-C01-F02). `principal` is a
    /// [`Principal::offline_principal`] other than `client:`, which
    /// [`client_status`] answers from the global database:
    /// - `key:`: revoked once that key (id and fingerprint) is no longer in
    ///   the server's keys, also when another key took its id
    ///   ([`key_status`], P05-R06-F13);
    /// - `oauth:`: revoked once the built-in sign-in is revoked or removed;
    ///   unverifiable when this server no longer runs the built-in sign-in;
    /// - `oidc:`: active, the external provider keeps no revocation list
    ///   here (its token lifetime bounds the access);
    /// - anything else is unverifiable.
    pub async fn principal_status(&self, principal: &str) -> ax_memory::offline::PrincipalStatus {
        use ax_memory::offline::PrincipalStatus;
        if let Some(rest) = principal.strip_prefix("key:") {
            return key_status(rest, &self.api_keys.current());
        }
        if let Some(id) = principal.strip_prefix("oauth:") {
            let Some(store) = &self.built_in else {
                return PrincipalStatus::Unavailable;
            };
            return match store.grant_revoked(id).await {
                Ok(Some(false)) => PrincipalStatus::Active,
                Ok(Some(true) | None) => PrincipalStatus::Revoked,
                Err(_) => PrincipalStatus::Unavailable,
            };
        }
        if principal.starts_with("oidc:") {
            return PrincipalStatus::Active;
        }
        PrincipalStatus::Unavailable
    }
    pub async fn verify(&self, token: &str) -> Result<Principal, String> {
        if token.is_empty() || token.len() > 16384 {
            return Err("Invalid access token".into());
        }
        let hash = Sha256::digest(token.as_bytes());
        for key in self.api_keys.current().iter() {
            let expected = hex::decode(&key.sha256).map_err(|_| "Invalid API key configuration")?;
            if bool::from(hash.as_slice().ct_eq(&expected)) {
                let mut scopes = HashSet::from([CONTEXT_SCOPE.to_string()]);
                if key.write {
                    scopes.insert(WRITE_SCOPE.to_string());
                }
                if key.admin {
                    scopes.insert(ADMIN_SCOPE.to_string());
                }
                return Ok(Principal {
                    id: format!("key:{}", key.id),
                    subject: None,
                    scopes,
                    key_projects: key.projects.clone(),
                    key_write: key.write,
                    key_admin: key.admin,
                    key_fingerprint: Some(key_fingerprint(&key.sha256)),
                });
            }
        }
        if let Some(store) = &self.built_in {
            return store.verify(token).await;
        }
        // Never follow a token's jku/x5u or accept symmetric algorithms.
        let header = decode_header(token).map_err(|_| "Invalid access token")?;
        if header.alg != Algorithm::RS256 {
            return Err("Unsupported token algorithm".into());
        }
        let kid = header.kid.ok_or("Token needs a signing key ID")?;
        let (stale, known) = {
            let keys = self.keys.read().await;
            (
                keys.fetched.elapsed() > KEY_MAX_AGE,
                keys.set.find(&kid).is_some(),
            )
        };
        if !known {
            // The provider may have rotated its key: fetch now, at most once per
            // back-off, and wait for it only briefly.
            self.refresh_for_unknown_key().await;
        } else if stale {
            // The cached keys still verify; refresh without making this request wait.
            let this = self.clone();
            tokio::spawn(async move { this.refresh_stale().await });
        }
        let key = {
            let keys = self.keys.read().await;
            let jwk = keys.set.find(&kid).ok_or("Unknown signing key")?;
            DecodingKey::from_jwk(jwk).map_err(|_| "Invalid signing key")?
        };
        let mut validation = Validation::new(Algorithm::RS256);
        validation.leeway = self.config.oauth.clock_skew_seconds;
        validation.validate_nbf = true;
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.set_issuer(&[&self.config.oauth.issuer]);
        validation.set_audience(&[&self.config.public_url]);
        let claims = decode::<Claims>(token, &key, &validation)
            .map_err(|_| "Invalid or expired access token")?
            .claims;
        if claims.sub.is_empty() {
            return Err("Missing token subject".into());
        }
        Ok(Principal {
            id: format!("oauth:{}", claims.sub),
            subject: Some(claims.sub),
            scopes: claims.scope.split_whitespace().map(str::to_owned).collect(),
            key_projects: Vec::new(),
            key_write: false,
            key_admin: false,
            key_fingerprint: None,
        })
    }
}

impl TokenVerifier {
    /// Starts a key fetch for a token whose key ID is not cached and waits for
    /// it at most [`UNKNOWN_KEY_WAIT`]. A token that arrives while a fetch is
    /// already running does not wait at all, so tokens with made-up key IDs never
    /// hold the server's authentication slots for the length of a slow fetch.
    async fn refresh_for_unknown_key(&self) {
        let Ok(state) = self.refresh.clone().try_lock_owned() else {
            return;
        };
        let this = self.clone();
        let fetch = tokio::spawn(async move { this.refresh_locked(state).await });
        // On timeout the fetch goes on; its keys serve the next request.
        let _ = tokio::time::timeout(UNKNOWN_KEY_WAIT, fetch).await;
    }

    /// Refreshes cached keys that are older than [`KEY_MAX_AGE`], unless a fetch
    /// already runs. The request that noticed keeps using the cached keys.
    async fn refresh_stale(&self) {
        let Ok(state) = self.refresh.clone().try_lock_owned() else {
            return;
        };
        if self.keys.read().await.fetched.elapsed() <= KEY_MAX_AGE {
            return;
        }
        self.refresh_locked(state).await;
    }

    /// Fetches the JWKS unless a fetch started within [`KEY_REFRESH_BACKOFF`].
    /// The key cache lock is never held across the network call, and a failed
    /// fetch keeps the cached keys.
    async fn refresh_locked(&self, mut state: tokio::sync::OwnedMutexGuard<RefreshState>) {
        if state
            .last_attempt
            .is_some_and(|at| at.elapsed() < KEY_REFRESH_BACKOFF)
        {
            return;
        }
        state.last_attempt = Some(Instant::now());
        match fetch_keys(&self.client, &self.config.oauth.jwks_uri).await {
            Ok(set) => {
                *self.keys.write().await = KeyCache {
                    set,
                    fetched: Instant::now(),
                };
            }
            Err(e) => tracing::warn!("OAuth signing key refresh failed; keeping cached keys: {e}"),
        }
    }
}

async fn fetch_keys(client: &reqwest::Client, url: &str) -> Result<JwkSet, String> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| "Cannot reach OAuth signing keys")?
        .error_for_status()
        .map_err(|_| "Cannot fetch OAuth signing keys")?;
    if response.content_length().is_some_and(|n| n > 1024 * 1024) {
        return Err("Signing key response too large".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Cannot read OAuth signing keys")?
    {
        if chunk.len() > (1024usize * 1024).saturating_sub(bytes.len()) {
            return Err("Signing key response too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid OAuth signing keys".into())
}

#[cfg(test)]
mod admin_grant {
    use super::*;

    fn project(admin_subjects: &[&str]) -> Project {
        Project {
            id: "alpha".into(),
            root: "/tmp/alpha".into(),
            subjects: vec!["ann".into(), "bob".into()],
            write_subjects: vec!["ann".into(), "bob".into()],
            admin_subjects: admin_subjects.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn principal(
        subject: Option<&str>,
        scopes: &[&str],
        key_write: bool,
        key_admin: bool,
    ) -> Principal {
        Principal {
            id: "test".into(),
            subject: subject.map(str::to_owned),
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
            key_projects: vec!["alpha".into()],
            key_write,
            key_admin,
            key_fingerprint: None,
        }
    }

    const ALL: &[&str] = &[CONTEXT_SCOPE, WRITE_SCOPE, ADMIN_SCOPE];

    #[test]
    fn a_key_needs_the_scope_the_grant_and_write_access() {
        let project = project(&[]);
        assert!(principal(None, ALL, true, true).can_admin(&project));
        // The admin scope alone is not a grant.
        assert!(!principal(None, ALL, true, false).can_admin(&project));
        // The grant without the scope is not enough either.
        assert!(!principal(None, &[CONTEXT_SCOPE, WRITE_SCOPE], true, true).can_admin(&project));
        // Admin never exists without write access.
        assert!(!principal(None, ALL, false, true).can_admin(&project));
        assert!(!principal(None, &[CONTEXT_SCOPE, ADMIN_SCOPE], true, true).can_admin(&project));
        // A key for another project has no access at all.
        let mut other = principal(None, ALL, true, true);
        other.key_projects = vec!["beta".into()];
        assert!(!other.can_admin(&project));
    }

    #[test]
    fn a_subject_needs_the_scope_and_a_place_in_admin_subjects() {
        let project = project(&["ann"]);
        assert!(principal(Some("ann"), ALL, false, false).can_admin(&project));
        // bob may write but is not an admin subject.
        assert!(principal(Some("bob"), ALL, false, false).can_write(&project));
        assert!(!principal(Some("bob"), ALL, false, false).can_admin(&project));
        // ann without the admin scope in her token.
        assert!(
            !principal(Some("ann"), &[CONTEXT_SCOPE, WRITE_SCOPE], false, false)
                .can_admin(&project)
        );
        // The key flag means nothing for a subject.
        assert!(!principal(Some("bob"), ALL, true, true).can_admin(&project));
        // An unknown subject.
        assert!(!principal(Some("eve"), ALL, false, false).can_admin(&project));
    }

    /// P04-C01-F02: every kind of caller has one stable name, and a grant of
    /// the built-in sign-in is never confused with an external subject.
    #[test]
    fn every_caller_has_a_distinct_offline_principal() {
        let named = |id: &str, subject: Option<&str>| {
            let mut p = principal(subject, ALL, false, false);
            p.id = id.into();
            p.offline_principal()
        };
        assert_eq!(named("key:ide", None), "key:ide");
        assert_eq!(named("client:c1", Some("member-1")), "client:c1");
        assert_eq!(named("oauth:grant-1", None), "oauth:grant-1");
        assert_eq!(named("oauth:ann", Some("ann")), "oidc:ann");
        // P05-R06-F13: an API key is named with its fingerprint.
        let mut key = principal(None, ALL, false, false);
        key.id = "key:ide".into();
        key.key_fingerprint = Some(key_fingerprint(&"ab".repeat(32)));
        assert_eq!(
            key.offline_principal(),
            format!("key:ide:{}", key_fingerprint(&"ab".repeat(32)))
        );
    }

    fn api_key(id: &str, sha256: &str) -> super::super::config::ApiKey {
        super::super::config::ApiKey {
            id: id.into(),
            sha256: sha256.into(),
            projects: vec!["alpha".into()],
            write: true,
            admin: false,
        }
    }

    /// P05-R06-F13: a key principal is bound to the key's fingerprint. A key
    /// re-created under the same id is another principal; a principal
    /// recorded before the fingerprint cannot be told apart from a re-created
    /// key, so it is unverifiable while its id exists.
    #[test]
    fn a_key_principal_is_bound_to_the_key_it_was_uploaded_with() {
        use ax_memory::offline::PrincipalStatus;
        let old = "aa".repeat(32);
        let new = "bb".repeat(32);
        let fingerprint = key_fingerprint(&old);
        assert_eq!(fingerprint.len(), 16);
        assert_eq!(fingerprint, key_fingerprint(&old.to_ascii_uppercase()));
        assert_ne!(fingerprint, key_fingerprint(&new));
        let bound = format!("ide:{fingerprint}");
        let original = [api_key("ide", &old)];
        let recreated = [api_key("ide", &new)];
        assert_eq!(key_status(&bound, &original), PrincipalStatus::Active);
        assert_eq!(key_status(&bound, &recreated), PrincipalStatus::Revoked);
        assert_eq!(key_status(&bound, &[]), PrincipalStatus::Revoked);
        // An id with a colon in it is read from the last colon.
        let colon = [api_key("team:ide", &old)];
        assert_eq!(
            key_status(&format!("team:ide:{fingerprint}"), &colon),
            PrincipalStatus::Active
        );
        // Recorded before P05-R06-F13: the bare id.
        assert_eq!(key_status("ide", &original), PrincipalStatus::Unavailable);
        assert_eq!(key_status("ide", &recreated), PrincipalStatus::Unavailable);
        assert_eq!(key_status("gone", &original), PrincipalStatus::Revoked);
    }

    /// P05-R06-F02: the lookup of a process without a remote server reads
    /// the global database and the announced server configurations; a store
    /// it cannot read makes the principal unverifiable.
    #[tokio::test]
    async fn a_local_lookup_reads_the_stores_of_this_computer() {
        use ax_global_db::access;
        use ax_memory::offline::PrincipalStatus;
        let dir = tempfile::tempdir().unwrap();
        let global = dir.path().join("global.db");
        let pool = ax_global_db::open_and_init(&global).await.unwrap();
        access::bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        let read = ["memory:write".to_string()];
        for client in ["c-active", "c-revoked"] {
            access::create_client(&pool, client, "owner", "IDE", "ide", &read)
                .await
                .unwrap();
        }
        assert!(access::revoke_client(&pool, "c-revoked").await.unwrap());
        let store =
            super::super::oauth::OAuthStore::with_pool(pool.clone(), "https://ax.example.com")
                .await
                .unwrap();
        for (id, revoked) in [("grant-live", 0), ("grant-revoked", 1)] {
            sqlx::query(
                "INSERT INTO remote_oauth_requests
                    (origin,id,nonce_hash,client_id,redirect,state,challenge,scope,project,resource,expires,status,revoked)
                 VALUES ('https://ax.example.com',?,?,'native','http://127.0.0.1/callback','s','c','ax:context ax:write','alpha','https://ax.example.com',?,'delivered',?)",
            )
            .bind(id)
            .bind(format!("nonce-{id}"))
            .bind(i64::MAX)
            .bind(revoked)
            .execute(&store.pool)
            .await
            .unwrap();
        }
        // One announced server, started from a configuration file.
        let hash = "cd".repeat(32);
        let project_root = dir.path().join("alpha");
        std::fs::create_dir_all(project_root.join(".ax")).unwrap();
        std::fs::write(project_root.join(".ax/ax.db"), b"").unwrap();
        let config = dir.path().join("remote.json");
        std::fs::write(
            &config,
            serde_json::json!({
                "public_url": "https://ax.example.com",
                "oauth": {"issuer": "https://issuer.example.com/", "jwks_uri": "https://issuer.example.com/jwks"},
                "projects": [{"id": "alpha", "root": project_root, "subjects": ["ann"]}],
                "api_keys": [{"id": "ide", "sha256": hash, "projects": ["alpha"], "write": true}],
            })
            .to_string(),
        )
        .unwrap();
        let runtime = dir.path().join("runtime");
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::write(
            runtime.join("abc123.json"),
            serde_json::json!({"version": 1, "state": "stopped", "start": {"configPath": config}})
                .to_string(),
        )
        .unwrap();

        let local = LocalPrincipals::new(Some(global.clone()), Some(runtime.clone()));
        let bound = format!("key:ide:{}", key_fingerprint(&hash));
        let stale = format!("key:ide:{}", key_fingerprint(&"ef".repeat(32)));
        for (principal, expected) in [
            ("client:c-active", PrincipalStatus::Active),
            ("client:c-revoked", PrincipalStatus::Revoked),
            ("client:c-unknown", PrincipalStatus::Revoked),
            ("oauth:grant-live", PrincipalStatus::Active),
            ("oauth:grant-revoked", PrincipalStatus::Revoked),
            ("oauth:grant-removed", PrincipalStatus::Revoked),
            (bound.as_str(), PrincipalStatus::Active),
            (stale.as_str(), PrincipalStatus::Revoked),
            ("key:ide", PrincipalStatus::Unavailable),
            ("oidc:ann", PrincipalStatus::Active),
            ("unknown", PrincipalStatus::Unavailable),
        ] {
            assert_eq!(local.status(principal).await, expected, "{principal}");
        }
        assert_eq!(
            local.check()("client:c-revoked".into()).await,
            PrincipalStatus::Revoked
        );

        // No global database and no announced server: nothing can decide.
        let nowhere = LocalPrincipals::new(
            Some(dir.path().join("missing.db")),
            Some(dir.path().join("no-runtime")),
        );
        for principal in ["client:c-active", "oauth:grant-live", bound.as_str()] {
            assert_eq!(
                nowhere.status(principal).await,
                PrincipalStatus::Unavailable,
                "{principal}"
            );
        }
        assert!(!dir.path().join("missing.db").exists());
        // An announced configuration that cannot be read: unverifiable.
        std::fs::write(&config, "{").unwrap();
        assert_eq!(local.status(&bound).await, PrincipalStatus::Unavailable);
    }
}

#[cfg(test)]
mod mcp_auth {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn malformed_authorization_is_rejected_not_anonymous() {
        let mut headers = HeaderMap::new();
        assert_eq!(bearer_token(&headers), None);
        for value in [
            "Basic axc_test",
            "Bearer",
            "Bearer ",
            "Bearer  ",
            "Bearer \tsecret",
            "bearer secret",
            "Token secret",
        ] {
            headers.insert(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
            assert_eq!(bearer_token(&headers), None, "value={value}");
        }
    }

    #[test]
    fn valid_bearer_still_accepted() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer test-ide-key"),
        );
        assert_eq!(bearer_token(&headers), Some("test-ide-key"));
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer axo_access-token"),
        );
        assert_eq!(bearer_token(&headers), Some("axo_access-token"));
    }
}

#[cfg(test)]
mod key_refresh {
    use super::*;
    use crate::remote::config::OAuthConfig;
    use jsonwebtoken::{encode, EncodingKey, Header};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct SigningKey {
        kid: &'static str,
        pem: String,
        jwks: serde_json::Value,
    }

    fn signing_key(kid: &'static str) -> SigningKey {
        use base64::Engine;
        let key = openssl::rsa::Rsa::generate(2048).unwrap();
        let b64 = |v: Vec<u8>| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v);
        let jwks = serde_json::json!({"keys": [{
            "kty": "RSA", "alg": "RS256", "use": "sig", "kid": kid,
            "n": b64(key.n().to_vec()), "e": b64(key.e().to_vec())
        }]});
        let pem = String::from_utf8(
            openssl::pkey::PKey::from_rsa(key)
                .unwrap()
                .private_key_to_pem_pkcs8()
                .unwrap(),
        )
        .unwrap();
        SigningKey { kid, pem, jwks }
    }

    fn token(key: &SigningKey) -> String {
        token_with(key, serde_json::json!({}))
    }

    /// A token with `extra` claims set over the defaults.
    fn token_with(key: &SigningKey, extra: serde_json::Value) -> String {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(key.kid.into());
        let mut claims = serde_json::json!({
            "sub": "ann", "iss": "https://issuer.example.com/", "aud": "https://ax.example.com",
            "exp": crate::remote::credentials::now() + 3600, "scope": CONTEXT_SCOPE
        });
        for (name, value) in extra.as_object().unwrap() {
            claims[name] = value.clone();
        }
        encode(
            &header,
            &claims,
            &EncodingKey::from_rsa_pem(key.pem.as_bytes()).unwrap(),
        )
        .unwrap()
    }

    /// How the fake JWKS endpoint answers.
    #[derive(Clone)]
    enum Jwks {
        Fails,
        Slow(Duration, serde_json::Value),
        Serves(serde_json::Value),
    }

    /// A JWKS endpoint on loopback; returns its URL and a hit counter.
    async fn jwks_server(mode: Jwks) -> (String, Arc<AtomicUsize>) {
        use axum::{http::StatusCode, response::IntoResponse, routing::get, Json, Router};
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        let app = Router::new().route(
            "/jwks",
            get(move || {
                let mode = mode.clone();
                counter.fetch_add(1, Ordering::SeqCst);
                async move {
                    match mode {
                        Jwks::Fails => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                        Jwks::Slow(delay, body) => {
                            tokio::time::sleep(delay).await;
                            Json(body).into_response()
                        }
                        Jwks::Serves(body) => Json(body).into_response(),
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/jwks", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, hits)
    }

    fn verifier(jwks_uri: String, cached: &SigningKey, age: Duration) -> TokenVerifier {
        let config = Arc::new(RemoteConfig {
            public_url: "https://ax.example.com".into(),
            oauth: OAuthConfig {
                built_in: false,
                issuer: "https://issuer.example.com/".into(),
                jwks_uri,
                clock_skew_seconds: crate::remote::config::DEFAULT_CLOCK_SKEW_SECONDS,
            },
            projects: vec![],
            api_keys: vec![],
            allowed_origins: vec![],
            client_address_header: None,
        });
        let verifier = TokenVerifier::with_keys(
            config,
            serde_json::from_value(cached.jwks.clone()).unwrap(),
            reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap(),
        );
        verifier.keys.try_write().unwrap().fetched = Instant::now() - age;
        verifier
    }

    const STALE: Duration = Duration::from_secs(301);

    #[tokio::test]
    async fn a_failed_refresh_keeps_verifying_with_the_cached_keys() {
        let key = signing_key("k1");
        let (url, hits) = jwks_server(Jwks::Fails).await;
        let verifier = verifier(url, &key, STALE);
        for _ in 0..3 {
            let principal = verifier.verify(&token(&key)).await;
            assert!(principal.is_ok(), "valid token refused: {principal:?}");
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "a failed refresh is retried after a back-off, not on every request"
        );
    }

    #[tokio::test]
    async fn a_slow_key_endpoint_does_not_hold_up_verification() {
        let key = signing_key("k1");
        let (url, _) = jwks_server(Jwks::Slow(Duration::from_secs(3), key.jwks.clone())).await;
        let verifier = verifier(url, &key, STALE);
        let started = Instant::now();
        let mut calls = Vec::new();
        for _ in 0..4 {
            let verifier = verifier.clone();
            let token = token(&key);
            calls.push(tokio::spawn(async move { verifier.verify(&token).await }));
        }
        for call in calls {
            assert!(call.await.unwrap().is_ok());
        }
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "verification waited {:?} for the key refresh",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn a_rotated_key_is_fetched_on_first_use_and_unknown_kids_are_rate_limited() {
        let old = signing_key("old");
        let new = signing_key("new");
        let (url, hits) = jwks_server(Jwks::Serves(new.jwks.clone())).await;
        let verifier = verifier(url, &old, Duration::ZERO);
        let principal = verifier.verify(&token(&new)).await;
        assert!(principal.is_ok(), "rotated key refused: {principal:?}");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        let stranger = signing_key("stranger");
        for _ in 0..5 {
            assert_eq!(
                verifier.verify(&token(&stranger)).await.unwrap_err(),
                "Unknown signing key"
            );
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "unknown key ids fetched the key set again within the back-off"
        );
    }

    #[tokio::test]
    async fn unknown_key_ids_do_not_wait_long_for_a_slow_key_fetch() {
        let key = signing_key("k1");
        let (url, hits) = jwks_server(Jwks::Slow(Duration::from_secs(4), key.jwks.clone())).await;
        let verifier = verifier(url, &key, Duration::ZERO);
        let started = Instant::now();
        let mut calls = Vec::new();
        for i in 0..40 {
            let verifier = verifier.clone();
            let token = token_with(
                &SigningKey {
                    kid: if i % 2 == 0 {
                        "stranger-a"
                    } else {
                        "stranger-b"
                    },
                    ..signing_key_clone(&key)
                },
                serde_json::json!({}),
            );
            calls.push(tokio::spawn(async move { verifier.verify(&token).await }));
        }
        for call in calls {
            assert_eq!(call.await.unwrap().unwrap_err(), "Unknown signing key");
        }
        assert!(
            started.elapsed() < UNKNOWN_KEY_WAIT + Duration::from_millis(800),
            "unknown key ids waited {:?} for the key fetch",
            started.elapsed()
        );
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "one fetch for the whole burst"
        );
        // Known keys keep verifying while the fetch still runs.
        assert!(verifier.verify(&token(&key)).await.is_ok());
    }

    fn signing_key_clone(key: &SigningKey) -> SigningKey {
        SigningKey {
            kid: key.kid,
            pem: key.pem.clone(),
            jwks: key.jwks.clone(),
        }
    }

    #[tokio::test]
    async fn a_few_seconds_of_clock_difference_with_the_provider_are_allowed() {
        let key = signing_key("k1");
        let verifier = verifier("http://127.0.0.1:9/jwks".into(), &key, Duration::ZERO);
        let now = crate::remote::credentials::now();
        // The provider's clock runs ahead: the token is not valid yet by ours.
        let early = token_with(&key, serde_json::json!({"nbf": now + 5, "iat": now + 5}));
        assert!(verifier.verify(&early).await.is_ok());
        // It ran out a moment ago by our clock.
        let just_expired = token_with(&key, serde_json::json!({"exp": now - 5}));
        assert!(verifier.verify(&just_expired).await.is_ok());
        let long_expired = token_with(&key, serde_json::json!({"exp": now - 600}));
        assert!(verifier.verify(&long_expired).await.is_err());
    }

    #[tokio::test]
    async fn a_clock_skew_of_zero_checks_token_times_exactly() {
        let key = signing_key("k1");
        let mut verifier = verifier("http://127.0.0.1:9/jwks".into(), &key, Duration::ZERO);
        let mut config = (*verifier.config).clone();
        config.oauth.clock_skew_seconds = 0;
        verifier.config = Arc::new(config);
        let now = crate::remote::credentials::now();
        let early = token_with(&key, serde_json::json!({"nbf": now + 30}));
        assert!(verifier.verify(&early).await.is_err());
        let just_expired = token_with(&key, serde_json::json!({"exp": now - 5}));
        assert!(verifier.verify(&just_expired).await.is_err());
    }
}
