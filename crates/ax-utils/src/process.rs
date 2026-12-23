//! Process liveness checks and port listener lookup (no heavy deps).
//!
//! There is deliberately no "kill whatever listens on this port" helper:
//! a caller must check that a listener is ax before it stops it (see
//! `stop_previous_ax_web` in ax-web).

/// Windows process creation flags for a server that keeps running in the
/// background after the program that started it stops:
/// `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP`.
///
/// `CREATE_NO_WINDOW` gives the server a console without a window, and the
/// console programs it starts (`git`, a language server, `ax watchdog-child`)
/// share that console. Do not use `DETACHED_PROCESS` (`0x0000_0008`) for such a
/// server: it leaves the server without any console, and Windows then opens a
/// new visible console window for every console program the server starts, so
/// windows flash on the screen for as long as it runs. The two cannot be
/// combined either: next to `DETACHED_PROCESS`, `CREATE_NO_WINDOW` is ignored.
///
/// The console is the server's own, so closing the starter's terminal does not
/// stop the server, and `CREATE_NEW_PROCESS_GROUP` keeps Ctrl+C there away
/// from it.
pub const WINDOWS_BACKGROUND_FLAGS: u32 = 0x0800_0000 | 0x0000_0200;

/// PIDs with a TCP listener on `port`.
pub fn pids_listening_on_port(port: u16) -> Result<Vec<u32>, String> {
    #[cfg(windows)]
    {
        return pids_listening_on_port_windows(port);
    }
    #[cfg(unix)]
    {
        pids_listening_on_port_unix(port)
    }
}

#[cfg(any(windows, test))]
fn local_endpoint_has_port(endpoint: &str, port: u16) -> bool {
    endpoint
        .rsplit_once(':')
        .and_then(|(_, p)| p.parse::<u16>().ok())
        == Some(port)
}

#[cfg(windows)]
fn pids_listening_on_port_windows(port: u16) -> Result<Vec<u32>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("netstat")
        .args(["-ano"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("netstat failed: {e}"))?;
    parse_netstat_pids(&String::from_utf8_lossy(&out.stdout), port)
}

#[cfg(unix)]
fn pids_listening_on_port_unix(port: u16) -> Result<Vec<u32>, String> {
    if let Ok(out) = std::process::Command::new("lsof")
        .args(["-ti", &format!("tcp:{port}"), "-sTCP:LISTEN"])
        .output()
    {
        if out.status.success() {
            let pids = parse_pid_lines(&String::from_utf8_lossy(&out.stdout));
            if !pids.is_empty() {
                return Ok(pids);
            }
        }
    }

    if let Ok(out) = std::process::Command::new("ss")
        .args(["-ltnp", &format!("sport = :{port}")])
        .output()
    {
        if out.status.success() {
            let pids = parse_ss_pids(&String::from_utf8_lossy(&out.stdout));
            if !pids.is_empty() {
                return Ok(pids);
            }
        }
    }

    Ok(Vec::new())
}

#[cfg(any(windows, test))]
fn parse_netstat_pids(text: &str, port: u16) -> Result<Vec<u32>, String> {
    let mut pids = Vec::new();
    for line in text.lines() {
        let upper = line.to_ascii_uppercase();
        if !upper.contains("LISTEN") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(proto) = parts.next() else {
            continue;
        };
        if proto != "TCP" && proto != "TCPv6" {
            continue;
        }
        let Some(local) = parts.next() else {
            continue;
        };
        if !local_endpoint_has_port(local, port) {
            continue;
        }
        let Some(pid_str) = line.split_whitespace().last() else {
            continue;
        };
        if let Ok(pid) = pid_str.parse::<u32>() {
            if pid > 0 {
                pids.push(pid);
            }
        }
    }
    pids.sort_unstable();
    pids.dedup();
    Ok(pids)
}

#[cfg(unix)]
fn parse_pid_lines(text: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    for line in text.lines() {
        if let Ok(pid) = line.trim().parse::<u32>() {
            if pid > 0 {
                pids.push(pid);
            }
        }
    }
    pids.sort_unstable();
    pids.dedup();
    pids
}

#[cfg(unix)]
fn parse_ss_pids(text: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    for line in text.lines() {
        if let Some(start) = line.find("pid=") {
            let rest = &line[start + 4..];
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            if let Ok(pid) = rest[..end].parse::<u32>() {
                if pid > 0 {
                    pids.push(pid);
                }
            }
        }
    }
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// Whether `pid` is a running process.
pub fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        match out {
            Ok(o) => {
                let s = String::from_utf8_lossy(&o.stdout);
                s.contains(&pid.to_string()) && !s.to_ascii_lowercase().contains("no tasks")
            }
            Err(_) => false,
        }
    }

    #[cfg(unix)]
    {
        // Signal 0 checks existence without spawning `kill`, which minimal
        // images (distroless) do not ship. EPERM means it exists but belongs
        // to another user.
        let Ok(pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        // SAFETY: kill(2) with signal 0 sends nothing; it only checks the PID.
        if unsafe { libc::kill(pid, 0) } == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

/// When `pid` started, in milliseconds since the Unix epoch. `None` when the
/// process does not exist or the platform does not say. Linux reports whole
/// seconds of boot time, so the value can be up to one second early.
///
/// A registry that stores a pid with the time it saw the process uses this to
/// tell a reused pid from the process it recorded: a process that started
/// after the row was written is not the one the row names.
pub fn process_start_time_ms(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    process_start_time_ms_os(pid)
}

#[cfg(target_os = "macos")]
fn process_start_time_ms_os(pid: u32) -> Option<u64> {
    let pid = libc::c_int::try_from(pid).ok()?;
    // SAFETY: proc_bsdinfo is plain old data; zeroed is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is a proc_bsdinfo of exactly `size` bytes.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if written != size {
        return None;
    }
    Some(info.pbi_start_tvsec * 1000 + info.pbi_start_tvusec / 1000)
}

#[cfg(target_os = "linux")]
fn process_start_time_ms_os(pid: u32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let boot = std::fs::read_to_string("/proc/stat").ok()?;
    // SAFETY: sysconf has no preconditions.
    let ticks_per_sec = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    linux_start_time_ms(&stat, &boot, u64::try_from(ticks_per_sec).ok()?)
}

/// Start time from `/proc/<pid>/stat` (field 22, clock ticks after boot) and
/// the `btime` line of `/proc/stat` (boot time, seconds since the epoch).
#[cfg(any(target_os = "linux", test))]
fn linux_start_time_ms(stat: &str, proc_stat: &str, ticks_per_sec: u64) -> Option<u64> {
    if ticks_per_sec == 0 {
        return None;
    }
    // The command name (field 2) may hold spaces and parentheses; the fields
    // after the last ')' start at field 3.
    let after_comm = &stat[stat.rfind(')')? + 1..];
    let start_ticks: u64 = after_comm.split_whitespace().nth(19)?.parse().ok()?;
    let boot_secs: u64 = proc_stat
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    Some(boot_secs * 1000 + start_ticks * 1000 / ticks_per_sec)
}

#[cfg(windows)]
fn process_start_time_ms_os(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: OpenProcess returns null on failure; the handle is closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: the handle is valid and every out pointer is a FILETIME.
    let ok = unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) };
    // SAFETY: the handle came from OpenProcess and is closed once.
    unsafe { CloseHandle(handle) };
    if ok == 0 {
        return None;
    }
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    // FILETIME counts 100 ns since 1601-01-01; the Unix epoch is 11644473600 s later.
    (ticks / 10_000).checked_sub(11_644_473_600_000)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn process_start_time_ms_os(_pid: u32) -> Option<u64> {
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHolder {
    pub pid: u32,
    pub command: String,
}

pub fn parse_lsof_holders(text: &str) -> Vec<FileHolder> {
    let mut holders = Vec::new();
    let mut pid: Option<u32> = None;
    let mut command = String::new();
    let mut have_command = false;
    for line in text.lines() {
        let mut chars = line.chars();
        let Some(kind) = chars.next() else {
            continue;
        };
        let rest: String = chars.collect();
        match kind {
            'p' => {
                push_holder(&mut holders, pid.take(), &command, have_command);
                command.clear();
                have_command = false;
                pid = rest.trim().parse().ok();
            }
            'c' if pid.is_some() && !have_command => {
                command = rest;
                have_command = true;
            }
            _ => {}
        }
    }
    push_holder(&mut holders, pid.take(), &command, have_command);
    holders
}

fn push_holder(holders: &mut Vec<FileHolder>, pid: Option<u32>, command: &str, have_command: bool) {
    let Some(pid) = pid else {
        return;
    };
    if pid == 0 || holders.iter().any(|holder| holder.pid == pid) {
        return;
    }
    holders.push(FileHolder {
        pid,
        command: if have_command {
            command.to_string()
        } else {
            String::new()
        },
    });
}

pub fn file_holders(path: &std::path::Path) -> Vec<FileHolder> {
    let Ok(output) = std::process::Command::new("lsof")
        .args(["-F", "pc", "--"])
        .arg(path)
        .output()
    else {
        return Vec::new();
    };
    parse_lsof_holders(&String::from_utf8_lossy(&output.stdout))
}

pub fn with_holders(detail: &str, holders: &[FileHolder]) -> String {
    if holders.is_empty() || detail.contains("holders:") {
        return detail.to_string();
    }
    let listed = holders
        .iter()
        .map(|holder| {
            if holder.command.is_empty() {
                holder.pid.to_string()
            } else {
                format!("{} {}", holder.pid, holder.command)
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{detail}; holders: {listed}")
}

/// The environment of process `pid` as `KEY=value` entries, read with
/// `sysctl(KERN_PROCARGS2)`. macOS only (its `ps -E` no longer prints the
/// environment). `None` when it cannot be read: the process is gone or a
/// zombie, or belongs to another user. macOS returns no environment for its
/// own platform binaries (`/bin/sh`, `/bin/sleep`, ...) when another process
/// asks: those come back as an empty list.
#[cfg(target_os = "macos")]
pub fn process_environment(pid: u32) -> Option<Vec<Vec<u8>>> {
    let pid = libc::c_int::try_from(pid).ok()?;
    let mut argmax: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    // SAFETY: `mib` names two levels and `argmax`/`size` describe a writable
    // c_int; nothing is written to the kernel.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&mut argmax as *mut libc::c_int).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || argmax <= 0 {
        return None;
    }
    let mut buf = vec![0u8; usize::try_from(argmax).ok()?];
    let mut size = buf.len();
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    // SAFETY: `buf` is `size` writable bytes; the kernel writes at most that
    // many and sets `size` to the count written.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(size);
    parse_procargs2_environment(&buf)
}

/// The environment entries of a `KERN_PROCARGS2` buffer: `argc` (native
/// i32), the executable path, NUL padding, `argc` arguments, then the
/// environment, each NUL-terminated, ending at an empty string or the buffer
/// end.
#[cfg(any(target_os = "macos", test))]
fn parse_procargs2_environment(buf: &[u8]) -> Option<Vec<Vec<u8>>> {
    let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?);
    let argc = usize::try_from(argc).ok()?;
    let rest = &buf[4..];
    // The executable path, then the padding after it.
    let path_end = rest.iter().position(|b| *b == 0)?;
    let mut at = path_end;
    while rest.get(at) == Some(&0) {
        at += 1;
    }
    let mut fields = rest[at..].split(|b| *b == 0);
    for _ in 0..argc {
        fields.next()?;
    }
    Some(
        fields
            .take_while(|field| !field.is_empty())
            .map(<[u8]>::to_vec)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn procargs2(argv: &[&str], env: &[&str]) -> Vec<u8> {
        let mut buf = i32::try_from(argv.len()).unwrap().to_ne_bytes().to_vec();
        buf.extend_from_slice(b"/bin/sh\0\0\0\0");
        for field in argv.iter().chain(env) {
            buf.extend_from_slice(field.as_bytes());
            buf.push(0);
        }
        buf.extend_from_slice(b"\0\0ptr_munge=junk\0");
        buf
    }

    #[test]
    fn procargs2_environment_skips_path_padding_and_arguments() {
        let buf = procargs2(
            &["sh", "-c", "AX_RUN_ID=fake"],
            &["HOME=/h", "AX_RUN_ID=r1"],
        );
        assert_eq!(
            parse_procargs2_environment(&buf).unwrap(),
            vec![b"HOME=/h".to_vec(), b"AX_RUN_ID=r1".to_vec()],
            "an argument that looks like an entry is not part of the environment"
        );
    }

    #[test]
    fn procargs2_environment_rejects_a_short_buffer() {
        assert_eq!(parse_procargs2_environment(&[1, 0]), None);
        let buf = procargs2(&["sh", "-c"], &[]);
        assert_eq!(
            parse_procargs2_environment(&buf[..14]),
            None,
            "arguments cut off"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn process_environment_reads_a_process_of_this_user() {
        // This test binary is not a platform binary, so its environment is
        // readable; PATH was set before it started and is left unchanged.
        let path = std::env::var("PATH").unwrap();
        let env = process_environment(std::process::id()).expect("own environment is readable");
        assert!(env
            .iter()
            .any(|entry| *entry == format!("PATH={path}").into_bytes()));
        assert_eq!(process_environment(999_999_999), None);
    }

    #[test]
    fn current_process_is_alive() {
        assert!(is_pid_alive(std::process::id()));
    }

    #[test]
    fn dead_pid_is_not_alive() {
        assert!(!is_pid_alive(999_999_999));
    }

    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    #[test]
    fn own_start_time_is_in_the_past_and_recent() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let start = super::process_start_time_ms(std::process::id()).expect("own start time");
        assert!(start <= now + 1000, "start {start} is after now {now}");
        assert!(
            now - start < 24 * 3600 * 1000,
            "test process started a day ago"
        );
        assert_eq!(super::process_start_time_ms(999_999_999), None);
        assert_eq!(super::process_start_time_ms(0), None);
    }

    #[test]
    fn linux_stat_start_time_skips_a_command_with_spaces_and_parens() {
        // Field 22 (starttime) is 500 ticks; the name holds ") (".
        let stat = "123 (a) (b c) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 500 99 100";
        let proc_stat = "cpu  1 2 3\nbtime 1700000000\nprocesses 5\n";
        assert_eq!(
            super::linux_start_time_ms(stat, proc_stat, 100),
            Some(1_700_000_000_000 + 5_000)
        );
        assert_eq!(super::linux_start_time_ms(stat, "cpu 1\n", 100), None);
        assert_eq!(super::linux_start_time_ms(stat, proc_stat, 0), None);
    }

    #[test]
    fn local_endpoint_has_port_matches_exact_port() {
        assert!(super::local_endpoint_has_port("127.0.0.1:7070", 7070));
        assert!(super::local_endpoint_has_port("[::1]:7070", 7070));
        assert!(!super::local_endpoint_has_port("127.0.0.1:7071", 7070));
        assert!(!super::local_endpoint_has_port("127.0.0.1:17070", 7070));
    }

    #[test]
    fn parse_netstat_pids_finds_listener() {
        let sample = "\
  TCP    127.0.0.1:7070         0.0.0.0:0              LISTENING       4242
  TCP    127.0.0.1:7680         0.0.0.0:0              LISTENING       9999
";
        let pids = super::parse_netstat_pids(sample, 7070).unwrap();
        assert_eq!(pids, vec![4242]);
    }

    #[cfg(unix)]
    #[test]
    fn parse_ss_pids_extracts_pid() {
        let sample = "LISTEN 0 128 127.0.0.1:7070 0.0.0.0:* users:((\"ax\",pid=1234,fd=3))";
        assert_eq!(super::parse_ss_pids(sample), vec![1234]);
    }

    #[test]
    fn lsof_fields_list_each_holder_once() {
        let holders =
            parse_lsof_holders("p7\ncax-mcp\np0\ncignored\ncorphan\np9\ncax\np7\ncagain\n");
        assert_eq!(
            holders,
            vec![
                FileHolder {
                    pid: 7,
                    command: "ax-mcp".to_string(),
                },
                FileHolder {
                    pid: 9,
                    command: "ax".to_string(),
                },
            ]
        );
    }

    #[test]
    fn holders_are_appended_to_a_lock_message() {
        let detail = with_holders(
            "database is locked",
            &[
                FileHolder {
                    pid: 7,
                    command: "ax-mcp".to_string(),
                },
                FileHolder {
                    pid: 9,
                    command: String::new(),
                },
            ],
        );
        assert_eq!(detail, "database is locked; holders: 7 ax-mcp, 9");
    }

    #[test]
    fn an_empty_holder_list_leaves_the_lock_message() {
        assert_eq!(
            with_holders("database is locked", &[]),
            "database is locked"
        );
    }
}

#[cfg(test)]
mod background_flag_tests {
    use super::WINDOWS_BACKGROUND_FLAGS;

    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    #[test]
    fn a_background_server_gets_a_hidden_console_and_is_never_detached() {
        assert_eq!(
            WINDOWS_BACKGROUND_FLAGS,
            CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
        );
        assert_eq!(
            WINDOWS_BACKGROUND_FLAGS & DETACHED_PROCESS,
            0,
            "a detached server makes every console program it starts open a window"
        );
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::WINDOWS_BACKGROUND_FLAGS;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::System::Console::{GetConsoleCP, GetConsoleWindow};

    #[link(name = "user32")]
    extern "system" {
        fn IsWindowVisible(window: *mut core::ffi::c_void) -> i32;
    }

    const STAND_IN: &str = "process::windows_tests::background_stand_in";
    /// Where the stand-in writes what it sees.
    const REPORT: &str = "AX_BACKGROUND_STAND_IN";
    /// Where the console program started by the stand-in writes what it sees.
    const CHILD_REPORT: &str = "AX_BACKGROUND_STAND_IN_CHILD";

    fn stand_in() -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([STAND_IN, "--exact"])
            .env_remove(CHILD_REPORT)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// Not a test on its own: stands in for a background server, and for a
    /// console program that server starts (as it starts `git`).
    #[test]
    fn background_stand_in() {
        let Some(report) = std::env::var_os(REPORT) else {
            return;
        };
        // SAFETY: these calls only read the console state of this process.
        let console = unsafe { GetConsoleCP() } != 0;
        let window = unsafe { GetConsoleWindow() };
        let visible = !window.is_null() && unsafe { IsWindowVisible(window) } != 0;
        std::fs::write(report, format!("console={console} visible={visible}")).unwrap();
        if let Some(child_report) = std::env::var_os(CHILD_REPORT) {
            // No creation flags, as almost every program ax starts.
            let status = stand_in().env(REPORT, child_report).status().unwrap();
            assert!(status.success());
        }
    }

    fn run(flags: u32, report: &Path, child_report: &Path) {
        let status = stand_in()
            .env(REPORT, report)
            .env(CHILD_REPORT, child_report)
            .creation_flags(flags)
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn a_background_server_and_what_it_starts_share_a_console_without_a_window() {
        let dir = tempfile::tempdir().unwrap();
        let (server, child) = (dir.path().join("server"), dir.path().join("child"));
        run(WINDOWS_BACKGROUND_FLAGS, &server, &child);
        assert_eq!(
            std::fs::read_to_string(&server).unwrap(),
            "console=true visible=false"
        );
        // The program the server started uses the server's console: no new window.
        assert_eq!(
            std::fs::read_to_string(&child).unwrap(),
            "console=true visible=false"
        );
    }

    #[test]
    fn a_detached_server_has_no_console_to_share() {
        // Why DETACHED_PROCESS is not used: without a console to inherit, each
        // console program the server starts is given a new one by Windows.
        let dir = tempfile::tempdir().unwrap();
        let (server, child) = (dir.path().join("server"), dir.path().join("child"));
        run(0x0000_0008 | 0x0000_0200, &server, &child);
        assert_eq!(
            std::fs::read_to_string(&server).unwrap(),
            "console=false visible=false"
        );
        assert!(
            std::fs::read_to_string(&child)
                .unwrap()
                .starts_with("console=true"),
            "the started program has a console of its own"
        );
    }
}
