//! P05-C01-A-F02: the in-process tool runtime (`ax preflight`, `ax turn
//! begin` and `ax tool` call `ax_mcp::call_tool`) registers the local
//! principal check before it runs a tool, so a preflight import checks a
//! remote event against its uploader instead of denying it as
//! unverifiable.
//!
//! The check is registered for the whole process, so this binary holds one
//! test only.
use ax_memory::offline::{PrincipalCheck, PrincipalStatus};

#[tokio::test]
async fn an_in_process_tool_call_registers_the_local_principal_check() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = ax_mcp::McpEngine::with_project_root(dir.path().to_path_buf());
    // Arguments that are not an object are refused before any project
    // work; the check is registered before that refusal.
    let refused = ax_mcp::call_tool(&mut engine, "ax_preflight", serde_json::json!("x")).await;
    assert!(
        refused
            .as_ref()
            .is_err_and(|e| e.contains("must be an object")),
        "{refused:?}"
    );
    let other: PrincipalCheck = std::sync::Arc::new(|_principal: String| {
        Box::pin(async move { PrincipalStatus::Active })
            as std::pin::Pin<Box<dyn std::future::Future<Output = PrincipalStatus> + Send>>
    });
    assert!(
        !ax_memory::offline::set_principal_check_if_absent(other),
        "no principal check was registered by the in-process call"
    );
    ax_memory::offline::set_principal_check(None);
}
