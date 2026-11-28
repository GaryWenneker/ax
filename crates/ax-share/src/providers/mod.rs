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
/// helpers git starts (git-remote-https, ssh), which hold the output pipes,
/// are stopped with it; the pipe readers then finish on their own.
pub(crate) fn run_timed(
    mut command: std::process::Command,
    timeout: std::time::Duration,
) -> Result<std::process::Output, String> {
    use std::io::Read;
    use std::process::Stdio;
    let program = command.get_program().to_string_lossy().into_owned();
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to run {program}: {e}"))?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stdout.as_mut() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stderr.as_mut() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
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
    Ok(std::process::Output {
        status,
        stdout: out_reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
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

/// The shared HTTP client for share providers and sign-in.
pub(crate) fn http_client() -> reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            http_client_with(HTTP_CONNECT_TIMEOUT, HTTP_TOTAL_TIMEOUT)
                .build()
                .unwrap_or_default()
        })
        .clone()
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
