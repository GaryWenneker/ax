//! `ax_global_policy` on the remote server: the rules and skills of the global
//! level, which apply to every project of this machine, and who may change
//! them (docs/specs/global-policy-managers/SPEC.md).
//!
//! Changing one needs the capability: an owner has it, and so has a member an
//! owner appointed. Only an owner appoints. A credential that administers
//! something else on the machine is offered the tool to read; every other
//! credential keeps reading them through `ax_rules` and `ax_skill`. The data and its rules live in `ax_global_db::access` and
//! `ax_global_db::policy`; this module adds who may call what, the shape of
//! the answers and the audit trail.

use std::path::Path;

use ax_global_db::access::{self, ClientPrincipal, MemberRole, GLOBAL_POLICY_SCOPE};
use ax_global_db::policy::{self as store, PolicyKind};
use ax_policy::global_level::{self, Kind};
use ax_policy::global_payload::{
    payload_to_rule, payload_to_skill, rule_doc_from_parts, skill_doc_from_parts,
};
use serde_json::{json, Value};
use sqlx::SqlitePool;

/// Recorded as the source of a revision this tool writes.
const SOURCE: &str = "global-policy";
const DENIED: &str = "Only an owner or a global policy manager that an owner appointed can change global rules and skills";
const OWNER_ONLY: &str = "Only an owner can appoint or revoke a global policy manager";

/// Who is calling, as the remote server established it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    /// Written to the audit trail, e.g. `key:ops` or `client:<id>`.
    pub label: String,
    /// Set for a client token: the member it belongs to.
    pub member_id: Option<String>,
    /// Set for a client token: the client it belongs to.
    pub client_id: Option<String>,
    /// May change global rules and skills.
    pub manage: bool,
    /// May appoint and revoke managers.
    pub owner: bool,
}

impl Actor {
    /// A credential with the project admin grant. It is no member, but by the
    /// owner's rule the admin of the machine may do what an owner may.
    pub fn project_admin(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            member_id: None,
            client_id: None,
            manage: true,
            owner: true,
        }
    }

    /// A client token. `authenticate_client_token` leaves the scope in only
    /// while the member is an owner or an appointed manager.
    pub fn client(principal: &ClientPrincipal) -> Self {
        let manage = principal.allows(GLOBAL_POLICY_SCOPE);
        Self {
            label: format!("client:{}", principal.client_id),
            member_id: Some(principal.member_id.clone()),
            client_id: Some(principal.client_id.clone()),
            manage,
            owner: manage && principal.role == MemberRole::Owner,
        }
    }

    /// A credential that is offered the tool without the capability: it reads.
    pub fn reader(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            member_id: None,
            client_id: None,
            manage: false,
            owner: false,
        }
    }
}

pub fn definition() -> Value {
    json!({
        "name": "ax_global_policy",
        "description": "Remote MCP only, for a credential with the admin grant or a client token with an admin scope. The rules and skills of the global level: they apply to every project of this machine, not only this one. describe (default) says what this credential may do. list and get read them. save creates or replaces one and delete removes it from the global level; both need an owner or a global policy manager that an owner appointed (a client token also needs the scope admin:global-policy). managers.list shows the appointed managers; managers.grant and managers.revoke take a member_id and are for an owner only.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["describe", "list", "get", "save", "delete", "managers.list", "managers.grant", "managers.revoke"], "description": "Default describe" },
                "kind": { "type": "string", "enum": ["rule", "skill"], "description": "For get, save and delete; for list: only this kind" },
                "id": { "type": "string", "description": "For get and delete: the id of the rule or the name of the skill" },
                "item": {
                    "type": "object",
                    "description": "For save: frontmatter (a rule needs id and level, a skill name and description) and body",
                    "properties": { "frontmatter": { "type": "object" }, "body": { "type": "string" } },
                    "required": ["frontmatter", "body"]
                },
                "expected_version": { "type": "integer", "description": "For save and delete of an existing item: the version get returned. A change to another version is refused. 0 for a new item." },
                "member_id": { "type": "string", "description": "For managers.grant and managers.revoke" }
            },
            "additionalProperties": false
        }
    })
}

fn failed(e: impl std::fmt::Display) -> String {
    e.to_string()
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
    // Best effort, as for `ax_access`: the change stands without its row.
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

fn kinds(kind: Kind) -> (PolicyKind, &'static str) {
    match kind {
        Kind::Rule => (PolicyKind::Rules, "rule"),
        Kind::Skill => (PolicyKind::Skills, "skill"),
    }
}

fn kind_of(args: &Value, required: bool) -> Result<Option<Kind>, String> {
    match args.get("kind") {
        Some(Value::String(kind)) if kind == "rule" => Ok(Some(Kind::Rule)),
        Some(Value::String(kind)) if kind == "skill" => Ok(Some(Kind::Skill)),
        None | Some(Value::Null) if !required => Ok(None),
        _ => Err("kind must be rule or skill".into()),
    }
}

fn required<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{key} is required"))
}

/// One stored item, read back into a document.
struct Stored {
    changed_ms: i64,
    copies: usize,
    /// `frontmatter`, `body` and `raw`.
    item: Value,
}

async fn stored(pool: &SqlitePool, kind: Kind, id: &str) -> Result<Option<Stored>, String> {
    let level = global_level::load_from_pool(pool).await.map_err(failed)?;
    let Some(lead) = level.leader(kind, id) else {
        return Ok(None);
    };
    let copies = level.items(kind).get(id).map_or(1, Vec::len);
    let (policy_kind, _) = kinds(kind);
    let Some(payload) = store::load_policy_item(pool, lead.project_id, policy_kind, id)
        .await
        .map_err(failed)?
    else {
        return Ok(None);
    };
    let source = format!("global.db:{}:{id}", lead.project_id);
    let item = match kind {
        Kind::Rule => {
            let (fm, body) = payload_to_rule(&payload)?;
            let doc = rule_doc_from_parts(fm, body, source);
            json!({ "frontmatter": doc.frontmatter, "body": doc.body, "raw": doc.raw })
        }
        Kind::Skill => {
            let (fm, body) = payload_to_skill(&payload)?;
            let doc = skill_doc_from_parts(fm, body, source);
            json!({ "frontmatter": doc.frontmatter, "body": doc.body, "raw": doc.raw })
        }
    };
    Ok(Some(Stored {
        changed_ms: lead.changed_ms,
        copies,
        item,
    }))
}

async fn version(pool: &SqlitePool, kind: Kind, id: &str) -> Result<i64, String> {
    store::current_version(pool, kinds(kind).0, id)
        .await
        .map_err(failed)
}

async fn rows(pool: &SqlitePool, kind: Kind) -> Result<Vec<Value>, String> {
    let level = global_level::load_from_pool(pool).await.map_err(failed)?;
    let label = kinds(kind).1;
    let mut out = Vec::new();
    for id in level.items(kind).keys() {
        // A row that does not read back as a rule or skill is still listed, so
        // that it can be seen and removed.
        let (frontmatter, changed_ms, copies, problem) = match stored(pool, kind, id).await {
            Ok(Some(found)) => (
                found.item["frontmatter"].clone(),
                found.changed_ms,
                found.copies,
                None,
            ),
            Ok(None) => continue,
            Err(problem) => (json!({}), 0, 1, Some(problem)),
        };
        out.push(json!({
            "kind": label,
            "id": id,
            "frontmatter": frontmatter,
            "version": version(pool, kind, id).await?,
            "changedMs": changed_ms,
            "copies": copies,
            "problem": problem,
        }));
    }
    Ok(out)
}

async fn listing(pool: &SqlitePool, only: Option<Kind>, text: String) -> Result<Value, String> {
    let mut items = Vec::new();
    for kind in [Kind::Rule, Kind::Skill] {
        if only.is_none_or(|only| only == kind) {
            items.extend(rows(pool, kind).await?);
        }
    }
    let text = if text.is_empty() {
        format!("{} global rules and skills", items.len())
    } else {
        text
    };
    Ok(json!({ "text": text, "items": items }))
}

async fn managers(pool: &SqlitePool, actor: &Actor, text: String) -> Result<Value, String> {
    let managers = access::list_global_policy_managers(pool)
        .await
        .map_err(failed)?;
    let members = access::list_members(pool).await.map_err(failed)?;
    let owners: Vec<Value> = members
        .iter()
        .filter(|m| m.role == MemberRole::Owner && m.status == "active")
        .map(|m| json!({ "memberId": m.id, "displayName": m.display_name }))
        .collect();
    // Who could be appointed is the owner's to see: it is the team list.
    let candidates: Vec<Value> = if actor.owner {
        members
            .iter()
            .filter(|m| {
                m.status == "active"
                    && !matches!(m.role, MemberRole::Owner | MemberRole::Readonly)
                    && !managers.iter().any(|g| g.member_id == m.id)
            })
            .map(|m| json!({ "memberId": m.id, "displayName": m.display_name, "role": m.role }))
            .collect()
    } else {
        Vec::new()
    };
    let text = if text.is_empty() {
        format!("{} global policy managers", managers.len())
    } else {
        text
    };
    Ok(json!({
        "text": text,
        "owners": owners,
        "managers": managers.iter().map(|g| json!({
            "memberId": g.member_id,
            "displayName": g.display_name,
            "role": g.role,
            // A disabled or read-only manager keeps the appointment without the capability.
            "active": g.status == "active" && g.role != MemberRole::Readonly,
            "grantedBy": g.granted_by,
            "grantedAt": g.granted_at,
        })).collect::<Vec<_>>(),
        "candidates": candidates,
        "can": { "manage": actor.manage, "appoint": actor.owner },
    }))
}

fn describe(actor: &Actor) -> Value {
    json!({
        "text": "What this credential may do with global rules and skills",
        "can": { "read": true, "manage": actor.manage, "appoint": actor.owner },
        // What the capability also opens in `ax_policy_manage`: the rules and
        // skills of these scopes, next to the project's own.
        "policyScopes": if actor.manage { json!(crate::policy_scope_grant::WIDE_SCOPES) } else { json!([]) },
        "scope": GLOBAL_POLICY_SCOPE,
        "caller": { "label": actor.label, "memberId": actor.member_id, "clientId": actor.client_id },
        "reason": if actor.manage { Value::Null } else { json!(DENIED) },
    })
}

async fn refuse(
    pool: &SqlitePool,
    actor: &Actor,
    action: &str,
    message: &str,
) -> Result<Value, String> {
    audit(
        pool,
        actor,
        "authorization.denied",
        "scope",
        GLOBAL_POLICY_SCOPE,
        json!({ "action": action }),
    )
    .await;
    Err(message.to_string())
}

/// The version the caller read, when it sent one. It is compared inside the
/// write transaction (`*_expecting` in the store), never before it.
fn expected_version(args: &Value) -> Result<Option<i64>, String> {
    match args.get("expected_version") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_i64()
            .map(Some)
            .ok_or_else(|| "expected_version must be a whole number".to_string()),
    }
}

/// A store error, with a lost update said in words.
fn write_failed(kind: Kind, id: &str, e: anyhow::Error) -> String {
    match e.downcast_ref::<store::VersionConflict>() {
        Some(conflict) => format!("{} {id} {conflict}. Read it again.", kinds(kind).1),
        None => failed(e),
    }
}

async fn save(
    pool: &SqlitePool,
    home: &Path,
    actor: &Actor,
    args: &Value,
) -> Result<Value, String> {
    let kind = kind_of(args, true)?.ok_or("kind must be rule or skill")?;
    let (policy_kind, label) = kinds(kind);
    let item = args.get("item").ok_or("item is required")?;
    let mut fm = item
        .get("frontmatter")
        .filter(|fm| fm.is_object())
        .cloned()
        .ok_or("item.frontmatter is required")?;
    let body = item
        .get("body")
        .and_then(Value::as_str)
        .ok_or("item.body is required")?
        .to_string();
    // An item of the global level is not written to a file or a policy root.
    for key in ["source", "rootId", "root_id", "storage"] {
        if fm.get(key).is_some_and(|v| !v.is_null()) {
            return Err(format!("{key} cannot be set on a global {label}"));
        }
    }
    fm["scope"] = json!("company");
    // Serialized and parsed again: the parser holds the rules of a valid item.
    let invalid = |e: ax_policy::ValidationError| ax_policy::parse::format_validation(&e);
    let parsed = match kind {
        Kind::Rule => {
            let fm: ax_policy::RuleFrontmatter =
                serde_json::from_value(fm).map_err(|e| format!("invalid frontmatter: {e}"))?;
            let raw = ax_policy::serialize_rule(&fm, &body);
            let doc = ax_policy::parse_rule_file(Path::new("global.mdc"), &raw).map_err(invalid)?;
            Parsed::Rule(doc.frontmatter, doc.body)
        }
        Kind::Skill => {
            let fm: ax_policy::SkillFrontmatter =
                serde_json::from_value(fm).map_err(|e| format!("invalid frontmatter: {e}"))?;
            let raw = ax_policy::serialize_skill(&fm, &body);
            let doc = ax_policy::parse_skill_file(Path::new("SKILL.md"), &raw).map_err(invalid)?;
            Parsed::Skill(doc.frontmatter, doc.body)
        }
    };
    let id = match &parsed {
        Parsed::Rule(fm, _) => fm.id.clone(),
        Parsed::Skill(fm, _) => fm.name.clone(),
    };
    let expected = expected_version(args)?;
    // An existing name is updated where it leads; a new one is filed under the machine.
    let level = global_level::load_from_pool(pool).await.map_err(failed)?;
    let existing = level.leader(kind, &id).map(|lead| lead.project_id);
    let project_id = match existing {
        Some(project_id) => project_id,
        None => store::ensure_project(pool, &home.join(".ax"))
            .await
            .map_err(failed)?,
    };
    let source = format!("global.db:{project_id}:{id}");
    let doc = match parsed {
        Parsed::Rule(fm, body) => serde_json::to_value(rule_doc_from_parts(fm, body, source)),
        Parsed::Skill(fm, body) => serde_json::to_value(skill_doc_from_parts(fm, body, source)),
    }
    .map_err(failed)?;
    let flat = store::flatten_list_item(doc, policy_kind, &id);
    let written = store::upsert_policy_item_expecting(
        pool,
        project_id,
        policy_kind,
        &id,
        &flat,
        SOURCE,
        expected,
    )
    .await
    .map_err(|e| write_failed(kind, &id, e))?;
    finish(pool, actor, kind, &id, existing.is_some(), written).await
}

enum Parsed {
    Rule(ax_policy::RuleFrontmatter, String),
    Skill(ax_policy::SkillFrontmatter, String),
}

/// The audit row and the answer of a save.
async fn finish(
    pool: &SqlitePool,
    actor: &Actor,
    kind: Kind,
    id: &str,
    existed: bool,
    written: Option<i64>,
) -> Result<Value, String> {
    let label = kinds(kind).1;
    let verb = match (existed, written) {
        (_, None) => "unchanged",
        (true, _) => "updated",
        (false, _) => "created",
    };
    if written.is_some() {
        audit(
            pool,
            actor,
            &format!("global_policy.{label}_saved"),
            &format!("global_{label}"),
            id,
            json!({ "change": verb, "version": written }),
        )
        .await;
    }
    let found = stored(pool, kind, id)
        .await?
        .ok_or_else(|| format!("{label} {id} was not stored"))?;
    Ok(json!({
        "text": format!("global {label} {id} {verb}"),
        "ok": true,
        "kind": label,
        "id": id,
        "change": verb,
        "item": found.item,
        "version": version(pool, kind, id).await?,
    }))
}

async fn delete(pool: &SqlitePool, actor: &Actor, args: &Value) -> Result<Value, String> {
    let kind = kind_of(args, true)?.ok_or("kind must be rule or skill")?;
    let (policy_kind, label) = kinds(kind);
    let id = required(args, "id")?;
    let level = global_level::load_from_pool(pool).await.map_err(failed)?;
    if level.leader(kind, id).is_none() {
        return Err(format!("global {label} not found: {id}"));
    }
    let expected = expected_version(args)?;
    let removed =
        store::delete_global_policy_item_expecting(pool, policy_kind, id, SOURCE, expected)
            .await
            .map_err(|e| write_failed(kind, id, e))?;
    audit(
        pool,
        actor,
        &format!("global_policy.{label}_deleted"),
        &format!("global_{label}"),
        id,
        json!({ "copies": removed }),
    )
    .await;
    let mut out = listing(pool, None, format!("global {label} {id} deleted")).await?;
    out["ok"] = json!(true);
    out["kind"] = json!(label);
    out["id"] = json!(id);
    Ok(out)
}

/// Runs `ax_global_policy` for `actor` against the access database. `home` is
/// the home directory of the server: a new item is filed under `home/.ax`.
pub async fn tool(
    pool: &SqlitePool,
    home: &Path,
    actor: &Actor,
    args: &Value,
) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    if let Some(extra) = arguments.keys().find(|key| {
        !matches!(
            key.as_str(),
            "action" | "kind" | "id" | "item" | "expected_version" | "member_id" | "session"
        )
    }) {
        return Err(format!("unknown argument {extra:?}"));
    }
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("describe");
    match action {
        "describe" => Ok(describe(actor)),
        "list" => listing(pool, kind_of(args, false)?, String::new()).await,
        "get" => {
            let kind = kind_of(args, true)?.ok_or("kind must be rule or skill")?;
            let label = kinds(kind).1;
            let id = required(args, "id")?;
            let found = stored(pool, kind, id)
                .await?
                .ok_or_else(|| format!("global {label} not found: {id}"))?;
            Ok(json!({
                "text": format!("global {label} {id}"),
                "kind": label,
                "id": id,
                "item": found.item,
                "version": version(pool, kind, id).await?,
                "changedMs": found.changed_ms,
                "copies": found.copies,
            }))
        }
        "save" | "delete" => {
            if !actor.manage {
                return refuse(pool, actor, action, DENIED).await;
            }
            if action == "save" {
                save(pool, home, actor, args).await
            } else {
                delete(pool, actor, args).await
            }
        }
        "managers.list" => managers(pool, actor, String::new()).await,
        "managers.grant" | "managers.revoke" => {
            if !actor.owner {
                return refuse(pool, actor, action, OWNER_ONLY).await;
            }
            let member = required(args, "member_id")?;
            let (changed, event, done) = if action == "managers.grant" {
                (
                    access::grant_global_policy_manager(pool, member, &actor.label)
                        .await
                        .map_err(failed)?,
                    "global_policy.manager_granted",
                    "appointed as global policy manager",
                )
            } else {
                (
                    access::revoke_global_policy_manager(pool, member)
                        .await
                        .map_err(failed)?,
                    "global_policy.manager_revoked",
                    "no longer a global policy manager",
                )
            };
            if changed {
                audit(pool, actor, event, "member", member, json!({})).await;
            }
            let text = if changed {
                format!("{member} {done}")
            } else {
                format!("{member}: nothing to change")
            };
            managers(pool, actor, text).await
        }
        other => Err(format!(
            "unknown action {other:?}: use describe, list, get, save, delete, managers.list, managers.grant or managers.revoke"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture {
        _dir: tempfile::TempDir,
        pool: SqlitePool,
        home: std::path::PathBuf,
    }

    /// An owner, an admin and a member; nobody is appointed.
    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let pool = ax_global_db::open_and_init(&dir.path().join("global.db"))
            .await
            .unwrap();
        access::bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        access::create_member(&pool, "admin", "Admin", None, MemberRole::Admin)
            .await
            .unwrap();
        access::create_member(&pool, "member", "Member", None, MemberRole::Member)
            .await
            .unwrap();
        let home = dir.path().join("home");
        Fixture {
            _dir: dir,
            pool,
            home,
        }
    }

    /// The actor of a real token of `member`, asking for `scopes`. A scope the
    /// member may not carry is stored directly, as an older or tampered row
    /// would hold it, so that only the check at sign-in stands in the way.
    async fn token_actor(fx: &Fixture, member: &str, scopes: &[&str]) -> Actor {
        let client = format!("c-{member}-{}", uuid::Uuid::new_v4());
        access::create_client(&fx.pool, &client, member, &client, "cli", &[])
            .await
            .unwrap();
        sqlx::query("UPDATE clients SET scopes = ? WHERE id = ?")
            .bind(serde_json::to_string(scopes).unwrap())
            .bind(&client)
            .execute(&fx.pool)
            .await
            .unwrap();
        let token = access::issue_client_credential(&fx.pool, &client, None)
            .await
            .unwrap()
            .token;
        let principal = access::authenticate_client_token(&fx.pool, &token)
            .await
            .unwrap()
            .unwrap();
        Actor::client(&principal)
    }

    async fn call(fx: &Fixture, actor: &Actor, args: Value) -> Result<Value, String> {
        tool(&fx.pool, &fx.home, actor, &args).await
    }

    fn rule(id: &str, body: &str) -> Value {
        json!({ "action": "save", "kind": "rule", "item": {
            "frontmatter": { "id": id, "level": "WARNING", "alwaysApply": true },
            "body": body,
        }})
    }

    fn skill(name: &str, body: &str) -> Value {
        json!({ "action": "save", "kind": "skill", "item": {
            "frontmatter": { "name": name, "description": "What it is for." },
            "body": body,
        }})
    }

    async fn audit_events(fx: &Fixture) -> Vec<(String, String)> {
        sqlx::query_as("SELECT event_type, subject_id FROM security_audit_log ORDER BY rowid")
            .fetch_all(&fx.pool)
            .await
            .unwrap()
    }

    async fn rule_rows(fx: &Fixture) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM global_policy_rules")
            .fetch_one(&fx.pool)
            .await
            .unwrap()
    }

    const SCOPE: &[&str] = &["memory:read", GLOBAL_POLICY_SCOPE];

    #[tokio::test]
    async fn b1_every_credential_reads() {
        let fx = fixture().await;
        let admin = Actor::project_admin("key:ops");
        call(&fx, &admin, rule("be-kind", "Be kind."))
            .await
            .unwrap();
        for actor in [
            Actor::reader("key:reader"),
            token_actor(&fx, "member", &["memory:read"]).await,
        ] {
            let described = call(&fx, &actor, json!({})).await.unwrap();
            assert_eq!(described["can"]["read"], true);
            assert_eq!(described["can"]["manage"], false);
            assert_eq!(described["can"]["appoint"], false);
            assert!(described["reason"].as_str().unwrap().contains("owner"));
            let listed = call(&fx, &actor, json!({ "action": "list" }))
                .await
                .unwrap();
            assert_eq!(listed["items"][0]["id"], "be-kind");
            assert_eq!(listed["items"][0]["frontmatter"]["level"], "WARNING");
            let got = call(
                &fx,
                &actor,
                json!({ "action": "get", "kind": "rule", "id": "be-kind" }),
            )
            .await
            .unwrap();
            assert_eq!(got["item"]["body"], "Be kind.");
            assert_eq!(got["version"], 1);
            let managers = call(&fx, &actor, json!({ "action": "managers.list" }))
                .await
                .unwrap();
            assert_eq!(managers["owners"][0]["memberId"], "owner");
            // The team list is the owner's to see.
            assert_eq!(managers["candidates"], json!([]));
        }
    }

    #[tokio::test]
    async fn b2_owner_manager_and_admin_grant_change() {
        let fx = fixture().await;
        access::grant_global_policy_manager(&fx.pool, "member", "owner")
            .await
            .unwrap();
        let actors = [
            ("grant", Actor::project_admin("key:ops")),
            ("owner", token_actor(&fx, "owner", SCOPE).await),
            ("manager", token_actor(&fx, "member", SCOPE).await),
        ];
        for (name, actor) in &actors {
            assert!(actor.manage, "{name}");
            let id = format!("rule-{name}");
            let saved = call(&fx, actor, rule(&id, "Text.")).await.unwrap();
            assert_eq!(saved["change"], "created", "{name}");
            let gone = call(
                &fx,
                actor,
                json!({ "action": "delete", "kind": "rule", "id": id }),
            )
            .await
            .unwrap();
            assert_eq!(gone["ok"], true, "{name}");
        }
        assert_eq!(rule_rows(&fx).await, 0);
    }

    #[tokio::test]
    async fn b3_without_the_capability_a_change_is_refused_and_audited() {
        let fx = fixture().await;
        call(&fx, &Actor::project_admin("key:ops"), rule("kept", "Kept."))
            .await
            .unwrap();
        let refused = [
            ("reader", Actor::reader("key:reader")),
            // An owner's token that was not given the scope.
            ("owner", token_actor(&fx, "owner", &["memory:write"]).await),
            // A token that asks for the scope, of a member nobody appointed.
            ("member", token_actor(&fx, "member", SCOPE).await),
            ("admin", token_actor(&fx, "admin", SCOPE).await),
        ];
        let before = audit_events(&fx).await.len();
        for (name, actor) in &refused {
            assert!(!actor.manage, "{name}");
            for args in [
                rule("new-one", "Text."),
                rule("kept", "Changed."),
                json!({ "action": "delete", "kind": "rule", "id": "kept" }),
            ] {
                let error = call(&fx, actor, args).await.unwrap_err();
                assert!(error.contains("global policy manager"), "{name}: {error}");
            }
        }
        assert_eq!(rule_rows(&fx).await, 1);
        let kept = call(
            &fx,
            &refused[0].1,
            json!({ "action": "get", "kind": "rule", "id": "kept" }),
        )
        .await
        .unwrap();
        assert_eq!(kept["item"]["body"], "Kept.");
        let denied = audit_events(&fx).await.split_off(before);
        assert_eq!(denied.len(), refused.len() * 3);
        assert!(denied
            .iter()
            .all(|(event, subject)| event == "authorization.denied"
                && subject == GLOBAL_POLICY_SCOPE));
    }

    #[tokio::test]
    async fn b4_only_an_owner_appoints_and_revokes() {
        let fx = fixture().await;
        let owner = token_actor(&fx, "owner", SCOPE).await;
        assert!(owner.owner);
        let listed = call(&fx, &owner, json!({ "action": "managers.list" }))
            .await
            .unwrap();
        let candidates: Vec<&str> = listed["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["memberId"].as_str().unwrap())
            .collect();
        assert_eq!(candidates, ["admin", "member"]);

        let granted = call(
            &fx,
            &owner,
            json!({ "action": "managers.grant", "member_id": "member" }),
        )
        .await
        .unwrap();
        assert_eq!(granted["managers"][0]["memberId"], "member");
        assert_eq!(granted["managers"][0]["active"], true);

        // The manager changes policy, but appoints nobody and cannot stay by refusing a revoke.
        let manager = token_actor(&fx, "member", SCOPE).await;
        assert!(manager.manage && !manager.owner);
        for args in [
            json!({ "action": "managers.grant", "member_id": "admin" }),
            json!({ "action": "managers.revoke", "member_id": "member" }),
        ] {
            let error = call(&fx, &manager, args).await.unwrap_err();
            assert!(error.contains("Only an owner"), "{error}");
        }
        assert!(!access::may_manage_global_policy(&fx.pool, "admin")
            .await
            .unwrap());

        // The project admin grant has an owner's rights.
        let grant = Actor::project_admin("key:ops");
        let revoked = call(
            &fx,
            &grant,
            json!({ "action": "managers.revoke", "member_id": "member" }),
        )
        .await
        .unwrap();
        assert_eq!(revoked["managers"], json!([]));
        // A token issued while appointed has lost the capability.
        assert!(!token_actor(&fx, "member", SCOPE).await.manage);

        let events: Vec<String> = audit_events(&fx).await.into_iter().map(|e| e.0).collect();
        assert_eq!(
            events,
            [
                "global_policy.manager_granted",
                "authorization.denied",
                "authorization.denied",
                "global_policy.manager_revoked",
            ]
        );
    }

    #[tokio::test]
    async fn b5_a_new_name_goes_under_the_machine_and_an_existing_one_is_updated_in_place() {
        let fx = fixture().await;
        let actor = Actor::project_admin("key:ops");
        // A rule another project put on the global level.
        let other = store::ensure_project(&fx.pool, &fx.home.join("some-project"))
            .await
            .unwrap();
        store::upsert_policy_item(
            &fx.pool,
            other,
            PolicyKind::Rules,
            "existing",
            &json!({ "id": "existing", "level": "INFO", "alwaysApply": true, "body": "Old." }),
        )
        .await
        .unwrap();

        let updated = call(&fx, &actor, rule("existing", "New text."))
            .await
            .unwrap();
        assert_eq!(updated["change"], "updated");
        assert_eq!(updated["version"], 2);
        let created = call(&fx, &actor, rule("fresh", "Fresh.")).await.unwrap();
        assert_eq!(created["change"], "created");
        assert_eq!(created["item"]["frontmatter"]["scope"], "company");
        let made = call(&fx, &actor, skill("how-to", "Steps.")).await.unwrap();
        assert_eq!(
            made["item"]["frontmatter"]["description"],
            "What it is for."
        );
        // The same text again writes nothing and audits nothing.
        let again = call(&fx, &actor, rule("fresh", "Fresh.")).await.unwrap();
        assert_eq!(again["change"], "unchanged");

        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT g.item_id, p.path, g.level FROM global_policy_rules g
             JOIN projects p ON p.id = g.project_id ORDER BY g.item_id",
        )
        .fetch_all(&fx.pool)
        .await
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].1.ends_with("some-project"), "{rows:?}");
        assert!(rows[1].1.ends_with(".ax"), "{rows:?}");
        assert!(rows.iter().all(|row| row.2 == "global"));

        for (args, problem) in [
            (rule("Not Kebab", "x"), "kebab-case"),
            (
                json!({ "action": "save", "kind": "rule", "item": {
                    "frontmatter": { "id": "no-match", "level": "INFO" }, "body": "x" } }),
                "Always apply",
            ),
            (
                json!({ "action": "save", "kind": "rule", "item": {
                    "frontmatter": { "id": "bad-level", "level": "LOUD", "alwaysApply": true }, "body": "x" } }),
                "level",
            ),
            (
                json!({ "action": "save", "kind": "skill", "item": {
                    "frontmatter": { "name": "no-about", "description": "" }, "body": "x" } }),
                "description",
            ),
            (
                json!({ "action": "save", "kind": "rule", "item": {
                    "frontmatter": { "id": "outside", "level": "INFO", "alwaysApply": true, "source": "/etc/passwd" }, "body": "x" } }),
                "source cannot be set",
            ),
        ] {
            let error = call(&fx, &actor, args).await.unwrap_err();
            assert!(error.contains(problem), "{problem}: {error}");
        }
        assert_eq!(rule_rows(&fx).await, 2);
    }

    #[tokio::test]
    async fn b6_b7_a_delete_clears_the_global_level_and_changes_are_audited_without_text() {
        let fx = fixture().await;
        let actor = Actor::project_admin("key:ops");
        for name in ["one", "two"] {
            let pid = store::ensure_project(&fx.pool, &fx.home.join(name))
                .await
                .unwrap();
            store::upsert_policy_item(
                &fx.pool,
                pid,
                PolicyKind::Rules,
                "twice",
                &json!({ "id": "twice", "level": "INFO", "alwaysApply": true, "body": format!("copy {name}") }),
            )
            .await
            .unwrap();
        }
        call(&fx, &actor, skill("how-to", "SECRET-BODY"))
            .await
            .unwrap();
        call(
            &fx,
            &actor,
            rule("twice", "SECRET-BODY longer than both copies."),
        )
        .await
        .unwrap();
        let gone = call(
            &fx,
            &actor,
            json!({ "action": "delete", "kind": "rule", "id": "twice" }),
        )
        .await
        .unwrap();
        assert_eq!(gone["items"].as_array().unwrap().len(), 1);
        assert_eq!(rule_rows(&fx).await, 0);
        call(
            &fx,
            &actor,
            json!({ "action": "delete", "kind": "skill", "id": "how-to" }),
        )
        .await
        .unwrap();
        let missing = call(
            &fx,
            &actor,
            json!({ "action": "delete", "kind": "rule", "id": "twice" }),
        )
        .await
        .unwrap_err();
        assert!(missing.contains("not found"), "{missing}");

        let rows: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT event_type, subject_type, subject_id, details FROM security_audit_log ORDER BY rowid",
        )
        .fetch_all(&fx.pool)
        .await
        .unwrap();
        let events: Vec<(&str, &str)> = rows.iter().map(|r| (r.0.as_str(), r.2.as_str())).collect();
        assert_eq!(
            events,
            [
                ("global_policy.skill_saved", "how-to"),
                ("global_policy.rule_saved", "twice"),
                ("global_policy.rule_deleted", "twice"),
                ("global_policy.skill_deleted", "how-to"),
            ]
        );
        for row in &rows {
            assert!(
                row.3.contains("key:ops") && row.3.contains("remote-mcp"),
                "{row:?}"
            );
            assert!(!row.3.contains("SECRET-BODY"), "{row:?}");
        }
        assert_eq!(rows[2].1, "global_rule");
    }

    #[tokio::test]
    async fn b8_a_save_on_a_version_that_changed_is_refused() {
        let fx = fixture().await;
        let actor = Actor::project_admin("key:ops");
        let with = |mut args: Value, version: i64| {
            args["expected_version"] = json!(version);
            args
        };
        call(&fx, &actor, with(rule("raced", "First."), 0))
            .await
            .unwrap();
        // Somebody else saved in between.
        call(&fx, &actor, with(rule("raced", "Second."), 1))
            .await
            .unwrap();
        let stale = call(&fx, &actor, with(rule("raced", "Mine."), 1))
            .await
            .unwrap_err();
        assert!(stale.contains("changed since it was read"), "{stale}");
        // A name that exists is not created over by somebody who believes it is new.
        let taken = call(&fx, &actor, with(rule("raced", "New?"), 0))
            .await
            .unwrap_err();
        assert!(taken.contains("version 2"), "{taken}");
        let stale_delete = call(
            &fx,
            &actor,
            json!({ "action": "delete", "kind": "rule", "id": "raced", "expected_version": 1 }),
        )
        .await
        .unwrap_err();
        assert!(stale_delete.contains("changed since"), "{stale_delete}");
        let got = call(
            &fx,
            &actor,
            json!({ "action": "get", "kind": "rule", "id": "raced" }),
        )
        .await
        .unwrap();
        assert_eq!(got["item"]["body"], "Second.");
    }

    #[tokio::test]
    async fn unknown_arguments_and_actions_are_refused() {
        let fx = fixture().await;
        let actor = Actor::project_admin("key:ops");
        for args in [
            json!({ "action": "list", "projectId": 1 }),
            json!({ "action": "drop" }),
            json!({ "action": "get", "kind": "agent", "id": "x" }),
            json!({ "action": "managers.grant" }),
        ] {
            assert!(call(&fx, &actor, args.clone()).await.is_err(), "{args}");
        }
    }
}
