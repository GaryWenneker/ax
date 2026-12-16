//! `ax policy managers`: who, besides the owners, may change the rules and
//! skills of the global level (docs/specs/global-policy-managers/SPEC.md).
//!
//! The CLI runs as the person who owns `~/.ax` (spec decision 5), which is an
//! owner by definition; only an owner appoints and revokes (decision 3). Every
//! change writes one `security_audit_log` row, as the remote tool does.

use std::path::Path;

use ax_global_db::access::{self, MemberRole};
use serde_json::{json, Value};
use sqlx::SqlitePool;

const ACTOR: &str = "local-owner";

type Result<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

async fn open(db: Option<&Path>) -> Result<SqlitePool> {
    let path = match db {
        Some(path) => path.to_path_buf(),
        None => ax_global_db::global_db_path().map_err(err)?,
    };
    ax_global_db::open_and_init(&path).await.map_err(err)
}

/// The managers, the owners, and who could still be appointed.
pub async fn report(pool: &SqlitePool) -> Result<Value> {
    let managers = access::list_global_policy_managers(pool)
        .await
        .map_err(err)?;
    let members = access::list_members(pool).await.map_err(err)?;
    let owners: Vec<Value> = members
        .iter()
        .filter(|m| m.role == MemberRole::Owner && m.status == "active")
        .map(|m| json!({ "memberId": m.id, "displayName": m.display_name }))
        .collect();
    let candidates: Vec<Value> = members
        .iter()
        .filter(|m| {
            m.status == "active"
                && !matches!(m.role, MemberRole::Owner | MemberRole::Readonly)
                && !managers.iter().any(|g| g.member_id == m.id)
        })
        .map(|m| json!({ "memberId": m.id, "displayName": m.display_name, "role": m.role }))
        .collect();
    let mut holding = Vec::new();
    for m in &managers {
        holding.push(json!({
            "memberId": m.member_id,
            "displayName": m.display_name,
            "role": m.role,
            "status": m.status,
            "grantedBy": m.granted_by,
            "holdsCapability": access::may_manage_global_policy(pool, &m.member_id).await.map_err(err)?,
        }));
    }
    Ok(json!({ "owners": owners, "managers": holding, "candidates": candidates }))
}

/// Appoint (`grant = true`) or revoke one member. Returns whether anything changed.
pub async fn change(pool: &SqlitePool, member_id: &str, grant: bool) -> Result<bool> {
    let member = access::list_members(pool)
        .await
        .map_err(err)?
        .into_iter()
        .find(|m| m.id == member_id);
    let Some(member) = member else {
        return Err(format!(
            "unknown team member: {member_id} (see `ax policy managers list`)"
        ));
    };
    if grant && member.role == MemberRole::Owner {
        return Err(format!(
            "{member_id} is an owner and already holds the capability"
        ));
    }
    let changed = if grant {
        access::grant_global_policy_manager(pool, member_id, ACTOR)
            .await
            .map_err(err)?
    } else {
        access::revoke_global_policy_manager(pool, member_id)
            .await
            .map_err(err)?
    };
    if changed {
        let event = if grant {
            "global_policy.manager_granted"
        } else {
            "global_policy.manager_revoked"
        };
        // Best effort, as for the remote tool: the change stands without its row.
        let _ = access::audit(
            pool,
            None,
            None,
            event,
            "member",
            member_id,
            &json!({ "actor": ACTOR, "via": "cli" }),
        )
        .await;
    }
    Ok(changed)
}

fn print_report(report: &Value) {
    let names = |list: &Value| -> Vec<String> {
        list.as_array()
            .into_iter()
            .flatten()
            .map(|m| {
                format!(
                    "{} ({})",
                    m["displayName"].as_str().unwrap_or(""),
                    m["memberId"].as_str().unwrap_or("")
                )
            })
            .collect()
    };
    let owners = names(&report["owners"]);
    println!(
        "Owners (always may change global rules and skills): {}",
        if owners.is_empty() {
            "the person at this computer".to_string()
        } else {
            owners.join(", ")
        }
    );
    let managers = report["managers"].as_array().cloned().unwrap_or_default();
    if managers.is_empty() {
        println!("Managers: none appointed");
    } else {
        println!("Managers:");
        for m in managers {
            let note = if m["holdsCapability"].as_bool() == Some(true) {
                ""
            } else {
                "  (disabled or read-only: does not hold the capability now)"
            };
            println!(
                "  {} ({}), role {}{note}",
                m["displayName"].as_str().unwrap_or(""),
                m["memberId"].as_str().unwrap_or(""),
                m["role"].as_str().unwrap_or("")
            );
        }
    }
    let candidates = names(&report["candidates"]);
    if !candidates.is_empty() {
        println!("Could be appointed: {}", candidates.join(", "));
    }
}

pub async fn run_list(json_out: bool, db: Option<&Path>) -> Result<()> {
    let pool = open(db).await?;
    let report = report(&pool).await?;
    if json_out {
        println!("{}", serde_json::to_string_pretty(&report).map_err(err)?);
    } else {
        print_report(&report);
    }
    Ok(())
}

pub async fn run_change(
    member_id: &str,
    grant: bool,
    json_out: bool,
    db: Option<&Path>,
) -> Result<()> {
    let pool = open(db).await?;
    let changed = change(&pool, member_id, grant).await?;
    if json_out {
        println!(
            "{}",
            json!({ "memberId": member_id, "appointed": grant, "changed": changed })
        );
    } else {
        let text = match (grant, changed) {
            (true, true) => format!("{member_id} may now change global rules and skills"),
            (true, false) => format!("{member_id} was already a global policy manager"),
            (false, true) => format!("{member_id} is no longer a global policy manager"),
            (false, false) => format!("{member_id} was not a global policy manager"),
        };
        println!("{text}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn team() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::tempdir().unwrap();
        let pool = ax_global_db::open_and_init(&dir.path().join("global.db"))
            .await
            .unwrap();
        access::bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        access::create_member(&pool, "dana", "Dana", None, MemberRole::Member)
            .await
            .unwrap();
        access::create_member(&pool, "rita", "Rita", None, MemberRole::Readonly)
            .await
            .unwrap();
        (dir, pool)
    }

    #[tokio::test]
    async fn the_owner_appoints_and_revokes_from_the_cli_and_it_is_audited() {
        let (_dir, pool) = team().await;
        let before = report(&pool).await.unwrap();
        assert_eq!(before["managers"], json!([]));
        assert_eq!(before["candidates"][0]["memberId"], "dana");

        assert!(change(&pool, "dana", true).await.unwrap());
        assert!(!change(&pool, "dana", true).await.unwrap());
        assert!(access::may_manage_global_policy(&pool, "dana")
            .await
            .unwrap());
        let during = report(&pool).await.unwrap();
        assert_eq!(during["managers"][0]["memberId"], "dana");
        assert_eq!(during["managers"][0]["grantedBy"], ACTOR);
        assert_eq!(during["managers"][0]["holdsCapability"], true);

        assert!(change(&pool, "dana", false).await.unwrap());
        assert!(!change(&pool, "dana", false).await.unwrap());
        assert!(!access::may_manage_global_policy(&pool, "dana")
            .await
            .unwrap());

        let events: Vec<(String, String)> = sqlx::query_as(
            "SELECT event_type, subject_id FROM security_audit_log
             WHERE event_type LIKE 'global_policy.%' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            events,
            [
                ("global_policy.manager_granted".into(), "dana".into()),
                ("global_policy.manager_revoked".into(), "dana".into()),
            ]
        );
    }

    #[tokio::test]
    async fn unknown_owner_and_read_only_members_are_refused() {
        let (_dir, pool) = team().await;
        let unknown = change(&pool, "nobody", true).await.unwrap_err();
        assert!(unknown.contains("unknown team member"));
        let owner = change(&pool, "owner", true).await.unwrap_err();
        assert!(owner.contains("already holds"));
        assert!(change(&pool, "rita", true).await.is_err());
        assert!(access::list_global_policy_managers(&pool)
            .await
            .unwrap()
            .is_empty());
    }
}
