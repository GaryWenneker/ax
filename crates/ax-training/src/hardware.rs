//! Hardware discovery and per-method support states (P08.B, plan
//! decision 3).
//!
//! [`discover`] reports CPU cores, total RAM, OS and architecture, Apple
//! Silicon (unified memory), and NVIDIA GPUs where `nvidia-smi` is on PATH.
//! It reads `/proc/meminfo` on Linux and runs `/usr/sbin/sysctl -n
//! hw.memsize` on macOS; `nvidia-smi` is run once with an argv list (no
//! shell), stdin closed, and a short timeout after which it is killed.
//! Nothing else is spawned and nothing touches the network.
//!
//! The parsing and the support decision are pure functions over injected
//! inputs ([`parse_meminfo`], [`parse_nvidia_smi`], [`build_report`],
//! [`support`]) so they are unit-tested without the hardware.
//!
//! **Support** of a method is `supported` or `unsupported` with every
//! reason that applies:
//! - `unknown_os`: not Linux, macOS or Windows;
//! - `memory_unknown`: total RAM could not be read;
//! - `insufficient_memory`: total RAM below `maxMemoryMb`;
//! - `no_accelerator`: no NVIDIA GPU, and no Apple Silicon unified memory
//!   of at least `maxMemoryMb`.
//!
//! A CPU-only machine is never reported as supported.
//!
//! **Cache** ([`discover_cached`], P08-R06-F11). The surfaces and the
//! runner use a report cached in this process for [`CACHE_TTL`] (60 s).
//! Concurrent callers wait for one discovery instead of each starting
//! their own probes.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::TrainingConfig;
use crate::protocol::TrainingMethod;

/// How long the `nvidia-smi` and `sysctl` probes may run.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// The most probe output read (bytes).
const PROBE_OUTPUT_LIMIT: u64 = 64 * 1024;
/// How long [`discover_cached`] reuses a report.
pub const CACHE_TTL: Duration = Duration::from_secs(60);

static CACHE: std::sync::Mutex<Option<(Instant, HardwareReport)>> = std::sync::Mutex::new(None);

/// [`discover`], cached in this process for [`CACHE_TTL`]. Blocking (it may
/// run the probes): call it on a blocking thread. The lock is held during a
/// discovery, so concurrent callers share one.
pub fn discover_cached() -> HardwareReport {
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((at, report)) = cache.as_ref() {
        if at.elapsed() < CACHE_TTL {
            return report.clone();
        }
    }
    let report = discover();
    *cache = Some((Instant::now(), report.clone()));
    report
}

/// One NVIDIA GPU.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuInfo {
    pub name: String,
    pub memory_mb: u64,
}

/// What [`discover`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareReport {
    /// `std::env::consts::OS` (`linux`, `macos`, `windows`, ...).
    pub os: String,
    /// `std::env::consts::ARCH` (`x86_64`, `aarch64`, ...).
    pub arch: String,
    pub cpu_cores: u32,
    /// Total RAM in MiB, when it could be read.
    pub total_memory_mb: Option<u64>,
    /// macOS on aarch64.
    pub apple_silicon: bool,
    /// The unified memory of Apple Silicon (its total RAM), in MiB.
    pub unified_memory_mb: Option<u64>,
    /// Whether `nvidia-smi` was found on PATH.
    pub nvidia_smi_found: bool,
    pub nvidia_gpus: Vec<GpuInfo>,
    /// What could not be probed, and why.
    pub notes: Vec<String>,
}

/// The raw inputs of a report, injected in tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HardwareInputs {
    pub os: String,
    pub arch: String,
    pub cpu_cores: u32,
    /// `/proc/meminfo` text (Linux).
    pub meminfo: Option<String>,
    /// `sysctl -n hw.memsize` output (macOS).
    pub memsize: Option<String>,
    pub nvidia_smi_found: bool,
    /// `nvidia-smi --query-gpu=name,memory.total --format=csv,noheader`
    /// output, when it ran.
    pub nvidia_smi_output: Option<String>,
    pub notes: Vec<String>,
}

/// The reason code of an unsupported state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnsupportedCode {
    UnknownOs,
    MemoryUnknown,
    InsufficientMemory,
    NoAccelerator,
}

/// One reason a method is unsupported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsupportedReason {
    pub code: UnsupportedCode,
    pub message: String,
}

/// Whether a method can run here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SupportState {
    Supported,
    Unsupported { reasons: Vec<UnsupportedReason> },
}

impl SupportState {
    pub fn is_supported(&self) -> bool {
        matches!(self, SupportState::Supported)
    }

    /// Every reason in one sentence; empty when supported.
    pub fn reason(&self) -> String {
        match self {
            SupportState::Supported => String::new(),
            SupportState::Unsupported { reasons } => reasons
                .iter()
                .map(|reason| reason.message.as_str())
                .collect::<Vec<_>>()
                .join("; "),
        }
    }
}

/// The support state of one method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodSupport {
    pub method: TrainingMethod,
    #[serde(flatten)]
    pub state: SupportState,
}

/// Total RAM in MiB from `/proc/meminfo` (`MemTotal: <n> kB`).
pub fn parse_meminfo(text: &str) -> Option<u64> {
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let mut parts = line["MemTotal:".len()..].split_whitespace();
    let value: u64 = parts.next()?.parse().ok()?;
    let unit = parts.next().unwrap_or("kB");
    let bytes = match unit {
        "kB" | "KB" | "kb" => value.checked_mul(1024)?,
        "B" => value,
        _ => return None,
    };
    Some(bytes / (1024 * 1024))
}

/// Total RAM in MiB from `sysctl -n hw.memsize` (bytes).
pub fn parse_memsize(text: &str) -> Option<u64> {
    let bytes: u64 = text.trim().parse().ok()?;
    Some(bytes / (1024 * 1024))
}

/// GPUs from `nvidia-smi --query-gpu=name,memory.total
/// --format=csv,noheader` (`<name>, <n> MiB` per line). Lines that do not
/// parse are skipped.
pub fn parse_nvidia_smi(text: &str) -> Vec<GpuInfo> {
    text.lines()
        .filter_map(|line| {
            let (name, memory) = line.rsplit_once(',')?;
            let name = name.trim();
            let mut parts = memory.split_whitespace();
            let value: u64 = parts.next()?.parse().ok()?;
            let memory_mb = match parts.next() {
                Some("MiB") | Some("MB") | None => value,
                Some("GiB") | Some("GB") => value.checked_mul(1024)?,
                Some(_) => return None,
            };
            if name.is_empty() || name.len() > 256 {
                return None;
            }
            Some(GpuInfo {
                name: name.to_string(),
                memory_mb,
            })
        })
        .collect()
}

/// The report from raw inputs. Pure.
pub fn build_report(inputs: HardwareInputs) -> HardwareReport {
    let mut notes = inputs.notes;
    let total_memory_mb = match inputs.os.as_str() {
        "linux" => inputs.meminfo.as_deref().and_then(parse_meminfo),
        "macos" => inputs.memsize.as_deref().and_then(parse_memsize),
        _ => None,
    };
    if total_memory_mb.is_none() {
        notes.push(format!("total memory could not be read on {}", inputs.os));
    }
    let apple_silicon = inputs.os == "macos" && inputs.arch == "aarch64";
    let nvidia_gpus = inputs
        .nvidia_smi_output
        .as_deref()
        .map(parse_nvidia_smi)
        .unwrap_or_default();
    if inputs.nvidia_smi_found && inputs.nvidia_smi_output.is_some() && nvidia_gpus.is_empty() {
        notes.push("nvidia-smi reported no GPU".into());
    }
    HardwareReport {
        os: inputs.os,
        arch: inputs.arch,
        cpu_cores: inputs.cpu_cores,
        total_memory_mb,
        apple_silicon,
        unified_memory_mb: if apple_silicon { total_memory_mb } else { None },
        nvidia_smi_found: inputs.nvidia_smi_found,
        nvidia_gpus,
        notes,
    }
}

/// The support state of `method` on `report` under `config`. Pure.
pub fn support_for(
    report: &HardwareReport,
    config: &TrainingConfig,
    method: TrainingMethod,
) -> MethodSupport {
    let required = config.limits.max_memory_mb;
    let mut reasons = Vec::new();
    if !matches!(report.os.as_str(), "linux" | "macos" | "windows") {
        reasons.push(UnsupportedReason {
            code: UnsupportedCode::UnknownOs,
            message: format!("unknown operating system {:?}", report.os),
        });
    }
    match report.total_memory_mb {
        None => reasons.push(UnsupportedReason {
            code: UnsupportedCode::MemoryUnknown,
            message: "total memory could not be read".into(),
        }),
        Some(total) if total < required => reasons.push(UnsupportedReason {
            code: UnsupportedCode::InsufficientMemory,
            message: format!(
                "insufficient memory: {total} MiB total, {required} MiB required (maxMemoryMb)"
            ),
        }),
        Some(_) => {}
    }
    let nvidia = !report.nvidia_gpus.is_empty();
    let unified = report
        .unified_memory_mb
        .is_some_and(|memory| report.apple_silicon && memory >= required);
    if !nvidia && !unified {
        reasons.push(UnsupportedReason {
            code: UnsupportedCode::NoAccelerator,
            message: format!(
                "no supported accelerator: no NVIDIA GPU and no Apple Silicon unified memory of at least {required} MiB"
            ),
        });
    }
    let state = if reasons.is_empty() {
        SupportState::Supported
    } else {
        SupportState::Unsupported { reasons }
    };
    MethodSupport { method, state }
}

/// The support state of LoRA training (the one method in P08).
pub fn support(report: &HardwareReport, config: &TrainingConfig) -> MethodSupport {
    support_for(report, config, TrainingMethod::Lora)
}

/// The support state of every method.
pub fn support_all(report: &HardwareReport, config: &TrainingConfig) -> Vec<MethodSupport> {
    TrainingMethod::ALL
        .iter()
        .map(|method| support_for(report, config, *method))
        .collect()
}

/// `name` in a directory of `PATH`, when it is a file there.
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| {
            let plain = dir.join(name);
            let exe = dir.join(format!("{name}.exe"));
            [plain, exe]
        })
        .find(|candidate| candidate.is_file())
}

/// Run `program` with `args` (no shell, stdin closed, stderr discarded)
/// and return its stdout when it exits successfully within `timeout`.
/// The process is killed on timeout.
pub fn run_probe(program: &Path, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("could not start: {}", error.kind()))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timed out after {} s", timeout.as_secs()));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("could not wait: {}", error.kind()));
            }
        }
    };
    let mut output = String::new();
    if let Some(stdout) = child.stdout.take() {
        let _ = stdout.take(PROBE_OUTPUT_LIMIT).read_to_string(&mut output);
    }
    if !status.success() {
        return Err("exited with an error".into());
    }
    Ok(output)
}

/// Discover this machine's hardware. Reads `/proc/meminfo` (Linux), runs
/// `sysctl` (macOS) and `nvidia-smi` (when on PATH), each bounded by
/// [`PROBE_TIMEOUT`]. Never fails: what cannot be read is a note.
pub fn discover() -> HardwareReport {
    let os = std::env::consts::OS.to_string();
    let mut notes = Vec::new();
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| u32::try_from(n.get()).unwrap_or(u32::MAX))
        .unwrap_or(1);
    let meminfo = if os == "linux" {
        std::fs::read_to_string("/proc/meminfo").ok()
    } else {
        None
    };
    let memsize = if os == "macos" {
        match run_probe(
            Path::new("/usr/sbin/sysctl"),
            &["-n", "hw.memsize"],
            PROBE_TIMEOUT,
        ) {
            Ok(text) => Some(text),
            Err(error) => {
                notes.push(format!("sysctl hw.memsize: {error}"));
                None
            }
        }
    } else {
        None
    };
    let nvidia_smi = find_on_path("nvidia-smi");
    let nvidia_smi_output = nvidia_smi.as_deref().and_then(|program| {
        match run_probe(
            program,
            &["--query-gpu=name,memory.total", "--format=csv,noheader"],
            PROBE_TIMEOUT,
        ) {
            Ok(text) => Some(text),
            Err(error) => {
                notes.push(format!("nvidia-smi: {error}"));
                None
            }
        }
    });
    build_report(HardwareInputs {
        os,
        arch: std::env::consts::ARCH.to_string(),
        cpu_cores,
        meminfo,
        memsize,
        nvidia_smi_found: nvidia_smi.is_some(),
        nvidia_smi_output,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux(meminfo: &str, gpus: Option<&str>) -> HardwareReport {
        build_report(HardwareInputs {
            os: "linux".into(),
            arch: "x86_64".into(),
            cpu_cores: 4,
            meminfo: Some(meminfo.into()),
            memsize: None,
            nvidia_smi_found: gpus.is_some(),
            nvidia_smi_output: gpus.map(str::to_string),
            notes: Vec::new(),
        })
    }

    fn codes(support: &MethodSupport) -> Vec<UnsupportedCode> {
        match &support.state {
            SupportState::Supported => Vec::new(),
            SupportState::Unsupported { reasons } => reasons.iter().map(|r| r.code).collect(),
        }
    }

    #[test]
    fn parses_meminfo_memsize_and_nvidia_smi() {
        assert_eq!(
            parse_meminfo("MemFree: 1 kB\nMemTotal:       16303524 kB\n"),
            Some(15921)
        );
        assert_eq!(parse_meminfo("nothing"), None);
        assert_eq!(parse_meminfo("MemTotal: lots kB"), None);
        assert_eq!(parse_memsize("51539607552\n"), Some(49152));
        assert_eq!(parse_memsize("x"), None);
        let gpus = parse_nvidia_smi("GPU A, 24576 MiB\nbad line\nGPU, B, 80 GiB\n");
        assert_eq!(
            gpus,
            vec![
                GpuInfo {
                    name: "GPU A".into(),
                    memory_mb: 24576
                },
                GpuInfo {
                    name: "GPU, B".into(),
                    memory_mb: 81920
                },
            ]
        );
    }

    #[test]
    fn this_kind_of_container_is_unsupported() {
        let config = TrainingConfig::default();
        let report = linux("MemTotal: 16303524 kB", None);
        let state = support(&report, &config);
        assert!(!state.state.is_supported());
        assert_eq!(
            codes(&state),
            vec![
                UnsupportedCode::InsufficientMemory,
                UnsupportedCode::NoAccelerator
            ]
        );
        assert!(state.state.reason().contains("insufficient memory"));
        let json = serde_json::to_value(&state).expect("json");
        assert_eq!(json["state"], "unsupported");
        assert_eq!(json["method"], "lora");
    }

    #[test]
    fn a_gpu_with_enough_ram_is_supported() {
        let config = TrainingConfig::default();
        let report = linux("MemTotal: 67108864 kB", Some("GPU A, 24576 MiB\n"));
        assert!(support(&report, &config).state.is_supported());
        // RAM alone is not enough.
        let report = linux("MemTotal: 67108864 kB", None);
        assert_eq!(
            codes(&support(&report, &config)),
            vec![UnsupportedCode::NoAccelerator]
        );
    }

    #[test]
    fn apple_silicon_needs_enough_unified_memory() {
        let config = TrainingConfig::default();
        let mac = |memsize: &str| {
            build_report(HardwareInputs {
                os: "macos".into(),
                arch: "aarch64".into(),
                cpu_cores: 12,
                memsize: Some(memsize.into()),
                ..HardwareInputs::default()
            })
        };
        let big = mac("51539607552");
        assert!(big.apple_silicon);
        assert_eq!(big.unified_memory_mb, Some(49152));
        assert!(support(&big, &config).state.is_supported());
        let small = mac("17179869184");
        assert_eq!(
            codes(&support(&small, &config)),
            vec![
                UnsupportedCode::InsufficientMemory,
                UnsupportedCode::NoAccelerator
            ]
        );
    }

    #[test]
    fn unknown_os_and_memory_are_explicit() {
        let config = TrainingConfig::default();
        let report = build_report(HardwareInputs {
            os: "plan9".into(),
            arch: "x".into(),
            cpu_cores: 1,
            ..HardwareInputs::default()
        });
        assert_eq!(report.total_memory_mb, None);
        assert_eq!(
            codes(&support(&report, &config)),
            vec![
                UnsupportedCode::UnknownOs,
                UnsupportedCode::MemoryUnknown,
                UnsupportedCode::NoAccelerator
            ]
        );
        assert_eq!(
            support_all(&report, &config).len(),
            TrainingMethod::ALL.len()
        );
    }

    #[test]
    fn discovery_never_fails() {
        let report = discover();
        assert!(report.cpu_cores >= 1);
        assert_eq!(report.os, std::env::consts::OS);
    }

    #[test]
    fn the_cached_report_is_reused() {
        let first = discover_cached();
        let second = discover_cached();
        assert_eq!(first, second);
        assert_eq!(first.os, std::env::consts::OS);
    }
}
