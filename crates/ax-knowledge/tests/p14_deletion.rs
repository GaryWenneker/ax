//! The P14 deletion contract end to end, model-free (AX-SPEC-INTELLIGENCE-001
//! P14.G and H; plan decisions 3 and 4, finding F05; round P14-R09).
//!
//! A verified memory feeds a record, a reflection and a built dataset. The
//! memory is purged through the real ax-memory write path, and then:
//!
//! 1. every read (`show`, `list`, `dataset_show`) hides what was derived
//!    from it before any consolidation ran (read-time source check);
//! 2. `sweep` invalidates the record, revokes the dataset, deletes its
//!    items, passes the revoked dataset to the adapter step and reports the
//!    model step as deferred (OD-26);
//! 3. `affected` finds nothing that still depends on the memory;
//! 4. restoring an older copy of the knowledge store (a rollback) cannot
//!    bring the statement back: reads hide it and the next run invalidates
//!    it again.
//!
//! The adapter step here is a recording fake: ax-knowledge keeps no
//! ax-training dependency (ax-training depends on ax-knowledge). The real
//! step on stub-trainer adapters is tested in
//! `crates/ax-training/tests/p14_artifacts.rs` and in ax-mcp.
//!
//! P14-AC01 (revocation), P14-AC03 (model-free analogue: invalidated records
//! hold no text, revoked datasets hold no items, revoked adapters are
//! marked). Learned answers about deleted knowledge, model rollback and
//! inference after revocation are NOT_APPLICABLE: no model exists (OD-26).
//!
//! Nothing here touches the machine's home directory: the service gets
//! explicit [`Locations`].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ax_db::Database;
use ax_knowledge::service::{
    self, AdapterStep, AdapterSweep, ListOptions, Locations, ServiceCaller, MAX_SHOWN_ITEMS,
    SWEEP_MODEL_STEP,
};
use ax_knowledge::{
    resolve_project_key, DatasetState, KnowledgeRecord, KnowledgeStatus, ProjectKey, Result,
    RunOptions,
};
use serde_json::json;
use sqlx::SqlitePool;
use tempfile::TempDir;

/// Verified decision memories without a title (the statement is the body),
/// enough for a dataset build. `m-store` is the one that is purged.
const ELIGIBLE: [(&str, &str); 6] = [
    (
        "m-store",
        "The reflections store lives beside the knowledge store on this machine",
    ),
    (
        "m-manifest",
        "Dataset manifests list every item hash together with its lineage",
    ),
    (
        "m-shares",
        "Partition shares come from a seeded hash of the group id",
    ),
    (
        "m-lock",
        "The build lock keeps one dataset build per project at a time",
    ),
    (
        "m-revoked",
        "Revoked datasets keep their manifest while their items files are deleted",
    ),
    (
        "m-templates",
        "Template answers are rendered from verified statements without a model",
    ),
];

const PURGED: &str = "m-store";

struct Fixture {
    dir: TempDir,
    db: Database,
    locations: Locations,
}

impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join(".ax")).expect("project");
        let db = Database::open(&root.join(".ax").join("ax.db"))
            .await
            .expect("ax.db");
        let locations = Locations {
            machine_config: Some(dir.path().join("config.json")),
            learned_memory_root: Some(dir.path().join("home").join("learned-memory")),
        };
        let config = json!({
            "memoryProviders": { "enabled": true, "providers": { "learned": true } }
        });
        std::fs::write(
            dir.path().join("config.json"),
            serde_json::to_vec(&config).expect("json"),
        )
        .expect("config");
        Self { dir, db, locations }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("project")
    }

    fn pool(&self) -> &SqlitePool {
        self.db.pool()
    }

    async fn eligible(&self) {
        for (n, (id, body)) in ELIGIBLE.iter().enumerate() {
            sqlx::query(
                "INSERT INTO memories
                   (id, kind, title, body, tags, source, created_at, updated_at,
                    status, enabled, trust_level, instruction_like, author)
                 VALUES (?1, 'decision', '', ?2, '[]', 'manual', ?3, ?3,
                         'active', 1, 'trusted', 0, '')",
            )
            .bind(*id)
            .bind(*body)
            .bind(10 + n as i64)
            .execute(self.pool())
            .await
            .expect("insert memory");
        }
    }

    async fn consolidate(&self) -> service::ConsolidateResult {
        service::consolidate_in(
            &self.locations,
            &self.root(),
            self.pool(),
            RunOptions::default(),
            &ServiceCaller::local(),
        )
        .await
        .expect("consolidate")
    }

    async fn build(&self) -> String {
        let built = service::dataset_build_in(
            &self.locations,
            &self.root(),
            self.pool(),
            None,
            false,
            &ServiceCaller::local(),
        )
        .await
        .expect("build");
        built.outcome.dataset_version.expect("a built dataset")
    }

    async fn key(&self) -> ProjectKey {
        // The identity exists after the first consolidation, so this reads it.
        resolve_project_key(self.pool(), None, &self.root())
            .await
            .expect("key")
    }

    async fn knowledge_dir(&self) -> PathBuf {
        let key = self.key().await;
        self.locations.knowledge_dir(&key).expect("knowledge dir")
    }

    async fn listed(&self) -> service::ListResult {
        service::list_in(
            &self.locations,
            &self.root(),
            self.pool(),
            &ListOptions {
                limit: 200,
                ..ListOptions::default()
            },
            &ServiceCaller::local(),
        )
        .await
        .expect("list")
    }

    async fn show(&self, knowledge_id: &str) -> KnowledgeRecord {
        service::show_in(
            &self.locations,
            &self.root(),
            self.pool(),
            knowledge_id,
            &ServiceCaller::local(),
        )
        .await
        .expect("show")
        .record
    }

    async fn dataset_state(&self, version: &str) -> (DatasetState, bool) {
        let entry = service::dataset_list_in(
            &self.locations,
            &self.root(),
            self.pool(),
            &ServiceCaller::local(),
        )
        .await
        .expect("dataset list")
        .datasets
        .into_iter()
        .find(|entry| entry.dataset_version == version)
        .expect("listed");
        (entry.state, entry.items_present)
    }

    async fn affected(&self, adapters: &Adapters) -> service::AffectedResult {
        service::affected_in(
            &self.locations,
            &self.root(),
            self.pool(),
            &format!("memory:{PURGED}"),
            Some(adapters),
            &ServiceCaller::local(),
        )
        .await
        .expect("affected")
    }
}

/// A draft adapter per dataset, marked revoked when `revoke` is called with
/// that dataset: the shape of the ax-training step, without ax-training.
#[derive(Default)]
struct Adapters {
    revoked: Mutex<BTreeSet<String>>,
    calls: Mutex<Vec<(BTreeSet<String>, bool)>>,
}

fn adapter_of(dataset: &str) -> String {
    format!("adp_{dataset}")
}

impl AdapterStep for Adapters {
    fn adapters_for(
        &self,
        _project: &ProjectKey,
        datasets: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        let revoked = self.revoked.lock().expect("revoked");
        Ok(datasets
            .iter()
            .map(|dataset: &String| adapter_of(dataset.as_str()))
            .filter(|adapter: &String| !revoked.contains(adapter))
            .collect())
    }

    fn revoke(
        &self,
        _project: &ProjectKey,
        datasets: &BTreeSet<String>,
        dry_run: bool,
    ) -> Result<AdapterSweep> {
        self.calls
            .lock()
            .expect("calls")
            .push((datasets.clone(), dry_run));
        let mut revoked = self.revoked.lock().expect("revoked");
        let mut sweep = AdapterSweep::default();
        for dataset in datasets {
            let adapter = adapter_of(dataset.as_str());
            if revoked.contains(&adapter) {
                sweep.already_revoked += 1;
                continue;
            }
            if !dry_run {
                revoked.insert(adapter.clone());
            }
            sweep.revoked.push(adapter);
        }
        Ok(sweep)
    }
}

fn record_with<'a>(records: &'a [KnowledgeRecord], text: &str) -> &'a KnowledgeRecord {
    records
        .iter()
        .find(|record| {
            record
                .statement
                .as_deref()
                .is_some_and(|statement| statement.contains(text))
        })
        .unwrap_or_else(|| panic!("no record with {text}"))
}

fn assert_hidden(record: &KnowledgeRecord) {
    assert_eq!(record.status, KnowledgeStatus::Invalidated, "{record:?}");
    assert!(record.statement.is_none(), "{record:?}");
    assert!(!record.training_eligible, "{record:?}");
}

/// Every regular file of `from` copied into `to` (a store snapshot taken
/// while no connection is open: the stores close after each service call).
fn copy_files(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("snapshot dir");
    for entry in std::fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("entry");
        if entry.file_type().expect("type").is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name())).expect("copy");
        }
    }
}

fn replace_files(dir: &Path, with: &Path) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let entry = entry.expect("entry");
        if entry.file_type().expect("type").is_file() {
            std::fs::remove_file(entry.path()).expect("remove");
        }
    }
    copy_files(with, dir);
}

#[tokio::test]
async fn purge_hides_then_sweep_revokes_and_rollback_cannot_reactivate() {
    let f = Fixture::new().await;
    let adapters = Adapters::default();
    let statement = ELIGIBLE[0].1;
    f.eligible().await;
    f.consolidate().await;
    let version = f.build().await;

    let before = f.listed().await;
    let gone = record_with(&before.records, statement).knowledge_id.clone();
    assert_eq!(before.stale_sources, 0);
    let depends = f.affected(&adapters).await;
    assert_eq!(depends.records, vec![gone.clone()]);
    assert!(!depends.reflections.is_empty());
    assert_eq!(depends.datasets, vec![version.clone()]);
    assert_eq!(depends.adapters, vec![adapter_of(&version)]);

    // A copy of the knowledge store as it was before the purge: what a
    // backup or a rollback would bring back.
    let snapshot = f.dir.path().join("knowledge-before-purge");
    let knowledge_dir = f.knowledge_dir().await;
    copy_files(&knowledge_dir, &snapshot);

    // 1. The purge (tombstone, row gone), through the real write path.
    assert!(ax_memory::store::purge_memory(f.pool(), PURGED)
        .await
        .expect("purge"));

    // 2. Reads hide the statement before any consolidation ran.
    assert_hidden(&f.show(&gone).await);
    let listed = f.listed().await;
    assert!(listed.stale_sources >= 1);
    assert_hidden(
        listed
            .records
            .iter()
            .find(|record| record.knowledge_id == gone)
            .expect("still listed"),
    );
    let text = serde_json::to_string(&listed).expect("json");
    assert!(!text.contains(statement), "{text}");
    let shown = service::dataset_show_in(
        &f.locations,
        &f.root(),
        f.pool(),
        &version,
        MAX_SHOWN_ITEMS,
        &ServiceCaller::local(),
    )
    .await
    .expect("dataset show");
    assert!(shown
        .items
        .iter()
        .all(|item| !item.evidence_ids.contains(&gone)));
    let text = serde_json::to_string(&shown).expect("json");
    assert!(!text.contains(statement), "{text}");

    // 3. sweep: consolidate, revoke the dataset and delete its items, mark
    //    the adapter, purge and vacuum. The model step is deferred.
    let swept = service::sweep_in(
        &f.locations,
        &f.root(),
        f.pool(),
        false,
        Some(&adapters),
        &ServiceCaller::local(),
    )
    .await
    .expect("sweep");
    assert!(!swept.dry_run);
    assert!(swept.consolidate.as_ref().expect("step 1").invalidated >= 1);
    let regeneration = swept.regeneration.as_ref().expect("step 2");
    assert_eq!(regeneration.datasets_revoked, vec![version.clone()]);
    assert!(regeneration.item_dirs_deleted >= 1);
    assert_eq!(
        swept.adapters.as_ref().map(|step| step.revoked.clone()),
        Some(vec![adapter_of(&version)])
    );
    assert!(swept.vacuum.is_some());
    assert_eq!(swept.model, SWEEP_MODEL_STEP);
    assert_eq!(SWEEP_MODEL_STEP, "deferred (OD-26)");
    let text = serde_json::to_string(&swept).expect("json");
    for (_, body) in ELIGIBLE {
        assert!(!text.contains(body), "sweep answers counts and ids: {text}");
    }
    assert_eq!(
        f.dataset_state(&version).await,
        (DatasetState::Revoked, false)
    );
    assert_hidden(&f.show(&gone).await);

    // 4. Nothing depends on the purged memory any more.
    let after = f.affected(&adapters).await;
    assert!(after.records.is_empty(), "{after:?}");
    assert!(after.reflections.is_empty(), "{after:?}");
    assert!(after.datasets.is_empty(), "{after:?}");
    assert!(after.adapters.is_empty(), "{after:?}");
    assert!(after.adapters_checked);

    // 5. Rollback: the store as it was before the purge comes back. Reads
    //    still hide the statement (its source is gone), and the next run
    //    invalidates it again; a second run keeps it invalidated.
    replace_files(&knowledge_dir, &snapshot);
    assert_hidden(&f.show(&gone).await);
    let run = f.consolidate().await;
    assert!(run.report.invalidated >= 1, "{:?}", run.report);
    assert_hidden(&f.show(&gone).await);
    f.consolidate().await;
    assert_hidden(&f.show(&gone).await);
    let text = serde_json::to_string(&f.listed().await).expect("json");
    assert!(!text.contains(statement), "{text}");
    assert!(f.affected(&adapters).await.records.is_empty());
    // The revoked dataset stays revoked; a sweep revokes nothing new and
    // finds the adapter already marked.
    let again = service::sweep_in(
        &f.locations,
        &f.root(),
        f.pool(),
        false,
        Some(&adapters),
        &ServiceCaller::local(),
    )
    .await
    .expect("second sweep");
    assert!(again
        .regeneration
        .as_ref()
        .expect("regeneration")
        .datasets_revoked
        .is_empty());
    let adapter_step = again.adapters.as_ref().expect("adapter step");
    assert!(adapter_step.revoked.is_empty());
    assert_eq!(adapter_step.already_revoked, 1);
    assert_eq!(
        f.dataset_state(&version).await,
        (DatasetState::Revoked, false)
    );
}

/// A dry run of `sweep` after a purge changes nothing: the dataset stays
/// built with its items, the adapter is not marked, and reads still hide
/// the purged statement.
#[tokio::test]
async fn a_dry_sweep_writes_nothing_and_reads_still_hide() {
    let f = Fixture::new().await;
    let adapters = Adapters::default();
    let statement = ELIGIBLE[0].1;
    f.eligible().await;
    f.consolidate().await;
    let version = f.build().await;
    let gone = record_with(&f.listed().await.records, statement)
        .knowledge_id
        .clone();
    assert!(ax_memory::store::purge_memory(f.pool(), PURGED)
        .await
        .expect("purge"));

    let dry = service::sweep_in(
        &f.locations,
        &f.root(),
        f.pool(),
        true,
        Some(&adapters),
        &ServiceCaller::local(),
    )
    .await
    .expect("dry sweep");
    assert!(dry.dry_run);
    assert_eq!(dry.vacuum, None);
    assert_eq!(dry.model, SWEEP_MODEL_STEP);
    assert!(adapters.revoked.lock().expect("revoked").is_empty());
    assert!(adapters
        .calls
        .lock()
        .expect("calls")
        .iter()
        .all(|(_, dry_run)| *dry_run));
    assert_eq!(f.dataset_state(&version).await, (DatasetState::Built, true));
    assert_hidden(&f.show(&gone).await);
}
