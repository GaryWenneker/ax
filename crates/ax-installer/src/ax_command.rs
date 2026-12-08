//! Which `ax` path the installer writes into agent configs and hooks.
//!
//! Order: an explicit absolute path in `AX_BIN`; the first `ax` on PATH (PATHEXT on
//! Windows); the running binary when it is not a build output; a well-known install
//! location; a non-executable PATH hit (a `.cmd` shim); the bare name `ax`. A build
//! folder (`target*/…/debug|release*`) is never written: it disappears on the next
//! clean.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Environment variable with an explicit absolute path to the `ax` executable.
pub const OVERRIDE_ENV: &str = "AX_BIN";

/// Where the written path came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AxCommandSource {
    /// `AX_BIN` named an absolute executable.
    Override,
    /// The first `ax` on PATH.
    Path,
    /// The running binary (no `ax` on PATH).
    Running,
    /// A well-known install location (no `ax` on PATH, running binary is a build output).
    InstallLocation,
    /// Nothing resolvable: the bare name `ax`.
    Bare,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AxCommand {
    /// Written into configs.
    pub path: String,
    /// The binary doing the install, when known.
    pub running: Option<String>,
    pub on_path: bool,
    pub source: AxCommandSource,
    /// The first `ax` found on PATH, when any.
    pub path_hit: Option<String>,
    /// An `AX_BIN` value that was set but not usable.
    pub override_ignored: Option<String>,
}

/// What [`resolve_with`] looks at; every field is injectable for tests.
#[derive(Debug, Clone, Default)]
pub struct Inputs<'a> {
    pub override_path: Option<&'a OsStr>,
    pub path_env: Option<&'a OsStr>,
    /// Windows `PATHEXT`; ignored elsewhere.
    pub pathext: Option<&'a OsStr>,
    pub windows: bool,
    pub running: Option<PathBuf>,
    pub install_locations: Vec<PathBuf>,
}

/// The first `ax` on PATH as written there (a shim stays a shim); else the running binary.
pub fn resolve(path_env: Option<&OsStr>, running: Option<PathBuf>) -> AxCommand {
    resolve_with(Inputs {
        path_env,
        windows: cfg!(windows),
        running,
        ..Inputs::default()
    })
}

pub fn resolve_with(inputs: Inputs<'_>) -> AxCommand {
    let running_str = inputs
        .running
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    let names = candidate_names(inputs.pathext, inputs.windows);
    let path_hit = inputs.path_env.and_then(|env| first_on_path(env, &names));
    let make = |path: String, source: AxCommandSource, ignored: Option<String>| AxCommand {
        path,
        running: running_str.clone(),
        on_path: path_hit.is_some(),
        source,
        path_hit: path_hit.as_ref().map(|p| p.to_string_lossy().into_owned()),
        override_ignored: ignored,
    };

    let mut ignored = None;
    if let Some(raw) = inputs.override_path.filter(|v| !v.is_empty()) {
        let candidate = PathBuf::from(raw);
        if candidate.is_absolute() && is_executable(&candidate) {
            return make(
                candidate.to_string_lossy().into_owned(),
                AxCommandSource::Override,
                None,
            );
        }
        ignored = Some(raw.to_string_lossy().into_owned());
    }
    if let Some(hit) = &path_hit {
        if spawnable(hit, inputs.windows) {
            return make(
                hit.to_string_lossy().into_owned(),
                AxCommandSource::Path,
                ignored,
            );
        }
    }
    if let Some(running) = inputs.running.as_ref().filter(|p| !is_build_output(p)) {
        return make(
            running.to_string_lossy().into_owned(),
            AxCommandSource::Running,
            ignored,
        );
    }
    if let Some(found) = inputs
        .install_locations
        .iter()
        .find(|p| p.is_absolute() && !is_build_output(p) && is_executable(p))
    {
        return make(
            found.to_string_lossy().into_owned(),
            AxCommandSource::InstallLocation,
            ignored,
        );
    }
    if let Some(hit) = &path_hit {
        return make(
            hit.to_string_lossy().into_owned(),
            AxCommandSource::Path,
            ignored,
        );
    }
    make("ax".to_string(), AxCommandSource::Bare, ignored)
}

/// File names searched in each PATH directory. Windows tries `ax` with every PATHEXT
/// extension in order (default `.COM;.EXE;.BAT;.CMD`); elsewhere only `ax`.
fn candidate_names(pathext: Option<&OsStr>, windows: bool) -> Vec<String> {
    if !windows {
        return vec!["ax".to_string()];
    }
    let raw = pathext
        .map(|v| v.to_string_lossy().into_owned())
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string());
    let mut names: Vec<String> = raw
        .split(';')
        .map(str::trim)
        .filter(|ext| ext.starts_with('.') && ext.len() > 1)
        .map(|ext| format!("ax{}", ext.to_ascii_lowercase()))
        .collect();
    if !names.iter().any(|n| n == "ax.exe") {
        names.push("ax.exe".to_string());
    }
    names.dedup();
    names
}

fn first_on_path(path_env: &OsStr, names: &[String]) -> Option<PathBuf> {
    std::env::split_paths(path_env)
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| {
            names
                .iter()
                .map(|name| dir.join(name))
                .find(|candidate| is_executable(candidate))
        })
}

/// Whether an agent can start `path` directly (no shell). Windows starts `.exe` and
/// `.com` files only; a `.cmd` or `.bat` shim needs `cmd /c`.
fn spawnable(path: &Path, windows: bool) -> bool {
    if !windows {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("com"))
}

/// A cargo build output: a `target` or `target-*` folder with a `debug` or
/// `release*` folder below it.
pub fn is_build_output(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    parts.iter().enumerate().any(|(i, part)| {
        (part == "target" || part.starts_with("target-") || part.starts_with("target_"))
            && parts[i + 1..]
                .iter()
                .any(|p| p == "debug" || p == "release" || p.starts_with("release-"))
    })
}

#[cfg(unix)]
fn is_executable(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &std::path::Path) -> bool {
    path.is_file()
}

fn same_file(a: &str, b: &str) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(x), Ok(y)) if x == y
        )
}

/// Where the installers put ax, newest convention first.
pub fn install_locations() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let home = ax_utils::paths::home_dir();
    if cfg!(windows) {
        if let Some(dir) = std::env::var_os("AX_SLIM_INSTALL_DIR").filter(|v| !v.is_empty()) {
            out.push(PathBuf::from(dir).join("bin").join("ax.exe"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            out.push(
                PathBuf::from(local)
                    .join("ax-slim")
                    .join("bin")
                    .join("ax.exe"),
            );
        }
        if let Some(home) = &home {
            out.push(home.join(".cargo").join("bin").join("ax.exe"));
        }
    } else {
        if let Some(home) = &home {
            out.push(home.join(".local").join("bin").join("ax"));
            out.push(home.join(".cargo").join("bin").join("ax"));
        }
        out.push(PathBuf::from("/opt/homebrew/bin/ax"));
        out.push(PathBuf::from("/usr/local/bin/ax"));
    }
    out
}

pub fn current() -> AxCommand {
    let override_path = std::env::var_os(OVERRIDE_ENV);
    let path_env = std::env::var_os("PATH");
    let pathext = std::env::var_os("PATHEXT");
    resolve_with(Inputs {
        override_path: override_path.as_deref(),
        path_env: path_env.as_deref(),
        pathext: pathext.as_deref(),
        windows: cfg!(windows),
        running: std::env::current_exe().ok(),
        install_locations: install_locations(),
    })
}

impl AxCommand {
    /// Install-report line when the written path is not simply the running binary on PATH.
    pub fn note(&self) -> Option<String> {
        let base = match self.source {
            AxCommandSource::Override => Some(format!(
                "Agents run ax from {}: {}",
                OVERRIDE_ENV, self.path
            )),
            AxCommandSource::Path => match &self.running {
                Some(running) if !same_file(&self.path, running) => Some(format!(
                    "Agents run ax from PATH: {} (this binary: {running})",
                    self.path
                )),
                _ => None,
            },
            AxCommandSource::Running => Some(format!(
                "No ax on PATH; agents run this binary: {}",
                self.path
            )),
            AxCommandSource::InstallLocation => Some(format!(
                "No ax on PATH; agents run the installed ax: {} (this binary is a build output: {})",
                self.path,
                self.running.as_deref().unwrap_or("unknown")
            )),
            AxCommandSource::Bare => Some(format!(
                "No ax on PATH and no installed ax found; agents run `ax` by name. Add ax to PATH or set {} to its absolute path.",
                OVERRIDE_ENV
            )),
        };
        match &self.override_ignored {
            Some(raw) => {
                let ignored = format!(
                    "{}={raw} was ignored: not an absolute path to an executable file.",
                    OVERRIDE_ENV
                );
                Some(match base {
                    Some(line) => format!("{line} {ignored}"),
                    None => ignored,
                })
            }
            None => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn exe(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(if cfg!(windows) { "ax.exe" } else { "ax" });
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    fn path_env(dirs: &[&Path]) -> std::ffi::OsString {
        std::env::join_paths(dirs).unwrap()
    }

    #[test]
    fn c1_first_ax_on_path_wins_as_found() {
        let t = tempfile::tempdir().unwrap();
        let running = exe(&t.path().join("build"));
        let empty = t.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let first = exe(&t.path().join("shim"));
        exe(&t.path().join("later"));
        let env = path_env(&[&empty, &t.path().join("shim"), &t.path().join("later")]);
        let cmd = resolve(Some(&env), Some(running.clone()));
        assert_eq!(cmd.path, first.to_string_lossy());
        assert!(cmd.on_path);
    }

    #[cfg(unix)]
    #[test]
    fn c1_a_symlinked_shim_is_not_resolved() {
        let t = tempfile::tempdir().unwrap();
        let running = exe(&t.path().join("build"));
        let shim_dir = t.path().join("shim");
        std::fs::create_dir_all(&shim_dir).unwrap();
        std::os::unix::fs::symlink(&running, shim_dir.join("ax")).unwrap();
        let cmd = resolve(Some(&path_env(&[&shim_dir])), Some(running));
        assert_eq!(cmd.path, shim_dir.join("ax").to_string_lossy());
    }

    #[cfg(unix)]
    #[test]
    fn c1_skips_a_file_that_is_not_executable_and_relative_entries() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let running = exe(&t.path().join("build"));
        let plain = exe(&t.path().join("plain"));
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
        let good = exe(&t.path().join("good"));
        exe(&t.path().join("rel"));
        let relative = relative_from_cwd(&t.path().join("rel"));
        assert!(
            relative.join("ax").is_file(),
            "the relative entry holds an executable ax"
        );
        let env = path_env(&[&relative, &t.path().join("plain"), &t.path().join("good")]);
        let cmd = resolve(Some(&env), Some(running));
        assert_eq!(cmd.path, good.to_string_lossy());
    }

    /// `dir` as a path relative to the current directory (`../../…/dir`).
    #[cfg(unix)]
    fn relative_from_cwd(dir: &Path) -> PathBuf {
        let cwd = std::env::current_dir().unwrap().canonicalize().unwrap();
        let dir = dir.canonicalize().unwrap();
        let up = cwd.components().count() - 1;
        let mut rel: PathBuf = std::iter::repeat_n("..", up).collect();
        rel.push(dir.strip_prefix("/").unwrap());
        rel
    }

    #[test]
    fn c2_without_ax_on_path_the_running_binary_is_used_and_said() {
        let t = tempfile::tempdir().unwrap();
        let running = exe(&t.path().join("build"));
        let empty = t.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let cmd = resolve(Some(&path_env(&[&empty])), Some(running.clone()));
        assert_eq!(cmd.path, running.to_string_lossy());
        assert!(!cmd.on_path);
        let note = cmd.note().expect("a note");
        assert!(note.contains("No ax on PATH"), "{note}");
        assert!(note.contains(&*running.to_string_lossy()), "{note}");
    }

    #[test]
    fn c3_the_note_names_both_paths_when_they_differ() {
        let t = tempfile::tempdir().unwrap();
        let running = exe(&t.path().join("build"));
        let shim = exe(&t.path().join("shim"));
        let cmd = resolve(
            Some(&path_env(&[&t.path().join("shim")])),
            Some(running.clone()),
        );
        let note = cmd.note().expect("a note");
        assert!(note.contains(&*shim.to_string_lossy()), "{note}");
        assert!(note.contains(&*running.to_string_lossy()), "{note}");
    }

    #[test]
    fn c3_no_note_when_the_path_ax_is_the_running_binary() {
        let t = tempfile::tempdir().unwrap();
        let running = exe(&t.path().join("bin"));
        let cmd = resolve(Some(&path_env(&[&t.path().join("bin")])), Some(running));
        assert_eq!(cmd.note(), None);
    }

    fn inputs(path_env: Option<&std::ffi::OsStr>, running: Option<PathBuf>) -> Inputs<'_> {
        Inputs {
            path_env,
            // As `resolve` does: `exe` writes `ax.exe` on Windows, which only the
            // Windows names find on PATH.
            windows: cfg!(windows),
            running,
            ..Inputs::default()
        }
    }

    #[test]
    fn c4_an_absolute_override_wins_over_path() {
        let t = tempfile::tempdir().unwrap();
        let running = exe(&t.path().join("bin"));
        let chosen = exe(&t.path().join("chosen"));
        let env = path_env(&[&t.path().join("bin")]);
        let cmd = resolve_with(Inputs {
            override_path: Some(chosen.as_os_str()),
            ..inputs(Some(&env), Some(running))
        });
        assert_eq!(cmd.path, chosen.to_string_lossy());
        assert_eq!(cmd.source, AxCommandSource::Override);
        assert!(cmd.on_path, "PATH still has an ax");
    }

    #[test]
    fn c4_a_relative_or_missing_override_is_ignored_and_said() {
        let t = tempfile::tempdir().unwrap();
        let running = exe(&t.path().join("bin"));
        let env = path_env(&[&t.path().join("bin")]);
        for raw in ["ax", "/no/such/ax"] {
            let cmd = resolve_with(Inputs {
                override_path: Some(std::ffi::OsStr::new(raw)),
                ..inputs(Some(&env), Some(running.clone()))
            });
            assert_eq!(cmd.source, AxCommandSource::Path, "{raw}");
            let note = cmd.note().expect("a note");
            assert!(note.contains("AX_BIN") && note.contains(raw), "{note}");
        }
    }

    #[test]
    fn c5_a_build_output_is_never_written() {
        let t = tempfile::tempdir().unwrap();
        let running = exe(&t.path().join("target-dev").join("release"));
        assert!(is_build_output(&running));
        let empty = t.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let env = path_env(&[&empty]);

        let installed = exe(&t.path().join("home").join(".local").join("bin"));
        let cmd = resolve_with(Inputs {
            install_locations: vec![t.path().join("missing").join("ax"), installed.clone()],
            ..inputs(Some(&env), Some(running.clone()))
        });
        assert_eq!(cmd.path, installed.to_string_lossy());
        assert_eq!(cmd.source, AxCommandSource::InstallLocation);

        let cmd = resolve_with(inputs(Some(&env), Some(running)));
        assert_eq!(cmd.path, "ax");
        assert_eq!(cmd.source, AxCommandSource::Bare);
        assert!(cmd.note().unwrap().contains("AX_BIN"));
    }

    #[test]
    fn c5_build_output_detection() {
        assert!(is_build_output(Path::new("/r/target/debug/ax")));
        assert!(is_build_output(Path::new("/r/target/debug/deps/ax-123")));
        assert!(is_build_output(Path::new("/r/target-slim/release-slim/ax")));
        assert!(is_build_output(Path::new(
            "/r/target/x86_64-pc-windows-msvc/release/ax.exe"
        )));
        assert!(!is_build_output(Path::new("/home/u/.local/bin/ax")));
        assert!(!is_build_output(Path::new("/tmp/t/build/ax")));
        assert!(!is_build_output(Path::new("/srv/target/bin/ax")));
    }

    #[test]
    fn c6_windows_names_follow_pathext() {
        let names = candidate_names(Some(std::ffi::OsStr::new(".COM;.EXE;.BAT;.CMD")), true);
        assert_eq!(names, ["ax.com", "ax.exe", "ax.bat", "ax.cmd"]);
        let names = candidate_names(Some(std::ffi::OsStr::new(".CMD")), true);
        assert_eq!(names, ["ax.cmd", "ax.exe"], ".exe is always tried");
        assert_eq!(
            candidate_names(None, true),
            ["ax.com", "ax.exe", "ax.bat", "ax.cmd"]
        );
        assert_eq!(candidate_names(None, false), ["ax"]);
        assert!(spawnable(Path::new(r"C:\t\ax.EXE"), true));
        assert!(!spawnable(Path::new(r"C:\t\ax.cmd"), true));
    }

    /// A `.cmd` shim on PATH counts as "on PATH", but agents get a program they can
    /// start without a shell: the running binary.
    #[test]
    fn c6_a_script_shim_on_windows_path_is_not_written() {
        let t = tempfile::tempdir().unwrap();
        let shim_dir = t.path().join("shim");
        std::fs::create_dir_all(&shim_dir).unwrap();
        let shim = shim_dir.join("ax.cmd");
        std::fs::write(&shim, "@echo off\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let running = exe(&t.path().join("apps"));
        let env = path_env(&[&shim_dir]);
        let cmd = resolve_with(Inputs {
            pathext: Some(std::ffi::OsStr::new(".EXE;.CMD")),
            windows: true,
            ..inputs(Some(&env), Some(running.clone()))
        });
        assert!(cmd.on_path);
        assert_eq!(cmd.path_hit.as_deref(), Some(&*shim.to_string_lossy()));
        assert_eq!(cmd.path, running.to_string_lossy());
        assert_eq!(cmd.source, AxCommandSource::Running);
    }
}
