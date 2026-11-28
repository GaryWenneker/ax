use std::path::PathBuf;

pub mod github;
pub mod gitlab_api;
pub mod onedrive;

#[derive(Debug, Default)]
pub struct PullResult {
    pub pack_dir: Option<PathBuf>,
    pub memory_file: Option<PathBuf>,
    pub files_copied: usize,
}

/// How long one git command of a share sync may run.
pub(crate) const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);
/// Connect and total timeouts for share HTTP requests.
pub(crate) const HTTP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
pub(crate) const HTTP_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// A `git` command for unattended use: git and Git Credential Manager never
/// prompt (a sync runs in the background with nobody to answer), and stdin
/// is closed.
pub(crate) fn git_command() -> std::process::Command {
    let mut command = std::process::Command::new("git");
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(std::process::Stdio::null());
    command
}

/// Runs `command` with captured output, killing it when it takes longer
/// than `timeout`. On unix the command gets its own process group, so the
/// helpers git starts (git-remote-https, ssh) are stopped with it.
///
/// Output goes to anonymous temp files, not pipes. A helper that outlives
/// git and keeps the inherited output open (an ssh ControlPersist master in
/// its own session, a credential cache daemon) then cannot hold the caller:
/// the result is read as soon as git itself has exited.
pub(crate) fn run_timed(
    mut command: std::process::Command,
    timeout: std::time::Duration,
) -> Result<std::process::Output, String> {
    use std::io::{Read, Seek};
    use std::process::Stdio;
    let program = command.get_program().to_string_lossy().into_owned();
    let capture = || -> Result<(std::fs::File, Stdio), String> {
        let file = tempfile::tempfile()
            .map_err(|e| format!("failed to capture the output of {program}: {e}"))?;
        let handle = file
            .try_clone()
            .map_err(|e| format!("failed to capture the output of {program}: {e}"))?;
        Ok((file, Stdio::from(handle)))
    };
    let (mut stdout_file, stdout) = capture()?;
    let (mut stderr_file, stderr) = capture()?;
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let scope = cancel::current_scope();
    if scope.is_some_and(cancel::is_cancelled) {
        return Err(format!(
            "{program} was not started: the share sync was cancelled"
        ));
    }
    let mut child = command
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .map_err(|e| format!("failed to run {program}: {e}"))?;
    // The spawned command holds its own copies; drop the builder's so no
    // handle of ours outlives this call.
    drop(command);
    // A cancelled sync stops this command's process group; the guard takes
    // it off the list once the command is done.
    let registered = scope.map(|scope| cancel::Registered::new(scope, child.id()));
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() >= deadline => {
                #[cfg(unix)]
                if let Ok(pgid) = i32::try_from(child.id()) {
                    // SAFETY: killpg only sends a signal; the group id is the
                    // command's own pid because it was started with
                    // process_group(0), and the child is not reaped yet.
                    unsafe {
                        libc::killpg(pgid, libc::SIGKILL);
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "{program} timed out after {}s and was stopped",
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(e) => return Err(format!("failed to wait for {program}: {e}")),
        }
    };
    drop(registered);
    let read_back = |file: &mut std::fs::File| {
        let mut buf = Vec::new();
        let _ = file.rewind();
        let _ = file.read_to_end(&mut buf);
        buf
    };
    Ok(std::process::Output {
        status,
        stdout: read_back(&mut stdout_file),
        stderr: read_back(&mut stderr_file),
    })
}

/// An HTTP client builder with connect and total timeouts.
pub(crate) fn http_client_with(
    connect: std::time::Duration,
    total: std::time::Duration,
) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(connect)
        .timeout(total)
}

/// An HTTP client for share providers and sign-in, with the share timeouts.
///
/// Each call builds a new client. Pooled keep-alive connections belong to
/// the Tokio runtime that opened them, so a client kept for the whole
/// process could hand a later runtime a connection whose runtime is gone.
pub(crate) fn http_client() -> reqwest::Client {
    http_client_with(HTTP_CONNECT_TIMEOUT, HTTP_TOTAL_TIMEOUT)
        .build()
        .unwrap_or_default()
}

/// Runs blocking share work (git commands) on a blocking thread, so the
/// async runtime is not held for the length of a clone or push. Commands
/// run there belong to the caller's cancel scope, if any.
pub(crate) async fn run_blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let scope = cancel::task_scope();
    // The hold keeps a cancelled scope cancelled until this thread is done,
    // even when the caller has already given up on it.
    let hold = scope.map(cancel::hold);
    tokio::task::spawn_blocking(move || {
        let _hold = hold;
        cancel::with_thread_scope(scope, f)
    })
    .await
    .map_err(|e| format!("share sync worker failed: {e}"))?
}

/// Cancelling a share sync. git runs in its own process group (see
/// [`run_timed`]), so a terminal's Ctrl+C does not reach it; a cancelled
/// sync stops the process groups of the commands it started instead.
pub(crate) mod cancel {
    use std::cell::Cell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    tokio::task_local! {
        static TASK_SCOPE: u64;
    }

    thread_local! {
        static THREAD_SCOPE: Cell<Option<u64>> = const { Cell::new(None) };
    }

    /// Running commands as (scope, process group id).
    static RUNNING: Mutex<Vec<(u64, u32)>> = Mutex::new(Vec::new());
    static CANCELLED: Mutex<BTreeSet<u64>> = Mutex::new(BTreeSet::new());
    /// Live holds per scope (see [`hold`]).
    static HOLDERS: Mutex<BTreeMap<u64, usize>> = Mutex::new(BTreeMap::new());
    static NEXT: AtomicU64 = AtomicU64::new(1);

    pub(crate) fn new_scope() -> u64 {
        NEXT.fetch_add(1, Ordering::Relaxed)
    }

    /// Runs `work` inside cancel scope `scope`.
    pub(crate) async fn scoped<F: std::future::Future>(scope: u64, work: F) -> F::Output {
        TASK_SCOPE.scope(scope, work).await
    }

    pub(crate) fn task_scope() -> Option<u64> {
        TASK_SCOPE.try_with(|s| *s).ok()
    }

    pub(crate) fn with_thread_scope<T>(scope: Option<u64>, f: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                THREAD_SCOPE.with(|c| c.set(None));
            }
        }
        THREAD_SCOPE.with(|c| c.set(scope));
        let _reset = Reset;
        f()
    }

    /// The scope of the running code: the blocking thread's, else the task's.
    pub(crate) fn current_scope() -> Option<u64> {
        THREAD_SCOPE.with(Cell::get).or_else(task_scope)
    }

    pub(crate) fn is_cancelled(scope: u64) -> bool {
        CANCELLED
            .lock()
            .map(|set| set.contains(&scope))
            .unwrap_or(false)
    }

    /// Fails when the running code's scope is cancelled. Code that would take
    /// a fallback path after a failed command calls it first, so a command
    /// stopped by a cancel is not followed by another one.
    pub(crate) fn check() -> Result<(), String> {
        if current_scope().is_some_and(is_cancelled) {
            return Err("the share sync was cancelled".into());
        }
        Ok(())
    }

    /// Marks `scope` cancelled and stops every command it is running. A
    /// command it would start later is refused.
    pub(crate) fn cancel(scope: u64) {
        if let Ok(mut set) = CANCELLED.lock() {
            set.insert(scope);
        }
        let groups: Vec<u32> = RUNNING
            .lock()
            .map(|running| {
                running
                    .iter()
                    .filter(|(s, _)| *s == scope)
                    .map(|(_, pid)| *pid)
                    .collect()
            })
            .unwrap_or_default();
        for pid in groups {
            kill_group(pid);
        }
    }

    /// Keeps `scope` alive: a cancel stays in force until every hold on
    /// the scope is dropped. The sync itself holds its scope, and so does
    /// each blocking thread it starts, because a blocking thread keeps
    /// running after the sync has been dropped. The last hold to go forgets
    /// the scope.
    pub(crate) fn hold(scope: u64) -> Hold {
        if let Ok(mut holders) = HOLDERS.lock() {
            *holders.entry(scope).or_insert(0) += 1;
        }
        Hold(scope)
    }

    /// See [`hold`].
    pub(crate) struct Hold(u64);

    impl Drop for Hold {
        fn drop(&mut self) {
            let last = HOLDERS
                .lock()
                .map(|mut holders| {
                    let count = holders.entry(self.0).or_insert(1);
                    *count -= 1;
                    let last = *count == 0;
                    if last {
                        holders.remove(&self.0);
                    }
                    last
                })
                .unwrap_or(false);
            if last {
                if let Ok(mut set) = CANCELLED.lock() {
                    set.remove(&self.0);
                }
            }
        }
    }

    fn kill_group(pid: u32) {
        #[cfg(unix)]
        if let Ok(pgid) = i32::try_from(pid) {
            // SAFETY: killpg only sends a signal. The group id is the
            // command's own pid (it was started with process_group(0)) and
            // it is still registered, so the child has not been reaped.
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
        }
        #[cfg(not(unix))]
        let _ = pid;
    }

    /// A running command of a scope; unregistered on drop.
    pub(crate) struct Registered {
        scope: u64,
        pid: u32,
    }

    impl Registered {
        pub(crate) fn new(scope: u64, pid: u32) -> Self {
            if let Ok(mut running) = RUNNING.lock() {
                running.push((scope, pid));
            }
            // A cancel that came between the check before spawning and the
            // registration above would have missed this command.
            if is_cancelled(scope) {
                kill_group(pid);
            }
            Self { scope, pid }
        }
    }

    impl Drop for Registered {
        fn drop(&mut self) {
            if let Ok(mut running) = RUNNING.lock() {
                running.retain(|entry| *entry != (self.scope, self.pid));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn git_never_prompts_for_credentials() {
        let command = git_command();
        let envs: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(
            envs.contains(&("GIT_TERMINAL_PROMPT".into(), Some("0".into()))),
            "{envs:?}"
        );
        assert!(
            envs.contains(&("GCM_INTERACTIVE".into(), Some("never".into()))),
            "{envs:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_hanging_command_is_killed_at_the_timeout() {
        let mut command = std::process::Command::new("sleep");
        command.arg("5");
        let started = Instant::now();
        let err = run_timed(command, Duration::from_millis(300)).unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        assert!(err.contains("timed out"), "{err}");
    }

    /// git runs helpers (git-remote-https, ssh) that inherit its output
    /// pipes. A timeout stops them too, and returns without waiting for them.
    #[cfg(unix)]
    #[test]
    fn a_timeout_stops_the_helpers_that_hold_the_output_pipes() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("helper-still-running");
        let mut command = std::process::Command::new("sh");
        command.args([
            "-c",
            &format!("(sleep 2; touch '{}') & sleep 5", marker.display()),
        ]);
        let started = Instant::now();
        let err = run_timed(command, Duration::from_millis(300)).unwrap_err();
        assert!(err.contains("timed out"), "{err}");
        assert!(
            started.elapsed() < Duration::from_millis(1500),
            "waited for the helper: {:?}",
            started.elapsed()
        );
        std::thread::sleep(Duration::from_secs(3));
        assert!(
            !marker.exists(),
            "a helper of the command outlived the timeout"
        );
    }

    /// A helper that outlives git and keeps its inherited output open (an ssh
    /// ControlPersist master, a credential cache daemon) must not hold the
    /// caller once git itself has finished.
    #[cfg(unix)]
    #[test]
    fn a_lingering_helper_does_not_hold_a_finished_command() {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "(sleep 5) & echo out; echo err >&2"]);
        let started = Instant::now();
        let out = run_timed(command, Duration::from_secs(30)).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "waited for the lingering helper: {:?}",
            started.elapsed()
        );
        assert_eq!(String::from_utf8_lossy(&out.stdout), "out\n");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "err\n");
        assert!(out.status.success());
    }

    /// Ctrl+C on `ax policy share sync` must stop git and the helpers it
    /// started (they run in their own process group, so the terminal's
    /// SIGINT does not reach them), and the caller returns at once.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_cancelled_sync_stops_git_and_its_helpers() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("helper-still-running");
        let script = format!("(sleep 2; touch '{}') & sleep 5", marker.display());
        let work = run_blocking(move || {
            let mut command = std::process::Command::new("sh");
            command.args(["-c", &script]);
            run_timed(command, Duration::from_secs(30)).map(|_| ())
        });
        let cancel = tokio::time::sleep(Duration::from_millis(300));
        let started = Instant::now();
        let err = crate::sync::until_cancelled(work, cancel)
            .await
            .unwrap_err();
        assert!(err.contains("cancelled"), "{err}");
        assert!(
            started.elapsed() < Duration::from_millis(1500),
            "{:?}",
            started.elapsed()
        );
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(!marker.exists(), "a git helper outlived the cancel");
    }

    /// A blocking thread keeps running after the sync gave up on it. A
    /// command it starts after the cancel (a fallback after the killed one)
    /// must be refused, not run in a scope that was forgotten.
    #[cfg(unix)]
    #[tokio::test]
    async fn no_command_starts_after_a_cancel_in_a_multi_command_sequence() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("fallback-ran");
        let fallback_marker = marker.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let work = run_blocking(move || {
            let mut first = std::process::Command::new("sleep");
            first.arg("5");
            let first = run_timed(first, Duration::from_secs(30));
            if !first.is_ok_and(|out| out.status.success()) {
                // Like push_github: a failed command falls through to
                // another. Give the caller time to return first.
                std::thread::sleep(Duration::from_millis(500));
                let mut fallback = std::process::Command::new("touch");
                fallback.arg(&fallback_marker);
                let result = run_timed(fallback, Duration::from_secs(5));
                let _ = done_tx.send(result.map(|_| ()));
            }
            Ok(())
        });
        let cancel = tokio::time::sleep(Duration::from_millis(300));
        let err = crate::sync::until_cancelled(work, cancel)
            .await
            .unwrap_err();
        assert!(err.contains("cancelled"), "{err}");
        let fallback = tokio::task::spawn_blocking(move || {
            done_rx.recv_timeout(Duration::from_secs(5)).unwrap()
        })
        .await
        .unwrap();
        assert!(
            fallback.as_ref().is_err_and(|e| e.contains("cancelled")),
            "{fallback:?}"
        );
        assert!(!marker.exists(), "a command started after the cancel");
    }

    /// Once the last hold on a cancelled scope is gone, the scope is
    /// forgotten.
    #[test]
    fn a_cancelled_scope_is_forgotten_after_its_last_hold() {
        let scope = cancel::new_scope();
        let sync = cancel::hold(scope);
        let thread = cancel::hold(scope);
        cancel::cancel(scope);
        drop(sync);
        assert!(cancel::is_cancelled(scope), "released while a thread runs");
        assert!(cancel::with_thread_scope(Some(scope), cancel::check).is_err());
        drop(thread);
        assert!(!cancel::is_cancelled(scope));
    }

    #[cfg(unix)]
    #[test]
    fn a_finished_command_returns_its_output() {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "echo out; echo err >&2; exit 3"]);
        let out = run_timed(command, Duration::from_secs(5)).unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "out\n");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "err\n");
        assert_eq!(out.status.code(), Some(3));
    }

    /// A keep-alive HTTP/1.1 server on a plain thread: it answers every
    /// request on a connection with a short 200 and keeps the connection open.
    fn keep_alive_server() -> std::net::SocketAddr {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut writer = stream;
                    loop {
                        let mut line = String::new();
                        // Read one request head.
                        loop {
                            line.clear();
                            match reader.read_line(&mut line) {
                                Ok(0) | Err(_) => return,
                                Ok(_) if line == "\r\n" => break,
                                Ok(_) => {}
                            }
                        }
                        let reply = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: keep-alive\r\n\r\nok";
                        if writer.write_all(reply.as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        addr
    }

    /// Pooled connections belong to the runtime that opened them. A client
    /// used from one runtime after another has gone away (a test per
    /// runtime, a fresh runtime per call) must not reuse a dead connection.
    #[test]
    fn the_share_client_works_from_one_runtime_after_another() {
        let addr = keep_alive_server();
        let url = format!("http://{addr}/");
        for round in 0..20 {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let body = runtime.block_on(async {
                http_client()
                    .get(&url)
                    .send()
                    .await
                    .map_err(|e| format!("{e:?}"))?
                    .text()
                    .await
                    .map_err(|e| format!("{e:?}"))
            });
            assert_eq!(body.as_deref(), Ok("ok"), "round {round}");
            drop(runtime);
        }
    }

    #[tokio::test]
    async fn http_requests_give_up_at_the_total_timeout() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(3)))
            .mount(&server)
            .await;
        let client = http_client_with(Duration::from_secs(1), Duration::from_millis(300))
            .build()
            .unwrap();
        let started = Instant::now();
        let res = client.get(server.uri()).send().await;
        assert!(res.is_err(), "the slow answer was awaited");
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
