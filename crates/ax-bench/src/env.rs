//! The recorded environment of a run (P15.H). Owned by round R07, which
//! adds the commit, the toolchain, memory and the configuration. R01 fixes
//! the record and fills only what the standard library knows.

use serde::{Deserialize, Serialize};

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
    /// Environment overrides that change behaviour (e.g. `AX_MEMORY_BENCH_*`).
    pub overrides: Vec<String>,
}

/// The environment as far as the standard library can tell. R07 extends it.
pub fn capture() -> Environment {
    Environment {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        cpus: std::thread::available_parallelism()
            .ok()
            .map(|n| n.get() as u64),
        ax_bench_version: env!("CARGO_PKG_VERSION").to_string(),
        ..Environment::default()
    }
}
