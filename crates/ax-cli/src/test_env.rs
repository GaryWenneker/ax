//! Process environment changes for unit tests.
//!
//! Tests in this binary run on parallel threads and share one process environment.
//! A test that sets a variable takes [`scoped_env`], which holds one lock for the
//! whole test and puts every variable back when the guard drops. Tests that touch
//! the usage database point `AX_USAGE_DB` at a temp file this way, so they never
//! write to the developer's `~/.ax/usage.db`.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::OnceLock;

/// The home the unit tests of this binary run in, and the one they started with.
struct IsolatedHome {
    dir: tempfile::TempDir,
    original: Option<OsString>,
}

static HOME: OnceLock<IsolatedHome> = OnceLock::new();

/// Every unit test of the `ax` binary runs in a temporary home, set before
/// `main` while the process has one thread. Code under test that resolves the
/// home itself (the agent-hook refresh after an upgrade, the Claude Code status
/// line, `~/.ax`) then never reads or writes the developer's real files: the
/// upgrade test once rewrote `~/.claude/settings.json` this way.
fn isolate() -> &'static IsolatedHome {
    HOME.get_or_init(|| {
        let original = std::env::var_os("HOME");
        let dir = tempfile::tempdir().expect("temporary home for unit tests");
        let home = dir.path();
        for (name, value) in [
            ("HOME", home.as_os_str().to_owned()),
            ("AX_HOME_DIR", home.as_os_str().to_owned()),
            ("USERPROFILE", home.as_os_str().to_owned()),
            ("XDG_CONFIG_HOME", home.join(".config").into_os_string()),
            ("AX_GLOBAL_DB", home.join("global.db").into_os_string()),
            ("AX_USAGE_DB", home.join("usage.db").into_os_string()),
            ("AX_TELEMETRY", "0".into()),
            ("AX_NO_UPDATE_CHECK", "1".into()),
        ] {
            std::env::set_var(name, value);
        }
        // Claude Code's own override of `~/.claude` would lead back to the real one.
        std::env::remove_var("CLAUDE_CONFIG_DIR");
        IsolatedHome { dir, original }
    })
}

/// The temporary home every unit test runs in.
pub(crate) fn isolated_home() -> PathBuf {
    isolate().dir.path().to_path_buf()
}

/// `HOME` as the test process found it, before [`isolate`].
pub(crate) fn original_home() -> Option<PathBuf> {
    isolate().original.clone().map(PathBuf::from)
}

extern "C" fn isolate_before_main() {
    isolate();
}

#[used]
#[cfg_attr(target_vendor = "apple", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(all(unix, not(target_vendor = "apple")), link_section = ".init_array")]
#[cfg_attr(windows, link_section = ".CRT$XCU")]
static ISOLATE_BEFORE_MAIN: extern "C" fn() = isolate_before_main;

static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Holds the environment lock and restores the variables it changed on drop.
pub(crate) struct EnvGuard {
    saved: Vec<(String, Option<OsString>)>,
    _lock: tokio::sync::MutexGuard<'static, ()>,
}

/// Set `vars` for the rest of the calling test. Other tests that use this helper
/// wait until the returned guard drops.
pub(crate) async fn scoped_env(vars: &[(&str, &OsStr)]) -> EnvGuard {
    let lock = ENV_LOCK.lock().await;
    let saved = vars
        .iter()
        .map(|(name, value)| {
            let previous = std::env::var_os(name);
            std::env::set_var(name, value);
            ((*name).to_string(), previous)
        })
        .collect();
    EnvGuard { saved, _lock: lock }
}

/// A usage database of the test's own, under the environment lock, so a test
/// elsewhere that points `AX_USAGE_DB` at a temp file it later deletes cannot
/// pull it away mid-test. Keep both values alive for the whole test.
pub(crate) async fn own_usage_db() -> (EnvGuard, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("usage.db");
    let guard = scoped_env(&[("AX_USAGE_DB", db.as_os_str())]).await;
    (guard, dir)
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (name, previous) in self.saved.drain(..).rev() {
            match previous {
                Some(value) => std::env::set_var(&name, value),
                None => std::env::remove_var(&name),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unit_tests_run_in_a_temporary_home() {
        // Holds the environment lock: other tests point AX_HOME_DIR elsewhere for a while.
        let _env = scoped_env(&[]).await;
        let home = isolated_home();
        assert_eq!(ax_utils::paths::home_dir().as_deref(), Some(home.as_path()));
        assert_eq!(
            std::env::var_os("HOME").map(PathBuf::from),
            Some(home.clone())
        );
        assert!(std::env::var_os("CLAUDE_CONFIG_DIR").is_none());
        if let Some(original) = original_home() {
            assert_ne!(
                original, home,
                "the developer's home is never the test home"
            );
        }
    }

    #[tokio::test]
    async fn guard_restores_previous_values_on_drop() {
        let name = "AX_TEST_ENV_GUARD_RESTORE";
        {
            let _outer = scoped_env(&[(name, OsStr::new("set"))]).await;
            assert_eq!(std::env::var(name).unwrap(), "set");
        }
        assert!(std::env::var_os(name).is_none());
    }
}
