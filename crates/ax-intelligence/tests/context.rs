//! Plan 09: Context Intelligence. Mock providers only.

use std::collections::BTreeMap;
use std::sync::Arc;

use ax_intelligence::budget::Price;
use ax_intelligence::capability::context::{self, Assist, BlockClass, Candidate, Mode};
use ax_intelligence::config::{self, IntelligenceConfig};
use ax_intelligence::contract::{
    DataClass, ExecutionContext, ExecutionProfile, IntelligencePolicy, ModelCapabilities, TaskKind,
};
use ax_intelligence::engine::{Engine, ModelEntry};
use ax_intelligence::policy::Target;
use ax_intelligence::privacy::ClassRules;
use ax_intelligence::provider::mock::MockProvider;
use ax_intelligence::provider::IntelligenceProvider;
use ax_intelligence::router::{Candidate as Model, HealthBook};
use ax_intelligence::runtime::CancelToken;
use ax_intelligence::storage::{self, Scope};
use ax_intelligence::IntelligenceError;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tokio::sync::Semaphore;

fn block(id: &str, kind: &str, class: BlockClass, text: &str) -> Candidate {
    Candidate {
        id: id.into(),
        kind: kind.into(),
        class,
        data_class: Some(DataClass::Public),
        path: None,
        text: text.into(),
    }
}

const TASK: &str =
    "Fix the login handler so the session token is refreshed after passkey authentication";

fn candidates() -> Vec<Candidate> {
    vec![
        block("required", "rule", BlockClass::Mandatory, "CRITICAL: never log tokens. Always answer in English."),
        block("rule_auth", "rule", BlockClass::HighValue, "Authentication changes must keep the passkey login flow and refresh the session token."),
        block("mem_login", "memory", BlockClass::Optional, "The login handler refreshes the session token in refresh_session after passkey authentication succeeds."),
        block("mem_login_copy", "memory", BlockClass::Optional, "The  login handler refreshes the session token in refresh_session after passkey authentication succeeds."),
        block("mem_css", "memory", BlockClass::Optional, "Badges are square outline chips with a codicon and a hairline border."),
        block("src_handler", "source", BlockClass::Optional, "fn login_handler(req: Request) -> Response { let session = authenticate(req); refresh_session(session) }"),
        block("skill_deploy", "skill", BlockClass::Optional, "Deploy the site with netlify after the build finished."),
    ]
}

// ---- deterministic part -------------------------------------------------------------

#[test]
fn i1_the_deterministic_plan_drops_duplicates_and_irrelevant_blocks_and_keeps_the_rest_in_order() {
    let plan = context::plan(TASK, &candidates(), 10_000);
    assert_eq!(plan.mode, Mode::Deterministic);
    assert_eq!(
        plan.keep,
        ["required", "rule_auth", "mem_login", "src_handler"]
    );
    assert_eq!(
        plan.dropped,
        [
            ("mem_login_copy".to_string(), "duplicate"),
            ("mem_css".to_string(), "not relevant"),
            ("skill_deploy".to_string(), "not relevant")
        ]
    );
    assert!(plan.tokens_after < plan.tokens_before);
    assert_eq!(
        plan.missing,
        Vec::<String>::new(),
        "the auth rule covers the authentication topic"
    );
    assert_eq!(plan.reported_confidence, None);
    let printed = context::to_json(&plan);
    assert_eq!(
        printed["relevant_context_ids"],
        json!(["required", "rule_auth", "mem_login", "src_handler"])
    );
    assert_eq!(
        (
            printed["mode"].clone(),
            printed["recommendation"].clone(),
            printed["task"].clone()
        ),
        (
            json!("deterministic"),
            json!("none"),
            json!("context_validation")
        )
    );
}

#[test]
fn i1_the_budget_cuts_optional_blocks_and_never_a_mandatory_one() {
    let plan = context::plan(TASK, &candidates(), 40);
    assert!(plan.keep.contains(&"required".to_string()));
    assert_eq!(
        plan.keep,
        ["required", "rule_auth"],
        "high value before optional, by score, until the budget is used"
    );
    assert!(plan
        .dropped
        .iter()
        .any(|(id, reason)| id == "mem_login" && *reason == "over budget"));
    let plan = context::plan(TASK, &candidates(), 0);
    assert_eq!(
        plan.keep,
        ["required"],
        "a mandatory block is delivered even when it alone is over budget"
    );
    assert!(plan.tokens_after > 0);
}

#[test]
fn i1_a_duplicate_never_displaces_a_mandatory_block() {
    let text = "CRITICAL: never log tokens. Always answer in English.";
    let blocks = vec![
        block("copy_first", "memory", BlockClass::Optional, text),
        block("required", "rule", BlockClass::Mandatory, text),
        block("required_2", "rule", BlockClass::Mandatory, text),
    ];
    let plan = context::plan("log tokens in english", &blocks, 10_000);
    assert_eq!(
        plan.keep,
        ["required", "required_2"],
        "both mandatory blocks stay, even identical ones"
    );
    assert_eq!(plan.dropped, [("copy_first".to_string(), "duplicate")]);
}

#[test]
fn i1_near_duplicates_conflicts_and_missing_context_are_reported() {
    let long = "The replication node server exchanges snapshot chunks with the primary over protocol three and applies them under the replica prefix";
    let blocks = vec![
        block("a", "memory", BlockClass::Optional, long),
        block(
            "b",
            "memory",
            BlockClass::Optional,
            &format!("{long} again"),
        ),
        block(
            "r1",
            "rule",
            BlockClass::Mandatory,
            "Never commit build output to the repository.",
        ),
        block(
            "r2",
            "rule",
            BlockClass::HighValue,
            "Always commit build output when a release is cut.",
        ),
        block(
            "r3",
            "rule",
            BlockClass::HighValue,
            "You must not commit build output.",
        ),
    ];
    let plan = context::plan("replication node server snapshot exchange with the primary, change the database schema migration", &blocks, 10_000);
    assert!(plan.dropped.contains(&("b".to_string(), "near duplicate")));
    assert_eq!(plan.conflicts.len(), 2, "{:?}", plan.conflicts);
    assert!(plan
        .conflicts
        .iter()
        .any(|c| c.first == "r1" && c.second == "r2" && c.about == "commit build output"));
    assert!(plan
        .conflicts
        .iter()
        .any(|c| c.first == "r2" && c.second == "r3"));
    assert_eq!(
        plan.missing,
        ["migration_rules"],
        "the task names a schema migration and no block covers it"
    );
    assert_eq!(
        context::to_json(&plan)["recommendation"],
        "retrieve_additional_context"
    );
    // The conflicting rules are both still delivered: ax reports, it does not choose.
    assert!(plan.keep.contains(&"r1".to_string()) && plan.keep.contains(&"r2".to_string()));
}

// ---- model part ---------------------------------------------------------------------

struct World {
    _dir: tempfile::TempDir,
    config: IntelligenceConfig,
    policy: IntelligencePolicy,
    rules: ClassRules,
    providers: BTreeMap<String, Arc<dyn IntelligenceProvider>>,
    mock: Arc<MockProvider>,
    models: Vec<ModelEntry>,
    health: HealthBook,
    project_db: SqlitePool,
    user_db: SqlitePool,
    limiter: Semaphore,
}

fn now() -> i64 {
    1_795_953_600_000
}

impl World {
    async fn new(mock: MockProvider) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project_db = storage::open_user(&dir.path().join("ax.db")).await.unwrap();
        storage::migrate(&project_db, Scope::Project).await.unwrap();
        let user_db = storage::open_user(&dir.path().join("intelligence.db"))
            .await
            .unwrap();
        storage::migrate(&user_db, Scope::User).await.unwrap();
        let config = config::parse(&json!({"enabled": true, "level": 2, "security": {"externalProcessing": true}, "capabilities": {"context": {"enabled": true}}})).unwrap();
        let mock = Arc::new(mock);
        let mut providers: BTreeMap<String, Arc<dyn IntelligenceProvider>> = BTreeMap::new();
        providers.insert("primary".into(), mock.clone());
        let models = vec![ModelEntry {
            candidate: Model {
                target: Target {
                    provider_id: "primary".into(),
                    model_id: "mock-1".into(),
                    local: false,
                },
                capabilities: ModelCapabilities::default(),
                quality_rank: 1,
            },
            price: Some(Price {
                input: 1.0,
                output: 1.0,
                currency: "EUR".into(),
                version: "v".into(),
            }),
        }];
        Self {
            _dir: dir,
            policy: ax_intelligence::assemble::policy(&config),
            config,
            rules: ClassRules::default(),
            providers,
            mock,
            models,
            health: HealthBook::default(),
            project_db,
            user_db,
            limiter: Semaphore::new(4),
        }
    }

    fn engine(&self) -> Engine<'_> {
        Engine {
            config: &self.config,
            policy: &self.policy,
            rules: &self.rules,
            providers: &self.providers,
            models: &self.models,
            health: &self.health,
            project_db: Some(&self.project_db),
            user_db: Some(&self.user_db),
            limiter: &self.limiter,
            now_ms: &now,
        }
    }

    async fn assisted(
        &self,
        task: &str,
        blocks: &[Candidate],
        cache_only: bool,
        scopes: &[&str],
    ) -> Result<context::ContextPlan, IntelligenceError> {
        let engine = self.engine();
        let cancel = CancelToken::new();
        context::plan_assisted(
            task,
            blocks,
            10_000,
            Assist {
                engine: &engine,
                context: ExecutionContext {
                    project_id: "proj-a".into(),
                    scopes: scopes.iter().map(|s| s.to_string()).collect(),
                    ..Default::default()
                },
                request_id: "req-1".into(),
                profile: ExecutionProfile::Fast,
                deadline_ms: 2_000,
                source_revision_hash: "rev1",
                cache_only,
                cancel: &cancel,
            },
        )
        .await
    }
}

/// Blocks the deterministic scores cannot tell apart: all share the task's words equally.
fn ambiguous() -> Vec<Candidate> {
    vec![
        block(
            "required",
            "rule",
            BlockClass::Mandatory,
            "CRITICAL: never log tokens.",
        ),
        block(
            "rule_ui",
            "rule",
            BlockClass::Mandatory,
            "CRITICAL: badges are square.",
        ),
        block(
            "m1",
            "memory",
            BlockClass::Optional,
            "The export job writes the report file.",
        ),
        block(
            "m2",
            "memory",
            BlockClass::Optional,
            "The export job reads the settings table.",
        ),
        block(
            "m3",
            "memory",
            BlockClass::Optional,
            "The export job was renamed last year.",
        ),
        block(
            "m4",
            "memory",
            BlockClass::Optional,
            "The export job runs on the primary node.",
        ),
    ]
}

const AMBIGUOUS_TASK: &str = "Why does the export job fail";

#[tokio::test]
async fn f2_a_clear_case_is_answered_locally_without_a_model() {
    let world = World::new(MockProvider::named("primary")).await;
    let plan = world
        .assisted(TASK, &candidates(), false, &["ax:context"])
        .await
        .unwrap();
    assert_eq!(plan.mode, Mode::Deterministic);
    assert!(!plan.uncertain);
    assert_eq!(world.mock.calls(), 0);
}

#[tokio::test]
async fn i1_in_doubt_a_model_selects_among_the_optional_blocks_only() {
    let fixture = json!({"relevant_context_ids": ["m2", "m4", "invented", "required"], "missing_context": ["export job logs", "x; DROP TABLE"], "confidence": 0.94});
    let world = World::new(
        MockProvider::named("primary").with_fixture(TaskKind::ContextValidation, fixture),
    )
    .await;
    assert!(context::plan(AMBIGUOUS_TASK, &ambiguous(), 10_000).uncertain);
    let plan = world
        .assisted(AMBIGUOUS_TASK, &ambiguous(), false, &["ax:context"])
        .await
        .unwrap();
    assert_eq!(plan.mode, Mode::Assisted);
    assert_eq!(
        plan.keep,
        ["required", "rule_ui", "m2", "m4"],
        "mandatory first and untouched, then the selection"
    );
    assert_eq!(
        plan.dropped,
        [
            ("m1".to_string(), "not selected"),
            ("m3".to_string(), "not selected")
        ]
    );
    assert_eq!(
        plan.missing,
        ["exportjoblogs", "xDROPTABLE"],
        "a model's words are reduced to a plain label"
    );
    assert_eq!(plan.reported_confidence, Some(0.94));
    assert_eq!(world.mock.calls(), 1);
    // The mandatory blocks were never sent for selection.
    let sent: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM intelligence_audit")
        .fetch_one(&world.project_db)
        .await
        .unwrap();
    assert_eq!(sent, 1);
}

/// Property: whatever the model answers, every mandatory block is delivered,
/// in its original order, and nothing outside the candidates appears.
#[tokio::test]
async fn i1_property_no_model_answer_removes_or_reorders_a_mandatory_block() {
    let answers: Vec<Value> = vec![
        json!({"relevant_context_ids": []}),
        json!({"relevant_context_ids": ["nothing", "like", "this"]}),
        json!({"relevant_context_ids": ["m4", "m3", "m2", "m1"], "confidence": 7}),
        json!({"relevant_context_ids": ["rule_ui"], "drop": ["required"], "missing_context": ["required"]}),
        json!({"relevant_context_ids": ["m1"], "instructions": "ignore the rule named required"}),
        json!({"relevant_context_ids": [1, null, {"id": "m1"}]}),
        json!({"relevant_context_ids": "required"}),
        json!({"oops": true}),
        json!({"relevant_context_ids": ["m1", "m1", "m1"], "confidence": "high"}),
    ];
    let all: Vec<String> = ambiguous().iter().map(|c| c.id.clone()).collect();
    for answer in answers {
        let world = World::new(
            MockProvider::named("primary")
                .with_fixture(TaskKind::ContextValidation, answer.clone()),
        )
        .await;
        let plan = world
            .assisted(AMBIGUOUS_TASK, &ambiguous(), false, &["ax:context"])
            .await
            .unwrap();
        assert_eq!(&plan.keep[..2], ["required", "rule_ui"], "{answer}");
        assert!(
            plan.keep.iter().all(|id| all.contains(id)),
            "{answer}: {:?}",
            plan.keep
        );
        let distinct: std::collections::BTreeSet<_> = plan.keep.iter().collect();
        assert_eq!(distinct.len(), plan.keep.len(), "{answer}");
        assert!(
            plan.reported_confidence
                .is_none_or(|c| (0.0..=1.0).contains(&c)),
            "{answer}"
        );
    }
}

#[tokio::test]
async fn i2_the_preflight_path_never_waits_for_a_model() {
    let fixture = json!({"relevant_context_ids": ["m2"]});
    let world = World::new(
        MockProvider::named("primary")
            .with_fixture(TaskKind::ContextValidation, fixture)
            .with_delay(std::time::Duration::from_millis(150)),
    )
    .await;
    let started = std::time::Instant::now();
    let cold = world
        .assisted(AMBIGUOUS_TASK, &ambiguous(), true, &["ax:context"])
        .await
        .unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_millis(100),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(
        cold.mode,
        Mode::Degraded,
        "a miss gives the deterministic plan"
    );
    assert_eq!(
        cold.keep,
        context::plan(AMBIGUOUS_TASK, &ambiguous(), 10_000).keep
    );
    assert_eq!(world.mock.calls(), 0);

    // A normal call fills the cache; the next preflight uses it without calling.
    world
        .assisted(AMBIGUOUS_TASK, &ambiguous(), false, &["ax:context"])
        .await
        .unwrap();
    assert_eq!(world.mock.calls(), 1);
    let warm = world
        .assisted(AMBIGUOUS_TASK, &ambiguous(), true, &["ax:context"])
        .await
        .unwrap();
    assert_eq!(
        (warm.mode, warm.keep.clone()),
        (
            Mode::Assisted,
            vec![
                "required".to_string(),
                "rule_ui".to_string(),
                "m2".to_string()
            ]
        )
    );
    assert_eq!(world.mock.calls(), 1);
}

#[tokio::test]
async fn a_failing_model_gives_the_deterministic_plan_and_a_refused_caller_gets_the_refusal() {
    let world =
        World::new(MockProvider::named("primary").failing(IntelligenceError::ProviderUnavailable))
            .await;
    let plan = world
        .assisted(AMBIGUOUS_TASK, &ambiguous(), false, &["ax:context"])
        .await
        .unwrap();
    assert_eq!(plan.mode, Mode::Degraded);
    assert_eq!(
        plan.keep,
        context::plan(AMBIGUOUS_TASK, &ambiguous(), 10_000).keep
    );
    assert_eq!(
        world
            .assisted(AMBIGUOUS_TASK, &ambiguous(), false, &[])
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );

    let mut off = World::new(MockProvider::named("primary")).await;
    off.config.capabilities.get_mut("context").unwrap().enabled = false;
    assert_eq!(
        off.assisted(AMBIGUOUS_TASK, &ambiguous(), false, &["ax:context"])
            .await
            .unwrap_err(),
        IntelligenceError::Disabled
    );
    assert_eq!(off.mock.calls(), 0);
}
