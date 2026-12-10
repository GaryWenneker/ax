//! `ax admin`: the ax-admin interface served by ax itself, for a computer
//! that may run `ax` and refuses a separate `ax-admin` program.
//!
//! Every test runs the built `ax` with its own home and its own ax-admin
//! folder, and keeps keys in memory, so the machine's saved connections and
//! key store are never touched.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use common::ax_bin;

fn ax(home: &Path) -> Command {
    let mut cmd = Command::new(ax_bin());
    cmd.env("HOME", home)
        .env("AX_HOME_DIR", home)
        .env("USERPROFILE", home)
        .env("AX_ADMIN_HOME", home.join("admin-home"))
        .env("AX_ADMIN_SECRET_STORE", "memory")
        .env_remove("AX_ADMIN_LOG")
        .env_remove("AX_GLOBAL_DB")
        .env_remove("AX_USAGE_DB")
        .env("AX_NO_UPDATE_CHECK", "1")
        .env("NO_COLOR", "1")
        .current_dir(home)
        .stdin(Stdio::null());
    cmd
}

/// Without the `admin` feature the command does not exist.
#[cfg(not(feature = "admin"))]
#[test]
fn admin_is_unknown_without_the_admin_feature() {
    let home = tempfile::tempdir().unwrap();
    let out = ax(home.path()).args(["admin", "--help"]).output().unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unrecognized subcommand 'admin'"),
        "{stderr}"
    );
}

#[cfg(feature = "admin")]
mod with_admin {
    use super::*;

    /// Stops the interface when a test ends, also when it fails.
    struct Running(Child);

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// One HTTP/1.1 GET against the interface; status line, headers and body.
    fn get(port: u16, path: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn help_names_the_options_of_ax_admin() {
        let home = tempfile::tempdir().unwrap();
        let out = ax(home.path()).args(["admin", "--help"]).output().unwrap();
        assert!(out.status.success());
        let help = String::from_utf8_lossy(&out.stdout);
        for expected in ["--port", "--no-open", "--verbose", "connections", "7080"] {
            assert!(help.contains(expected), "no {expected} in:\n{help}");
        }
    }

    #[test]
    fn connections_reads_the_ax_admin_folder() {
        let home = tempfile::tempdir().unwrap();
        let out = ax(home.path())
            .args(["admin", "connections"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "No saved connections. Start ax admin and add one.\n"
        );
    }

    /// The headless ax serves the interface on a free port and prints where.
    #[test]
    fn serves_the_interface_on_a_free_port() {
        let home = tempfile::tempdir().unwrap();
        let mut child = ax(home.path())
            .args(["admin", "--port", "0", "--no-open"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let _running = Running(child);
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line).unwrap();
        let address = line
            .trim()
            .strip_prefix("ax admin is running at ")
            .unwrap_or_else(|| panic!("unexpected first line: {line:?}"));
        let port: u16 = address
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("no loopback address in {line:?}"));
        assert_ne!(port, 0);

        let index = get(port, "/");
        assert!(index.starts_with("HTTP/1.1 200"), "{index}");
        assert!(index.to_ascii_lowercase().contains("text/html"), "{index}");
        // A build that ran the interface build embeds the real application,
        // not the placeholder page of a build that skipped it.
        if option_env!("AX_SKIP_WEB_BUILD").is_none() {
            assert!(index.contains("<div id=\"root\">"), "{index}");
            assert!(!index.contains("built without its UI"), "{index}");
        }
        // The interface answers only requests that name its own address.
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut foreign = String::new();
        stream.read_to_string(&mut foreign).unwrap();
        assert!(!foreign.starts_with("HTTP/1.1 200"), "{foreign}");
    }
}
