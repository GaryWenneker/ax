//! ax.bridge v2: `ax bridge` and the `ax_bridge` MCP tool are one function.
//! The CLI agent comes from `--agent`, the MCP agent from the client name.

mod common;

use common::{ax_command, isolated_home};
use serde_json::{json, Value};

fn ax(root: &std::path::Path, args: &[&str]) -> std::process::Output {
    ax_command()
        .current_dir(root)
        .args(args)
        .output()
        .expect("spawn ax")
}

fn ax_json(root: &std::path::Path, args: &[&str]) -> Value {
    let out = ax(root, args);
    assert!(
        out.status.success(),
        "ax {args:?}\nstdout {}\nstderr {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)))
}

#[tokio::test]
async fn cli_and_mcp_send_read_and_report_the_same_bridge() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(ax(root, &["init"]).status.success());

    // copilot asks through the CLI.
    let sent = ax_json(
        root,
        &[
            "bridge",
            "send",
            "--agent",
            "copilot",
            "--to",
            "claude",
            "--type",
            "task.request",
            "--priority",
            "P1",
            "--payload",
            r#"{"title":"Check the inbox block","goal":"g","acceptance_criteria":["a"],"autonomy":"propose"}"#,
            "--json",
        ],
    );
    assert_eq!(sent["taskId"], "T-001");
    assert_eq!(sent["threadId"], "T-001");

    // claude-code over MCP is the bridge agent claude.
    isolated_home();
    let mut engine = ax_mcp::McpEngine::with_project_root(root.to_path_buf());
    engine.policy_sessions().begin("claude-code");
    let mcp_inbox = ax_mcp::call_tool(&mut engine, "ax_bridge", json!({"action": "inbox"}))
        .await
        .unwrap();
    let cli_inbox = ax_json(root, &["bridge", "inbox", "--agent", "claude", "--json"]);
    assert_eq!(mcp_inbox["agent"], "claude");
    assert_eq!(mcp_inbox["unread"], 1);
    assert_eq!(mcp_inbox, cli_inbox, "inbox differs between MCP and CLI");

    // The preflight of the MCP agent shows the block; the CLI's AX_AGENT does too.
    let preflight = ax_mcp::call_tool(
        &mut engine,
        "ax_preflight",
        json!({"prompt": "what is waiting for me"}),
    )
    .await
    .unwrap();
    let inject = preflight["inject"].as_str().unwrap_or_default();
    assert!(
        inject.contains("<ax_inbox agent=\"claude\" unread=\"1\">"),
        "{inject}"
    );
    assert!(inject.contains("P1 task.request T-001 from copilot: Check the inbox block"));
    assert!(inject.contains("ax bridge inbox for all"));

    // claude accepts over MCP, then both doors show the same thread and tasks.
    let accepted = ax_mcp::call_tool(
        &mut engine,
        "ax_bridge",
        json!({"action": "send", "to": "copilot", "type": "task.accept",
            "inReplyTo": sent["messageId"], "payload": {"task_id": "T-001"}}),
    )
    .await
    .unwrap();
    assert_eq!(accepted["from"], "claude");
    assert_eq!(accepted["threadId"], "T-001");
    let read = ax_mcp::call_tool(
        &mut engine,
        "ax_bridge",
        json!({"action": "read", "message": sent["messageId"]}),
    )
    .await
    .unwrap();
    assert_eq!(read["message"]["from"]["agent"], "copilot");
    assert_eq!(read["readBy"], json!(["claude"]));
    for (action, extra) in [
        ("thread", vec!["T-001"]),
        ("tasks", vec![]),
        ("findings", vec![]),
    ] {
        let mut args = vec!["bridge", action];
        args.extend(extra.iter());
        args.push("--json");
        let cli = ax_json(root, &args);
        let mut call = json!({"action": action});
        if action == "thread" {
            call["thread"] = json!("T-001");
        }
        let mcp = ax_mcp::call_tool(&mut engine, "ax_bridge", call)
            .await
            .unwrap();
        assert_eq!(mcp, cli, "{action} differs between MCP and CLI");
    }
    let tasks = ax_json(root, &["bridge", "tasks", "--json"]);
    assert_eq!(tasks["tasks"][0]["state"], "accepted");

    // Neither door writes approvals.
    let out = ax(
        root,
        &[
            "bridge",
            "send",
            "--agent",
            "user",
            "--to",
            "claude",
            "--type",
            "approval.grant",
            "--payload",
            &json!({"message_id": sent["messageId"]}).to_string(),
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("only AX Admin writes approvals"),
        "{stderr}"
    );
    let err = ax_mcp::call_tool(
        &mut engine,
        "ax_bridge",
        json!({"action": "send", "to": "copilot", "type": "task.move",
            "payload": {"task_id": "T-001", "state": "done"}}),
    )
    .await
    .unwrap_err();
    assert!(err.contains("only AX Admin writes approvals"), "{err}");

    // The gated tool's schema is found by name.
    let schema = ax(root, &["tool", "ax_bridge", "--schema"]);
    assert!(schema.status.success());
    assert!(String::from_utf8_lossy(&schema.stdout).contains("inbox"));
}

#[tokio::test]
async fn push_and_pull_without_a_remote_fail_the_same_way_in_both_doors() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(ax(root, &["init"]).status.success());
    isolated_home();
    std::env::remove_var("AX_BRIDGE_REMOTE");
    std::env::remove_var("AX_BRIDGE_REMOTE_KEY");
    let mut engine = ax_mcp::McpEngine::with_project_root(root.to_path_buf());
    engine.policy_sessions().begin("claude-code");
    for action in ["push", "pull"] {
        let out = ax(root, &["bridge", action]);
        assert!(!out.status.success(), "{action}");
        let cli = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(cli.contains("no ax remote server"), "{cli}");
        assert!(cli.contains("ax mcp remote login"), "{cli}");
        let mcp = ax_mcp::call_tool(&mut engine, "ax_bridge", json!({"action": action}))
            .await
            .unwrap_err();
        assert!(
            mcp.contains("no ax remote server is configured for ax bridge"),
            "{mcp}"
        );
        assert!(mcp.contains("ax mcp remote login"), "{mcp}");
        // A plain-HTTP address that is not this machine is refused before any call.
        let out = ax(
            root,
            &[
                "bridge",
                action,
                "--remote",
                "http://ax.example.com/projects/a/mcp",
            ],
        );
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("HTTPS"),
            "{action}"
        );
    }
    // The session a CLI message is sent from is kept on its thread.
    let sent = ax_json(
        root,
        &[
            "bridge",
            "send",
            "--agent",
            "codex",
            "--session",
            "axs_cli_test",
            "--to",
            "gemini",
            "--type",
            "question.ask",
            "--thread",
            "T-009",
            "--payload",
            r#"{"question":"which branch?"}"#,
            "--json",
        ],
    );
    assert_eq!(sent["session"], "axs_cli_test");
}
