//! Resource measurements (P15.F). Owned by round R07: RSS through
//! `ax_neural::rss::process_rss_bytes`, CPU seconds, binary size and store
//! sizes. External spend is always 0: nothing here calls a paid service
//! (SPEC §1.8).
//!
//! CPU seconds come from `sysinfo` (the process's accumulated CPU time);
//! libc is not a dependency of ax-bench. Store sizes are the bytes of the
//! regular files under the run's temporary HOME, per top-level entry.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};

/// One resource snapshot. A field that could not be read is `None`, and
/// the report lists it as not measured.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResourceSample {
    pub rss_bytes: Option<u64>,
    pub cpu_seconds: Option<f64>,
    pub binary_bytes: Option<u64>,
    /// Store name -> bytes on disk.
    pub store_bytes: BTreeMap<String, u64>,
    /// Always 0.0 in this baseline.
    pub external_spend_usd: f64,
    /// Wall time of the measured span, when the sample closes one
    /// ([`ResourceMeter::finish`]).
    #[serde(default)]
    pub wall_seconds: Option<f64>,
}

/// Current process RSS in bytes; `None` when unreadable or 0.
pub fn rss_bytes() -> Option<u64> {
    ax_neural::rss::process_rss_bytes().filter(|bytes| *bytes > 0)
}

/// CPU seconds the current process has used so far (user + system, all
/// threads), from `sysinfo`'s accumulated CPU time in milliseconds.
pub fn cpu_seconds() -> Option<f64> {
    let pid = sysinfo::get_current_pid().ok()?;
    let mut system = sysinfo::System::new().ok()?;
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), false);
    let millis = system.process(pid)?.accumulated_cpu_time();
    Some(millis as f64 / 1000.0)
}

/// Size of the file at `path` (e.g. the `ax` binary); `None` when it is
/// missing or not a regular file.
pub fn binary_bytes(path: &Path) -> Option<u64> {
    let meta = std::fs::metadata(path).ok()?;
    meta.is_file().then_some(meta.len())
}

/// Bytes of the regular files under `root` (itself when it is a file).
/// Symbolic links are not followed; unreadable entries count 0.
pub fn tree_bytes(root: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(root) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                total = total.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
            }
        }
    }
    total
}

/// Store sizes under a temporary HOME: each top-level entry of `home`
/// (e.g. `.ax`, `.config`) -> [`tree_bytes`]. Empty when `home` cannot be
/// listed.
pub fn store_bytes(home: &Path) -> BTreeMap<String, u64> {
    let mut stores = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(home) else {
        return stores;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        stores.insert(name, tree_bytes(&entry.path()));
    }
    stores
}

/// A snapshot now: RSS, cumulative process CPU seconds, store sizes under
/// `home` and the size of `binary`, each when given and readable.
pub fn sample(home: Option<&Path>, binary: Option<&Path>) -> ResourceSample {
    ResourceSample {
        rss_bytes: rss_bytes(),
        cpu_seconds: cpu_seconds(),
        binary_bytes: binary.and_then(binary_bytes),
        store_bytes: home.map(store_bytes).unwrap_or_default(),
        external_spend_usd: 0.0,
        wall_seconds: None,
    }
}

/// Measures one span: wall time and the CPU seconds used during it.
#[derive(Debug, Clone)]
pub struct ResourceMeter {
    started: Instant,
    cpu_at_start: Option<f64>,
}

impl ResourceMeter {
    pub fn start() -> Self {
        Self {
            started: Instant::now(),
            cpu_at_start: cpu_seconds(),
        }
    }

    /// Wall seconds since [`ResourceMeter::start`].
    pub fn elapsed_seconds(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// A [`sample`] whose `cpu_seconds` is the CPU used during the span
    /// (not since process start) and whose `wall_seconds` is set. RSS is
    /// the value at the end of the span.
    pub fn finish(&self, home: Option<&Path>, binary: Option<&Path>) -> ResourceSample {
        let wall = self.elapsed_seconds();
        let mut snapshot = sample(home, binary);
        snapshot.cpu_seconds = match (self.cpu_at_start, snapshot.cpu_seconds) {
            (Some(start), Some(end)) => Some((end - start).max(0.0)),
            _ => None,
        };
        snapshot.wall_seconds = Some(wall);
        snapshot
    }
}

/// The fields of `sample` that are not measured, with the reason, for the
/// report's "Not measured and why".
pub fn not_measured(sample: &ResourceSample) -> Vec<(&'static str, &'static str)> {
    let mut missing = Vec::new();
    if sample.rss_bytes.is_none() {
        missing.push((
            "rss_bytes",
            "ax_neural::rss::process_rss_bytes returned nothing on this platform",
        ));
    }
    if sample.cpu_seconds.is_none() {
        missing.push((
            "cpu_seconds",
            "sysinfo could not read this process's CPU time",
        ));
    }
    if sample.binary_bytes.is_none() {
        missing.push(("binary_bytes", "no binary path given or it is not a file"));
    }
    if sample.store_bytes.is_empty() {
        missing.push(("store_bytes", "no temporary HOME given or it is empty"));
    }
    if sample.wall_seconds.is_none() {
        missing.push(("wall_seconds", "a point snapshot, not a measured span"));
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_and_binary_sizes_count_files_under_home() {
        let home = tempfile::tempdir().expect("tempdir");
        let ax = home.path().join(".ax").join("db");
        std::fs::create_dir_all(&ax).expect("mkdir");
        std::fs::write(ax.join("a.sqlite"), vec![0u8; 100]).expect("write");
        std::fs::write(home.path().join(".ax").join("b"), vec![0u8; 20]).expect("write");
        std::fs::write(home.path().join("loose"), vec![0u8; 7]).expect("write");

        let stores = store_bytes(home.path());
        assert_eq!(stores.get(".ax"), Some(&120));
        assert_eq!(stores.get("loose"), Some(&7));
        assert_eq!(binary_bytes(&home.path().join("loose")), Some(7));
        assert_eq!(binary_bytes(home.path()), None);
        assert_eq!(binary_bytes(&home.path().join("missing")), None);

        let meter = ResourceMeter::start();
        let s = meter.finish(Some(home.path()), Some(&home.path().join("loose")));
        assert_eq!(s.external_spend_usd, 0.0);
        assert_eq!(s.binary_bytes, Some(7));
        assert!(s.wall_seconds.is_some_and(|w| w >= 0.0));
        assert!(s.cpu_seconds.is_none_or(|c| c >= 0.0));
        assert!(!not_measured(&s).iter().any(|(f, _)| *f == "wall_seconds"));
        assert!(not_measured(&ResourceSample::default())
            .iter()
            .any(|(f, _)| *f == "rss_bytes"));
    }
}
