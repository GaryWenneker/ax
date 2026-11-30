//! `ax_login` on the remote server: who is signed in to the Command Center of
//! this machine, and which passkeys exist
//! (docs/specs/remote-admin-settings-rest/SPEC-M.md).
//!
//! A passkey cannot be registered from here: it is bound to the address of
//! the Command Center. Sessions and passkeys can be seen and revoked.

use serde_json::{json, Value};
use sqlx::SqlitePool;

/// One row for the audit table.
pub struct Audit {
    pub event: &'static str,
    pub subject_type: &'static str,
    pub subject: String,
    pub details: Value,
}

pub fn definition() -> Value {
    json!({
        "name": "ax_login",
        "description": "Remote MCP only. The sign-ins of the Command Center on this machine. status (default) lists the active sessions and the passkeys of every member, and whether the login is switched on. revoke_session ends one session; revoke_member_sessions ends every session of a member; revoke_passkey removes a passkey, unless it is the last way an active owner can sign in. A passkey cannot be added here: it is bound to the address of the Command Center.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["status", "revoke_session", "revoke_member_sessions", "revoke_passkey"], "description": "Default status" },
                "id": { "type": "string", "description": "For revoke_session and revoke_passkey" },
                "member_id": { "type": "string", "description": "For revoke_member_sessions" }
            },
            "additionalProperties": false
        }
    })
}

/// id, member id, member name, created, last seen, expires.
type SessionRow = (String, String, Option<String>, i64, i64, i64);
/// id, member id, member name, label, created, last used.
type PasskeyRow = (String, String, Option<String>, String, String, Option<i64>);

const UNAVAILABLE: &str = "The sign-in records of this machine could not be read";

async fn status(pool: &SqlitePool) -> Result<Value, String> {
    let enabled: Option<i64> =
        sqlx::query_scalar("SELECT enabled FROM web_auth_settings WHERE singleton=1")
            .fetch_optional(pool)
            .await
            .map_err(|_| UNAVAILABLE.to_string())?;
    let sessions: Vec<SessionRow> = sqlx::query_as(
        "SELECT s.id, s.member_id, m.display_name, s.created_at, s.last_seen_at, s.expires_at
         FROM web_sessions s LEFT JOIN team_members m ON m.id = s.member_id
         WHERE s.revoked_at IS NULL AND s.expires_at > unixepoch()
         ORDER BY s.last_seen_at DESC LIMIT 500",
    )
    .fetch_all(pool)
    .await
    .map_err(|_| UNAVAILABLE.to_string())?;
    let passkeys: Vec<PasskeyRow> = sqlx::query_as(
        "SELECT p.id, p.member_id, m.display_name, p.label, CAST(p.created_at AS TEXT), p.last_used_at
         FROM web_passkeys p LEFT JOIN team_members m ON m.id = p.member_id
         WHERE p.revoked_at IS NULL
         ORDER BY p.member_id, p.created_at LIMIT 500",
    )
    .fetch_all(pool)
    .await
    .map_err(|_| UNAVAILABLE.to_string())?;
    Ok(json!({
        "enabled": enabled.unwrap_or(0) != 0,
        "sessions": sessions.into_iter().map(|(id, member_id, member, created_at, last_seen_at, expires_at)| json!({
            "id": id, "member_id": member_id, "member": member.unwrap_or_default(),
            "created_at": created_at, "last_seen_at": last_seen_at, "expires_at": expires_at,
        })).collect::<Vec<_>>(),
        "passkeys": passkeys.into_iter().map(|(id, member_id, member, label, created_at, last_used_at)| json!({
            "id": id, "member_id": member_id, "member": member.unwrap_or_default(),
            "label": label, "created_at": created_at, "last_used_at": last_used_at,
        })).collect::<Vec<_>>(),
    }))
}

fn text_argument<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{name} is required"))
}

/// Runs `ax_login` against the access database of this machine.
pub async fn tool(
    pool: &SqlitePool,
    args: &Value,
    audit: &mut Vec<Audit>,
) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    if let Some(extra) = arguments
        .keys()
        .find(|key| !matches!(key.as_str(), "action" | "id" | "member_id" | "session"))
    {
        return Err(format!("unknown argument {extra:?}"));
    }
    let failed = |_| "The change could not be saved".to_string();
    let text = match args.get("action").and_then(Value::as_str).unwrap_or("status") {
        "status" => {
            let mut value = status(pool).await?;
            value["text"] = json!("Sign-ins of the Command Center");
            return Ok(value);
        }
        "revoke_session" => {
            let id = text_argument(args, "id")?;
            let member: Option<String> = sqlx::query_scalar(
                "UPDATE web_sessions SET revoked_at=unixepoch() WHERE id=? AND revoked_at IS NULL AND expires_at > unixepoch() RETURNING member_id",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(failed)?;
            let member = member.ok_or("No such active session")?;
            audit.push(Audit {
                event: "web_auth.session_revoked",
                subject_type: "web_session",
                subject: id.to_string(),
                details: json!({ "member": member }),
            });
            "The session was ended".to_string()
        }
        "revoke_member_sessions" => {
            let member = text_argument(args, "member_id")?;
            let ended = sqlx::query(
                "UPDATE web_sessions SET revoked_at=unixepoch() WHERE member_id=? AND revoked_at IS NULL AND expires_at > unixepoch()",
            )
            .bind(member)
            .execute(pool)
            .await
            .map_err(failed)?
            .rows_affected();
            if ended == 0 {
                return Err("This member has no active session".into());
            }
            audit.push(Audit {
                event: "web_auth.sessions_revoked",
                subject_type: "member",
                subject: member.to_string(),
                details: json!({ "sessions": ended }),
            });
            format!("{ended} sessions were ended")
        }
        "revoke_passkey" => {
            let id = text_argument(args, "id")?;
            let owner: Option<String> = sqlx::query_scalar(
                "SELECT member_id FROM web_passkeys WHERE id=? AND revoked_at IS NULL",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(failed)?;
            let member = owner.ok_or("No such passkey")?;
            // The Command Center's own rule: an active owner keeps a way to sign in.
            let revoked = sqlx::query(
                "UPDATE web_passkeys SET revoked_at=unixepoch()
                 WHERE id=? AND member_id=? AND revoked_at IS NULL
                   AND (NOT EXISTS (
                            SELECT 1 FROM team_members WHERE id=? AND role='owner' AND status='active'
                        ) OR EXISTS (
                            SELECT 1 FROM web_password_credentials WHERE member_id=?
                        ) OR EXISTS (
                            SELECT 1 FROM web_passkeys AS other
                            WHERE other.member_id=? AND other.id!=? AND other.revoked_at IS NULL
                        ))",
            )
            .bind(id)
            .bind(&member)
            .bind(&member)
            .bind(&member)
            .bind(&member)
            .bind(id)
            .execute(pool)
            .await
            .map_err(failed)?
            .rows_affected();
            if revoked == 0 {
                return Err("This is the last way this owner can sign in to the Command Center; it was not removed".into());
            }
            audit.push(Audit {
                event: "web_auth.passkey_revoked",
                subject_type: "web_passkey",
                subject: id.to_string(),
                details: json!({ "member": member }),
            });
            "The passkey was removed".to_string()
        }
        other => {
            return Err(format!(
                "unknown action {other:?}: use status, revoke_session, revoke_member_sessions or revoke_passkey"
            ))
        }
    };
    let mut value = status(pool).await?;
    value["text"] = json!(text);
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_definition_offers_no_way_to_add_a_passkey() {
        let tool = definition();
        assert_eq!(
            tool["inputSchema"]["properties"]["action"]["enum"],
            json!([
                "status",
                "revoke_session",
                "revoke_member_sessions",
                "revoke_passkey"
            ])
        );
        assert!(tool["description"]
            .as_str()
            .unwrap()
            .contains("cannot be added here"));
    }

    #[test]
    fn an_argument_is_real_text() {
        assert_eq!(text_argument(&json!({"id": " abc "}), "id"), Ok("abc"));
        for odd in [
            json!({}),
            json!({"id": ""}),
            json!({"id": "  "}),
            json!({"id": 7}),
        ] {
            assert_eq!(text_argument(&odd, "id"), Err("id is required".into()));
        }
    }
}
