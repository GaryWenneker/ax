//! The preflight regression set (tests/fixtures/preflight-eval.json) against
//! the repository's own rules and skills: real prompts get the rules and
//! skills that concern them, never the ones that do not, and stay under the
//! noise ceiling. `ax preflight --eval` runs the same file.
use std::path::Path;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

#[tokio::test]
async fn real_prompts_get_the_policy_that_concerns_them_and_little_noise() {
    let base = std::env::temp_dir().join(format!("ax-preflight-eval-{}", std::process::id()));
    std::fs::create_dir_all(base.join("home")).unwrap();
    std::env::set_var("AX_HOME_DIR", base.join("home"));
    std::env::set_var("AX_USAGE_DB", base.join("usage.db"));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    copy_dir(&repo.join(".agents/rules"), &root.join(".agents/rules"));
    copy_dir(&repo.join(".agents/skills"), &root.join(".agents/skills"));
    // The approved specs, matched by topic and by the rules that name them.
    copy_dir(&repo.join("docs/specs"), &root.join("docs/specs"));
    let ax = ax_core::Ax::init(root).await.unwrap();
    ax_policy::index_policy(ax.db_pool(), root, true)
        .await
        .unwrap();
    // Approved specs are Vault decisions (what `ax_specs action=decisions
    // apply=true` writes once on an existing project).
    let backfill = ax_mcp::spec_decisions::sync_all(ax.db_pool(), root, true)
        .await
        .unwrap();
    assert!(backfill["created"].as_u64().unwrap() > 0, "{backfill}");
    drop(ax);
    // Open audits like the ones every preflight used to carry.
    let audits = root.join(".ax/skill-audits");
    for name in ["domain", "java-review", "startup"] {
        let dir = root.join(".agents/skills").join(name);
        let report = ax_skill_catalog::audit_directory_present(
            &dir,
            &ax_skill_catalog::SkillPresence {
                project: root,
                roots: &[],
                database_names: &[],
            },
        )
        .unwrap();
        ax_skill_catalog::store_report(&audits, &report).unwrap();
    }
    let raw = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/preflight-eval.json"),
    )
    .unwrap();
    let set: ax_mcp::preflight_eval::EvalSet = serde_json::from_str(&raw).unwrap();
    let results = ax_mcp::preflight_eval::run(root, &set).await.unwrap();
    let report = ax_mcp::preflight_eval::report(&results);
    println!("{report}");
    for r in &results {
        println!("{}: {:?}\n  why: {}", r.name, r.blocks, r.relevance);
    }
    assert!(results.iter().all(|r| r.ok()), "{report}");
}
