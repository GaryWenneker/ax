//! Phase 12 slice 12-H: the budget ledger and limit functions of `runs.rs`
//! under mutation testing. Each test pins one behaviour a surviving mutant
//! changed: what a run reserves under a workflow node's limits, a run that
//! lands exactly on a money limit, what the report says of a money limit,
//! which limits a project patch writes, what a removal reports, the
//! validation of the limits of before 11-B, and the agent filter of
//! `list_runs`.

use ax_orchestrator::runs::{
    self, LimitPeriod, LimitScope, LimitsChange, NewRun, PeriodLimits, ProjectLimitsPatch,
    RunLimits, RunState,
};
use ax_orchestrator::settings::{ConfigFiles, ModuleSource};
use ax_orchestrator::{AgentDefinition, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;

struct Fixture {
    dir: tempfile::TempDir,
    pool: SqlitePool,
    registry: Registry,
    files: ConfigFiles,
}

impl Fixture {
    fn machine(&self) -> ax_orchestrator::settings::MachineSettings {
        self.files.status().machine
    }

    /// The orchestration limits stored in the project's `ax.json`.
    fn stored(&self) -> Vec<serde_json::Value> {
        let path = self.dir.path().join("project").join("ax.json");
        let Ok(text) = std::fs::read_to_string(path) else {
            return Vec::new();
        };
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["budget"]["orchestrationLimits"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    /// The stored project limit of `period`, if any.
    fn project(&self, period: &str) -> Option<serde_json::Value> {
        self.stored()
            .into_iter()
            .find(|limit| limit["scope"] == "project" && limit["period"] == period)
    }
}

/// Two agents that reserve $3 each, with the module on, read from real
/// settings files as `ax` reads them.
async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let root = dir.path().join("project");
    std::fs::create_dir_all(home.join(".ax")).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        home.join(".ax").join("config.json"),
        json!({ "orchestration": { "enabled": true } }).to_string(),
    )
    .unwrap();
    let open = |name: &str| {
        SqlitePoolOptions::new().connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
    };
    let global = open("global.db").await.unwrap();
    let pool = open("ax.db").await.unwrap();
    let files = ConfigFiles::new(Some(&home), Some(&root));
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(files.clone().shared())
        .with_runtime("mock");
    for id in ["worker", "other"] {
        let body = json!({ "id": id, "name": id, "vendor": "mock",
                           "budget": { "maxCostUsd": 3.0 } });
        let definition: AgentDefinition = serde_json::from_value(body).unwrap();
        registry
            .create(Scope::Project, definition, "tester")
            .await
            .unwrap();
        registry.set_enabled(id, true).await.unwrap();
    }
    Fixture {
        dir,
        pool,
        registry,
        files,
    }
}

async fn set(f: &Fixture, value: serde_json::Value) {
    let limit = serde_json::from_value(value).unwrap();
    runs::set_limit(&f.pool, &f.files, &limit, "tester")
        .await
        .unwrap();
}

fn run_of(agent: &str) -> NewRun {
    NewRun {
        agent_id: agent.into(),
        prompt: "do it".into(),
        trigger_kind: "manual".into(),
        ..NewRun::default()
    }
}

async fn start(f: &Fixture, new: NewRun) -> runs::Run {
    runs::create_run(&f.registry, new).await.unwrap()
}

async fn reserved(f: &Fixture, run: &runs::Run) -> Option<f64> {
    runs::ledger(&f.pool, &run.id).await.unwrap()[0].reserved_usd
}

async fn patch(f: &Fixture, patch: serde_json::Value) -> ax_orchestrator::Result<()> {
    let patch: ProjectLimitsPatch = serde_json::from_value(patch).unwrap();
    runs::set_project_limits(&f.pool, &f.files, &patch, "tester").await
}

async fn audited(f: &Fixture, action: &str) -> usize {
    runs::audit_trail(&f.pool, 1000)
        .await
        .unwrap()
        .iter()
        .filter(|entry| entry.action == action)
        .count()
}

/// A workflow node's cost limit narrows what its run reserves: the lower
/// of the node's and the agent's, stored with the run (SPEC-10 U2).
#[tokio::test]
async fn a_node_cost_limit_narrows_what_the_run_reserves() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "project", "period": "day", "maxCostUsd": 100 }),
    )
    .await;
    let narrow = RunLimits {
        max_cost_usd: Some(1.0),
        ..RunLimits::default()
    };
    let run = start(
        &f,
        NewRun {
            limits: Some(narrow.clone()),
            ..run_of("worker")
        },
    )
    .await;
    assert_eq!(run.state, RunState::Queued);
    assert_eq!(reserved(&f, &run).await, Some(1.0), "the node's $1, not $3");
    let stored = runs::get_run(&f.pool, &run.id).await.unwrap();
    assert_eq!(stored.limits, Some(narrow));
    // A node limit above the agent's cap does not widen it.
    let wide = start(
        &f,
        NewRun {
            limits: Some(RunLimits {
                max_cost_usd: Some(5.0),
                ..RunLimits::default()
            }),
            ..run_of("worker")
        },
    )
    .await;
    assert_eq!(reserved(&f, &wide).await, Some(3.0), "the agent's $3");
}

/// Node limits that set nothing are not stored with the run.
#[tokio::test]
async fn empty_node_limits_are_not_stored_with_the_run() {
    assert!(RunLimits::default().is_empty());
    assert!(!RunLimits {
        timeout_secs: Some(5),
        ..RunLimits::default()
    }
    .is_empty());
    let f = fixture().await;
    let run = start(
        &f,
        NewRun {
            limits: Some(RunLimits::default()),
            ..run_of("worker")
        },
    )
    .await;
    let stored = runs::get_run(&f.pool, &run.id).await.unwrap();
    assert_eq!(stored.limits, None, "{stored:?}");
}

/// A run whose reservation lands exactly on a money limit fits: only one
/// that would pass it is refused (SPEC-11 U1, "would pass the limit").
#[tokio::test]
async fn a_run_that_reaches_a_money_limit_exactly_fits_and_the_next_is_refused() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "project", "period": "day", "maxCostUsd": 6 }),
    )
    .await;
    assert_eq!(start(&f, run_of("worker")).await.state, RunState::Queued);
    let exact = start(&f, run_of("worker")).await;
    assert_eq!(exact.state, RunState::Queued, "$3 + $3 is the $6 limit");
    let over = start(&f, run_of("worker")).await;
    assert_eq!(over.state, RunState::BudgetExceeded);
    let events = runs::events(&f.pool, &over.id).await.unwrap();
    assert_eq!(
        events.last().unwrap().message,
        "project: daily cost $6.00 used + $3.00 reserve passes $6.00"
    );
}

/// The report gives a money limit's amount and says how it is checked.
#[tokio::test]
async fn the_report_gives_a_money_limit_its_amount_and_note() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "project", "period": "day", "maxCostUsd": 10 }),
    )
    .await;
    start(&f, run_of("worker")).await;
    let report = runs::budget_report(&f.pool, &f.machine()).await.unwrap();
    let report = serde_json::to_value(&report).unwrap();
    let day = report["usage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["scope"] == "project" && entry["key"] == "maxCostUsd")
        .cloned()
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(day["limit"], json!(10.0), "{day}");
    assert_eq!(day["used"], json!(3.0), "{day}");
    assert_eq!(
        day["note"],
        "checked before each run with its reservation; an attempt without a reported cost \
         counts its reservation"
    );
}

/// Removing a limit says whether one was set, and removes it.
#[tokio::test]
async fn removing_a_limit_reports_whether_one_was_set() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "agent", "target": "worker", "period": "week", "maxCostUsd": 5 }),
    )
    .await;
    let remove = || {
        runs::remove_limit(
            &f.pool,
            &f.files,
            LimitScope::Agent,
            Some("worker"),
            LimitPeriod::Week,
            "tester",
        )
    };
    assert!(remove().await.unwrap(), "it was set");
    assert!(f.stored().is_empty(), "{:?}", f.stored());
    assert!(!remove().await.unwrap(), "nothing left to remove");
    assert_eq!(audited(&f, "budget.remove").await, 1);
}

/// A project patch with only a cost per day stores a day limit with it;
/// an absent value keeps what is set.
#[tokio::test]
async fn a_project_patch_stores_a_cost_only_limit_and_keeps_the_rest() {
    let f = fixture().await;
    patch(&f, json!({ "maxCostPerDayUsd": 9 })).await.unwrap();
    assert_eq!(
        f.stored(),
        [json!({ "scope": "project", "period": "day", "maxCostUsd": 9.0 })]
    );
    patch(&f, json!({ "maxRunsPerDay": 4 })).await.unwrap();
    assert_eq!(
        f.project("day"),
        Some(json!({ "scope": "project", "period": "day", "maxRuns": 4, "maxCostUsd": 9.0 }))
    );
}

/// A patch changes the project's limit of its own period, never a limit of
/// another scope or another period that is stored beside it.
#[tokio::test]
async fn a_project_patch_changes_only_the_project_limit_of_its_period() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "agent", "target": "worker", "period": "day", "maxCostUsd": 5 }),
    )
    .await;
    set(
        &f,
        json!({ "scope": "project", "period": "month", "maxCostUsd": 50 }),
    )
    .await;
    patch(&f, json!({ "maxCostPerDayUsd": 9, "maxRunsPerDay": 4 }))
        .await
        .unwrap();
    let stored = f.stored();
    assert_eq!(stored.len(), 3, "{stored:?}");
    assert!(stored.contains(
        &json!({ "scope": "agent", "target": "worker", "period": "day", "maxCostUsd": 5.0 })
    ));
    assert_eq!(
        f.project("month"),
        Some(json!({ "scope": "project", "period": "month", "maxCostUsd": 50.0 }))
    );
    assert_eq!(
        f.project("day"),
        Some(json!({ "scope": "project", "period": "day", "maxRuns": 4, "maxCostUsd": 9.0 }))
    );
}

/// The per-run default goes with each project limit set; with none, with a
/// day limit of its own; with only a month limit, not with a day limit.
#[tokio::test]
async fn a_project_per_run_default_goes_with_each_limit_set() {
    let f = fixture().await;
    patch(&f, json!({ "perRunDefaultUsd": 2 })).await.unwrap();
    assert_eq!(
        f.stored(),
        [json!({ "scope": "project", "period": "day", "perRunDefaultUsd": 2.0 })]
    );

    let f = fixture().await;
    patch(
        &f,
        json!({ "maxCostPerMonthUsd": 50, "perRunDefaultUsd": 2 }),
    )
    .await
    .unwrap();
    assert_eq!(
        f.stored(),
        [
            json!({ "scope": "project", "period": "month", "maxCostUsd": 50.0,
                 "perRunDefaultUsd": 2.0 })
        ]
    );

    let f = fixture().await;
    patch(
        &f,
        json!({ "maxRunsPerDay": 4, "maxCostPerMonthUsd": 50, "perRunDefaultUsd": 2 }),
    )
    .await
    .unwrap();
    assert_eq!(
        f.project("day"),
        Some(json!({ "scope": "project", "period": "day", "maxRuns": 4, "perRunDefaultUsd": 2.0 }))
    );
    assert_eq!(
        f.project("month"),
        Some(
            json!({ "scope": "project", "period": "month", "maxCostUsd": 50.0,
                     "perRunDefaultUsd": 2.0 })
        )
    );
}

/// Runs per day above 0 are taken; 0 and below are refused and nothing is
/// written.
#[tokio::test]
async fn a_project_patch_takes_runs_per_day_above_zero_only() {
    let f = fixture().await;
    for runs in [0, -1] {
        let refused = patch(&f, json!({ "maxRunsPerDay": runs }))
            .await
            .unwrap_err();
        assert!(
            refused.to_string().contains("maxRuns is above 0"),
            "{refused}"
        );
    }
    assert!(f.stored().is_empty(), "{:?}", f.stored());
    patch(&f, json!({ "maxRunsPerDay": 1 })).await.unwrap();
    assert_eq!(
        f.stored(),
        [json!({ "scope": "project", "period": "day", "maxRuns": 1 })]
    );
}

/// An empty project patch changes nothing and audits nothing; a patch with
/// a value is applied.
#[tokio::test]
async fn an_empty_project_patch_writes_nothing() {
    assert!(ProjectLimitsPatch::default().is_empty());
    assert!(!ProjectLimitsPatch {
        per_run_default_usd: Some(1.0),
        ..ProjectLimitsPatch::default()
    }
    .is_empty());
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "project", "period": "day", "maxCostUsd": 9 }),
    )
    .await;
    let before = audited(&f, "budget.set").await;
    let change = |patch| LimitsChange::Project {
        clear: false,
        patch,
    };
    runs::limits_report(
        &f.registry,
        &f.pool,
        &f.files,
        false,
        change(ProjectLimitsPatch::default()),
        "tester",
    )
    .await
    .unwrap();
    assert_eq!(audited(&f, "budget.set").await, before, "nothing was set");
    runs::limits_report(
        &f.registry,
        &f.pool,
        &f.files,
        false,
        change(ProjectLimitsPatch {
            max_runs_per_day: Some(2),
            ..ProjectLimitsPatch::default()
        }),
        "tester",
    )
    .await
    .unwrap();
    assert_eq!(
        f.project("day"),
        Some(json!({ "scope": "project", "period": "day", "maxRuns": 2, "maxCostUsd": 9.0 }))
    );
}

/// The limits of before 11-B: each money value and the per-run default is
/// checked on its own as a finite amount above 0.
#[tokio::test]
async fn each_old_period_limit_must_be_a_finite_amount_above_zero() {
    let f = fixture().await;
    type Field = fn(&mut PeriodLimits) -> &mut Option<f64>;
    let fields: [(&str, Field); 3] = [
        ("maxCostPerDayUsd", |l| &mut l.max_cost_per_day_usd),
        ("maxCostPer30DaysUsd", |l| &mut l.max_cost_per_30_days_usd),
        ("perRunDefaultUsd", |l| &mut l.per_run_default_usd),
    ];
    for (name, field) in fields {
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let mut limits = PeriodLimits::default();
            *field(&mut limits) = Some(bad);
            let refused = runs::set_period_limits(&f.pool, limits, "tester").await;
            assert!(refused.is_err(), "{name} = {bad} was taken");
        }
        let mut limits = PeriodLimits::default();
        *field(&mut limits) = Some(0.5);
        runs::set_period_limits(&f.pool, limits, "tester")
            .await
            .unwrap_or_else(|e| panic!("{name} = 0.5 was refused: {e}"));
        assert_eq!(runs::period_limits(&f.pool).await.unwrap().limits, limits);
    }
}

/// What the old period limits say of themselves: a money limit is a limit
/// per day or per 30 days in dollars; nothing set is empty.
#[test]
fn old_period_limits_name_their_money_limits_and_emptiness() {
    let none = PeriodLimits::default();
    assert!(none.is_empty());
    assert!(!none.limits_money());
    let runs_only = PeriodLimits {
        max_runs_per_day: Some(3),
        ..PeriodLimits::default()
    };
    assert!(!runs_only.is_empty());
    assert!(!runs_only.limits_money());
    let day = PeriodLimits {
        max_cost_per_day_usd: Some(1.0),
        ..PeriodLimits::default()
    };
    assert!(day.limits_money());
    let month = PeriodLimits {
        max_cost_per_30_days_usd: Some(1.0),
        ..PeriodLimits::default()
    };
    assert!(month.limits_money());
    let default_only = PeriodLimits {
        per_run_default_usd: Some(1.0),
        ..PeriodLimits::default()
    };
    assert!(!default_only.is_empty());
    assert!(!default_only.limits_money());
}

/// `list_runs` with an agent lists that agent's runs only.
#[tokio::test]
async fn list_runs_of_an_agent_lists_only_its_runs() {
    let f = fixture().await;
    let mine = start(&f, run_of("worker")).await;
    start(&f, run_of("other")).await;
    let listed = runs::list_runs(&f.pool, Some("worker"), None, 100)
        .await
        .unwrap();
    let ids: Vec<&str> = listed.iter().map(|run| run.id.as_str()).collect();
    assert_eq!(ids, [mine.id.as_str()]);
    assert_eq!(
        runs::list_runs(&f.pool, None, None, 100)
            .await
            .unwrap()
            .len(),
        2
    );
}

/// A `limitsSet` body with `remove` or `clear` and no scope is refused, and
/// the project's limits stay as they are; either one alone is enough.
#[tokio::test]
async fn remove_or_clear_without_a_scope_is_refused_and_changes_nothing() {
    let f = fixture().await;
    set(
        &f,
        json!({ "scope": "project", "period": "day", "maxCostUsd": 9 }),
    )
    .await;
    let before = f.stored();
    for body in [
        json!({ "remove": true }),
        json!({ "clear": true }),
        json!({ "remove": true, "clear": true }),
    ] {
        let refused = runs::set_limits(&f.pool, &f.files, body.clone(), "tester")
            .await
            .unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("remove and clear name a scope"),
            "{body}: {refused}"
        );
        assert_eq!(f.stored(), before, "{body} changed the limits");
    }
}

/// The agents are listed also for a project that stores no orchestration
/// data yet; only the schedules, runs and costs are left out.
#[tokio::test]
async fn agent_activity_lists_the_agents_when_nothing_is_stored() {
    let f = fixture().await;
    let activity = runs::agent_activity(&f.registry, &f.pool, false, 10)
        .await
        .unwrap();
    let mut ids: Vec<&str> = activity
        .agents
        .iter()
        .map(|agent| agent.definition.id.as_str())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["other", "worker"]);
    assert!(activity.runs.is_empty() && activity.schedules.is_empty());
}
