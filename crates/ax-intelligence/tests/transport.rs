//! The real transport against a listener on this machine. No request leaves it.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

use ax_intelligence::credentials::Secret;
use ax_intelligence::endpoint::{self, Pinned, SystemResolver};
use ax_intelligence::provider::http::{
    status_error, HttpRequest, HttpResponse, ReqwestTransport, Transport,
};
use ax_intelligence::IntelligenceError;
use serde_json::json;

const CANARY: &str = "sk-CANARY-7f3a9c0b1d2e4f56a7b8";

/// Serve one canned response and hand back the raw request it received.
fn serve(response: String) -> (u16, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buffer = vec![0u8; 65_536];
            let mut seen = Vec::new();
            loop {
                let n = stream.read(&mut buffer).unwrap_or(0);
                if n == 0 {
                    break;
                }
                seen.extend_from_slice(&buffer[..n]);
                let text = String::from_utf8_lossy(&seen).to_string();
                if let Some(head_end) = text.find("\r\n\r\n") {
                    let length = text
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if seen.len() >= head_end + 4 + length {
                        break;
                    }
                }
            }
            let _ = stream.write_all(response.as_bytes());
            let _ = sender.send(String::from_utf8_lossy(&seen).to_string());
        }
    });
    (port, receiver)
}

fn http(status: &str, extra: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n{extra}\r\n{body}", body.len())
}

fn request() -> HttpRequest {
    HttpRequest {
        method: "POST",
        path: "/v1/chat".into(),
        headers: vec![("x-version".into(), "1".into())],
        secret_headers: vec![(
            "authorization".into(),
            Secret::new(format!("Bearer {CANARY}")),
        )],
        body: Some(json!({"model": "m", "messages": []})),
        timeout_ms: 5_000,
    }
}

fn pinned(port: u16) -> Pinned {
    endpoint::validate(
        &format!("http://127.0.0.1:{port}"),
        true,
        true,
        &SystemResolver,
    )
    .unwrap()
}

#[tokio::test]
async fn the_request_goes_to_the_pinned_address_with_its_headers_and_body() {
    let (port, seen) = serve(http("200 OK", "", "{\"ok\":true}"));
    // The host name does not exist; only the pin makes this reachable.
    let mut pin = pinned(port);
    pin.host = "provider.invalid".into();
    let response = ReqwestTransport
        .send(request(), &pin, 10_000)
        .await
        .unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.json().unwrap(), json!({"ok": true}));
    assert_eq!(response.header("content-type"), Some("application/json"));
    let raw = seen.recv().unwrap();
    assert!(raw.starts_with("POST /v1/chat HTTP/1.1\r\n"), "{raw}");
    assert!(
        raw.to_ascii_lowercase()
            .contains(&format!("host: provider.invalid:{port}")),
        "{raw}"
    );
    assert!(raw.contains(&format!("authorization: Bearer {CANARY}")));
    assert!(raw.contains("x-version: 1"));
    assert!(raw.ends_with("{\"messages\":[],\"model\":\"m\"}"), "{raw}");
}

#[tokio::test]
async fn c7_a_redirect_is_not_followed() {
    let (elsewhere, elsewhere_seen) = serve(http("200 OK", "", "{}"));
    let (port, _seen) = serve(http(
        "302 Found",
        &format!("location: http://127.0.0.1:{elsewhere}/steal\r\n"),
        "",
    ));
    let response = ReqwestTransport
        .send(request(), &pinned(port), 10_000)
        .await
        .unwrap();
    assert_eq!(response.status, 302);
    assert_eq!(
        status_error(&response),
        Some(IntelligenceError::ProviderUnavailable)
    );
    assert!(
        elsewhere_seen
            .recv_timeout(std::time::Duration::from_millis(300))
            .is_err(),
        "the credential did not travel to the redirect target"
    );
}

#[tokio::test]
async fn e10_a_response_above_the_cap_is_cut_off() {
    let big = format!("{{\"text\":\"{}\"}}", "x".repeat(5_000));
    let (port, _seen) = serve(http("200 OK", "", &big));
    assert_eq!(
        ReqwestTransport
            .send(request(), &pinned(port), 1_000)
            .await
            .unwrap_err(),
        IntelligenceError::TooLarge
    );
    // Without a declared length the cap still holds.
    let (port, _seen) = serve(format!("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n{big}"));
    assert_eq!(
        ReqwestTransport
            .send(request(), &pinned(port), 1_000)
            .await
            .unwrap_err(),
        IntelligenceError::TooLarge
    );
}

#[tokio::test]
async fn an_unreachable_or_slow_provider_is_unavailable_or_timeout() {
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    assert_eq!(
        ReqwestTransport
            .send(request(), &pinned(closed), 1_000)
            .await
            .unwrap_err(),
        IntelligenceError::ProviderUnavailable
    );
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut slow = request();
    slow.timeout_ms = 150;
    let error = ReqwestTransport
        .send(slow, &pinned(silent.local_addr().unwrap().port()), 1_000)
        .await
        .unwrap_err();
    assert_eq!(error, IntelligenceError::Timeout);
}

fn status(code: u16, headers: &[(&str, &str)]) -> Option<IntelligenceError> {
    status_error(&HttpResponse {
        status: code,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: format!("{{\"error\":\"{CANARY}\"}}").into_bytes(),
    })
}

#[test]
fn c2_every_status_has_one_meaning_and_carries_nothing_of_the_response() {
    assert_eq!(status(200, &[]), None);
    assert_eq!(status(204, &[]), None);
    let cases = [
        (301, "provider_unavailable"),
        (307, "provider_unavailable"),
        (400, "request_rejected"),
        (401, "auth_failed"),
        (403, "permission_denied"),
        (404, "model_not_found"),
        (408, "timeout"),
        (413, "too_large"),
        (422, "request_rejected"),
        (429, "rate_limited"),
        (500, "provider_unavailable"),
        (502, "provider_unavailable"),
        (503, "provider_overloaded"),
        (504, "provider_unavailable"),
        (529, "provider_overloaded"),
    ];
    for (code, expected) in cases {
        let error = status(code, &[("x-request-key", CANARY)]).unwrap();
        assert_eq!(error.code(), expected, "{code}");
        assert!(!format!("{error} {error:?}").contains("CANARY"), "{code}");
    }
    assert_eq!(
        status(429, &[("retry-after", "2")]),
        Some(IntelligenceError::RateLimited {
            retry_after_ms: Some(2_000)
        })
    );
    assert_eq!(
        status(429, &[("retry-after", "0.5")]),
        Some(IntelligenceError::RateLimited {
            retry_after_ms: Some(500)
        })
    );
    assert_eq!(
        status(429, &[("retry-after", "2"), ("retry-after-ms", "150")]),
        Some(IntelligenceError::RateLimited {
            retry_after_ms: Some(150)
        })
    );
    assert_eq!(
        status(429, &[("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT")]),
        Some(IntelligenceError::RateLimited {
            retry_after_ms: None
        })
    );
    assert_eq!(
        status(429, &[]),
        Some(IntelligenceError::RateLimited {
            retry_after_ms: None
        })
    );
}

#[test]
fn a_body_that_is_not_json_is_malformed_without_echoing_it() {
    let response = HttpResponse {
        status: 200,
        headers: vec![],
        body: format!("<html>{CANARY}</html>").into_bytes(),
    };
    let error = response.json().unwrap_err();
    assert_eq!(error.code(), "malformed_response");
    assert!(!format!("{error} {error:?}").contains("CANARY"));
    assert!(
        !format!("{:?}", request()).contains("CANARY"),
        "a request prints its credential as a mask"
    );
}
