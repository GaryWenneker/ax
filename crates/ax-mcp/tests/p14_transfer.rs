//! P14-R09 (AC07, plan decision 12): external transfer is closed and there
//! is no consent switch. One test per transfer path, each asserting the
//! control that closes it:
//!
//! | Path | Control |
//! |---|---|
//! | any purpose, any record | `ax_knowledge::may_transfer` denies |
//! | external training | the config switch is never effective |
//! | training on a Replica | `refuse_on_replica` |
//! | external inference | the provider crate cannot reach learned memory |
//! | graph and history replication | no learned-memory table is replicated |
//! | node replication snapshot | memories, rules, skills and datasets only |
//! | learned artifact sync | a deferred section with no operation |
//! | the tool surface | no action exports, uploads or replicates |
//!
//! The source checks read files of other crates with `include_str!`, the
//! way `upgrade_2026_3_0.rs` reads a fixture of `ax-orchestrator`: the
//! controls they check are private constants or dependency lists.

use ax_knowledge::{
    may_transfer, AccessScope, Classification, Decision, KnowledgeRecord, KnowledgeStatus,
    KnowledgeType, TransferPurpose, VerificationStatus, KNOWLEDGE_SCHEMA_VERSION,
};
use ax_remote_client::capability;
use ax_training::service::{refuse_on_replica, PRIMARY_ROLE, REPLICA_ROLE};
use ax_training::{resolve_training_config, TrainingError};
use serde_json::json;

const PURPOSES: [TransferPurpose; 4] = [
    TransferPurpose::ExternalTraining,
    TransferPurpose::ExternalInference,
    TransferPurpose::Replication,
    TransferPurpose::Export,
];

/// The record most likely to be let through: public, verified, eligible.
fn eligible_record() -> KnowledgeRecord {
    KnowledgeRecord {
        schema_version: KNOWLEDGE_SCHEMA_VERSION,
        knowledge_id: "knw_p14_transfer".into(),
        project_id: "p14".into(),
        knowledge_type: KnowledgeType::Decision,
        statement: Some("The release branch is cut on Thursday".into()),
        source_ids: vec!["memory:p14".into()],
        source_revisions: vec!["blake3:p14".into()],
        verification_status: VerificationStatus::Verified,
        training_eligible: true,
        security_classification: Classification::Public,
        created_at_ms: 0,
        valid_from_ms: 0,
        valid_until_ms: None,
        supersedes: vec![],
        content_hash: "blake3:p14".into(),
        status: KnowledgeStatus::Active,
        status_reason: None,
        quality_flags: vec![],
        access: AccessScope::project("p14"),
    }
}

/// Every purpose is denied for every record, and the reason names the
/// purpose and says the path is closed (there is no switch to open it).
#[test]
fn every_transfer_purpose_is_denied_for_an_eligible_record() {
    let record = eligible_record();
    for purpose in PURPOSES {
        match may_transfer(&record, purpose) {
            Decision::Allowed => panic!("{purpose:?} was allowed"),
            Decision::Denied { reason } => {
                assert!(reason.contains("not permitted"), "{purpose:?}: {reason}");
                assert!(reason.contains("closed"), "{purpose:?}: {reason}");
                assert!(
                    !reason.contains("The release branch"),
                    "{purpose:?}: the reason quotes the statement"
                );
            }
        }
    }
}

/// External training: `allowExternalTraining` in the machine or project
/// config is recorded as asked and never takes effect.
#[test]
fn external_training_cannot_be_switched_on() {
    let on = json!({ "learnedMemory": { "training": { "allowExternalTraining": true } } });
    for (machine, project) in [(Some(&on), None), (None, Some(&on)), (Some(&on), Some(&on))] {
        let loaded = resolve_training_config(machine, project);
        assert!(!loaded.config.allow_external_training);
    }
    let loaded = resolve_training_config(Some(&on), None);
    assert!(loaded.config.external_training_requested);
    assert!(
        loaded
            .warnings
            .iter()
            .any(|w| w.contains("allowExternalTraining") && w.contains("not permitted")),
        "{:?}",
        loaded.warnings
    );
}

/// Training on a Replica (decision 10): refused, and an unknown role is
/// refused too.
#[test]
fn training_is_refused_on_a_replica_and_on_an_unknown_role() {
    for role in [Some(REPLICA_ROLE), Some(" Replica "), None, Some("peer")] {
        let err = refuse_on_replica(role).expect_err("refused");
        assert!(matches!(err, TrainingError::Prohibited(_)), "{role:?}");
        assert_eq!(err.code(), "prohibited");
    }
    assert!(refuse_on_replica(Some(PRIMARY_ROLE)).is_ok());
    assert!(refuse_on_replica(Some("standalone")).is_ok());
}

/// External inference: the crate that talks to remote model providers
/// depends on neither the learned-memory store nor training.
#[test]
fn the_provider_crate_cannot_reach_learned_memory() {
    let manifest = include_str!("../../ax-intelligence/Cargo.toml");
    let dependencies = manifest
        .split("[dependencies]")
        .nth(1)
        .expect("a dependencies table");
    for name in ["ax-knowledge", "ax-training", "ax-memory"] {
        assert!(
            !dependencies.contains(name),
            "ax-intelligence depends on {name}"
        );
    }
}

/// The table names of a `const TABLES: &[&str] = &[ .. ];` list in `source`.
fn table_list(source: &'static str) -> Vec<&'static str> {
    let start = source
        .find("const TABLES: &[&str] = &[")
        .expect("the replicated table list");
    let end = start + source[start..].find("];").expect("end of the list");
    source[start..end].split('"').skip(1).step_by(2).collect()
}

/// Graph and history replication: neither replicated table list (graph and
/// history of `ax.db`; the usage and history tables of the usage database)
/// holds a table of the knowledge, reflections or training job stores, or
/// the replica binding (decision 6). Those stores are separate databases
/// under `~/.ax/learned-memory/`, outside both. The reply caches are
/// replicated by design; a purge clears them (decision 11).
#[test]
fn no_learned_memory_table_is_replicated() {
    let graph = table_list(include_str!("../../ax-db/src/replication.rs"));
    let history = table_list(include_str!("../../ax-usage/src/replication.rs"));
    assert!(graph.contains(&"nodes"), "{graph:?}");
    assert!(history.contains(&"mcp_context_cache"), "{history:?}");
    for tables in [&graph, &history] {
        for table in [
            "ax_replica_binding",
            "knowledge_schema_versions",
            "records",
            "lineage",
            "conflicts",
            "near_duplicates",
            "events",
            "cursors",
            "manifest",
            "reflection_schema_versions",
            "reflections",
            "reflection_evidence",
            "dataset_state",
            "dataset_items",
            "job_schema_versions",
            "jobs",
            "job_events",
        ] {
            assert!(!tables.contains(&table), "{table} is replicated");
        }
        for table in tables.iter() {
            for word in ["knowledge", "learned", "reflection", "dataset", "adapter"] {
                assert!(!table.contains(word), "{table} is replicated");
            }
        }
    }
}

/// Node replication: a snapshot carries memories, rules, skills and the
/// graph datasets, nothing of the learned-memory store.
#[test]
fn a_node_snapshot_carries_no_learned_artifact() {
    let source = include_str!("../../ax-cli/src/server_snapshot.rs");
    assert!(source.contains("pub const MAX_SNAPSHOT_FILES: usize = 4;"));
    for path in [
        "\"state/memories.json\"",
        "\"state/rules.json\"",
        "\"state/skills.json\"",
    ] {
        assert!(source.contains(path), "{path}");
    }
    assert!(include_str!("../../ax-db/src/replication.rs")
        .contains("pub const DATA_PATH: &str = \"state/datasets.json\";"));
    for word in [
        "learned",
        "adapter",
        "revocation.json",
        "ax_knowledge",
        "ax_training",
    ] {
        assert!(!source.contains(word), "the snapshot mentions {word}");
    }
}

/// Learned artifact sync (decision 7): a deferred section with no
/// operation, so nothing can call it.
#[test]
fn learned_artifact_sync_is_deferred_without_an_operation() {
    let section = capability::deferred_section("learned_artifact_replication").expect("section");
    assert_eq!(section.step, "P14.D");
    assert!(section.operations.is_empty());
    assert!(section.reason.contains("OD-26"), "{}", section.reason);
}

/// The tool surface: no learned-memory action exports, uploads, syncs or
/// replicates, and there is no consent action.
#[test]
fn no_learned_memory_action_moves_data_off_the_machine() {
    let names: Vec<&str> = capability::actions::LEARNED_MEMORY_ACTIONS
        .iter()
        .map(|a| a.name)
        .collect();
    assert!(names.contains(&"affected") && names.contains(&"sweep"));
    for name in &names {
        for word in [
            "export", "upload", "sync", "replicat", "push", "share", "transfer", "consent",
        ] {
            assert!(!name.contains(word), "action {name}");
        }
    }
}
