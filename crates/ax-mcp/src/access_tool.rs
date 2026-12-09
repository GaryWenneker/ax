//! `ax_access`: members, clients, tokens and replication nodes of this machine,
//! managed over remote MCP (docs/specs/remote-admin-access/SPEC.md, slice A).
//!
//! The data and its hard rules (last active owner, scopes within the role,
//! tokens stored as hashes) live in `ax_global_db::access`. This module adds
//! who may call what, the rules about the caller itself, and the audit trail.
//! It is only reachable through the remote server, which builds the [`Actor`].

use ax_global_db::access::{self, ClientPrincipal, MemberRole};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use uuid::Uuid;

const TEAM: &str = "admin:team";
const CLIENTS: &str = "admin:clients";
const NODES: &str = "admin:nodes";
const ROLES: &[(&str, &str, &str)] = &[
    ("owner", "Owner", "Full control, including ownership."),
    (
        "approver",
        "Approver",
        "Approve specifications and plans. Cannot manage the team.",
    ),
    ("admin", "Admin", "Manage people, clients and nodes."),
    (
        "member",
        "Member",
        "Use authorized clients to read and write.",
    ),
    (
        "readonly",
        "Read-only",
        "Query context and memory without changing data.",
    ),
];
const CLIENT_TYPES: &[(&str, &str)] = &[
    ("chatgpt", "ChatGPT"),
    ("cursor", "Cursor"),
    ("cline", "Cline"),
    ("cli", "CLI"),
    ("custom", "Custom"),
];

/// Who is calling, as the remote server established it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// Set for a client token: the member it belongs to.
    pub member_id: Option<String>,
    /// Set for a client token: the client it belongs to.
    pub client_id: Option<String>,
    /// The member's strongest role. `None` for an API key or an OAuth subject.
    pub role: Option<MemberRole>,
    /// Written to the audit trail, e.g. `api-key:ops` or `client:<id>`.
    pub label: String,
    /// The project admin grant: it may do what an owner may, by the owner's
    /// rule that the admin of the machine can do anything. Never set for a
    /// client token.
    pub owner_rights: bool,
    pub team: bool,
    pub clients: bool,
    pub nodes: bool,
}

impl Actor {
    /// A credential with the project admin grant: it may manage all three areas
    /// and has an owner's rights, although it is no member.
    pub fn project_admin(label: impl Into<String>) -> Self {
        Self {
            member_id: None,
            client_id: None,
            role: None,
            label: label.into(),
            owner_rights: true,
            team: true,
            clients: true,
            nodes: true,
        }
    }

    /// A client token: exactly the `admin:*` scopes it carries.
    pub fn client(principal: &ClientPrincipal) -> Self {
        Self {
            member_id: Some(principal.member_id.clone()),
            client_id: Some(principal.client_id.clone()),
            role: Some(principal.role),
            label: format!("client:{}", principal.client_id),
            owner_rights: false,
            team: principal.allows(TEAM),
            clients: principal.allows(CLIENTS),
            nodes: principal.allows(NODES),
        }
    }

    /// True when at least one area may be managed; only then is the tool offered.
    pub fn any(&self) -> bool {
        self.team || self.clients || self.nodes
    }

    fn is_owner(&self) -> bool {
        self.owner_rights || self.role == Some(MemberRole::Owner)
    }
}

pub fn definition() -> Value {
    json!({
        "name": "ax_access",
        "description": "Manage who may use this Ax machine: team members and their roles, client applications and their scopes, client tokens, and replication nodes. It applies to the whole machine, not only this project. describe (default) returns what this credential may manage and the role, scope and client type catalog. A token is returned once, by tokens.issue or tokens.rotate, and never again. tokens.remove deletes a revoked token from the list.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": [
                    "describe",
                    "members.list", "members.add", "members.set_roles", "members.set_status", "members.remove",
                    "clients.list", "clients.add", "clients.set_scopes", "clients.revoke",
                    "tokens.issue", "tokens.rotate", "tokens.revoke", "tokens.remove",
                    "nodes.list", "nodes.block", "nodes.allow_reenrollment", "nodes.remove"
                ] },
                "id": { "type": "string", "description": "The member, client, token or node the action is about" },
                "client_id": { "type": "string", "description": "tokens.issue, tokens.rotate: the client" },
                "member_id": { "type": "string", "description": "clients.add: the member the client belongs to" },
                "display_name": { "type": "string" },
                "email": { "type": "string" },
                "roles": { "type": "array", "items": { "type": "string" } },
                "status": { "type": "string", "enum": ["active", "disabled"] },
                "client_type": { "type": "string" },
                "scopes": { "type": "array", "items": { "type": "string" } }
            }
        }
    })
}

/// Runs one `ax_access` action for `actor` against the access database.
pub async fn access_tool(
    pool: &SqlitePool,
    actor: &Actor,
    params: &Value,
) -> Result<Value, String> {
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("describe");
    let needed = match action {
        "describe" => None,
        a if a.starts_with("members.") => Some((TEAM, actor.team)),
        a if a.starts_with("clients.") || a.starts_with("tokens.") => {
            Some((CLIENTS, actor.clients))
        }
        a if a.starts_with("nodes.") => Some((NODES, actor.nodes)),
        other => return Err(format!("unknown action {other:?}")),
    };
    if let Some((scope, false)) = needed {
        audit(
            pool,
            actor,
            "authorization.denied",
            "scope",
            scope,
            json!({ "action": action }),
        )
        .await;
        return Err(format!(
            "This credential may not use {action}: it needs {scope}"
        ));
    }
    match action {
        "describe" => Ok(describe(actor)),
        "members.list" => members(pool, "members").await,
        "members.add" => member_add(pool, actor, params).await,
        "members.set_roles" => member_set_roles(pool, actor, params).await,
        "members.set_status" => member_set_status(pool, actor, params).await,
        "members.remove" => member_remove(pool, actor, params).await,
        "clients.list" => clients(pool, "clients").await,
        "clients.add" => client_add(pool, actor, params).await,
        "clients.set_scopes" => client_set_scopes(pool, actor, params).await,
        "clients.revoke" => client_revoke(pool, actor, params).await,
        "tokens.issue" => token_issue(pool, actor, params, false).await,
        "tokens.rotate" => token_issue(pool, actor, params, true).await,
        "tokens.revoke" => token_revoke(pool, actor, params).await,
        "tokens.remove" => token_remove(pool, actor, params).await,
        "nodes.list" => nodes(pool, "nodes").await,
        "nodes.block" => node_change(pool, actor, params, "node.revoked").await,
        "nodes.allow_reenrollment" => {
            node_change(pool, actor, params, "node.reenrollment_allowed").await
        }
        "nodes.remove" => node_change(pool, actor, params, "node.removed").await,
        other => Err(format!("unknown action {other:?}")),
    }
}

fn describe(actor: &Actor) -> Value {
    let roles: Vec<Value> = ROLES
        .iter()
        .map(|(id, label, about)| {
            let role = role(id).expect("catalog role");
            json!({ "id": id, "label": label, "description": about, "scopes": role.default_scopes() })
        })
        .collect();
    let types: Vec<Value> = CLIENT_TYPES
        .iter()
        .map(|(id, label)| json!({ "id": id, "label": label }))
        .collect();
    json!({
        "text": "What this credential may manage",
        "can": { "team": actor.team, "clients": actor.clients, "nodes": actor.nodes },
        "caller": {
            "label": actor.label,
            "memberId": actor.member_id,
            "clientId": actor.client_id,
            "role": actor.role.map(MemberRole::as_str),
            "owner": actor.is_owner(),
        },
        "roles": roles,
        "scopes": access::VALID_SCOPES,
        "clientTypes": types,
    })
}

fn role(value: &str) -> Result<MemberRole, String> {
    Ok(match value {
        "owner" => MemberRole::Owner,
        "approver" => MemberRole::Approver,
        "admin" => MemberRole::Admin,
        "member" => MemberRole::Member,
        "readonly" => MemberRole::Readonly,
        other => return Err(format!("unknown role {other:?}")),
    })
}

fn failed(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn required<'a>(params: &'a Value, key: &str) -> Result<&'a str, String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{key} is required"))
}

/// One line of at most `max` characters.
fn line(params: &Value, key: &str, max: usize) -> Result<String, String> {
    let text = required(params, key)?;
    if text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(format!(
            "{key} must be one line of at most {max} characters"
        ));
    }
    Ok(text.to_string())
}

fn strings(params: &Value, key: &str) -> Result<Vec<String>, String> {
    let list = params
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{key} must be a list"))?;
    list.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{key} must be a list of text"))
        })
        .collect()
}

fn roles(params: &Value) -> Result<Vec<MemberRole>, String> {
    let parsed: Vec<MemberRole> = strings(params, "roles")?
        .iter()
        .map(|r| role(r))
        .collect::<Result<_, _>>()?;
    if parsed.is_empty() {
        return Err("roles must name at least one role".into());
    }
    Ok(parsed)
}

async fn audit(
    pool: &SqlitePool,
    actor: &Actor,
    event: &str,
    subject_type: &str,
    subject: &str,
    mut details: Value,
) {
    details["actor"] = json!(actor.label);
    details["via"] = json!("remote-mcp");
    let _ = access::audit(
        pool,
        actor.member_id.as_deref(),
        actor.client_id.as_deref(),
        event,
        subject_type,
        subject,
        &details,
    )
    .await;
}

async fn members(pool: &SqlitePool, text: &str) -> Result<Value, String> {
    let members = access::list_members(pool).await.map_err(failed)?;
    // An appointment adds the scope admin:global-policy to what a member's
    // clients may carry, so the list says who holds one.
    let managers = access::list_global_policy_managers(pool)
        .await
        .map_err(failed)?;
    let count = members.len();
    let mut rows = serde_json::to_value(members).map_err(failed)?;
    for row in rows.as_array_mut().into_iter().flatten() {
        let appointed = managers
            .iter()
            .any(|manager| row["id"] == json!(manager.member_id));
        row["global_policy_manager"] = json!(appointed);
    }
    Ok(json!({ "text": format!("{count} {text}"), "members": rows }))
}

async fn clients(pool: &SqlitePool, text: &str) -> Result<Value, String> {
    let clients = access::list_clients(pool).await.map_err(failed)?;
    let credentials = access::list_client_credentials(pool)
        .await
        .map_err(failed)?;
    Ok(
        json!({ "text": format!("{} {text}", clients.len()), "clients": clients, "credentials": credentials }),
    )
}

async fn nodes(pool: &SqlitePool, text: &str) -> Result<Value, String> {
    let nodes = access::list_nodes(pool).await.map_err(failed)?;
    Ok(json!({ "text": format!("{} {text}", nodes.len()), "nodes": nodes }))
}

async fn member(pool: &SqlitePool, id: &str) -> Result<access::TeamMember, String> {
    access::list_members(pool)
        .await
        .map_err(failed)?
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| "member not found".to_string())
}

/// Ownership is given, taken and touched by owners and by the project admin
/// grant only; a client token of another role never does.
fn owner_only(actor: &Actor, touches_owner: bool) -> Result<(), String> {
    if touches_owner && !actor.is_owner() {
        return Err("Only an owner can assign ownership or change an owner".into());
    }
    Ok(())
}

async fn member_add(pool: &SqlitePool, actor: &Actor, params: &Value) -> Result<Value, String> {
    let name = line(params, "display_name", 100)?;
    let email = match params
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|e| !e.is_empty())
    {
        Some(email)
            if email.len() <= 254
                && email.contains('@')
                && !email.chars().any(char::is_whitespace) =>
        {
            Some(email)
        }
        Some(_) => return Err("email must be an email address".into()),
        None => None,
    };
    let roles = roles(params)?;
    owner_only(actor, roles.contains(&MemberRole::Owner))?;
    let id = Uuid::new_v4().to_string();
    access::create_member(pool, &id, &name, email, roles[0])
        .await
        .map_err(failed)?;
    access::update_member_roles(pool, &id, &roles, "active")
        .await
        .map_err(failed)?;
    audit(
        pool,
        actor,
        "member.created",
        "member",
        &id,
        json!({ "roles": strings(params, "roles")? }),
    )
    .await;
    let mut out = members(pool, "members").await?;
    out["id"] = json!(id);
    Ok(out)
}

async fn member_set_roles(
    pool: &SqlitePool,
    actor: &Actor,
    params: &Value,
) -> Result<Value, String> {
    let id = required(params, "id")?;
    let roles = roles(params)?;
    let current = member(pool, id).await?;
    owner_only(
        actor,
        roles.contains(&MemberRole::Owner) || current.roles.contains(&MemberRole::Owner),
    )?;
    access::update_member_roles(pool, id, &roles, &current.status)
        .await
        .map_err(failed)?;
    audit(
        pool,
        actor,
        "member.updated",
        "member",
        id,
        json!({ "roles": strings(params, "roles")? }),
    )
    .await;
    members(pool, "members").await
}

async fn member_set_status(
    pool: &SqlitePool,
    actor: &Actor,
    params: &Value,
) -> Result<Value, String> {
    let id = required(params, "id")?;
    let status = required(params, "status")?;
    if !["active", "disabled"].contains(&status) {
        return Err("status must be active or disabled".into());
    }
    if status == "disabled" && actor.member_id.as_deref() == Some(id) {
        return Err("You cannot disable your own member".into());
    }
    let current = member(pool, id).await?;
    owner_only(actor, current.roles.contains(&MemberRole::Owner))?;
    access::update_member_roles(pool, id, &current.roles, status)
        .await
        .map_err(failed)?;
    audit(
        pool,
        actor,
        "member.updated",
        "member",
        id,
        json!({ "status": status }),
    )
    .await;
    members(pool, "members").await
}

async fn member_remove(pool: &SqlitePool, actor: &Actor, params: &Value) -> Result<Value, String> {
    let id = required(params, "id")?;
    if actor.member_id.as_deref() == Some(id) {
        return Err("You cannot remove your own member".into());
    }
    let current = member(pool, id).await?;
    owner_only(actor, current.roles.contains(&MemberRole::Owner))?;
    access::delete_member(pool, id).await.map_err(failed)?;
    audit(pool, actor, "member.deleted", "member", id, json!({})).await;
    members(pool, "members").await
}

async fn client_add(pool: &SqlitePool, actor: &Actor, params: &Value) -> Result<Value, String> {
    let member_id = required(params, "member_id")?;
    let name = line(params, "display_name", 100)?;
    let kind = required(params, "client_type")?;
    if !CLIENT_TYPES.iter().any(|(id, _)| *id == kind) {
        return Err(format!("unknown client_type {kind:?}"));
    }
    let scopes = strings(params, "scopes")?;
    // A client of an owner can carry every scope: creating one is an owner's act.
    owner_only(
        actor,
        member(pool, member_id)
            .await?
            .roles
            .contains(&MemberRole::Owner),
    )?;
    let id = Uuid::new_v4().to_string();
    access::create_client(pool, &id, member_id, &name, kind, &scopes)
        .await
        .map_err(failed)?;
    audit(
        pool,
        actor,
        "client.created",
        "client",
        &id,
        json!({ "member_id": member_id, "scopes": scopes }),
    )
    .await;
    let mut out = clients(pool, "clients").await?;
    out["id"] = json!(id);
    Ok(out)
}

/// The client, and whether it belongs to an owner.
async fn client_of(pool: &SqlitePool, id: &str) -> Result<(access::Client, bool), String> {
    let client = access::list_clients(pool)
        .await
        .map_err(failed)?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| "client not found".to_string())?;
    let owner = member(pool, &client.member_id)
        .await?
        .roles
        .contains(&MemberRole::Owner);
    Ok((client, owner))
}

fn not_own_client(actor: &Actor, client_id: &str, what: &str) -> Result<(), String> {
    if actor.client_id.as_deref() == Some(client_id) {
        return Err(format!(
            "You cannot {what} the client you are connected with"
        ));
    }
    Ok(())
}

async fn client_set_scopes(
    pool: &SqlitePool,
    actor: &Actor,
    params: &Value,
) -> Result<Value, String> {
    let id = required(params, "id")?;
    let scopes = strings(params, "scopes")?;
    let (_, owner) = client_of(pool, id).await?;
    owner_only(actor, owner)?;
    access::update_client_scopes(pool, id, &scopes)
        .await
        .map_err(failed)?;
    audit(
        pool,
        actor,
        "client.scopes_updated",
        "client",
        id,
        json!({ "scopes": scopes }),
    )
    .await;
    clients(pool, "clients").await
}

async fn client_revoke(pool: &SqlitePool, actor: &Actor, params: &Value) -> Result<Value, String> {
    let id = required(params, "id")?;
    not_own_client(actor, id, "revoke")?;
    let (_, owner) = client_of(pool, id).await?;
    owner_only(actor, owner)?;
    if !access::revoke_client(pool, id).await.map_err(failed)? {
        return Err("client is already revoked".into());
    }
    audit(pool, actor, "client.revoked", "client", id, json!({})).await;
    clients(pool, "clients").await
}

async fn token_issue(
    pool: &SqlitePool,
    actor: &Actor,
    params: &Value,
    rotate: bool,
) -> Result<Value, String> {
    let id = required(params, "client_id")?;
    if rotate {
        not_own_client(actor, id, "rotate the tokens of")?;
    }
    let (_, owner) = client_of(pool, id).await?;
    owner_only(actor, owner)?;
    let credential = if rotate {
        access::rotate_client_credential(pool, id).await
    } else {
        access::issue_client_credential(pool, id, None).await
    }
    .map_err(failed)?;
    let event = if rotate {
        "client.token_rotated"
    } else {
        "client.token_issued"
    };
    audit(
        pool,
        actor,
        event,
        "client",
        id,
        json!({ "credential_id": credential.credential_id }),
    )
    .await;
    let mut out = clients(pool, "clients").await?;
    out["text"] = json!("Token issued. It is shown once and cannot be read again.");
    // The only place the token value ever leaves the server.
    out["credential"] = json!({ "id": credential.credential_id, "token": credential.token, "token_prefix": credential.token_prefix });
    Ok(out)
}

async fn token_revoke(pool: &SqlitePool, actor: &Actor, params: &Value) -> Result<Value, String> {
    let id = required(params, "id")?;
    let credential = access::list_client_credentials(pool)
        .await
        .map_err(failed)?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| "token not found".to_string())?;
    not_own_client(actor, &credential.client_id, "revoke a token of")?;
    let (_, owner) = client_of(pool, &credential.client_id).await?;
    owner_only(actor, owner)?;
    if !access::revoke_client_credential(pool, id)
        .await
        .map_err(failed)?
    {
        return Err("token is already revoked".into());
    }
    audit(
        pool,
        actor,
        "client.token_revoked",
        "credential",
        id,
        json!({ "client_id": credential.client_id }),
    )
    .await;
    clients(pool, "clients").await
}

/// Deletes a token that was revoked before. An active token is refused: it
/// is revoked first, so access is never taken away by a removal.
async fn token_remove(pool: &SqlitePool, actor: &Actor, params: &Value) -> Result<Value, String> {
    let id = required(params, "id")?;
    let credential = access::list_client_credentials(pool)
        .await
        .map_err(failed)?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| "token not found".to_string())?;
    let (_, owner) = client_of(pool, &credential.client_id).await?;
    owner_only(actor, owner)?;
    if !access::delete_revoked_client_credential(pool, id)
        .await
        .map_err(failed)?
    {
        return Err("Only a revoked token can be removed; revoke it first".into());
    }
    audit(
        pool,
        actor,
        "client.token_removed",
        "credential",
        id,
        json!({ "client_id": credential.client_id, "token_prefix": credential.token_prefix }),
    )
    .await;
    clients(pool, "clients").await
}

async fn node_change(
    pool: &SqlitePool,
    actor: &Actor,
    params: &Value,
    event: &str,
) -> Result<Value, String> {
    let id = required(params, "id")?;
    let (changed, refusal) = match event {
        "node.revoked" => (
            access::revoke_node(pool, id).await,
            "node not found or already blocked",
        ),
        "node.reenrollment_allowed" => (
            access::allow_node_reenrollment(pool, id).await,
            "only a blocked node can be allowed to enroll again",
        ),
        _ => (
            access::remove_revoked_node(pool, id).await,
            "only a blocked node can be removed",
        ),
    };
    if !changed.map_err(failed)? {
        return Err(refusal.into());
    }
    audit(pool, actor, event, "node", id, json!({})).await;
    nodes(pool, "nodes").await
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _dir: tempfile::TempDir,
        pool: SqlitePool,
        owner: String,
    }

    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let pool = ax_global_db::open_and_init(&dir.path().join("global.db"))
            .await
            .unwrap();
        let owner = "owner-1".to_string();
        assert!(access::bootstrap_owner(&pool, &owner, "Olivia Owner", None)
            .await
            .unwrap());
        Fixture {
            _dir: dir,
            pool,
            owner,
        }
    }

    fn admin_key() -> Actor {
        Actor::project_admin("api-key:ops")
    }

    /// A client-token actor for `member` with `role` and the three admin scopes.
    fn token_actor(member: &str, client: &str, role: MemberRole) -> Actor {
        Actor::client(&ClientPrincipal {
            member_id: member.into(),
            client_id: client.into(),
            role,
            scopes: vec![TEAM.into(), CLIENTS.into(), NODES.into()],
        })
    }

    async fn call(f: &Fixture, actor: &Actor, params: Value) -> Result<Value, String> {
        access_tool(&f.pool, actor, &params).await
    }

    async fn add_member(f: &Fixture, name: &str, roles: &[&str]) -> String {
        let actor = token_actor(&f.owner, "owner-client", MemberRole::Owner);
        let out = call(
            f,
            &actor,
            json!({"action":"members.add","display_name":name,"roles":roles}),
        )
        .await
        .unwrap();
        out["id"].as_str().unwrap().to_string()
    }

    async fn add_client(f: &Fixture, member: &str, scopes: &[&str]) -> String {
        let actor = token_actor(&f.owner, "owner-client", MemberRole::Owner);
        let out = call(f, &actor, json!({"action":"clients.add","member_id":member,"display_name":"Laptop","client_type":"cli","scopes":scopes})).await.unwrap();
        out["id"].as_str().unwrap().to_string()
    }

    async fn audit_rows(f: &Fixture) -> Vec<(String, String, String, Option<String>)> {
        sqlx::query_as("SELECT event_type, subject_id, details, actor_client_id FROM security_audit_log ORDER BY rowid")
            .fetch_all(&f.pool)
            .await
            .unwrap()
    }

    fn member_of<'a>(out: &'a Value, id: &str) -> &'a Value {
        out["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .expect("member")
    }

    #[tokio::test]
    async fn describe_says_what_the_caller_may_manage_and_lists_the_catalog() {
        let f = fixture().await;
        for params in [json!({}), json!({"action":"describe"})] {
            let out = call(&f, &admin_key(), params).await.unwrap();
            assert_eq!(out["can"], json!({"team":true,"clients":true,"nodes":true}));
            assert_eq!(
                out["caller"],
                json!({"label":"api-key:ops","memberId":null,"clientId":null,"role":null,"owner":true})
            );
            assert_eq!(out["roles"].as_array().unwrap().len(), 5);
            assert_eq!(
                out["roles"][4],
                json!({"id":"readonly","label":"Read-only","description":"Query context and memory without changing data.","scopes":["memory:read","preflight:read","context:read","share:read"]})
            );
            // The nine scopes of a role, plus admin:global-policy for owners and appointed managers.
            assert_eq!(out["scopes"].as_array().unwrap().len(), 10);
            assert_eq!(out["clientTypes"].as_array().unwrap().len(), 5);
        }
        let only_nodes = Actor::client(&ClientPrincipal {
            member_id: "m".into(),
            client_id: "c".into(),
            role: MemberRole::Admin,
            scopes: vec![NODES.into(), "context:read".into()],
        });
        let out = call(&f, &only_nodes, json!({})).await.unwrap();
        assert_eq!(
            out["can"],
            json!({"team":false,"clients":false,"nodes":true})
        );
        assert_eq!(
            out["caller"],
            json!({"label":"client:c","memberId":"m","clientId":"c","role":"admin","owner":false})
        );
        assert!(only_nodes.any());
        let none = Actor::client(&ClientPrincipal {
            member_id: "m".into(),
            client_id: "c".into(),
            role: MemberRole::Member,
            scopes: vec!["context:read".into()],
        });
        assert!(!none.any());
    }

    #[tokio::test]
    async fn each_area_needs_its_own_permission_and_a_denial_is_audited() {
        let f = fixture().await;
        let cases: &[(&str, [bool; 3], &str)] = &[
            ("members.list", [false, true, true], TEAM),
            ("members.add", [false, true, true], TEAM),
            ("clients.list", [true, false, true], CLIENTS),
            ("tokens.issue", [true, false, true], CLIENTS),
            ("tokens.revoke", [true, false, true], CLIENTS),
            ("nodes.list", [true, true, false], NODES),
            ("nodes.block", [true, true, false], NODES),
        ];
        for (action, [team, clients, nodes], scope) in cases {
            let actor = Actor {
                team: *team,
                clients: *clients,
                nodes: *nodes,
                ..admin_key()
            };
            let err = call(
                &f,
                &actor,
                json!({"action":action,"id":"x","client_id":"x"}),
            )
            .await
            .unwrap_err();
            assert_eq!(
                err,
                format!("This credential may not use {action}: it needs {scope}")
            );
        }
        let rows = audit_rows(&f).await;
        assert_eq!(rows.len(), cases.len());
        assert!(rows
            .iter()
            .all(|(event, _, details, _)| event == "authorization.denied"
                && details.contains("\"actor\":\"api-key:ops\"")));
        assert_eq!(rows[0].1, TEAM);
        // With the permission the same call gets past the gate.
        assert!(call(&f, &admin_key(), json!({"action":"members.list"}))
            .await
            .is_ok());
        assert_eq!(
            call(&f, &admin_key(), json!({"action":"members.destroy"}))
                .await
                .unwrap_err(),
            "unknown action \"members.destroy\""
        );
        assert_eq!(
            call(&f, &admin_key(), json!({"action":"reboot"}))
                .await
                .unwrap_err(),
            "unknown action \"reboot\""
        );
    }

    #[tokio::test]
    async fn members_are_added_changed_disabled_and_removed_with_an_audit_trail() {
        let f = fixture().await;
        let key = admin_key();
        let out = call(&f, &key, json!({"action":"members.add","display_name":"  Ada Admin ","email":"ada@example.test","roles":["member","admin"]})).await.unwrap();
        let ada = out["id"].as_str().unwrap().to_string();
        assert_eq!(member_of(&out, &ada)["display_name"], json!("Ada Admin"));
        assert_eq!(member_of(&out, &ada)["role"], json!("admin"));
        assert_eq!(member_of(&out, &ada)["roles"], json!(["admin", "member"]));
        assert_eq!(member_of(&out, &ada)["email"], json!("ada@example.test"));

        let out = call(
            &f,
            &key,
            json!({"action":"members.set_roles","id":ada,"roles":["readonly"]}),
        )
        .await
        .unwrap();
        assert_eq!(member_of(&out, &ada)["roles"], json!(["readonly"]));
        assert_eq!(member_of(&out, &ada)["status"], json!("active"));
        let out = call(
            &f,
            &key,
            json!({"action":"members.set_status","id":ada,"status":"disabled"}),
        )
        .await
        .unwrap();
        assert_eq!(member_of(&out, &ada)["status"], json!("disabled"));
        assert_eq!(member_of(&out, &ada)["roles"], json!(["readonly"]));
        // Changing roles keeps the status; changing the status keeps the roles.
        let out = call(
            &f,
            &key,
            json!({"action":"members.set_roles","id":ada,"roles":["member"]}),
        )
        .await
        .unwrap();
        assert_eq!(member_of(&out, &ada)["status"], json!("disabled"));
        let out = call(
            &f,
            &key,
            json!({"action":"members.set_status","id":ada,"status":"active"}),
        )
        .await
        .unwrap();
        assert_eq!(member_of(&out, &ada)["roles"], json!(["member"]));
        let out = call(&f, &key, json!({"action":"members.remove","id":ada}))
            .await
            .unwrap();
        assert_eq!(out["members"].as_array().unwrap().len(), 1);

        let events: Vec<String> = audit_rows(&f)
            .await
            .into_iter()
            .map(|(event, subject, details, _)| {
                assert_eq!(subject, ada);
                assert!(
                    details.contains("\"actor\":\"api-key:ops\"")
                        && details.contains("\"via\":\"remote-mcp\""),
                    "{details}"
                );
                event
            })
            .collect();
        assert_eq!(
            events,
            [
                "member.created",
                "member.updated",
                "member.updated",
                "member.updated",
                "member.updated",
                "member.deleted"
            ]
        );
    }

    #[tokio::test]
    async fn member_input_is_validated() {
        let f = fixture().await;
        let key = admin_key();
        let bad: &[(Value, &str)] = &[
            (
                json!({"action":"members.add","roles":["member"]}),
                "display_name is required",
            ),
            (
                json!({"action":"members.add","display_name":"  ","roles":["member"]}),
                "display_name is required",
            ),
            (
                json!({"action":"members.add","display_name":"x".repeat(101),"roles":["member"]}),
                "display_name must be one line of at most 100 characters",
            ),
            (
                json!({"action":"members.add","display_name":"a\nb","roles":["member"]}),
                "display_name must be one line of at most 100 characters",
            ),
            (
                json!({"action":"members.add","display_name":"A","roles":[]}),
                "roles must name at least one role",
            ),
            (
                json!({"action":"members.add","display_name":"A"}),
                "roles must be a list",
            ),
            (
                json!({"action":"members.add","display_name":"A","roles":[1]}),
                "roles must be a list of text",
            ),
            (
                json!({"action":"members.add","display_name":"A","roles":["king"]}),
                "unknown role \"king\"",
            ),
            (
                json!({"action":"members.add","display_name":"A","roles":["member"],"email":"nope"}),
                "email must be an email address",
            ),
            (
                json!({"action":"members.add","display_name":"A","roles":["member"],"email":"a b@x.test"}),
                "email must be an email address",
            ),
            (
                json!({"action":"members.set_roles","roles":["member"]}),
                "id is required",
            ),
            (
                json!({"action":"members.set_roles","id":"ghost","roles":["member"]}),
                "member not found",
            ),
            (
                json!({"action":"members.set_status","id":"ghost","status":"active"}),
                "member not found",
            ),
            (
                json!({"action":"members.set_status","id":f.owner,"status":"asleep"}),
                "status must be active or disabled",
            ),
            (
                json!({"action":"members.remove","id":"ghost"}),
                "member not found",
            ),
        ];
        for (params, message) in bad {
            assert_eq!(
                &call(&f, &key, params.clone()).await.unwrap_err(),
                message,
                "{params}"
            );
        }
        assert_eq!(
            call(&f, &key, json!({"action":"members.list"}))
                .await
                .unwrap()["members"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(
            audit_rows(&f).await.is_empty(),
            "a refused change is not recorded as a change"
        );
        assert!(call(
            &f,
            &key,
            json!({"action":"members.add","display_name":"x".repeat(100),"roles":["member"]})
        )
        .await
        .is_ok());
    }

    #[tokio::test]
    async fn only_an_owner_gives_takes_or_touches_ownership() {
        let f = fixture().await;
        let admin = add_member(&f, "Ada Admin", &["admin"]).await;
        let non_owners = [token_actor(&admin, "ada-client", MemberRole::Admin)];
        let message = "Only an owner can assign ownership or change an owner";
        for actor in &non_owners {
            for params in [
                json!({"action":"members.add","display_name":"New","roles":["owner"]}),
                json!({"action":"members.add","display_name":"New","roles":["member","owner"]}),
                json!({"action":"members.set_roles","id":admin,"roles":["owner"]}),
                json!({"action":"members.set_roles","id":f.owner,"roles":["member"]}),
                json!({"action":"members.set_status","id":f.owner,"status":"disabled"}),
                json!({"action":"members.remove","id":f.owner}),
                json!({"action":"clients.add","member_id":f.owner,"display_name":"X","client_type":"cli","scopes":[]}),
            ] {
                assert_eq!(
                    call(&f, actor, params.clone()).await.unwrap_err(),
                    message,
                    "{params}"
                );
            }
        }
        let owner = token_actor(&f.owner, "owner-client", MemberRole::Owner);
        let out = call(
            &f,
            &owner,
            json!({"action":"members.set_roles","id":admin,"roles":["owner"]}),
        )
        .await
        .unwrap();
        assert_eq!(member_of(&out, &admin)["role"], json!("owner"));
        // An owner's client and its tokens are an owner's business as well.
        let client = add_client(&f, &f.owner, &["context:read"]).await;
        for actor in &non_owners {
            for params in [
                json!({"action":"clients.set_scopes","id":client,"scopes":[]}),
                json!({"action":"clients.revoke","id":client}),
                json!({"action":"tokens.issue","client_id":client}),
                json!({"action":"tokens.rotate","client_id":client}),
            ] {
                assert_eq!(
                    call(&f, actor, params.clone()).await.unwrap_err(),
                    message,
                    "{params}"
                );
            }
        }
    }

    #[tokio::test]
    async fn the_project_admin_grant_has_an_owners_rights() {
        let f = fixture().await;
        let key = admin_key();
        assert_eq!(describe(&key)["caller"]["owner"], json!(true));
        assert_eq!(
            describe(&token_actor("m", "c", MemberRole::Admin))["caller"]["owner"],
            json!(false)
        );
        let client = add_client(&f, &f.owner, &["context:read"]).await;
        let issued = call(
            &f,
            &key,
            json!({"action":"tokens.issue","client_id":client}),
        )
        .await
        .unwrap();
        assert!(issued["credential"]["token"]
            .as_str()
            .is_some_and(|t| !t.is_empty()));
        let second = add_member(&f, "Second", &["member"]).await;
        let out = call(
            &f,
            &key,
            json!({"action":"members.set_roles","id":second,"roles":["owner"]}),
        )
        .await
        .unwrap();
        assert_eq!(member_of(&out, &second)["role"], json!("owner"));
        // The last-owner guard holds for the admin grant too.
        call(&f, &key, json!({"action":"members.remove","id":second}))
            .await
            .unwrap();
        assert_eq!(
            call(&f, &key, json!({"action":"members.remove","id":f.owner}))
                .await
                .unwrap_err(),
            "last active owner cannot be deleted"
        );
    }

    #[tokio::test]
    async fn only_a_revoked_token_is_removed_and_the_removal_is_audited() {
        let f = fixture().await;
        let key = admin_key();
        let client = add_client(&f, &f.owner, &["context:read"]).await;
        let issued = call(
            &f,
            &key,
            json!({"action":"tokens.issue","client_id":client}),
        )
        .await
        .unwrap();
        let id = issued["credential"]["id"].as_str().unwrap().to_string();
        let remove = json!({"action":"tokens.remove","id":id});
        assert_eq!(
            call(&f, &key, remove.clone()).await.unwrap_err(),
            "Only a revoked token can be removed; revoke it first"
        );
        assert_eq!(
            call(&f, &key, json!({"action":"tokens.remove","id":"ghost"}))
                .await
                .unwrap_err(),
            "token not found"
        );
        call(&f, &key, json!({"action":"tokens.revoke","id":id}))
            .await
            .unwrap();
        // A client token of another role does not touch an owner's token.
        let admin = add_member(&f, "Ada Admin", &["admin"]).await;
        assert_eq!(
            call(
                &f,
                &token_actor(&admin, "ada-client", MemberRole::Admin),
                remove.clone()
            )
            .await
            .unwrap_err(),
            "Only an owner can assign ownership or change an owner"
        );
        let out = call(&f, &key, remove.clone()).await.unwrap();
        assert!(out["credentials"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["id"] != json!(id)));
        assert_eq!(call(&f, &key, remove).await.unwrap_err(), "token not found");
        let events: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM security_audit_log WHERE event_type='client.token_removed' AND subject_id=?",
        )
        .bind(&id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(events, 1);
    }

    #[tokio::test]
    async fn the_last_active_owner_stays() {
        let f = fixture().await;
        let owner = token_actor("someone-else", "other-client", MemberRole::Owner);
        for params in [
            json!({"action":"members.set_roles","id":f.owner,"roles":["member"]}),
            json!({"action":"members.set_status","id":f.owner,"status":"disabled"}),
        ] {
            assert_eq!(
                call(&f, &owner, params).await.unwrap_err(),
                "member not found or last active owner cannot be changed"
            );
        }
        assert_eq!(
            call(&f, &owner, json!({"action":"members.remove","id":f.owner}))
                .await
                .unwrap_err(),
            "last active owner cannot be deleted"
        );
        // With a second owner the first one can go.
        add_member(&f, "Second Owner", &["owner"]).await;
        assert!(
            call(&f, &owner, json!({"action":"members.remove","id":f.owner}))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn a_caller_cannot_cut_off_itself() {
        let f = fixture().await;
        add_member(&f, "Second Owner", &["owner"]).await;
        let client = add_client(&f, &f.owner, &["admin:clients"]).await;
        let me = token_actor(&f.owner, &client, MemberRole::Owner);
        let issued = call(&f, &me, json!({"action":"tokens.issue","client_id":client}))
            .await
            .unwrap();
        let token_id = issued["credential"]["id"].as_str().unwrap().to_string();
        let refused: &[(Value, &str)] = &[
            (
                json!({"action":"members.set_status","id":f.owner,"status":"disabled"}),
                "You cannot disable your own member",
            ),
            (
                json!({"action":"members.remove","id":f.owner}),
                "You cannot remove your own member",
            ),
            (
                json!({"action":"clients.revoke","id":client}),
                "You cannot revoke the client you are connected with",
            ),
            (
                json!({"action":"tokens.rotate","client_id":client}),
                "You cannot rotate the tokens of the client you are connected with",
            ),
            (
                json!({"action":"tokens.revoke","id":token_id}),
                "You cannot revoke a token of the client you are connected with",
            ),
        ];
        for (params, message) in refused {
            assert_eq!(&call(&f, &me, params.clone()).await.unwrap_err(), message);
        }
        // Enabling itself, issuing one more token and acting on another client are fine.
        assert!(call(
            &f,
            &me,
            json!({"action":"members.set_status","id":f.owner,"status":"active"})
        )
        .await
        .is_ok());
        assert!(
            call(&f, &me, json!({"action":"tokens.issue","client_id":client}))
                .await
                .is_ok()
        );
        let other = add_client(&f, &f.owner, &[]).await;
        assert!(call(&f, &me, json!({"action":"clients.revoke","id":other}))
            .await
            .is_ok());
        // Another caller can do all of it.
        let colleague = token_actor("second", "their-client", MemberRole::Owner);
        assert!(call(
            &f,
            &colleague,
            json!({"action":"tokens.revoke","id":token_id})
        )
        .await
        .is_ok());
        assert!(call(
            &f,
            &colleague,
            json!({"action":"clients.revoke","id":client})
        )
        .await
        .is_ok());
    }

    #[tokio::test]
    async fn clients_carry_scopes_within_the_role_and_can_be_revoked() {
        let f = fixture().await;
        let key = admin_key();
        let reader = add_member(&f, "Rita Reader", &["readonly"]).await;
        let out = call(&f, &key, json!({"action":"clients.add","member_id":reader,"display_name":"Rita's Cursor","client_type":"cursor","scopes":["memory:read","context:read"]})).await.unwrap();
        let client = out["id"].as_str().unwrap().to_string();
        let row = out["clients"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == client.as_str())
            .unwrap();
        assert_eq!(row["member_id"], json!(reader));
        assert_eq!(row["client_type"], json!("cursor"));
        assert_eq!(row["scopes"], json!(["memory:read", "context:read"]));
        assert_eq!(out["credentials"], json!([]));

        for (scopes, message) in [
            (
                json!(["memory:write"]),
                "scope memory:write exceeds the member role",
            ),
            (
                json!(["admin:team"]),
                "scope admin:team exceeds the member role",
            ),
            (json!(["root"]), "unknown client scope: root"),
        ] {
            assert_eq!(
                call(
                    &f,
                    &key,
                    json!({"action":"clients.set_scopes","id":client,"scopes":scopes})
                )
                .await
                .unwrap_err(),
                message
            );
            assert_eq!(call(&f, &key, json!({"action":"clients.add","member_id":reader,"display_name":"X","client_type":"cli","scopes":scopes})).await.unwrap_err(), message);
        }
        let out = call(
            &f,
            &key,
            json!({"action":"clients.set_scopes","id":client,"scopes":["preflight:read"]}),
        )
        .await
        .unwrap();
        assert_eq!(out["clients"][0]["scopes"], json!(["preflight:read"]));

        for (params, message) in [
            (
                json!({"action":"clients.add","member_id":reader,"display_name":"X","client_type":"toaster","scopes":[]}),
                "unknown client_type \"toaster\"",
            ),
            (
                json!({"action":"clients.add","member_id":"ghost","display_name":"X","client_type":"cli","scopes":[]}),
                "member not found",
            ),
            (
                json!({"action":"clients.add","member_id":reader,"client_type":"cli","scopes":[]}),
                "display_name is required",
            ),
            (
                json!({"action":"clients.add","member_id":reader,"display_name":"X","client_type":"cli"}),
                "scopes must be a list",
            ),
            (
                json!({"action":"clients.set_scopes","id":"ghost","scopes":[]}),
                "client not found",
            ),
            (
                json!({"action":"clients.revoke","id":"ghost"}),
                "client not found",
            ),
        ] {
            assert_eq!(
                call(&f, &key, params.clone()).await.unwrap_err(),
                message,
                "{params}"
            );
        }

        let out = call(&f, &key, json!({"action":"clients.revoke","id":client}))
            .await
            .unwrap();
        assert_eq!(out["clients"][0]["status"], json!("revoked"));
        assert_eq!(
            call(&f, &key, json!({"action":"clients.revoke","id":client}))
                .await
                .unwrap_err(),
            "client is already revoked"
        );
        let events: Vec<String> = audit_rows(&f)
            .await
            .into_iter()
            .map(|r| r.0)
            .filter(|e| e.starts_with("client."))
            .collect();
        assert_eq!(
            events,
            ["client.created", "client.scopes_updated", "client.revoked"]
        );
    }

    #[tokio::test]
    async fn a_token_is_returned_once_works_and_stops_working_when_revoked() {
        let f = fixture().await;
        let key = admin_key();
        let member = add_member(&f, "Mo Member", &["member"]).await;
        let client = add_client(&f, &member, &["context:read"]).await;

        let issued = call(
            &f,
            &key,
            json!({"action":"tokens.issue","client_id":client}),
        )
        .await
        .unwrap();
        let token = issued["credential"]["token"].as_str().unwrap().to_string();
        let token_id = issued["credential"]["id"].as_str().unwrap().to_string();
        assert!(token.starts_with("axc_") && token.len() > 40);
        assert_eq!(issued["credential"]["token_prefix"], json!(token[..12]));
        assert_eq!(
            issued["text"],
            json!("Token issued. It is shown once and cannot be read again.")
        );
        let principal = access::authenticate_client_token(&f.pool, &token)
            .await
            .unwrap()
            .expect("the token works");
        assert_eq!(principal.client_id, client);

        // No later answer and no audit row holds the value.
        let later = call(&f, &key, json!({"action":"clients.list"}))
            .await
            .unwrap();
        assert_eq!(later["credentials"][0]["token_prefix"], json!(token[..12]));
        assert!(later.get("credential").is_none());
        for text in [later.to_string(), format!("{:?}", audit_rows(&f).await)] {
            assert!(!text.contains(&token), "the token leaked");
        }

        let out = call(&f, &key, json!({"action":"tokens.revoke","id":token_id}))
            .await
            .unwrap();
        assert!(out["credentials"][0]["revoked_at"].is_string());
        assert!(access::authenticate_client_token(&f.pool, &token)
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            call(&f, &key, json!({"action":"tokens.revoke","id":token_id}))
                .await
                .unwrap_err(),
            "token is already revoked"
        );
        assert_eq!(
            call(&f, &key, json!({"action":"tokens.revoke","id":"ghost"}))
                .await
                .unwrap_err(),
            "token not found"
        );
        assert_eq!(
            call(
                &f,
                &key,
                json!({"action":"tokens.issue","client_id":"ghost"})
            )
            .await
            .unwrap_err(),
            "client not found"
        );
        assert_eq!(
            call(&f, &key, json!({"action":"tokens.issue"}))
                .await
                .unwrap_err(),
            "client_id is required"
        );

        // Rotate: every earlier token stops, the new one works.
        let first = call(
            &f,
            &key,
            json!({"action":"tokens.issue","client_id":client}),
        )
        .await
        .unwrap()["credential"]["token"]
            .as_str()
            .unwrap()
            .to_string();
        let rotated = call(
            &f,
            &key,
            json!({"action":"tokens.rotate","client_id":client}),
        )
        .await
        .unwrap()["credential"]["token"]
            .as_str()
            .unwrap()
            .to_string();
        assert_ne!(first, rotated);
        assert!(access::authenticate_client_token(&f.pool, &first)
            .await
            .unwrap()
            .is_none());
        assert!(access::authenticate_client_token(&f.pool, &rotated)
            .await
            .unwrap()
            .is_some());

        // A disabled member's token stops working, and no new one is issued.
        call(
            &f,
            &key,
            json!({"action":"members.set_status","id":member,"status":"disabled"}),
        )
        .await
        .unwrap();
        assert!(access::authenticate_client_token(&f.pool, &rotated)
            .await
            .unwrap()
            .is_none());
        assert!(call(
            &f,
            &key,
            json!({"action":"tokens.issue","client_id":client})
        )
        .await
        .is_err());

        let events: Vec<String> = audit_rows(&f)
            .await
            .into_iter()
            .map(|r| r.0)
            .filter(|e| e.contains("token"))
            .collect();
        assert_eq!(
            events,
            [
                "client.token_issued",
                "client.token_revoked",
                "client.token_issued",
                "client.token_rotated"
            ]
        );
    }

    #[tokio::test]
    async fn nodes_are_blocked_allowed_back_and_removed() {
        let f = fixture().await;
        let key = admin_key();
        access::register_trusted_replica(
            &f.pool,
            "node-1",
            "Replica one",
            Some("https://replica.example.test"),
            "proj",
        )
        .await
        .unwrap();
        let out = call(&f, &key, json!({"action":"nodes.list"}))
            .await
            .unwrap();
        assert_eq!(out["nodes"][0]["trust_state"], json!("trusted"));
        assert_eq!(out["text"], json!("1 nodes"));

        // Only a blocked node can be allowed back or removed.
        assert_eq!(
            call(
                &f,
                &key,
                json!({"action":"nodes.allow_reenrollment","id":"node-1"})
            )
            .await
            .unwrap_err(),
            "only a blocked node can be allowed to enroll again"
        );
        assert_eq!(
            call(&f, &key, json!({"action":"nodes.remove","id":"node-1"}))
                .await
                .unwrap_err(),
            "only a blocked node can be removed"
        );
        let out = call(&f, &key, json!({"action":"nodes.block","id":"node-1"}))
            .await
            .unwrap();
        assert_eq!(out["nodes"][0]["trust_state"], json!("revoked"));
        assert_eq!(
            call(&f, &key, json!({"action":"nodes.block","id":"node-1"}))
                .await
                .unwrap_err(),
            "node not found or already blocked"
        );
        assert_eq!(
            call(&f, &key, json!({"action":"nodes.block","id":"ghost"}))
                .await
                .unwrap_err(),
            "node not found or already blocked"
        );
        assert_eq!(
            call(&f, &key, json!({"action":"nodes.block"}))
                .await
                .unwrap_err(),
            "id is required"
        );
        let out = call(
            &f,
            &key,
            json!({"action":"nodes.allow_reenrollment","id":"node-1"}),
        )
        .await
        .unwrap();
        assert_eq!(out["nodes"][0]["trust_state"], json!("pending"));
        call(&f, &key, json!({"action":"nodes.block","id":"node-1"}))
            .await
            .unwrap();
        let out = call(&f, &key, json!({"action":"nodes.remove","id":"node-1"}))
            .await
            .unwrap();
        assert_eq!(out["nodes"], json!([]));

        // (Registering the node in this test wrote `node.registered` itself.)
        let events: Vec<String> = audit_rows(&f)
            .await
            .into_iter()
            .map(|r| r.0)
            .filter(|e| e != "node.registered")
            .collect();
        assert_eq!(
            events,
            [
                "node.revoked",
                "node.reenrollment_allowed",
                "node.revoked",
                "node.removed"
            ]
        );
    }

    #[tokio::test]
    async fn a_client_token_is_audited_as_its_member_and_client() {
        let f = fixture().await;
        // The audit table refers to real members and clients.
        access::create_client(&f.pool, "owner-laptop", &f.owner, "Laptop", "cli", &[])
            .await
            .unwrap();
        let actor = token_actor(&f.owner, "owner-laptop", MemberRole::Owner);
        call(
            &f,
            &actor,
            json!({"action":"members.add","display_name":"New","roles":["member"]}),
        )
        .await
        .unwrap();
        let (member, client, details): (Option<String>, Option<String>, String) = sqlx::query_as(
            "SELECT actor_member_id, actor_client_id, details FROM security_audit_log",
        )
        .fetch_one(&f.pool)
        .await
        .unwrap();
        assert_eq!(member.as_deref(), Some(f.owner.as_str()));
        assert_eq!(client.as_deref(), Some("owner-laptop"));
        assert!(details.contains("\"actor\":\"client:owner-laptop\""));
    }

    #[test]
    fn the_definition_names_every_action() {
        let actions = definition()["inputSchema"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap()
            .len();
        assert_eq!(actions, 18);
        assert_eq!(definition()["name"], json!("ax_access"));
    }
}
