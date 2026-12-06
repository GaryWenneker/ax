//! The one place a socket is opened. An adapter builds an [`HttpRequest`] and
//! reads an [`HttpResponse`]; it never sees a client, so a test can put a
//! recording transport in its place.
//!
//! The real transport follows no redirect, connects only to the address that
//! [`crate::endpoint::validate`] checked, and stops reading at the size cap.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use crate::credentials::Secret;
use crate::endpoint::Pinned;
use crate::error::IntelligenceError;

#[derive(Debug)]
pub struct HttpRequest {
    pub method: &'static str,
    /// Path and query under the pinned base URL, starting with `/`.
    pub path: String,
    pub headers: Vec<(String, String)>,
    /// Headers that carry the credential. `Debug` prints a mask.
    pub secret_headers: Vec<(String, Secret)>,
    pub body: Option<Value>,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The body as JSON, or `malformed_response`. The body text is not put
    /// into the error.
    pub fn json(&self) -> Result<Value, IntelligenceError> {
        serde_json::from_slice(&self.body)
            .map_err(|_| IntelligenceError::MalformedResponse("the body is not JSON".into()))
    }
}

#[async_trait]
pub trait Transport: Send + Sync {
    async fn send(
        &self,
        request: HttpRequest,
        pinned: &Pinned,
        max_response_bytes: u64,
    ) -> Result<HttpResponse, IntelligenceError>;
}

/// `retry-after-ms` in milliseconds, or `retry-after` in whole seconds. A
/// date form is not read.
fn retry_after_ms(response: &HttpResponse) -> Option<u64> {
    if let Some(ms) = response
        .header("retry-after-ms")
        .and_then(|value| value.trim().parse::<f64>().ok())
    {
        return Some(ms.max(0.0) as u64);
    }
    response
        .header("retry-after")
        .and_then(|value| value.trim().parse::<f64>().ok())
        .map(|seconds| (seconds.max(0.0) * 1000.0) as u64)
}

/// The failure a status stands for, the same for every provider. `None` for
/// a 2xx. Nothing of the response body or of any header value goes into it.
pub fn status_error(response: &HttpResponse) -> Option<IntelligenceError> {
    Some(match response.status {
        200..=299 => return None,
        // A redirect is never followed: the credential would travel with it.
        300..=399 => IntelligenceError::ProviderUnavailable,
        401 => IntelligenceError::AuthFailed,
        403 => IntelligenceError::PermissionDenied,
        404 => IntelligenceError::ModelNotFound,
        408 => IntelligenceError::Timeout,
        413 => IntelligenceError::TooLarge,
        429 => IntelligenceError::RateLimited {
            retry_after_ms: retry_after_ms(response),
        },
        400..=499 => IntelligenceError::RequestRejected,
        503 | 529 => IntelligenceError::ProviderOverloaded,
        _ => IntelligenceError::ProviderUnavailable,
    })
}

/// reqwest with rustls. One client per call: the pin belongs to the request.
pub struct ReqwestTransport;

#[async_trait]
impl Transport for ReqwestTransport {
    async fn send(
        &self,
        request: HttpRequest,
        pinned: &Pinned,
        max_response_bytes: u64,
    ) -> Result<HttpResponse, IntelligenceError> {
        let timeout = Duration::from_millis(request.timeout_ms.max(1));
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .resolve(&pinned.host, pinned.address)
            .https_only(pinned.scheme == "https")
            .connect_timeout(timeout.min(Duration::from_secs(10)))
            .timeout(timeout)
            .no_proxy()
            .build()
            .map_err(|_| IntelligenceError::ProviderUnavailable)?;
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| IntelligenceError::ProviderUnavailable)?;
        let mut builder = client.request(method, format!("{}{}", pinned.base_url(), request.path));
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        for (name, value) in &request.secret_headers {
            let mut header = reqwest::header::HeaderValue::from_str(value.expose())
                .map_err(|_| IntelligenceError::AuthFailed)?;
            header.set_sensitive(true);
            builder = builder.header(name, header);
        }
        if let Some(body) = &request.body {
            builder = builder.json(body);
        }
        let mut response = builder.send().await.map_err(|error| {
            if error.is_timeout() {
                IntelligenceError::Timeout
            } else {
                IntelligenceError::ProviderUnavailable
            }
        })?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                Some((
                    name.as_str().to_ascii_lowercase(),
                    value.to_str().ok()?.to_string(),
                ))
            })
            .collect();
        if response
            .content_length()
            .is_some_and(|length| length > max_response_bytes)
        {
            return Err(IntelligenceError::TooLarge);
        }
        let mut body = Vec::new();
        loop {
            let chunk = response.chunk().await.map_err(|error| {
                if error.is_timeout() {
                    IntelligenceError::Timeout
                } else {
                    IntelligenceError::ProviderUnavailable
                }
            })?;
            let Some(chunk) = chunk else { break };
            if (body.len() + chunk.len()) as u64 > max_response_bytes {
                return Err(IntelligenceError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}
