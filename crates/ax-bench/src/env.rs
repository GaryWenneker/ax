//! The recorded environment of a run (P15.H). Owned by round R07, which
//! adds the commit, the toolchain, memory and the configuration. R01 fixes
//! the record and fills only what the standard library knows.
//!
//! Every probe tolerates failure: a missing `git`, `rustc` or `cargo`, or a
//! platform `sysinfo` cannot read, leaves the field `None`. Environment
//! overrides are recorded by name; the value only when it is not
//! secret-shaped (see [`is_secret_shaped`]).

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

/// Shown instead of a secret-shaped override value.
pub const REDACTED: &str = "<redacted>";

/// Where and how a run happened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub os: String,
    pub arch: String,
    pub cpus: Option<u64>,
    pub memory_bytes: Option<u64>,
    pub commit: Option<String>,
    pub rustc: Option<String>,
    pub ax_bench_version: String,
    /// Environment overrides that change behaviour (e.g. `AX_MEMORY_BENCH_*`),
    /// as `NAME=value`, or `NAME=<redacted>` for a secret-shaped one.
    pub overrides: Vec<String>,
    /// Uncommitted changes to tracked files at capture time.
    #[serde(default)]
    pub dirty: Option<bool>,
    /// `cargo -V`.
    #[serde(default)]
    pub cargo: Option<String>,
    /// The OS name and version (e.g. `Linux (Ubuntu 24.04)`).
    #[serde(default)]
    pub os_version: Option<String>,
    #[serde(default)]
    pub kernel: Option<String>,
    #[serde(default)]
    pub cpu_model: Option<String>,
    /// Free bytes on the disk holding the working directory.
    #[serde(default)]
    pub free_disk_bytes: Option<u64>,
    /// `debug` or `release`, from `cfg!(debug_assertions)`.
    #[serde(default)]
    pub profile: String,
    /// Cargo features ax-bench was built with. ax-bench declares none, so
    /// this is empty unless a later round adds some.
    #[serde(default)]
    pub features: Vec<String>,
}

/// The environment of this process: platform, toolchain, commit, memory,
/// disk, build profile and overrides.
pub fn capture() -> Environment {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (memory_bytes, cpu_model) = memory_and_cpu();
    let mut overrides: Vec<String> = std::env::vars_os()
        .filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            is_override(&name).then(|| {
                let value = value.to_string_lossy();
                render_override(&name, &value)
            })
        })
        .collect();
    overrides.sort();
    Environment {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        cpus: std::thread::available_parallelism()
            .ok()
            .map(|n| n.get() as u64),
        memory_bytes,
        commit: run(source, "git", &["rev-parse", "HEAD"]),
        rustc: run(source, "rustc", &["-Vv"]),
        ax_bench_version: env!("CARGO_PKG_VERSION").to_string(),
        overrides,
        dirty: run(
            source,
            "git",
            &["status", "--porcelain", "--untracked-files=no"],
        )
        .map(|out| !out.is_empty())
        .or_else(|| {
            // `run` drops empty output: a clean tree answers nothing.
            git_answers(source).then_some(false)
        }),
        cargo: run(source, "cargo", &["-V"]),
        os_version: sysinfo::System::long_os_version().ok(),
        kernel: sysinfo::System::kernel_version().ok(),
        cpu_model,
        free_disk_bytes: std::env::current_dir()
            .ok()
            .and_then(|dir| free_disk_bytes(&dir)),
        profile: profile().to_string(),
        features: Vec::new(),
    }
}

/// `debug` when built with debug assertions, else `release`.
pub fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
}

/// Runs `program args` in `dir`; the trimmed stdout when it succeeds and
/// is non-empty, `None` on any failure.
fn run(dir: &Path, program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Whether `git status` succeeds in `dir` (a work tree git can read).
fn git_answers(dir: &Path) -> bool {
    Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=no"])
        .current_dir(dir)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Total RAM and the first CPU's brand, through `sysinfo`.
fn memory_and_cpu() -> (Option<u64>, Option<String>) {
    let Ok(mut system) = sysinfo::System::new() else {
        return (None, None);
    };
    system.refresh_memory();
    system.refresh_cpu_all();
    let memory = Some(system.total_memory()).filter(|bytes| *bytes > 0);
    let model = system
        .cpus()
        .first()
        .map(|cpu| cpu.brand().trim().to_string())
        .filter(|brand| !brand.is_empty());
    (memory, model)
}

/// Free bytes of the disk whose mount point is the longest prefix of
/// `path`.
pub fn free_disk_bytes(path: &Path) -> Option<u64> {
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks
        .iter()
        .filter(|disk| path.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len())
        .map(|disk| disk.available_space())
}

/// Whether an environment variable is an override worth recording: every
/// `AX_*` variable (AX's own and the recall/memory overrides, which all
/// carry the prefix) and any name that mentions `RECALL`.
pub fn is_override(name: &str) -> bool {
    name.starts_with("AX_") || name.to_ascii_uppercase().contains("RECALL")
}

/// Name fragments of a secret.
const SECRET_NAME_PARTS: [&str; 10] = [
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "KEY",
    "CREDENTIAL",
    "AUTH",
    "PRIVATE",
    "COOKIE",
    "SIGNATURE",
];

/// Value prefixes of well-known credential formats.
const SECRET_VALUE_PREFIXES: [&str; 8] = [
    "sk-",
    "ghp_",
    "gho_",
    "github_pat_",
    "xox",
    "AKIA",
    "Bearer ",
    "eyJ",
];

/// Whether `name=value` looks like a secret: a secret-sounding name, a
/// credential prefix, a URL with a password, or a long token-like value
/// (24+ characters, no whitespace, letters and digits mixed).
pub fn is_secret_shaped(name: &str, value: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if SECRET_NAME_PARTS.iter().any(|part| upper.contains(part)) {
        return true;
    }
    let value = value.trim();
    if SECRET_VALUE_PREFIXES.iter().any(|p| value.starts_with(p)) {
        return true;
    }
    if let Some((_, rest)) = value.split_once("://") {
        let authority = rest.split('/').next().unwrap_or("");
        if authority.contains('@') && authority.split('@').next().unwrap_or("").contains(':') {
            return true;
        }
    }
    value.len() >= 24
        && !value.chars().any(char::is_whitespace)
        && value.chars().any(|c| c.is_ascii_digit())
        && value.chars().any(|c| c.is_ascii_alphabetic())
        && !value.contains('/')
        && !value.contains('\\')
}

/// `NAME=value`, or `NAME=<redacted>` when secret-shaped.
pub fn render_override(name: &str, value: &str) -> String {
    if is_secret_shaped(name, value) {
        format!("{name}={REDACTED}")
    } else {
        format!("{name}={value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_keep_names_and_hide_secret_values() {
        assert!(is_override("AX_MEMORY_BENCH_SEED"));
        assert!(is_override("AX_BENCH_HELDOUT"));
        assert!(!is_override("HOME"));

        assert_eq!(
            render_override("AX_BENCH_HELDOUT", "1"),
            "AX_BENCH_HELDOUT=1"
        );
        assert_eq!(
            render_override("AX_MEMORY_RECALL_MODE", "hybrid"),
            "AX_MEMORY_RECALL_MODE=hybrid"
        );
        for (name, value) in [
            ("AX_API_TOKEN", "short"),
            ("AX_REMOTE_KEY", "x"),
            ("AX_REMOTE_URL", "https://user:pw@example.invalid/path"),
            ("AX_PROVIDER", "sk-abcdef"),
            ("AX_THING", "a1b2c3d4e5f6a7b8c9d0e1f2a3b4"),
        ] {
            let rendered = render_override(name, value);
            assert_eq!(rendered, format!("{name}={REDACTED}"));
            assert!(!rendered.contains(value));
        }
        // Paths are long but not tokens.
        assert!(!is_secret_shaped(
            "AX_HOME",
            "/tmp/ax-bench-home-0123456789abcdef"
        ));
    }

    #[test]
    fn capture_tolerates_missing_tools_and_records_the_profile() {
        let env = capture();
        assert_eq!(env.os, std::env::consts::OS);
        assert_eq!(env.profile, profile());
        assert!(env.features.is_empty());
        assert!(env.overrides.windows(2).all(|w| w[0] <= w[1]));
        if let Some(commit) = &env.commit {
            assert!(commit.chars().all(|c| c.is_ascii_hexdigit()));
        }
        assert!(run(Path::new("."), "ax-bench-no-such-program", &[]).is_none());
    }
}
