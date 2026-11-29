//! Remote share sync engine — pull from provider, import pack + memory.

use std::path::Path;

use ax_memory::sync::import_shared;
use ax_policy::{export_pack, import_pack_with_origin, index_policy, open_rw_pool};
use sqlx::SqlitePool;

use crate::config::{load_share_config, ShareConfig, ShareProvider};
use crate::paths::share_cache_dir;
use crate::providers::{self, cancel, github, gitlab_api, onedrive};
use crate::status::{now_secs, save_status, ShareSyncStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncDirection {
    Pull,
    Push,
    Both,
}

#[derive(Debug, Default)]
pub struct SyncRunResult {
    pub status: ShareSyncStatus,
}

pub async fn run_sync(
    project_root: &Path,
    pool: &SqlitePool,
    direction: SyncDirection,
) -> Result<SyncRunResult, String> {
    // The credential store can block (a macOS Keychain access prompt, a
    // slow Secret Service over D-Bus), so it is read off the runtime thread.
    let config = {
        let root = project_root.to_path_buf();
        tokio::task::spawn_blocking(move || load_share_config(&root))
            .await
            .map_err(|e| format!("load share config: {e}"))?
    };
    require_readable_token(&config)?;
    let mut status = ShareSyncStatus {
        provider: Some(config.provider.as_str().to_string()),
        ..Default::default()
    };

    let cache = share_cache_dir();
    std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    sweep_stale_scratch(&cache, STALE_RUN_AGE);
    let run = RunDir::new(&cache)?;
    let work = run.path().join("work");
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;

    let (require_review, force) = config.import_mode.import_flags();

    if matches!(direction, SyncDirection::Pull | SyncDirection::Both) {
        let pull = match config.provider {
            ShareProvider::Github if gitlab_api::should_use_api(&config.github) => {
                gitlab_api::pull_gitlab_api(&config.github, &work)
                    .await
                    .map_err(|e| e.to_string())?
            }
            ShareProvider::Github => {
                // Several git commands of up to GIT_TIMEOUT each: run them
                // off the runtime thread.
                let github = config.github.clone();
                let work = work.clone();
                providers::run_blocking(move || github::pull_github(&github, &work)).await?
            }
            ShareProvider::Onedrive => onedrive::pull_onedrive(&config.onedrive, &work)
                .await
                .map_err(|e| e.to_string())?,
        };
        status.remote_files = pull.files_copied;

        if config.content.rules || config.content.skills {
            if let Some(pack_dir) = pull.pack_dir {
                let origin = share_origin(&config);
                let import = import_pack_with_origin(
                    pool,
                    project_root,
                    Some(&pack_dir),
                    force,
                    Some(require_review),
                    Some(&origin),
                )
                .await
                .map_err(|e| e.to_string())?;
                status.rules_added = import.rules_added + import.rules_updated;
                status.skills_added = import.skills_added + import.skills_updated;
                status.rules_pending = import.rules_pending;
                status.skills_pending = import.skills_pending;
            }
        }

        if config.content.memory {
            if let Some(mem) = pull.memory_file {
                let mem_result = import_shared(pool, &mem).await.map_err(|e| e.to_string())?;
                status.memory_inserted = mem_result.inserted;
                status.memory_updated = mem_result.updated;
            }
        }

        let _ = index_policy(pool, project_root, false).await;
    }

    if matches!(direction, SyncDirection::Push | SyncDirection::Both) {
        push_to_remote(project_root, pool, &config, run.path()).await?;
    }

    status.last_sync_at = Some(now_secs());
    status.last_error = None;
    save_status(project_root, &status)?;
    Ok(SyncRunResult { status })
}

async fn push_to_remote(
    project_root: &Path,
    pool: &SqlitePool,
    config: &ShareConfig,
    run_dir: &Path,
) -> Result<(), String> {
    let cache = run_dir.join("push");
    std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;

    let pack_out = cache.join("policy").join("shared");
    if config.content.rules || config.content.skills {
        export_pack(pool, project_root, "shared", Some(&pack_out))
            .await
            .map_err(|e| e.to_string())?;
    }

    let memory_path = if config.content.memory {
        Some(
            ax_memory::sync::export_shared(pool, project_root, "shared", None)
                .await
                .map_err(|e| e.to_string())?
                .path,
        )
    } else {
        None
    };

    match config.provider {
        ShareProvider::Onedrive => {
            onedrive::push_onedrive(&config.onedrive, &pack_out, memory_path.as_deref()).await?;
        }
        ShareProvider::Github if gitlab_api::should_use_api(&config.github) => {
            gitlab_api::push_gitlab_api(&config.github, &pack_out, memory_path.as_deref()).await?;
        }
        ShareProvider::Github => {
            let github = config.github.clone();
            let run_dir = run_dir.to_path_buf();
            providers::run_blocking(move || {
                github::push_github(&github, &pack_out, memory_path.as_deref(), &run_dir)
            })
            .await?;
        }
    }
    Ok(())
}

/// Fails a git sync while the credential store refuses to read the API token:
/// running without it would switch the transport to plain git.
fn require_readable_token(config: &ShareConfig) -> Result<(), String> {
    if config.provider == ShareProvider::Github && config.github.token_unreadable {
        return Err(
            "Cannot read the git API token from the OS credential store; unlock it and try again"
                .into(),
        );
    }
    Ok(())
}

/// The share config as shown to API clients: `github.tokenSet` tells whether
/// a git API token is stored; the token itself is never included. Read-only,
/// but it reads the credential store, which can block: async callers run it
/// on a blocking thread.
pub fn share_config_for_api(project_root: &Path) -> ShareConfig {
    redacted_for_api(load_share_config(project_root))
}

/// `config` without its token, for API clients.
pub fn redacted_for_api(mut config: ShareConfig) -> ShareConfig {
    config.github.token.clear();
    config
}

pub fn share_status_for_api(project_root: &Path) -> ShareSyncStatus {
    crate::status::load_status(project_root)
}

pub async fn open_policy_pool(project_root: &Path) -> Result<SqlitePool, String> {
    let db_path = project_root.join(".ax").join("ax.db");
    let pool = open_rw_pool(&db_path).await.map_err(|e| e.to_string())?;
    Ok(pool)
}

/// Share URLs can contain bearer credentials; only a scrubbed location is shown.
fn share_origin(config: &ShareConfig) -> String {
    let raw = match config.provider {
        ShareProvider::Github => &config.github.repo_url,
        ShareProvider::Onedrive => &config.onedrive.share_url,
    };
    let parsed = reqwest::Url::parse(raw).ok().or_else(|| {
        let (authority, path) = raw.split_once(':')?;
        let (_, host) = authority.rsplit_once('@')?;
        reqwest::Url::parse(&format!("ssh://{host}/{path}")).ok()
    });
    let location = parsed
        .filter(|url| matches!(url.scheme(), "http" | "https" | "ssh"))
        .and_then(|mut url| {
            url.set_username("").ok()?;
            url.set_password(None).ok()?;
            url.set_query(None);
            url.set_fragment(None);
            Some(url.to_string())
        })
        .unwrap_or_else(|| "configured remote".into());
    match config.provider {
        ShareProvider::Github => format!(
            "Git policy share {location} · branch {}",
            config.github.branch
        ),
        ShareProvider::Onedrive => {
            let host = reqwest::Url::parse(&location)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned));
            format!(
                "OneDrive policy share {}",
                host.as_deref().unwrap_or("configured remote")
            )
        }
    }
}

#[cfg(test)]
mod provenance_tests {
    use super::*;
    #[test]
    fn share_source_never_contains_url_credentials_or_query_tokens() {
        let mut config = ShareConfig {
            provider: ShareProvider::Github,
            ..Default::default()
        };
        config.github.repo_url =
            "https://user:secret@example.com/team/policies.git?token=private#credential".into();
        let source = share_origin(&config);
        assert_eq!(
            source,
            "Git policy share https://example.com/team/policies.git · branch main"
        );
        config.github.repo_url = "git@example.com:team/policies.git".into();
        assert_eq!(
            share_origin(&config),
            "Git policy share ssh://example.com/team/policies.git · branch main"
        );
        config.provider = ShareProvider::Onedrive;
        config.onedrive.share_url = "https://secret@example.com/team?access_token=private".into();
        assert_eq!(share_origin(&config), "OneDrive policy share example.com");
        config.onedrive.share_url = "secret-no-url".into();
        assert_eq!(
            share_origin(&config),
            "OneDrive policy share configured remote"
        );
    }
}

/// Runs `work` (a share sync) until `cancel` completes first. On cancel the
/// git commands the sync started, and their helpers, are stopped, the sync
/// is dropped (its scratch directory with it), and an error is returned.
/// git runs in its own process group, so a terminal's Ctrl+C does not stop
/// it by itself: the CLI passes Ctrl+C as `cancel`.
pub async fn until_cancelled<T>(
    work: impl std::future::Future<Output = Result<T, String>>,
    cancel: impl std::future::Future<Output = ()>,
) -> Result<T, String> {
    let scope = cancel::new_scope();
    // A blocking thread of the sync can outlive this call; it holds the
    // scope too, so the cancel stays in force until that thread is done.
    let _hold = cancel::hold(scope);
    let work = cancel::scoped(scope, work);
    tokio::pin!(work);
    tokio::select! {
        result = &mut work => result,
        () = cancel => {
            cancel::cancel(scope);
            Err("share sync cancelled; git was stopped and nothing more was sent".into())
        }
    }
}

/// Scratch directories older than this are left over from a sync that was
/// killed or crashed; no live run takes this long (each git command stops
/// after GIT_TIMEOUT).
const STALE_RUN_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Removes what earlier syncs left in `cache`: `run-*` directories older
/// than `max_age`, and the fixed `work`, `push` and `push-git` directories
/// of older ax versions. Best effort: a failure only leaves files behind.
fn sweep_stale_scratch(cache: &Path, max_age: std::time::Duration) {
    for legacy in ["work", "push", "push-git"] {
        let dir = cache.join(legacy);
        if dir.is_dir() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
    let Ok(entries) = std::fs::read_dir(cache) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("run-") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let old = meta
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > max_age);
        if meta.is_dir() && old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// A scratch directory for one sync run (`<cache>/run-XXXXXX`), removed when
/// dropped. Each run gets its own, so syncs of different projects, or of one
/// project from two processes, never delete each other's files.
pub(crate) struct RunDir {
    dir: tempfile::TempDir,
}

impl RunDir {
    pub(crate) fn new(cache: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(cache).map_err(|e| e.to_string())?;
        let dir = tempfile::Builder::new()
            .prefix("run-")
            .tempdir_in(cache)
            .map_err(|e| format!("create share scratch directory: {e}"))?;
        Ok(Self { dir })
    }

    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }
}

#[cfg(test)]
mod run_dir_tests {
    use super::*;

    /// A handle on a directory that may set its times. Windows opens a
    /// directory only with backup semantics, and setting a time needs
    /// attribute-write access; elsewhere a plain open is enough.
    fn open_dir_for_times(dir: &Path) -> std::fs::File {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            std::fs::OpenOptions::new()
                .access_mode(FILE_WRITE_ATTRIBUTES)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(dir)
                .unwrap()
        }
        #[cfg(not(windows))]
        {
            std::fs::File::open(dir).unwrap()
        }
    }

    /// Two syncs (two projects, or two processes) running at once must not
    /// share, wipe or delete each other's scratch files.
    #[test]
    fn concurrent_runs_get_their_own_scratch_directories() {
        let cache = tempfile::tempdir().unwrap();
        let one = RunDir::new(cache.path()).unwrap();
        std::fs::write(one.path().join("pulled.txt"), "one").unwrap();
        let two = RunDir::new(cache.path()).unwrap();
        assert_ne!(one.path(), two.path());
        assert!(
            one.path().join("pulled.txt").is_file(),
            "run two wiped run one"
        );
        let gone = two.path().to_path_buf();
        drop(two);
        assert!(!gone.exists(), "a finished run leaves its scratch behind");
        assert!(one.path().join("pulled.txt").is_file());
    }

    /// A run that was killed leaves its `run-*` directory; older ax versions
    /// left fixed `work`, `push` and `push-git` directories. The next sync
    /// removes them, but never a run that may still be going.
    #[test]
    fn a_sync_sweeps_scratch_left_by_killed_runs_and_older_versions() {
        let cache = tempfile::tempdir().unwrap();
        let old_run = cache.path().join("run-old123");
        std::fs::create_dir_all(old_run.join("push-git/clone")).unwrap();
        let two_days_ago =
            std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 24 * 60 * 60);
        open_dir_for_times(&old_run)
            .set_modified(two_days_ago)
            .unwrap();
        let live = RunDir::new(cache.path()).unwrap();
        std::fs::write(live.path().join("pulled.txt"), "live").unwrap();
        for legacy in ["work", "push", "push-git"] {
            std::fs::create_dir_all(cache.path().join(legacy).join("x")).unwrap();
        }
        let unrelated = cache.path().join("keep-me");
        std::fs::create_dir_all(&unrelated).unwrap();

        sweep_stale_scratch(cache.path(), STALE_RUN_AGE);

        assert!(!old_run.exists(), "a killed run's scratch was kept");
        for legacy in ["work", "push", "push-git"] {
            assert!(!cache.path().join(legacy).exists(), "{legacy} was kept");
        }
        assert!(
            live.path().join("pulled.txt").is_file(),
            "a live run was swept"
        );
        assert!(unrelated.is_dir());
    }
}

#[cfg(test)]
mod token_tests {
    use super::*;

    #[test]
    fn a_git_sync_fails_while_the_token_cannot_be_read() {
        let mut config = ShareConfig {
            provider: ShareProvider::Github,
            ..Default::default()
        };
        assert!(require_readable_token(&config).is_ok());
        config.github.token_unreadable = true;
        let err = require_readable_token(&config).expect_err("must not sync without the token");
        assert!(
            err.contains("credential store"),
            "the error does not name the credential store"
        );
        // OneDrive does not use the git token.
        config.provider = ShareProvider::Onedrive;
        assert!(require_readable_token(&config).is_ok());
    }
}
