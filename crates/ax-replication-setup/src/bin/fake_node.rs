//! Test stand-in for `ax server run --managed`: answers the local control
//! address the way the real service does, and nothing else. Built only with
//! the `test-fake-node` feature; never part of a release.
use std::io::{Read, Write};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // `server apply ...` (a replica's first sync) succeeds at once.
    if args.get(2).map(String::as_str) == Some("apply") {
        return;
    }
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_default()
    };
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(value("--config")).expect("config")).expect("json");
    let control = std::env::var("AX_COMMAND_CENTER_NODE_CONTROL").expect("control");
    let listener = std::net::TcpListener::bind(value("--bind")).expect("bind");
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        // Headers may arrive in several pieces.
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 4096];
        while !bytes.windows(4).any(|w| w == b"\r\n\r\n") && bytes.len() < 16384 {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => bytes.extend_from_slice(&buffer[..read]),
            }
        }
        let request = String::from_utf8_lossy(&bytes).to_string();
        let authorized = request.to_ascii_lowercase().contains(&format!(
            "authorization: bearer {}",
            control.to_ascii_lowercase()
        ));
        let (status, body, stop) = if !authorized {
            ("401 Unauthorized", "{}".to_string(), false)
        } else if request.starts_with("POST /managed/status") {
            (
                "200 OK",
                serde_json::json!({"node_id": config["node_id"], "cluster_id": config["cluster_id"]})
                    .to_string(),
                false,
            )
        } else if request.starts_with("POST /managed/stop") {
            ("200 OK", "{}".to_string(), true)
        } else {
            ("404 Not Found", "{}".to_string(), false)
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.flush();
        if stop {
            return;
        }
    }
}
