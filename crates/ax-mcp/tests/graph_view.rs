//! `ax_graph`: the graph the admin's Architecture map draws
//! (docs/specs/architecture-restore). Runs on a real index of a temp project.

use ax_mcp::graph_view;
use ax_mcp::tools::ToolHandler;
use serde_json::{json, Value};

async fn indexed_project(root: &std::path::Path) -> ax_core::Ax {
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/lib.rs"),
        "pub fn load_config() -> u32 { parse_line() + read_file() }\n\
         pub fn parse_line() -> u32 { read_file() }\n\
         pub fn read_file() -> u32 { 1 }\n\
         pub fn run() -> u32 { load_config() + parse_line() }\n",
    )
    .unwrap();
    let mut ax = ax_core::Ax::init(root).await.expect("init ax project");
    ax.index_all(
        ax_extraction::orchestrator::IndexOptions {
            quiet: true,
            ..Default::default()
        },
        None,
    )
    .await
    .expect("index project");
    ax
}

fn names(v: &Value) -> Vec<String> {
    v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn slice_returns_top_nodes_with_communities_and_edges_between_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut ax = indexed_project(dir.path()).await;

    let all = graph_view::tool(&mut ax, json!({})).await.expect("slice");
    let got = names(&all);
    for f in ["load_config", "parse_line", "read_file", "run"] {
        assert!(got.contains(&f.to_string()), "{f} missing from {got:?}");
    }
    // Communities are computed on first use.
    assert!(all["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["community_id"].as_i64().unwrap() >= 0));
    // Degree order: read_file has the most semantic edges.
    let degrees: Vec<i64> = all["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["degree"].as_i64().unwrap())
        .collect();
    assert!(
        degrees.windows(2).all(|w| w[0] >= w[1]),
        "not ordered by degree: {degrees:?}"
    );
    let ids: std::collections::HashSet<&str> = all["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect();
    let edges = all["edges"].as_array().unwrap();
    assert!(!edges.is_empty());
    for e in edges {
        assert!(
            ids.contains(e["source"].as_str().unwrap())
                && ids.contains(e["target"].as_str().unwrap())
        );
        assert_ne!(e["kind"], "contains");
    }
    assert_eq!(all["truncated"], false);

    let two = graph_view::tool(&mut ax, json!({ "action": "slice", "limit": 2 }))
        .await
        .unwrap();
    assert_eq!(two["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(two["truncated"], true);
}

#[tokio::test]
async fn node_detail_export_domain_and_errors() {
    let dir = tempfile::tempdir().unwrap();
    let mut ax = indexed_project(dir.path()).await;
    let all = graph_view::tool(&mut ax, json!({})).await.unwrap();
    let id = all["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "parse_line")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let d = graph_view::tool(&mut ax, json!({ "action": "node", "id": id }))
        .await
        .unwrap();
    assert_eq!(d["node"]["name"], "parse_line");
    let callers: Vec<&str> = d["callers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    let callees: Vec<&str> = d["callees"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(
        callers.contains(&"load_config") && callers.contains(&"run"),
        "{callers:?}"
    );
    assert!(callees.contains(&"read_file"), "{callees:?}");
    // Source comes from the source store with the original ±3 lines of context.
    let lines = d["source"]["lines"].as_array().expect("source lines");
    assert!(lines
        .iter()
        .any(|l| l["text"].as_str().unwrap().contains("fn parse_line")));
    assert_eq!(d["source"]["from"], 1);

    let mm = graph_view::tool(
        &mut ax,
        json!({ "action": "export", "format": "mermaid", "limit": 10 }),
    )
    .await
    .unwrap();
    assert_eq!(mm["filename"], "graph.mmd");
    assert!(mm["content"].as_str().unwrap().contains("parse_line"));
    let js = graph_view::tool(&mut ax, json!({ "action": "export", "format": "json" }))
        .await
        .unwrap();
    let parsed: Value = serde_json::from_str(js["content"].as_str().unwrap()).unwrap();
    assert!(parsed["nodes"].is_array());
    assert!(
        graph_view::tool(&mut ax, json!({ "action": "export", "format": "html" }))
            .await
            .is_err()
    );

    // Without a saved overlay ax builds one from the index: `run` is called by
    // nothing and calls two functions, so it is the entry point of `root`.
    let domain = graph_view::tool(&mut ax, json!({ "action": "domain" }))
        .await
        .unwrap();
    assert_eq!(domain["generated"], true, "{domain}");
    let names = |kind: &str| -> Vec<String> {
        domain["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["kind"] == kind)
            .map(|n| n["name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names("domain"), ["root"], "{domain}");
    assert!(names("flow").contains(&"run".to_string()), "{domain}");
    let nodes = domain["nodes"].as_array().unwrap();
    let run = nodes
        .iter()
        .find(|n| n["kind"] == "flow" && n["name"] == "run")
        .unwrap();
    let mut steps: Vec<(f64, &str)> = domain["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "flow_step" && e["source"] == run["id"])
        .map(|e| {
            let step = nodes.iter().find(|n| n["id"] == e["target"]).unwrap();
            (e["order"].as_f64().unwrap(), step["name"].as_str().unwrap())
        })
        .collect();
    steps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let names: Vec<&str> = steps.iter().map(|s| s.1).collect();
    assert_eq!(
        names,
        ["load_config", "parse_line"],
        "steps in call order: {domain}"
    );
    let again = graph_view::tool(&mut ax, json!({ "action": "domain" }))
        .await
        .unwrap();
    assert_eq!(again, domain, "the same index gives the same overlay");

    let recent = graph_view::tool(&mut ax, json!({ "action": "recent", "since": 0 }))
        .await
        .unwrap();
    assert!(recent["nodes"].is_array());

    assert!(
        graph_view::tool(&mut ax, json!({ "action": "node", "id": "nope" }))
            .await
            .is_err()
    );
    assert!(graph_view::tool(&mut ax, json!({ "action": "as_of" }))
        .await
        .is_err());
    assert!(
        graph_view::tool(&mut ax, json!({ "action": "slice", "origin": "../x" }))
            .await
            .is_err()
    );
    assert!(graph_view::tool(&mut ax, json!({ "action": "bogus" }))
        .await
        .is_err());

    // Wired into the catalog and the dispatcher.
    let listed = ToolHandler::list_tools(false).await;
    let tool = listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "ax_graph");
    assert!(tool.is_some() || std::env::var("AX_MCP_TOOLS").is_err());
    let via = ToolHandler::call_tool(&mut ax, "ax_graph", json!({ "limit": 3 }))
        .await
        .expect("dispatch");
    let text = serde_json::to_string(&via).unwrap();
    assert!(text.contains("total_nodes"), "{text}");
}

#[tokio::test]
async fn a_saved_overlay_with_flows_wins_and_a_broken_one_falls_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut ax = indexed_project(dir.path()).await;
    let file = dir.path().join(".ax/domain-graph.json");

    // A broken file (the old init seed's self-loop) falls back, with a note.
    std::fs::write(&file, r#"{"version":1,"nodes":[{"id":"a","kind":"domain","name":"A"}],"edges":[{"source":"a","target":"a","kind":"references"}]}"#).unwrap();
    let broken = graph_view::tool(&mut ax, json!({ "action": "domain" }))
        .await
        .unwrap();
    assert_eq!(broken["generated"], true);
    assert!(
        broken["note"].as_str().unwrap().contains("self-loop"),
        "{broken}"
    );

    // Domains without flows (the responsibility seed) are not a curated map.
    std::fs::write(
        &file,
        r#"{"version":1,"nodes":[{"id":"a","kind":"domain","name":"A"}],"edges":[]}"#,
    )
    .unwrap();
    let seed = graph_view::tool(&mut ax, json!({ "action": "domain" }))
        .await
        .unwrap();
    assert_eq!(seed["generated"], true);
    assert!(seed.get("note").is_none());

    // A saved map with flows is shown as saved.
    std::fs::write(&file, r#"{"version":1,"nodes":[{"id":"d","kind":"domain","name":"Billing"},{"id":"f","kind":"flow","name":"Pay"}],"edges":[{"source":"d","target":"f","kind":"contains_flow"}]}"#).unwrap();
    let saved = graph_view::tool(&mut ax, json!({ "action": "domain" }))
        .await
        .unwrap();
    assert!(saved.get("generated").is_none(), "{saved}");
    assert_eq!(saved["nodes"][0]["name"], "Billing");
}
