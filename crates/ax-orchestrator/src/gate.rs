//! Who may do what to orchestration (SPEC-05 X12, X13).
//!
//! Every operation has a class. Each identity is allowed some classes:
//!
//! | Identity | Allowed |
//! |---|---|
//! | local owner | every class |
//! | remote project admin key | every class, for its own project |
//! | remote client key | `read` (and stops) |
//! | a run (its token, `AX_RUN_ID`, or its process group or job) | `read`, `run-self` when its run is known (and stops) |
//!
//! A stop (the kill switch on, a cancel) is never refused. The CLI and the MCP
//! surfaces ask the same [`check`]. A refusal is audited.
//!
//! This guards against an agent, or a prompt injected into it, using ax's own
//! commands to lift its gates. It is not a sandbox: a process running as the
//! same OS user can still edit the store directly.

use crate::error::{Error, Result};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

/// The class of an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Read,
    Author,
    Operator,
    /// A run reporting about itself: its events.
    RunSelf,
    /// Stopping work. Never refused.
    Stop,
}

/// Every orchestration operation an interface offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Read,
    ChangeAgent,
    ChangeWorkflow,
    StartRun,
    EmitEvent,
    Approve,
    KillSwitchOn,
    KillSwitchOff,
    SetBudget,
    EnableAgent,
    DisableAgent,
    ChangeSchedule,
    ChangeModule,
    ChangeGrant,
    AcceptUnenforced,
    Prune,
    Cancel,
}

impl Operation {
    pub const ALL: [Operation; 17] = [
        Operation::Read,
        Operation::ChangeAgent,
        Operation::ChangeWorkflow,
        Operation::StartRun,
        Operation::EmitEvent,
        Operation::Approve,
        Operation::KillSwitchOn,
        Operation::KillSwitchOff,
        Operation::SetBudget,
        Operation::EnableAgent,
        Operation::DisableAgent,
        Operation::ChangeSchedule,
        Operation::ChangeModule,
        Operation::ChangeGrant,
        Operation::AcceptUnenforced,
        Operation::Prune,
        Operation::Cancel,
    ];

    pub fn class(self) -> Class {
        use Operation::*;
        match self {
            Read => Class::Read,
            ChangeAgent | ChangeWorkflow | StartRun => Class::Author,
            EmitEvent => Class::RunSelf,
            Approve | KillSwitchOff | SetBudget | EnableAgent | DisableAgent | ChangeSchedule
            | ChangeModule | ChangeGrant | AcceptUnenforced | Prune => Class::Operator,
            KillSwitchOn | Cancel => Class::Stop,
        }
    }

    /// What the operation does, as the end of "a run cannot …".
    pub fn name(self) -> &'static str {
        use Operation::*;
        match self {
            Read => "read",
            ChangeAgent => "change an agent",
            ChangeWorkflow => "change a workflow",
            StartRun => "start a run",
            EmitEvent => "emit an event",
            Approve => "approve",
            KillSwitchOn => "turn the kill switch on",
            KillSwitchOff => "turn the kill switch off",
            SetBudget => "set the budget",
            EnableAgent => "enable an agent",
            DisableAgent => "disable an agent",
            ChangeSchedule => "change a schedule",
            ChangeModule => "change the orchestration module",
            ChangeGrant => "change a grant",
            AcceptUnenforced => "accept unenforced controls",
            Prune => "prune",
            Cancel => "cancel",
        }
    }
}

/// Who is asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    /// The person at this machine.
    Owner,
    /// A remote credential with the project admin grant; `actor` is its id.
    ProjectAdmin { actor: String },
    /// A remote client key; `actor` is its client id.
    Client { actor: String },
    /// A process inside an agent run. `run` is its run id, when known.
    Run { run: Option<String> },
}

impl Identity {
    pub fn allows(&self, class: Class) -> bool {
        match self {
            Identity::Owner | Identity::ProjectAdmin { .. } => true,
            Identity::Client { .. } => matches!(class, Class::Read | Class::Stop),
            // A run reports its own events only when it is known which run
            // it is: an event with no cause would start a chain at depth 0.
            Identity::Run { run } => {
                matches!(class, Class::Read | Class::Stop)
                    || (class == Class::RunSelf && run.is_some())
            }
        }
    }

    /// The run this identity is, when it is one.
    pub fn run_id(&self) -> Option<&str> {
        match self {
            Identity::Run { run } => run.as_deref(),
            _ => None,
        }
    }

    /// The name written as the audit actor.
    pub fn actor(&self, owner: &str) -> String {
        match self {
            Identity::Owner => owner.to_string(),
            Identity::ProjectAdmin { actor } | Identity::Client { actor } => actor.clone(),
            Identity::Run { run } => format!("run:{}", run.as_deref().unwrap_or("unknown")),
        }
    }
}

/// Refuse `operation` when `identity` may not do it. A refusal is audited
/// with the operation and the run, when the project stores orchestration data.
pub async fn check(
    pool: Option<&SqlitePool>,
    identity: &Identity,
    operation: Operation,
) -> Result<()> {
    if identity.allows(operation.class()) {
        return Ok(());
    }
    let message = match identity {
        Identity::Run { run: None } if operation.class() == Class::RunSelf => format!(
            "a run whose id cannot be told cannot {}: the project store could not be read, or its run is no longer active",
            operation.name()
        ),
        Identity::Run { .. } => format!("a run cannot {}; ask an operator", operation.name()),
        _ => format!(
            "this credential cannot {}; ask an operator",
            operation.name()
        ),
    };
    if let Some(pool) = pool {
        if crate::schema::has_tables(pool).await.unwrap_or(false) {
            let _ = crate::runs::audit(
                pool,
                &identity.actor("ax"),
                "gate.refused",
                operation.name(),
                identity.run_id().unwrap_or_default(),
            )
            .await;
        }
    }
    Err(Error::Refused(message))
}

/// The environment variable that carries a run's token.
pub const TOKEN_VAR: &str = "AX_RUN_TOKEN";

fn hash(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A new token for a run: 32 random bytes, hex. Only its SHA-256 is stored;
/// it is removed when the run leaves the active states.
pub(crate) fn new_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| Error::Invalid(format!("no random bytes for a run token: {error}")))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Store the hash of `token` for `run_id`, replacing an earlier one.
pub(crate) async fn store_token(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    run_id: &str,
    token: &str,
) -> Result<()> {
    sqlx::query(
        "INSERT OR REPLACE INTO orch_run_tokens (run_id, hash, issued_at) VALUES (?1, ?2, ?3)",
    )
    .bind(run_id)
    .bind(hash(token))
    .bind(crate::runs::now_ms())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The run a token belongs to, while that run is active.
pub async fn run_of_token(pool: &SqlitePool, token: &str) -> Result<Option<String>> {
    if !crate::schema::has_tables(pool).await? {
        return Ok(None);
    }
    Ok(sqlx::query_scalar(
        "SELECT t.run_id FROM orch_run_tokens t JOIN orch_runs r ON r.id = t.run_id
         WHERE t.hash = ?1 AND r.state IN ('preparing', 'running', 'cancelling')",
    )
    .bind(hash(token))
    .fetch_optional(pool)
    .await?)
}

/// Who this process is, at this machine: a run when it carries a run token
/// or `AX_RUN_ID`, or when (Unix) its process group is led by a run's
/// runtime, or (Windows) it is in the job object of an active run. Otherwise
/// the owner. Unsetting the variables does not leave the run.
///
/// The run it names comes from what the process cannot choose first: a
/// valid token, then its process group or job. `AX_RUN_ID` names the run
/// only when nothing else does, and only while that run is active, so a run
/// cannot borrow another run's id (SPEC-05 X14). `pool` is the project
/// store, when one is open.
pub async fn detect_local(pool: Option<&SqlitePool>) -> Identity {
    let token = std::env::var(TOKEN_VAR).ok();
    if let (Some(token), Some(pool)) = (&token, pool) {
        if let Some(run) = run_of_token(pool, token).await.ok().flatten() {
            return Identity::Run { run: Some(run) };
        }
    }
    let group = run_of_this_process(pool).await;
    if let Some(Some(run)) = &group {
        return Identity::Run {
            run: Some(run.clone()),
        };
    }
    let claimed = std::env::var("AX_RUN_ID").ok();
    if token.is_none() && claimed.is_none() && group.is_none() {
        return Identity::Owner;
    }
    let run = match (claimed, pool) {
        (Some(id), Some(pool)) if is_active(pool, &id).await => Some(id),
        _ => None,
    };
    Identity::Run { run }
}

/// Whether `run_id` names a run in an active state; `false` when the store
/// cannot tell.
async fn is_active(pool: &SqlitePool, run_id: &str) -> bool {
    matches!(crate::schema::has_tables(pool).await, Ok(true))
        && active(pool, run_id).await.unwrap_or(false)
}

/// Whether `run_id` names a run in an active state, or the store's error.
async fn active(pool: &SqlitePool, run_id: &str) -> Result<bool> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_runs WHERE id = ?1 AND state IN ('preparing', 'running', 'cancelling')",
    )
    .bind(run_id)
    .fetch_one(pool)
    .await?;
    Ok(count > 0)
}

/// The run a process-group leader's `AX_RUN_ID` names, given whether the
/// store has orchestration tables and, when it has, whether that run is
/// active. Without tables the id is all there is; with them it must name an
/// active run; an error never yields the unchecked id.
#[cfg_attr(not(unix), allow(dead_code))]
fn leader_run(run: String, tables: Result<bool>, active: Option<Result<bool>>) -> Option<String> {
    match (tables, active) {
        (Ok(false), _) => Some(run),
        (Ok(true), Some(Ok(true))) => Some(run),
        _ => None,
    }
}

/// `Some` when this process belongs to a run's process tree, with the run id
/// when it can be told.
async fn run_of_this_process(pool: Option<&SqlitePool>) -> Option<Option<String>> {
    #[cfg(unix)]
    {
        let group = ax_utils::group::own_group()?;
        // A store that cannot be read on the way means this process may be
        // in a run whose id is unknown: it is never taken for the owner.
        let mut store_failed = false;
        // A recorded group of an active run, on this machine.
        if let Some(pool) = pool {
            match crate::schema::has_tables(pool).await {
                Ok(true) => {
                    let record = crate::exec::group_record(group).await;
                    let run: Result<Option<String>> = sqlx::query_scalar(
                        "SELECT r.id FROM orch_flags f JOIN orch_runs r ON f.key = 'pgroup:' || r.id
                         WHERE f.value = ?1 AND r.state IN ('preparing', 'running', 'cancelling')",
                    )
                    .bind(&record)
                    .fetch_optional(pool)
                    .await
                    .map_err(Into::into);
                    match run {
                        Ok(Some(run)) => return Some(Some(run)),
                        Ok(None) => {}
                        Err(_) => store_failed = true,
                    }
                }
                Ok(false) => {}
                Err(_) => store_failed = true,
            }
        }
        // The leader of this group is a run's runtime when it was started
        // with a run id (its environment as it started). With the store open,
        // that id names the run only while the run is active.
        // A store that cannot be read gives a run whose id is unknown: never
        // the unchecked id.
        let Some(run) = run_of_group(group) else {
            return store_failed.then_some(None);
        };
        let Some(pool) = pool else {
            return Some(Some(run));
        };
        let tables = crate::schema::has_tables(pool).await;
        let is_active = match tables {
            Ok(true) => Some(active(pool, &run).await),
            _ => None,
        };
        Some(leader_run(run, tables, is_active))
    }
    #[cfg(windows)]
    {
        let pool = pool?;
        // A store that cannot be read means this process may be in a run
        // whose id is unknown: it is never taken for the owner.
        match crate::schema::has_tables(pool).await {
            Ok(true) => {}
            Ok(false) => return None,
            Err(_) => return Some(None),
        }
        let active: Vec<String> = match sqlx::query_scalar(
            "SELECT id FROM orch_runs WHERE state IN ('preparing', 'running', 'cancelling')",
        )
        .fetch_all(pool)
        .await
        {
            Ok(active) => active,
            Err(_) => return Some(None),
        };
        active
            .into_iter()
            .find(|id| ax_utils::group::in_named_job(&crate::exec::job_name(id)))
            .map(Some)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pool;
        None
    }
}

/// Who this process is, without the project store: a run when it carries
/// a run token or `AX_RUN_ID`, or (Unix) when its process group is led by a
/// run's runtime. For callers that have no store open; Windows can tell only
/// from the variables there.
pub fn detect_without_store() -> Identity {
    if let Ok(run) = std::env::var("AX_RUN_ID") {
        return Identity::Run { run: Some(run) };
    }
    if std::env::var_os(TOKEN_VAR).is_some() {
        return Identity::Run { run: None };
    }
    #[cfg(unix)]
    if let Some(run) = ax_utils::group::own_group().and_then(run_of_group) {
        return Identity::Run { run: Some(run) };
    }
    Identity::Owner
}

/// The run whose runtime leads process group `group`, read from the
/// environment that process started with (`AX_RUN_ID`). Linux reads /proc:
/// the leader, or any live member when the leader is gone. macOS and the other
/// Unix systems ask `ps -E` about the leader.
#[cfg(unix)]
fn run_of_group(group: u32) -> Option<String> {
    let run_in = |environ: &[u8]| {
        environ.split(|b| *b == 0).find_map(|entry| {
            let entry = std::str::from_utf8(entry).ok()?;
            entry.strip_prefix("AX_RUN_ID=").map(str::to_string)
        })
    };
    if std::path::Path::new("/proc/self/stat").exists() {
        if let Ok(environ) = std::fs::read(format!("/proc/{group}/environ")) {
            return run_in(&environ);
        }
        return std::fs::read_dir("/proc")
            .ok()?
            .flatten()
            .find_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let stat = std::fs::read_to_string(format!("/proc/{name}/stat")).ok()?;
                let member = stat
                    .rsplit_once(')')
                    .and_then(|(_, rest)| rest.split_whitespace().nth(2)?.parse::<u32>().ok())
                    == Some(group);
                if !member {
                    return None;
                }
                run_in(&std::fs::read(format!("/proc/{name}/environ")).ok()?)
            });
    }
    let out = std::process::Command::new("ps")
        .args(["-E", "-ww", "-o", "command=", "-p", &group.to_string()])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .find_map(|word| word.strip_prefix("AX_RUN_ID=").map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leader_run_id_is_trusted_only_when_the_store_says_so() {
        let id = || "r1".to_string();
        let broken = || Err(Error::Invalid("busy".into()));
        assert_eq!(leader_run(id(), Ok(false), None), Some(id()));
        assert_eq!(leader_run(id(), Ok(true), Some(Ok(true))), Some(id()));
        assert_eq!(leader_run(id(), Ok(true), Some(Ok(false))), None);
        assert_eq!(leader_run(id(), Ok(true), Some(broken())), None);
        assert_eq!(leader_run(id(), broken(), None), None);
    }

    /// Review round 4: a store that cannot be read never makes a process
    /// the owner. Outside any run (this test's group leader carries no run
    /// id), a closed store gives a run whose id is unknown.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_store_that_cannot_be_read_is_never_the_owner() {
        if std::env::var_os("AX_RUN_ID").is_some() {
            return;
        }
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        pool.close().await;
        assert_eq!(run_of_this_process(Some(&pool)).await, Some(None));
        assert!(matches!(
            detect_local(Some(&pool)).await,
            Identity::Run { run: None }
        ));
    }

    /// Review round 6: a run whose id cannot be told reads and stops, and
    /// emits nothing, so no event of it starts a chain at depth 0.
    #[tokio::test]
    async fn a_run_with_an_unknown_id_emits_no_event() {
        let unknown = Identity::Run { run: None };
        let known = Identity::Run {
            run: Some("r1".into()),
        };
        assert!(known.allows(Operation::EmitEvent.class()));
        assert!(!unknown.allows(Operation::EmitEvent.class()));
        assert!(unknown.allows(Class::Read));
        assert!(unknown.allows(Class::Stop));
        let refused = check(None, &unknown, Operation::EmitEvent)
            .await
            .unwrap_err()
            .to_string();
        assert!(refused.contains("no longer active"), "{refused}");
    }

    #[test]
    fn a_token_is_32_random_bytes_and_only_its_hash_is_kept() {
        let token = new_token().unwrap();
        assert_eq!(token.len(), 64);
        assert_ne!(token, new_token().unwrap());
        assert_eq!(hash(&token).len(), 64);
        assert_ne!(hash(&token), token);
    }
}
