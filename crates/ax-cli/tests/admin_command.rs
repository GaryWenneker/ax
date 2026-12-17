//! `ax admin`: the ax-admin interface served by ax itself, for a computer
//! that may run `ax` and refuses a separate `ax-admin` program.
//!
//! Every test runs the built `ax` with its own home and its own ax-admin
//! folder, and keeps keys in memory, so the machine's saved connections and
//! key store are never touched.

mod common;

#[cfg(feature = "admin")]
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(feature = "admin")]
use std::net::TcpStream;
use std::path::Path;
#[cfg(feature = "admin")]
use std::process::Child;
use std::process::{Command, Stdio};

use common::ax_bin;

fn ax(home: &Path) -> Command {
    let mut cmd = Command::new(ax_bin());
    cmd.env("HOME", home)
        .env("AX_HOME_DIR", home)
        .env("USERPROFILE", home)
        .env("AX_ADMIN_HOME", home.join("admin-home"))
        .env("AX_ADMIN_SECRET_STORE", "memory")
        .env_remove("AX_ADMIN_LOG")
        .env_remove("AX_ADMIN_UI_DIR")
        .env_remove("AX_ADMIN_UI_URL")
        .env_remove("AX_GLOBAL_DB")
        .env_remove("AX_USAGE_DB")
        .env("AX_NO_UPDATE_CHECK", "1")
        .env("NO_COLOR", "1")
        .current_dir(home)
        .stdin(Stdio::null());
    cmd
}

/// Without the `admin` feature only the read-only project views remain
/// (`ax admin log`, `ax admin governance`, P13): the interface and its
/// options are not built in.
#[cfg(not(feature = "admin"))]
#[test]
fn admin_without_the_feature_offers_only_the_read_only_views() {
    let home = tempfile::tempdir().unwrap();
    let out = ax(home.path()).args(["admin", "--help"]).output().unwrap();
    assert!(out.status.success());
    let help = String::from_utf8_lossy(&out.stdout);
    assert!(
        help.contains("log") && help.contains("governance"),
        "{help}"
    );
    assert!(
        !help.contains("--port") && !help.contains("--no-open"),
        "{help}"
    );
    let out = ax(home.path())
        .args(["admin", "--port", "7080"])
        .output()
        .unwrap();
    assert!(!out.status.success());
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

    /// The page of the stand-in interface these tests hand to `ax admin`.
    const INDEX: &str = "<!doctype html><title>stand-in</title><div id=\"root\"></div>";

    /// An unpacked interface: what `AX_ADMIN_UI_DIR` points at.
    fn interface_folder(home: &Path) -> std::path::PathBuf {
        let folder = home.join("interface");
        std::fs::create_dir_all(folder.join("assets")).unwrap();
        std::fs::write(folder.join("index.html"), INDEX).unwrap();
        std::fs::write(folder.join("assets/app.js"), "console.log('stand-in')").unwrap();
        folder
    }

    /// ax holds no interface files: `version` names the archive it serves, or
    /// says that this build has none pinned.
    #[test]
    fn version_names_the_interface_of_this_build() {
        let home = tempfile::tempdir().unwrap();
        let out = ax(home.path()).args(["admin", "version"]).output().unwrap();
        assert!(out.status.success());
        let text = String::from_utf8_lossy(&out.stdout);
        let mut lines = text.lines();
        assert_eq!(
            lines.next(),
            Some(format!("ax admin {}", env!("CARGO_PKG_VERSION")).as_str())
        );
        let interface = lines.next().unwrap_or_default();
        match option_env!("AX_ADMIN_UI_SHA256") {
            Some(pinned) => assert_eq!(
                interface,
                format!(
                    "interface: ax-admin-ui.tar.gz sha256 {}",
                    pinned.to_lowercase()
                )
            ),
            None => assert_eq!(
                interface,
                "interface: not pinned in this build (set AX_ADMIN_UI_DIR)"
            ),
        }
    }

    /// A build without a pinned hash downloads nothing: it stops and says what
    /// to set. (A build with one would go to the network; not tested here.)
    #[test]
    fn an_unpinned_build_asks_for_the_interface_folder() {
        if option_env!("AX_ADMIN_UI_SHA256").is_some() {
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let out = ax(home.path())
            .args(["admin", "--port", "0", "--no-open"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("AX_ADMIN_UI_DIR"), "{stderr}");
        assert!(!home.path().join("admin-home").join("ui").exists());
    }

    /// The headless ax serves the interface folder on a free port and prints where.
    #[test]
    fn serves_the_interface_on_a_free_port() {
        let home = tempfile::tempdir().unwrap();
        let folder = interface_folder(home.path());
        let mut child = ax(home.path())
            .env("AX_ADMIN_UI_DIR", &folder)
            .args(["admin", "--port", "0", "--no-open"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let _running = Running(child);
        // Keep the reader open while ax admin runs: it prints a second line
        // after the address, and a closed stdout ends ax (exit 141), which
        // the next request would see as a reset connection.
        let mut stdout = BufReader::new(stdout);
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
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
        assert!(index.ends_with(INDEX), "{index}");
        let script = get(port, "/assets/app.js");
        assert!(script.starts_with("HTTP/1.1 200"), "{script}");
        assert!(script.contains("text/javascript"), "{script}");
        assert!(script.ends_with("console.log('stand-in')"), "{script}");
        // A client-side route of the application gets the page; a request
        // cannot name a file outside the folder.
        std::fs::write(home.path().join("secret.txt"), "not served").unwrap();
        for path in [
            "/settings/policy",
            "/../secret.txt",
            "/assets/../../secret.txt",
        ] {
            let answer = get(port, path);
            assert!(!answer.contains("not served"), "{path}: {answer}");
        }
        assert!(get(port, "/settings/policy").ends_with(INDEX));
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
