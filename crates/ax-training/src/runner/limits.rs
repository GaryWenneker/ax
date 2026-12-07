//! Resource limits enforced from outside the trainer (plan decision 6,
//! P08.F).
//!
//! The runner samples on an interval and kills the trainer's process group
//! when a limit is reached:
//!
//! | Limit | Measured | Failure |
//! |---|---|---|
//! | `maxWallSeconds` | time since the trainer started | `wall_time` |
//! | `maxMemoryMb` | proportional set size (PSS) of every process in the trainer's process group, resident memory where PSS cannot be read | `memory_limit` |
//! | `maxOutputBytes` | apparent size of the job directory (output, checkpoints, temporary files, trainer log) | `output_quota` |
//!
//! **Where memory is enforced.** Memory is read from `/proc` on Linux only
//! ([`group_usage`]): the PSS of each process from
//! `/proc/<pid>/smaps_rollup` (shared and copy-on-write pages count once
//! in total, so forked data-loader workers are not counted once each,
//! P08-R06-F04), falling back to its resident set size when that file
//! cannot be read. On other operating systems the memory limit is
//! **advisory**: it is passed to the trainer in the request and gates
//! hardware support, but not measured. CPU seconds for the local cost come
//! from the same `/proc` samples (Linux), a last sample when supervision
//! ends, and the CPU time of the reaped trainer
//! ([`children_cpu_seconds`], unix).
//!
//! **Best effort.** Limits are polled (every 2 s by default), over the
//! trainer's process group: a breach between two polls, or a helper that
//! leaves the group with `setsid`, is not seen until the next poll or at
//! all (recovery still kills marked helpers on Linux).
//!
//! [`check_limits`] is the pure decision, tested with injected
//! measurements.

use std::path::Path;
use std::time::Duration;

use crate::config::TrainingLimits;
use crate::jobs::model::FailureReason;

const MIB: u64 = 1024 * 1024;

/// One sample of a running job.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Measurements {
    /// Time since the trainer started.
    pub elapsed: Duration,
    /// Size of the job directory, when it could be read.
    pub output_bytes: Option<u64>,
    /// Memory of the process group (PSS, else RSS), where the OS exposes
    /// it.
    pub rss_bytes: Option<u64>,
}

/// A limit that was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitBreach {
    WallTime { max_seconds: u64 },
    Memory { used_mb: u64, max_mb: u64 },
    OutputQuota { used_bytes: u64, max_bytes: u64 },
}

impl LimitBreach {
    /// The failure reason the job records.
    pub fn reason(self) -> FailureReason {
        match self {
            LimitBreach::WallTime { .. } => FailureReason::WallTime,
            LimitBreach::Memory { .. } => FailureReason::MemoryLimit,
            LimitBreach::OutputQuota { .. } => FailureReason::OutputQuota,
        }
    }

    /// The error text the job records (numbers only).
    pub fn message(self) -> String {
        match self {
            LimitBreach::WallTime { max_seconds } => {
                format!("the job ran longer than maxWallSeconds ({max_seconds} s) and was stopped")
            }
            LimitBreach::Memory { used_mb, max_mb } => format!(
                "the trainer used {used_mb} MiB of resident memory, more than maxMemoryMb ({max_mb} MiB), and was stopped"
            ),
            LimitBreach::OutputQuota {
                used_bytes,
                max_bytes,
            } => format!(
                "the job directory grew to {used_bytes} bytes, more than maxOutputBytes ({max_bytes} bytes), and the trainer was stopped"
            ),
        }
    }
}

/// The first limit `measurements` break, in the order wall time, memory,
/// output. Pure.
pub fn check_limits(limits: &TrainingLimits, measurements: &Measurements) -> Option<LimitBreach> {
    if measurements.elapsed >= Duration::from_secs(limits.max_wall_seconds) {
        return Some(LimitBreach::WallTime {
            max_seconds: limits.max_wall_seconds,
        });
    }
    let max_memory = limits.max_memory_mb.saturating_mul(MIB);
    if let Some(rss) = measurements.rss_bytes {
        if rss > max_memory {
            return Some(LimitBreach::Memory {
                used_mb: rss / MIB,
                max_mb: limits.max_memory_mb,
            });
        }
    }
    if let Some(used) = measurements.output_bytes {
        if used > limits.max_output_bytes {
            return Some(LimitBreach::OutputQuota {
                used_bytes: used,
                max_bytes: limits.max_output_bytes,
            });
        }
    }
    None
}

/// The apparent size of every regular file under `dir`, without following
/// symbolic links. Entries that cannot be read count as 0 (best effort).
pub fn dir_size(dir: &Path) -> u64 {
    let mut total: u64 = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let kind = meta.file_type();
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// The fields of `/proc/<pid>/stat` the runner reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcStat {
    pub pid: u32,
    /// The state letter (`R`, `S`, `Z`, ...).
    pub state: char,
    pub ppid: u32,
    pub pgrp: u32,
    /// User and system time of the process, in clock ticks.
    pub utime: u64,
    pub stime: u64,
    /// User and system time of its waited-for children, in clock ticks.
    pub cutime: u64,
    pub cstime: u64,
    /// Resident set size in pages.
    pub rss_pages: u64,
}

/// Parse one `/proc/<pid>/stat` line. The command name (field 2) may hold
/// spaces and parentheses, so fields are counted from the last `)`. Pure.
pub fn parse_proc_stat(text: &str) -> Option<ProcStat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    if close < open {
        return None;
    }
    let pid: u32 = text[..open].trim().parse().ok()?;
    let fields: Vec<&str> = text[close + 1..].split_whitespace().collect();
    // fields[0] is field 3 (state); field n is fields[n - 3].
    let field = |n: usize| fields.get(n - 3).copied();
    let unsigned = |n: usize| -> Option<u64> {
        let value: i64 = field(n)?.parse().ok()?;
        Some(u64::try_from(value).unwrap_or(0))
    };
    let state = field(3)?.chars().next()?;
    Some(ProcStat {
        pid,
        state,
        ppid: field(4)?.parse().ok()?,
        pgrp: field(5)?.parse().ok()?,
        utime: unsigned(14)?,
        stime: unsigned(15)?,
        cutime: unsigned(16)?,
        cstime: unsigned(17)?,
        rss_pages: unsigned(24)?,
    })
}

/// Memory and CPU time of one process group.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GroupUsage {
    pub processes: u32,
    /// Resident set size, summed.
    pub rss_bytes: u64,
    /// The measure the memory limit uses: the PSS of every process where
    /// it can be read, its RSS otherwise. [`sum_group`] sets it to the RSS.
    pub memory_bytes: u64,
    /// utime + stime + cutime + cstime of every process in the group.
    pub cpu_ticks: u64,
}

/// The `Pss:` line of `/proc/<pid>/smaps_rollup`, in bytes. Pure.
pub fn parse_pss_bytes(smaps_rollup: &str) -> Option<u64> {
    smaps_rollup.lines().find_map(|line| {
        let rest = line.strip_prefix("Pss:")?;
        let mut parts = rest.split_whitespace();
        let value: u64 = parts.next()?.parse().ok()?;
        match parts.next() {
            Some("kB") | None => Some(value.saturating_mul(1024)),
            Some(_) => None,
        }
    })
}

/// The PSS of `pid` in bytes. Linux only.
#[cfg(target_os = "linux")]
pub fn pss_bytes(pid: u32) -> Option<u64> {
    parse_pss_bytes(&std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()?)
}

/// The user and system CPU seconds of every child of this process that
/// was waited for (`getrusage(RUSAGE_CHILDREN)`). `None` where it cannot
/// be read. The runner takes the difference over a run; it also counts
/// other children ax reaped meanwhile, so it is an upper bound.
#[cfg(unix)]
pub fn children_cpu_seconds() -> Option<f64> {
    // SAFETY: getrusage writes one rusage struct we own.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: a valid pointer to a zeroed rusage.
    if unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, &mut usage) } != 0 {
        return None;
    }
    let seconds = |time: libc::timeval| time.tv_sec as f64 + time.tv_usec as f64 / 1_000_000.0;
    Some(seconds(usage.ru_utime) + seconds(usage.ru_stime))
}

/// Not available on this operating system.
#[cfg(not(unix))]
pub fn children_cpu_seconds() -> Option<f64> {
    None
}

/// Sum `stats` of the processes in group `pgid`. Pure.
pub fn sum_group(stats: &[ProcStat], pgid: u32, page_size: u64) -> GroupUsage {
    let mut usage = GroupUsage::default();
    for stat in stats.iter().filter(|stat| stat.pgrp == pgid) {
        usage.processes = usage.processes.saturating_add(1);
        usage.rss_bytes = usage
            .rss_bytes
            .saturating_add(stat.rss_pages.saturating_mul(page_size));
        usage.memory_bytes = usage.rss_bytes;
        usage.cpu_ticks = usage.cpu_ticks.saturating_add(
            stat.utime
                .saturating_add(stat.stime)
                .saturating_add(stat.cutime)
                .saturating_add(stat.cstime),
        );
    }
    usage
}

/// The usage of process group `pgid`, from every `/proc/<pid>/stat`.
/// Linux only.
#[cfg(target_os = "linux")]
pub fn group_usage(pgid: u32) -> Option<GroupUsage> {
    let entries = std::fs::read_dir("/proc").ok()?;
    let mut stats = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|name| name.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            continue;
        };
        if let Some(stat) = parse_proc_stat(&text) {
            if stat.pgrp == pgid {
                stats.push(stat);
            }
        }
    }
    let page = page_size();
    let mut usage = sum_group(&stats, pgid, page);
    usage.memory_bytes = stats
        .iter()
        .map(|stat| pss_bytes(stat.pid).unwrap_or_else(|| stat.rss_pages.saturating_mul(page)))
        .fold(0u64, u64::saturating_add);
    Some(usage)
}

/// Not measured on this operating system (the memory limit is advisory).
#[cfg(not(target_os = "linux"))]
pub fn group_usage(_pgid: u32) -> Option<GroupUsage> {
    None
}

/// One process's `/proc/<pid>/stat`. Linux only.
#[cfg(target_os = "linux")]
pub fn proc_stat(pid: u32) -> Option<ProcStat> {
    parse_proc_stat(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// Not available on this operating system.
#[cfg(not(target_os = "linux"))]
pub fn proc_stat(_pid: u32) -> Option<ProcStat> {
    None
}

/// The page size in bytes (4096 when it cannot be read).
#[cfg(target_os = "linux")]
pub fn page_size() -> u64 {
    // SAFETY: sysconf only reads a system value.
    let value = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    u64::try_from(value)
        .ok()
        .filter(|value| *value > 0)
        .unwrap_or(4096)
}

/// Clock ticks per second (100 when it cannot be read).
#[cfg(target_os = "linux")]
pub fn clock_ticks_per_second() -> u64 {
    // SAFETY: sysconf only reads a system value.
    let value = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    u64::try_from(value)
        .ok()
        .filter(|value| *value > 0)
        .unwrap_or(100)
}

/// Clock ticks per second (CPU time is not sampled here).
#[cfg(not(target_os = "linux"))]
pub fn clock_ticks_per_second() -> u64 {
    100
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> TrainingLimits {
        TrainingLimits {
            max_memory_mb: 1024,
            max_parallel_jobs: 1,
            max_wall_seconds: 60,
            max_output_bytes: 10 * MIB,
            cancel_grace_seconds: 5,
        }
    }

    #[test]
    fn limit_decisions() {
        let limits = limits();
        let ok = Measurements {
            elapsed: Duration::from_secs(59),
            output_bytes: Some(10 * MIB),
            rss_bytes: Some(1024 * MIB),
        };
        assert_eq!(check_limits(&limits, &ok), None);
        assert_eq!(check_limits(&limits, &Measurements::default()), None);

        let wall = Measurements {
            elapsed: Duration::from_secs(60),
            ..ok
        };
        let breach = check_limits(&limits, &wall).expect("wall");
        assert_eq!(breach.reason(), FailureReason::WallTime);

        let memory = Measurements {
            rss_bytes: Some(1024 * MIB + 1),
            ..ok
        };
        let breach = check_limits(&limits, &memory).expect("memory");
        assert_eq!(breach.reason(), FailureReason::MemoryLimit);
        assert!(breach.message().contains("1024 MiB"));

        let output = Measurements {
            output_bytes: Some(10 * MIB + 1),
            ..ok
        };
        let breach = check_limits(&limits, &output).expect("output");
        assert_eq!(breach.reason(), FailureReason::OutputQuota);

        // Wall time wins over the others; memory over output.
        let all = Measurements {
            elapsed: Duration::from_secs(61),
            output_bytes: Some(u64::MAX),
            rss_bytes: Some(u64::MAX),
        };
        assert_eq!(
            check_limits(&limits, &all).map(LimitBreach::reason),
            Some(FailureReason::WallTime)
        );
        let both = Measurements {
            elapsed: Duration::ZERO,
            ..all
        };
        assert_eq!(
            check_limits(&limits, &both).map(LimitBreach::reason),
            Some(FailureReason::MemoryLimit)
        );
    }

    #[test]
    fn proc_stat_lines_parse() {
        let line = "4242 (python3 (trainer) x) S 4000 4242 4242 0 -1 4194304 100 0 0 0 250 50 7 3 20 10 4 0 12345 1000000 2560 18446744073709551615 0 0 0 0 0 0 0 0 0 0 0 0 17 1 0 0 0 0 0\n";
        let stat = parse_proc_stat(line).expect("parses");
        assert_eq!(stat.pid, 4242);
        assert_eq!(stat.state, 'S');
        assert_eq!(stat.ppid, 4000);
        assert_eq!(stat.pgrp, 4242);
        assert_eq!(
            (stat.utime, stat.stime, stat.cutime, stat.cstime),
            (250, 50, 7, 3)
        );
        assert_eq!(stat.rss_pages, 2560);
        assert!(parse_proc_stat("garbage").is_none());
        assert!(parse_proc_stat("1 (x) S 1").is_none());

        let other = ProcStat { pgrp: 1, ..stat };
        let usage = sum_group(&[stat, stat, other], 4242, 4096);
        assert_eq!(usage.processes, 2);
        assert_eq!(usage.rss_bytes, 2 * 2560 * 4096);
        assert_eq!(usage.memory_bytes, usage.rss_bytes);
        assert_eq!(usage.cpu_ticks, 2 * 310);
    }

    #[test]
    fn pss_lines_parse() {
        let rollup = "55d0c0000000-7ffd00000000 ---p 00000000 00:00 0   [rollup]\nRss:              204800 kB\nPss:              51200 kB\nPss_Anon:          1024 kB\n";
        assert_eq!(parse_pss_bytes(rollup), Some(51200 * 1024));
        assert_eq!(parse_pss_bytes("Rss: 1 kB\n"), None);
        assert_eq!(parse_pss_bytes("Pss: x kB\n"), None);
    }

    #[test]
    fn dir_size_counts_files_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("a/b")).expect("dirs");
        std::fs::write(dir.path().join("a/one"), vec![0u8; 100]).expect("one");
        std::fs::write(dir.path().join("a/b/two"), vec![0u8; 50]).expect("two");
        #[cfg(unix)]
        std::os::unix::fs::symlink("/", dir.path().join("root-link")).expect("symlink");
        assert_eq!(dir_size(dir.path()), 150);
        assert_eq!(dir_size(&dir.path().join("missing")), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_process_group_is_measured() {
        let own = proc_stat(std::process::id()).expect("own stat");
        let usage = group_usage(own.pgrp).expect("usage");
        assert!(usage.processes >= 1);
        assert!(usage.rss_bytes > 0);
        assert!(usage.memory_bytes > 0);
    }

    #[cfg(unix)]
    #[test]
    fn children_cpu_time_is_readable() {
        assert!(children_cpu_seconds().is_some_and(|seconds| seconds >= 0.0));
    }
}
