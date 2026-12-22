//! The ax processes an update must stop first and start again after.
//!
//! Only processes of this user whose program file is one of the binaries the
//! update replaces are listed. Each is recorded (program, arguments, folder)
//! before it is stopped, so exactly those are started again afterwards.
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What the update does with a running process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A long-running server (`ax mcp remote serve`, `ax server run`,
    /// `ax watch`, `ax daemon`, another AX Admin): stopped, then started
    /// again with the same command line.
    Server,
    /// An MCP server an editor or agent started over stdio (`ax mcp`): stopped;
    /// it cannot be started from here. The editor starts the new one when it
    /// is reloaded.
    Stdio,
    /// A short-lived call (a hook, a turn, a CLI command): waited for.
    ShortLived,
    /// A helper bound to another ax process (`ax watchdog-child`): it ends
    /// with that process; stopped when it is still there, never started again.
    Helper,
    /// This AX Admin: started again last.
    ThisAdmin,
}

/// One running process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub pid: u32,
    pub program: PathBuf,
    /// The arguments after the program.
    pub args: Vec<String>,
    /// The folder it runs in, when known.
    #[serde(skip)]
    pub cwd: Option<PathBuf>,
    pub kind: Kind,
    /// The command line as shown: values of key, token, secret or password
    /// options are replaced by `***`.
    pub shown: String,
}

/// The first argument that is not an option.
fn words(args: &[String]) -> Vec<&str> {
    args.iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with('-'))
        .collect()
}

/// How a process with these arguments is handled. `admin_program` is true
/// for the ax-admin program, whose every run is an AX Admin.
pub fn classify(args: &[String], admin_program: bool) -> Kind {
    let has = |word: &str| args.iter().any(|a| a == word);
    let admin_command = has("connections") || has("version") || has("prepare");
    if admin_program {
        // `ax-admin version`, `ax-admin connections` end at once.
        return if admin_command {
            Kind::ShortLived
        } else {
            Kind::Server
        };
    }
    let w = words(args);
    match (w.first().copied(), w.get(1).copied(), w.get(2).copied()) {
        (Some("serve"), _, _) if has("--daemon") => Kind::Server,
        // `ax serve --mcp --path …`: the MCP server an editor or agent started.
        (Some("serve"), _, _) => Kind::Stdio,
        (Some("watchdog-child"), _, _) => Kind::Helper,
        (Some("mcp"), Some("remote"), Some("serve")) => Kind::Server,
        (Some("mcp"), Some("remote"), _) => Kind::ShortLived,
        (Some("mcp"), _, _) => Kind::Stdio,
        (Some("server"), Some("run") | None, _) => Kind::Server,
        (Some("admin"), _, _) if !admin_command => Kind::Server,
        (Some("watch"), _, _) => Kind::Server,
        (Some("daemon"), Some("run") | None, _) => Kind::Server,
        (Some("web"), _, _) => Kind::Server,
        (Some("schedule"), Some("serve"), _) => Kind::Server,
        (Some("worker"), Some("run") | Some("serve"), _) => Kind::Server,
        _ => Kind::ShortLived,
    }
}

/// The command line with secret option values hidden.
pub fn shown(program: &Path, args: &[String]) -> String {
    let secret = |a: &str| {
        let a = a.to_ascii_lowercase();
        ["key", "token", "secret", "password"]
            .iter()
            .any(|s| a.starts_with("--") && a.contains(s))
    };
    let mut out = vec![program.display().to_string()];
    let mut hide_next = false;
    for arg in args {
        if hide_next {
            out.push("***".into());
            hide_next = false;
            continue;
        }
        if let Some((name, _)) = arg.split_once('=') {
            if secret(name) {
                out.push(format!("{name}=***"));
                continue;
            }
        } else if secret(arg) {
            hide_next = true;
        }
        out.push(arg.clone());
    }
    out.join(" ")
}

/// The order of the stop: short-lived calls are waited for first, then
/// editors' MCP servers and servers are stopped. This AX Admin is never in
/// the list: it restarts itself last. The restart order is the reverse
/// of [`restart_order`].
pub fn stop_order(list: &[Running]) -> Vec<&Running> {
    let rank = |k: Kind| match k {
        Kind::ShortLived => 0,
        Kind::Stdio => 1,
        Kind::Server => 2,
        Kind::Helper => 3,
        Kind::ThisAdmin => 4,
    };
    let mut v: Vec<&Running> = list.iter().filter(|r| r.kind != Kind::ThisAdmin).collect();
    v.sort_by_key(|r| (rank(r.kind), r.pid));
    v
}

/// What is started again, in order: servers (`ax mcp remote serve` and
/// `ax server` first, then other AX Admins and the rest). Editors' MCP
/// servers and short-lived calls are not started from here.
pub fn restart_order(list: &[Running]) -> Vec<&Running> {
    let rank = |r: &Running| {
        let w = words(&r.args);
        match (w.first().copied(), w.get(1).copied()) {
            (Some("mcp"), Some("remote")) => 0,
            (Some("server"), _) => 1,
            (Some("admin"), _) => 3,
            (None, _) => 3, // another ax-admin
            _ => 2,
        }
    };
    let mut v: Vec<&Running> = list.iter().filter(|r| r.kind == Kind::Server).collect();
    v.sort_by_key(|r| (rank(r), r.pid));
    v
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The processes of this user that run one of `binaries`. `admin_binary`
/// is the ax-admin program, when it is among them. `self_pid` is this
/// AX Admin.
pub fn list(binaries: &[PathBuf], admin_binary: Option<&Path>, self_pid: u32) -> Vec<Running> {
    let mut out = Vec::new();
    for (pid, program, args, cwd) in raw_processes() {
        if !binaries.iter().any(|b| same_file(b, &program)) {
            continue;
        }
        let is_admin = admin_binary.is_some_and(|a| same_file(a, &program));
        #[cfg(all(unix, not(target_os = "linux")))]
        let cwd = cwd.or_else(|| cwd_of(pid));
        let kind = if pid == self_pid {
            Kind::ThisAdmin
        } else {
            classify(&args, is_admin)
        };
        out.push(Running {
            shown: shown(&program, &args),
            pid,
            program,
            args,
            cwd,
            kind,
        });
    }
    out.sort_by_key(|r| r.pid);
    out
}

type Raw = (u32, PathBuf, Vec<String>, Option<PathBuf>);

#[cfg(target_os = "linux")]
fn raw_processes() -> Vec<Raw> {
    // Only this user's processes: /proc/<pid>/exe of another user cannot be read.
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let dir = entry.path();
        let Ok(exe) = std::fs::read_link(dir.join("exe")) else {
            continue;
        };
        let exe = PathBuf::from(exe.to_string_lossy().trim_end_matches(" (deleted)"));
        let args: Vec<String> = std::fs::read(dir.join("cmdline"))
            .map(|b| {
                b.split(|c| *c == 0)
                    .filter(|p| !p.is_empty())
                    .skip(1)
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .collect()
            })
            .unwrap_or_default();
        out.push((pid, exe, args, std::fs::read_link(dir.join("cwd")).ok()));
    }
    out
}

#[cfg(all(unix, not(target_os = "linux")))]
fn raw_processes() -> Vec<Raw> {
    // macOS: `comm` is the full program path; `args` is the command line.
    let uid = std::process::Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    if uid.is_empty() {
        return Vec::new();
    }
    let run = |field: &str| {
        std::process::Command::new("ps")
            .args(["-U", &uid, "-o", &format!("pid=,{field}=")])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    let parse = |text: String| -> Vec<(u32, String)> {
        text.lines()
            .filter_map(|l| {
                let l = l.trim_start();
                let (pid, rest) = l.split_once(' ')?;
                Some((pid.parse().ok()?, rest.trim().to_owned()))
            })
            .collect()
    };
    let comms = parse(run("comm"));
    let args = parse(run("args"));
    comms
        .into_iter()
        .filter(|(_, comm)| comm.starts_with('/'))
        .map(|(pid, comm)| {
            let line = args
                .iter()
                .find(|(p, _)| *p == pid)
                .map(|(_, a)| a.clone())
                .unwrap_or_default();
            // The command line is joined with spaces: arguments with spaces cannot be told apart.
            let rest = line
                .strip_prefix(&comm)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    line.split_once(' ')
                        .map(|(_, r)| r.to_owned())
                        .unwrap_or_default()
                });
            let argv = rest.split_whitespace().map(str::to_owned).collect();
            (pid, PathBuf::from(comm), argv, None)
        })
        .collect()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn cwd_of(pid: u32) -> Option<PathBuf> {
    let out = std::process::Command::new("lsof")
        .args(["-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix('n').map(PathBuf::from))
}

#[cfg(windows)]
fn raw_processes() -> Vec<Raw> {
    // ExecutablePath is empty for processes of other users unless elevated,
    // so those are never matched.
    let script = "Get-CimInstance Win32_Process -Filter \"Name='ax.exe' OR Name='ax-admin.exe'\" | Select-Object ProcessId,ExecutablePath,CommandLine | ConvertTo-Json -Compress";
    let mut command = std::process::Command::new("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let Ok(out) = command.output() else {
        return Vec::new();
    };
    let value: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
    let items = match value {
        serde_json::Value::Array(a) => a,
        v @ serde_json::Value::Object(_) => vec![v],
        _ => Vec::new(),
    };
    items
        .into_iter()
        .filter_map(|v| {
            let pid = v.get("ProcessId")?.as_u64()? as u32;
            let exe = v.get("ExecutablePath")?.as_str()?.to_owned();
            let line = v.get("CommandLine").and_then(|c| c.as_str()).unwrap_or("");
            Some((pid, PathBuf::from(exe), windows_args(line), None))
        })
        .collect()
}

/// The arguments of a Windows command line, after the program.
pub fn windows_args(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            c => current.push(c),
        }
    }
    if any || !current.is_empty() {
        args.push(current);
    }
    if !args.is_empty() {
        args.remove(0);
    }
    args
}

/// Whether process `pid` still runs.
pub fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .creation_flags(0x0800_0000)
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
    }
}

/// Asks `pid` to stop (SIGTERM; on Windows the process is ended).
pub fn stop(pid: u32) -> bool {
    #[cfg(unix)]
    {
        std::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .creation_flags(0x0800_0000)
            .status()
            .is_ok_and(|s| s.success())
    }
}

/// Waits until `pid` has ended, at most `limit`.
pub async fn wait_gone(pid: u32, limit: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        if !alive(pid) {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Starts `r` again as it ran: same program, arguments and folder, in the
/// background, output to `log`.
pub fn start_again(r: &Running, log: &Path) -> Result<u32, String> {
    let out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("cannot open {}: {e}", log.display()))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut command = std::process::Command::new(&r.program);
    command
        .args(&r.args)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err);
    if let Some(cwd) = r.cwd.as_ref().filter(|c| c.is_dir()) {
        command.current_dir(cwd);
    }
    if r.args.first().map(String::as_str) == Some("admin") || r.args.is_empty() {
        // Another AX Admin waits for its port like this one does.
        command.env(crate::update::RESTARTED_ENV, "1");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(ax_utils::process::WINDOWS_BACKGROUND_FLAGS);
    }
    command
        .spawn()
        .map(|c| c.id())
        .map_err(|e| format!("cannot start {}: {e}", r.shown))
}

/// `ax-stack` on this computer, when it is there: it starts the parts it
/// manages itself, with its own records.
pub fn ax_stack() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join("ax-stack"))
        .find(|p| p.is_file())
}

/// Removes `<program>.old-*` files left beside `program` by an update on
/// Windows (a running program can only be moved aside there).
pub fn remove_moved_aside(program: &Path) {
    let (Some(dir), Some(name)) = (program.parent(), program.file_name()) else {
        return;
    };
    let prefix = format!("{}.old-", name.to_string_lossy());
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn run(pid: u32, args: &[&str], kind: Kind) -> Running {
        let program = PathBuf::from("/home/me/.local/bin/ax");
        Running {
            shown: shown(&program, &s(args)),
            pid,
            program,
            args: s(args),
            cwd: None,
            kind,
        }
    }

    #[test]
    fn processes_are_sorted_by_what_they_do() {
        let c = |a: &[&str]| classify(&s(a), false);
        assert_eq!(
            c(&["mcp", "remote", "serve", "--config", "/x.json"]),
            Kind::Server
        );
        assert_eq!(c(&["--verbose", "mcp", "remote", "serve"]), Kind::Server);
        assert_eq!(c(&["mcp"]), Kind::Stdio);
        assert_eq!(c(&["mcp", "--project", "/p"]), Kind::Stdio);
        assert_eq!(c(&["server", "run", "--config", "/s.json"]), Kind::Server);
        assert_eq!(c(&["admin", "--port", "7080", "--no-open"]), Kind::Server);
        assert_eq!(c(&["admin", "connections"]), Kind::ShortLived);
        assert_eq!(c(&["turn-hook", "start"]), Kind::ShortLived);
        assert_eq!(c(&["stop-hook"]), Kind::ShortLived);
        assert_eq!(c(&["index", "."]), Kind::ShortLived);
        assert_eq!(c(&["watch", "."]), Kind::Server);
        // What editors and agents start, as seen on a real computer.
        assert_eq!(c(&["serve", "--mcp", "--path", "/p"]), Kind::Stdio);
        assert_eq!(
            c(&["serve", "--mcp", "--daemon", "--path", "/p"]),
            Kind::Server
        );
        assert_eq!(c(&["watchdog-child", "34513", "60000"]), Kind::Helper);
        assert_eq!(classify(&s(&["--port", "7080"]), true), Kind::Server);
        assert_eq!(classify(&s(&["version"]), true), Kind::ShortLived);
    }

    #[test]
    fn secrets_on_the_command_line_are_hidden() {
        let p = Path::new("/bin/ax");
        assert_eq!(
            shown(
                p,
                &s(&[
                    "server",
                    "run",
                    "--token",
                    "abc",
                    "--api-key=xyz",
                    "--port",
                    "1"
                ])
            ),
            "/bin/ax server run --token *** --api-key=*** --port 1"
        );
    }

    #[test]
    fn short_calls_are_waited_for_first_and_servers_restart_in_order() {
        let list = vec![
            run(10, &["admin", "--port", "7090"], Kind::Server),
            run(11, &["turn-hook", "end"], Kind::ShortLived),
            run(
                12,
                &["mcp", "remote", "serve", "--config", "/c.json"],
                Kind::Server,
            ),
            run(13, &["mcp"], Kind::Stdio),
            run(14, &["server", "run", "--config", "/s.json"], Kind::Server),
            run(15, &["admin", "--port", "7080"], Kind::ThisAdmin),
            run(9, &["watchdog-child", "13", "60000"], Kind::Helper),
        ];
        let stop: Vec<u32> = stop_order(&list).iter().map(|r| r.pid).collect();
        assert_eq!(stop, vec![11, 13, 10, 12, 14, 9]);
        let again: Vec<u32> = restart_order(&list).iter().map(|r| r.pid).collect();
        // The remote MCP server first, then `ax server`, then the other AX Admin.
        // Editors' MCP servers, hooks and this AX Admin are not in it.
        assert_eq!(again, vec![12, 14, 10]);
    }

    #[test]
    fn windows_command_lines_split_like_windows_does() {
        assert_eq!(
            windows_args(
                r#""C:\Users\me\AppData\Local\ax-slim\bin\ax.exe" mcp remote serve --config "C:\a b\c.json""#
            ),
            s(&["mcp", "remote", "serve", "--config", r"C:\a b\c.json"])
        );
        assert_eq!(windows_args("ax.exe"), Vec::<String>::new());
    }

    #[test]
    fn files_moved_aside_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("ax-admin.exe");
        std::fs::write(&exe, b"x").unwrap();
        std::fs::write(dir.path().join("ax-admin.exe.old-abc"), b"x").unwrap();
        std::fs::write(dir.path().join("ax.exe.old-abc"), b"x").unwrap();
        remove_moved_aside(&exe);
        assert!(exe.exists());
        assert!(!dir.path().join("ax-admin.exe.old-abc").exists());
        assert!(dir.path().join("ax.exe.old-abc").exists());
    }

    /// Not a test on its own: the stand-in process of the test below.
    #[test]
    fn stand_in_process() {
        if std::env::var_os("AX_ADMIN_STAND_IN").is_some() {
            std::thread::sleep(Duration::from_secs(30));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_process_of_a_replaced_binary_is_found_and_others_are_not() {
        // A copy of this test program stands in for ax; the real ax is never touched.
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("ax");
        std::fs::copy(std::env::current_exe().unwrap(), &fake).unwrap();
        let mut child = std::process::Command::new(&fake)
            .args(["processes::tests::stand_in_process", "--exact"])
            .env("AX_ADMIN_STAND_IN", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let found = list(std::slice::from_ref(&fake), None, std::process::id());
        let _ = child.kill();
        let _ = child.wait();
        let mine: Vec<&Running> = found.iter().filter(|r| r.pid == child.id()).collect();
        assert_eq!(mine.len(), 1, "{found:?}");
        assert_eq!(
            mine[0].args,
            s(&["processes::tests::stand_in_process", "--exact"])
        );
        assert_eq!(mine[0].kind, Kind::ShortLived);
        // Nothing else runs this copy; this test program is not in the list.
        assert_eq!(found.len(), 1);
    }
}
