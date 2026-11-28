//! Embed `ax_web::serve_with` on a dedicated Tokio runtime thread.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use ax_web::ServeOptions;

pub struct EmbeddedServer {
    shutdown: Arc<AtomicBool>,
    _handle: JoinHandle<()>,
}

impl EmbeddedServer {
    /// Starts the server thread. The receiver gets a message when the server
    /// cannot start (for example, the port is taken) or stops with an error.
    pub fn start(
        root: PathBuf,
        port: u16,
        bind: String,
    ) -> Result<(Self, std::sync::mpsc::Receiver<String>), String> {
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag = shutdown.clone();
        let (failed, failure) = std::sync::mpsc::channel::<String>();

        let handle = std::thread::Builder::new()
            .name("ax-web-embed".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .thread_name("ax-web-rt")
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = failed.send(format!("tokio runtime failed: {e}"));
                        return;
                    }
                };

                rt.block_on(async move {
                    let opts = ServeOptions {
                        root,
                        port,
                        open: false,
                        bind,
                        share_token: None,
                        // Opt-in through AX_WEB_ALLOW_ANONYMOUS_LAN=1 (`--allow-anonymous-lan`).
                        allow_anonymous_lan: false,
                    };
                    let serve = ax_web::serve_with(opts);
                    tokio::select! {
                        res = serve => {
                            if let Err(e) = res {
                                eprintln!("ax-desktop: embedded ax-web exited: {e}");
                                let _ = failed.send(e.to_string());
                            }
                        }
                        _ = wait_shutdown(flag) => {
                            eprintln!("ax-desktop: embedded ax-web shutting down.");
                        }
                    }
                });
            })
            .map_err(|e| format!("failed to spawn server thread: {e}"))?;

        Ok((
            Self {
                shutdown,
                _handle: handle,
            },
            failure,
        ))
    }

    pub fn stop(&self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

impl Drop for EmbeddedServer {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn wait_shutdown(flag: Arc<AtomicBool>) {
    while !flag.load(Ordering::SeqCst) {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

/// Waits until `probe` answers true, the server thread reports a failure on
/// `failure`, or `deadline` passes.
pub fn wait_until_ready(
    failure: &std::sync::mpsc::Receiver<String>,
    probe: impl FnMut() -> bool,
    deadline: std::time::Duration,
    poll: std::time::Duration,
) -> Result<(), String> {
    let mut probe = probe;
    let until = std::time::Instant::now() + deadline;
    loop {
        if let Ok(error) = failure.try_recv() {
            return Err(error);
        }
        if probe() {
            // A bind failure can be reported while another process on the
            // port answered the probe; that one must not count as ready.
            return match failure.try_recv() {
                Ok(error) => Err(error),
                Err(_) => Ok(()),
            };
        }
        if std::time::Instant::now() >= until {
            return Err(format!(
                "the embedded server did not answer within {}s",
                deadline.as_secs()
            ));
        }
        std::thread::sleep(poll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn a_server_that_failed_to_start_is_an_error() {
        let (tx, rx) = mpsc::channel();
        tx.send("address already in use".to_string()).unwrap();
        let err = wait_until_ready(
            &rx,
            || true,
            Duration::from_secs(2),
            Duration::from_millis(10),
        )
        .unwrap_err();
        assert!(err.contains("address already in use"), "{err}");
    }

    #[test]
    fn ready_as_soon_as_the_probe_answers() {
        let (_tx, rx) = mpsc::channel::<String>();
        let mut calls = 0;
        let started = Instant::now();
        wait_until_ready(
            &rx,
            || {
                calls += 1;
                calls >= 3
            },
            Duration::from_secs(5),
            Duration::from_millis(10),
        )
        .unwrap();
        assert_eq!(calls, 3);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_server_that_never_answers_times_out() {
        let (_tx, rx) = mpsc::channel::<String>();
        let err = wait_until_ready(
            &rx,
            || false,
            Duration::from_millis(200),
            Duration::from_millis(10),
        )
        .unwrap_err();
        assert!(err.contains("did not answer"), "{err}");
    }
}
