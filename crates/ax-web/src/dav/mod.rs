//! WebDAV view of rules, skills, and memories, for opening ax as an Obsidian vault.

mod fs;
pub mod pages;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{Method, StatusCode, Uri};
use axum::response::IntoResponse;
use axum::routing::any;
use axum::Router;
use dav_server::davpath::DavPath;
use dav_server::fakels::FakeLs;
use dav_server::DavHandler;

use crate::workspace_state::WebHub;
use pages::Target;

pub const MAX_PUT_BYTES: usize = 5 * 1024 * 1024;

const PREFIX: &str = "/dav";

/// Routes for `/dav`. Must not sit behind the CORS layer: browsers may not reach it cross-origin.
pub fn router(hub: WebHub) -> Router {
    let readonly = hub.readonly;
    let dav = DavHandler::builder()
        .strip_prefix(PREFIX)
        .locksystem(FakeLs::new())
        .filesystem(Box::new(fs::DavVault::new(hub)))
        .build_handler();
    let handle = move |req: Request| {
        let dav = dav.clone();
        async move {
            if let Some(status) = refuse(&req, readonly) {
                return status.into_response();
            }
            dav.handle(req).await.map(Body::new).into_response()
        }
    };
    Router::new()
        .route(PREFIX, any(handle.clone()))
        .route("/dav/", any(handle.clone()))
        .route("/dav/{*rest}", any(handle))
}

fn is_read(method: &Method) -> bool {
    matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS" | "PROPFIND")
}

/// Vault-relative, percent-decoded path of a request path. `None` if it does not parse.
fn vault_path(raw: &str) -> Option<String> {
    let mut path = DavPath::new(raw).ok()?;
    path.set_prefix(PREFIX).ok()?;
    path.as_rel_ospath().to_str().map(str::to_string)
}

/// The vault root and the area folders. `dav-server` deletes a folder's
/// children before the folder, so these must be refused before it sees the request.
fn is_protected(raw: &str) -> bool {
    vault_path(raw).is_some_and(|p| {
        matches!(
            pages::classify(&p),
            Target::Root | Target::GlobalDir | Target::AreaDir(_)
        )
    })
}

fn is_global_page(raw: &str) -> bool {
    vault_path(raw)
        .is_some_and(|p| matches!(pages::classify(&p), Target::Page(area, _) if area.is_global()))
}

fn refuse(req: &Request, readonly: bool) -> Option<StatusCode> {
    if vault_path(req.uri().path()).is_none() {
        return Some(StatusCode::BAD_REQUEST);
    }
    let method = req.method();
    if is_read(method) {
        return None;
    }
    if readonly {
        return Some(StatusCode::FORBIDDEN);
    }
    if !matches!(method.as_str(), "DELETE" | "MOVE" | "COPY") {
        return None;
    }
    let destination = req
        .headers()
        .get("destination")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<Uri>().ok())
        .map(|u| u.path().to_string());
    let source = req.uri().path();
    let protected = is_protected(source)
        || destination.as_deref().is_some_and(is_protected)
        || (method.as_str() == "COPY" && is_global_page(source));
    protected.then_some(StatusCode::FORBIDDEN)
}
