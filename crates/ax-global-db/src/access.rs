use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemberRole {
    Owner,
    Approver,
    Admin,
    Member,
    Readonly,
}

pub const VALID_SCOPES: &[&str] = &[
    "memory:read",
    "memory:write",
    "preflight:read",
    "context:read",
    "share:read",
    "share:write",
    "admin:clients",
    "admin:team",
    "admin:nodes",
    GLOBAL_POLICY_SCOPE,
];

/// What a client token must carry to change the rules and skills of the
/// global level. Unlike the other scopes it is not decided by the role: the
/// member must be an owner or an appointed manager
/// (see [`may_manage_global_policy`]).
pub const GLOBAL_POLICY_SCOPE: &str = "admin:global-policy";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientPrincipal {
    pub member_id: String,
    pub client_id: String,
    pub role: MemberRole,
    pub scopes: Vec<String>,
}

impl ClientPrincipal {
    pub fn allows(&self, scope: &str) -> bool {
        self.scopes.iter().any(|candidate| candidate == scope)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IssuedClientCredential {
    pub credential_id: String,
    pub token: String,
    pub token_prefix: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct IssuedNodeCredential {
    pub credential_id: String,
    pub token: String,
    pub token_prefix: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NodePrincipal {
    pub node_id: String,
}

impl MemberRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Approver => "approver",
            Self::Admin => "admin",
            Self::Member => "member",
            Self::Readonly => "readonly",
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value {
            "owner" => Ok(Self::Owner),
            "approver" => Ok(Self::Approver),
            "admin" => Ok(Self::Admin),
            "member" => Ok(Self::Member),
            "readonly" => Ok(Self::Readonly),
            other => bail!("unknown team member role: {other}"),
        }
    }

    pub fn default_scopes(self) -> &'static [&'static str] {
        match self {
            Self::Owner => VALID_SCOPES,
            Self::Approver => &[
                "memory:read",
                "memory:write",
                "preflight:read",
                "context:read",
                "share:read",
                "share:write",
            ],
            Self::Admin => &[
                "memory:read",
                "memory:write",
                "preflight:read",
                "context:read",
                "share:read",
                "share:write",
                "admin:clients",
                "admin:team",
                "admin:nodes",
            ],
            Self::Member => &[
                "memory:read",
                "memory:write",
                "preflight:read",
                "context:read",
                "share:read",
                "share:write",
            ],
            Self::Readonly => &[
                "memory:read",
                "preflight:read",
                "context:read",
                "share:read",
            ],
        }
    }

    pub fn permits(self, scope: &str) -> bool {
        self.default_scopes().contains(&scope)
    }

    /// Rank by scope breadth, broadest first. Each role holds every scope of
    /// the roles ranked below it, so the first role of a member's set grants
    /// the union of the set's scopes and is what team_members.role stores.
    pub fn breadth_rank(self) -> u8 {
        match self {
            Self::Owner => 0,
            Self::Admin => 1,
            Self::Approver => 2,
            Self::Member => 3,
            Self::Readonly => 4,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TeamMember {
    pub id: String,
    pub display_name: String,
    pub email: Option<String>,
    pub role: MemberRole,
    pub roles: Vec<MemberRole>,
    pub status: String,
    pub created_at: String,
    pub last_active_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Client {
    pub id: String,
    pub member_id: String,
    pub display_name: String,
    pub client_type: String,
    pub scopes: Vec<String>,
    pub status: String,
    pub created_at: String,
    pub last_seen_at: Option<String>,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReplicationNode {
    pub id: String,
    pub display_name: String,
    pub role: String,
    pub endpoint: Option<String>,
    pub trust_state: String,
    pub credential_id: Option<String>,
    pub discovered_at: String,
    pub approved_at: Option<String>,
    pub revoked_at: Option<String>,
    pub last_seen_at: Option<String>,
    pub last_sync_at: Option<String>,
}

// SQL row shapes are kept separate from the serialized domain models.
type MemberRow = (
    String,
    String,
    Option<String>,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
);
type ClientRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    String,
);
type ClientAuthRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    bool,
);

/// A token's last-used time is written again only when it is older than this,
/// so steady traffic does not take the global.db write lock on every request.
const TOUCH_INTERVAL_SQL: &str = "-60 seconds";
type NodeRow = (
    String,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

pub async fn bootstrap_owner(
    pool: &SqlitePool,
    id: &str,
    display_name: &str,
    email: Option<&str>,
) -> Result<bool> {
    let result = sqlx::query(
        "INSERT INTO team_members (id, display_name, email, role, status)
         SELECT ?, ?, ?, 'owner', 'active'
         WHERE NOT EXISTS (SELECT 1 FROM team_members)",
    )
    .bind(id)
    .bind(display_name)
    .bind(email)
    .execute(pool)
    .await?;
    if result.rows_affected() == 1 {
        sqlx::query("INSERT OR IGNORE INTO member_roles(member_id, role) VALUES (?, 'owner')")
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(result.rows_affected() == 1)
}

pub async fn create_member(
    pool: &SqlitePool,
    id: &str,
    display_name: &str,
    email: Option<&str>,
    role: MemberRole,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO team_members (id, display_name, email, role, status)
         VALUES (?, ?, ?, ?, 'active')",
    )
    .bind(id)
    .bind(display_name)
    .bind(email)
    .bind(role.as_str())
    .execute(pool)
    .await?;
    sqlx::query("INSERT INTO member_roles(member_id, role) VALUES (?, ?)")
        .bind(id)
        .bind(role.as_str())
        .execute(pool)
        .await?;
    Ok(())
}

/// Keep at least one active Owner, including under concurrent updates.
/// Update the compatibility role and role-set in one SQLite write transaction.
pub async fn update_member_roles(
    pool: &SqlitePool,
    id: &str,
    roles: &[MemberRole],
    status: &str,
) -> Result<()> {
    if !["active", "disabled"].contains(&status) || roles.is_empty() {
        bail!("invalid member status or empty role set");
    }
    let mut unique = roles.to_vec();
    unique.sort_by_key(|role| role.breadth_rank());
    unique.dedup();
    let strongest = unique[0];
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE team_members SET role = ?, status = ? WHERE id = ?
         AND (role != 'owner' OR status != 'active' OR (? = 'owner' AND ? = 'active')
              OR EXISTS (SELECT 1 FROM team_members other
                         WHERE other.id != team_members.id AND other.role = 'owner' AND other.status = 'active'))",
    )
    .bind(strongest.as_str()).bind(status).bind(id)
    .bind(strongest.as_str()).bind(status).execute(&mut *tx).await?;
    if result.rows_affected() != 1 {
        bail!("member not found or last active owner cannot be changed");
    }
    sqlx::query("DELETE FROM member_roles WHERE member_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for role in unique {
        sqlx::query("INSERT INTO member_roles(member_id,role) VALUES (?,?)")
            .bind(id)
            .bind(role.as_str())
            .execute(&mut *tx)
            .await?;
    }
    // Role and status edits invalidate every existing human browser session.
    // This is atomic with the role write, so disabled users cannot regain
    // an unexpired cookie if they are subsequently re-enabled.
    sqlx::query(
        "UPDATE web_sessions SET revoked_at=unixepoch()
         WHERE member_id=? AND revoked_at IS NULL",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Compatibility API for existing single-role clients.
pub async fn update_member(
    pool: &SqlitePool,
    id: &str,
    role: MemberRole,
    status: &str,
) -> Result<()> {
    update_member_roles(pool, id, &[role], status).await
}

pub async fn delete_member(pool: &SqlitePool, id: &str) -> Result<()> {
    let mut tx = pool.begin().await?;
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT role, status FROM team_members WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((role, status)) = row else {
        bail!("member not found");
    };
    if role == "owner" && status == "active" {
        let (others,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM team_members
             WHERE id != ? AND role = 'owner' AND status = 'active'",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        if others == 0 {
            bail!("last active owner cannot be deleted");
        }
    }
    sqlx::query(
        "DELETE FROM client_credentials
         WHERE client_id IN (SELECT id FROM clients WHERE member_id = ?)",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM clients WHERE member_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM global_policy_managers WHERE member_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE security_audit_log SET actor_member_id = NULL WHERE actor_member_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let removed = sqlx::query("DELETE FROM team_members WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if removed.rows_affected() != 1 {
        bail!("member not found");
    }
    tx.commit().await?;
    Ok(())
}

pub async fn update_client_scopes(pool: &SqlitePool, id: &str, scopes: &[String]) -> Result<()> {
    let (role, member_id): (String, String) = sqlx::query_as(
        "SELECT tm.role, tm.id FROM clients c JOIN team_members tm ON tm.id = c.member_id
         WHERE c.id = ? AND c.status = 'active' AND tm.status = 'active'",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    validate_member_client_scopes(pool, &member_id, MemberRole::parse(&role)?, scopes).await?;
    sqlx::query("UPDATE clients SET scopes = ? WHERE id = ?")
        .bind(serde_json::to_string(scopes)?)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct ClientCredential {
    pub id: String,
    pub client_id: String,
    pub token_prefix: String,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
}

type CredentialRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

pub async fn list_client_credentials(pool: &SqlitePool) -> Result<Vec<ClientCredential>> {
    let rows: Vec<CredentialRow> = sqlx::query_as(
        "SELECT id, client_id, token_prefix, created_at, expires_at, last_used_at, revoked_at
         FROM client_credentials ORDER BY created_at, id",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, client_id, token_prefix, created_at, expires_at, last_used_at, revoked_at)| {
                ClientCredential {
                    id,
                    client_id,
                    token_prefix,
                    created_at,
                    expires_at,
                    last_used_at,
                    revoked_at,
                }
            },
        )
        .collect())
}

/// Immediate rotation: invalidate every previous credential atomically.
pub async fn rotate_client_credential(
    pool: &SqlitePool,
    client_id: &str,
) -> Result<IssuedClientCredential> {
    let credential_id = Uuid::new_v4().to_string();
    let token = format!("axc_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let token_prefix = token.chars().take(12).collect::<String>();
    let verifier = token_verifier(&token);
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "INSERT INTO client_credentials (id, client_id, token_prefix, verifier)
        SELECT ?, c.id, ?, ? FROM clients c JOIN team_members tm ON tm.id = c.member_id
        WHERE c.id = ? AND c.status = 'active' AND tm.status = 'active'",
    )
    .bind(&credential_id)
    .bind(&token_prefix)
    .bind(verifier)
    .bind(client_id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() != 1 {
        bail!("client or member is not active");
    }
    sqlx::query(
        "UPDATE client_credentials SET revoked_at = CURRENT_TIMESTAMP
        WHERE client_id = ? AND id != ? AND revoked_at IS NULL",
    )
    .bind(client_id)
    .bind(&credential_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(IssuedClientCredential {
        credential_id,
        token,
        token_prefix,
    })
}

pub async fn member_avatar(pool: &SqlitePool, id: &str) -> Result<Option<String>> {
    let image: Option<String> =
        sqlx::query_scalar("SELECT avatar_image FROM team_members WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    Ok(image.filter(|value| !value.is_empty()))
}

pub async fn set_member_avatar(pool: &SqlitePool, id: &str, image: Option<&str>) -> Result<()> {
    sqlx::query("UPDATE team_members SET avatar_image = ? WHERE id = ?")
        .bind(image)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn list_members(pool: &SqlitePool) -> Result<Vec<TeamMember>> {
    let rows: Vec<MemberRow> = sqlx::query_as(
        "SELECT id, display_name, email, role, status, created_at, last_active_at,
                (SELECT GROUP_CONCAT(role, ',') FROM member_roles WHERE member_id = team_members.id)
             FROM team_members ORDER BY created_at, id",
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(
            |(id, display_name, email, role, status, created_at, last_active_at, roles): MemberRow| {
                Ok(TeamMember {
                    id,
                    display_name,
                    email,
                    role: MemberRole::parse(&role)?,
                    roles: roles
                        .unwrap_or(role)
                        .split(',')
                        .map(MemberRole::parse)
                        .collect::<Result<Vec<_>>>()?,
                    status,
                    created_at,
                    last_active_at,
                })
            },
        )
        .collect()
}

pub async fn create_client(
    pool: &SqlitePool,
    id: &str,
    member_id: &str,
    display_name: &str,
    client_type: &str,
    scopes: &[String],
) -> Result<()> {
    let (role, status): (String, String) =
        sqlx::query_as("SELECT role, status FROM team_members WHERE id = ?")
            .bind(member_id)
            .fetch_one(pool)
            .await?;
    if status != "active" {
        bail!("team member is not active");
    }
    let role = MemberRole::parse(&role)?;
    validate_member_client_scopes(pool, member_id, role, scopes).await?;
    let scopes = serde_json::to_string(scopes)?;
    sqlx::query(
        "INSERT INTO clients (id, member_id, display_name, client_type, scopes, status)
         VALUES (?, ?, ?, ?, ?, 'active')",
    )
    .bind(id)
    .bind(member_id)
    .bind(display_name)
    .bind(client_type)
    .bind(scopes)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn list_clients(pool: &SqlitePool) -> Result<Vec<Client>> {
    let rows: Vec<ClientRow> = sqlx::query_as(
        "SELECT c.id, c.member_id, c.display_name, c.client_type, c.scopes, c.status,
                c.created_at, c.last_seen_at, c.revoked_at, tm.role, tm.status
         FROM clients c JOIN team_members tm ON tm.id = c.member_id ORDER BY c.created_at, c.id",
    )
    .fetch_all(pool)
    .await?;
    let managers: std::collections::HashSet<String> = list_global_policy_managers(pool)
        .await?
        .into_iter()
        .map(|manager| manager.member_id)
        .collect();
    rows.into_iter()
        .map(
            |(
                id,
                member_id,
                display_name,
                client_type,
                scopes,
                status,
                created_at,
                last_seen_at,
                revoked_at,
                role,
                member_status,
            )| {
                let role = MemberRole::parse(&role)?;
                let requested: Vec<String> = serde_json::from_str(&scopes)?;
                let scopes = requested
                    .into_iter()
                    .filter(|scope| {
                        status == "active"
                            && member_status == "active"
                            && role_or_grant_permits(role, managers.contains(&member_id), scope)
                    })
                    .collect();
                Ok(Client {
                    id,
                    member_id,
                    display_name,
                    client_type,
                    scopes,
                    status,
                    created_at,
                    last_seen_at,
                    revoked_at,
                })
            },
        )
        .collect()
}

pub fn validate_client_scopes(role: MemberRole, scopes: &[String]) -> Result<()> {
    for scope in scopes {
        if !VALID_SCOPES.contains(&scope.as_str()) {
            bail!("unknown client scope: {scope}");
        }
        if !role.permits(scope) {
            bail!("scope {scope} exceeds the member role");
        }
    }
    Ok(())
}

/// Whether a member with this role may carry `scope`. Every scope follows the
/// role, except [`GLOBAL_POLICY_SCOPE`]: an owner has it, and so has a member
/// an owner appointed (`manager`) unless it is read-only.
fn role_or_grant_permits(role: MemberRole, manager: bool, scope: &str) -> bool {
    if scope == GLOBAL_POLICY_SCOPE {
        return role == MemberRole::Owner || (manager && role != MemberRole::Readonly);
    }
    role.permits(scope)
}

/// [`validate_client_scopes`] for one member: [`GLOBAL_POLICY_SCOPE`] is also
/// within reach of an appointed global policy manager.
async fn validate_member_client_scopes(
    pool: &SqlitePool,
    member_id: &str,
    role: MemberRole,
    scopes: &[String],
) -> Result<()> {
    let asks = scopes.iter().any(|scope| scope == GLOBAL_POLICY_SCOPE);
    let manager = asks && is_global_policy_manager(pool, member_id).await?;
    for scope in scopes {
        if !VALID_SCOPES.contains(&scope.as_str()) {
            bail!("unknown client scope: {scope}");
        }
        if !role_or_grant_permits(role, manager, scope) {
            if scope == GLOBAL_POLICY_SCOPE {
                bail!("scope {scope} exceeds the member: only an owner or an appointed global policy manager may carry it");
            }
            bail!("scope {scope} exceeds the member role");
        }
    }
    Ok(())
}

/// A member an owner appointed to change global rules and skills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GlobalPolicyManager {
    pub member_id: String,
    pub display_name: String,
    pub role: MemberRole,
    pub status: String,
    /// Who appointed the member: a member id or a credential label.
    pub granted_by: Option<String>,
    pub granted_at: String,
}

/// Every appointed manager, by name. Owners are not listed: they need no row.
pub async fn list_global_policy_managers(pool: &SqlitePool) -> Result<Vec<GlobalPolicyManager>> {
    let rows: Vec<(String, String, String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT g.member_id, tm.display_name, tm.role, tm.status, g.granted_by, g.granted_at
         FROM global_policy_managers g JOIN team_members tm ON tm.id = g.member_id
         ORDER BY tm.display_name, g.member_id",
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(
            |(member_id, display_name, role, status, granted_by, granted_at)| {
                Ok(GlobalPolicyManager {
                    member_id,
                    display_name,
                    role: MemberRole::parse(&role)?,
                    status,
                    granted_by,
                    granted_at,
                })
            },
        )
        .collect()
}

async fn is_global_policy_manager(pool: &SqlitePool, member_id: &str) -> Result<bool> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT 1 FROM global_policy_managers WHERE member_id = ?")
            .bind(member_id)
            .fetch_optional(pool)
            .await?;
    Ok(row.is_some())
}

/// True when the member may change the rules and skills of the global level:
/// an active owner, or an active member an owner appointed that is not
/// read-only. An unknown member may not.
pub async fn may_manage_global_policy(pool: &SqlitePool, member_id: &str) -> Result<bool> {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT role, status FROM team_members WHERE id = ?")
            .bind(member_id)
            .fetch_optional(pool)
            .await?;
    let Some((role, status)) = row else {
        return Ok(false);
    };
    if status != "active" {
        return Ok(false);
    }
    let role = MemberRole::parse(&role)?;
    if role == MemberRole::Owner {
        return Ok(true);
    }
    Ok(role != MemberRole::Readonly && is_global_policy_manager(pool, member_id).await?)
}

/// Appoints an active member that is not read-only. Returns false when the
/// member already was a manager. The caller checks that an owner asks.
pub async fn grant_global_policy_manager(
    pool: &SqlitePool,
    member_id: &str,
    granted_by: &str,
) -> Result<bool> {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT role, status FROM team_members WHERE id = ?")
            .bind(member_id)
            .fetch_optional(pool)
            .await?;
    let Some((role, status)) = row else {
        bail!("member not found");
    };
    if status != "active" {
        bail!("a disabled member cannot manage global policy");
    }
    match MemberRole::parse(&role)? {
        MemberRole::Owner => bail!("an owner already manages global policy"),
        MemberRole::Readonly => bail!("a read-only member cannot manage global policy"),
        _ => {}
    }
    let result = sqlx::query(
        "INSERT OR IGNORE INTO global_policy_managers (member_id, granted_by) VALUES (?, ?)",
    )
    .bind(member_id)
    .bind(granted_by)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Takes the appointment away. Returns false when the member was no manager.
pub async fn revoke_global_policy_manager(pool: &SqlitePool, member_id: &str) -> Result<bool> {
    let result = sqlx::query("DELETE FROM global_policy_managers WHERE member_id = ?")
        .bind(member_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

fn token_verifier(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

pub async fn issue_client_credential(
    pool: &SqlitePool,
    client_id: &str,
    expires_at: Option<&str>,
) -> Result<IssuedClientCredential> {
    let status: Option<(String,)> =
        sqlx::query_as("SELECT c.status FROM clients c JOIN team_members tm ON tm.id = c.member_id WHERE c.id = ? AND tm.status = 'active'")
            .bind(client_id)
            .fetch_optional(pool)
            .await?;
    match status {
        Some((status,)) if status == "active" => {}
        Some(_) => bail!("client is revoked"),
        None => bail!("client does not exist"),
    }

    let credential_id = Uuid::new_v4().to_string();
    let secret = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let token = format!("axc_{secret}");
    let token_prefix = token.chars().take(12).collect::<String>();
    let verifier = token_verifier(&token);
    add_client_credential(
        pool,
        &credential_id,
        client_id,
        &token_prefix,
        &verifier,
        expires_at,
    )
    .await?;

    Ok(IssuedClientCredential {
        credential_id,
        token,
        token_prefix,
    })
}

pub async fn authenticate_client_token(
    pool: &SqlitePool,
    token: &str,
) -> Result<Option<ClientPrincipal>> {
    if !token.starts_with("axc_") || token.len() < 40 {
        return Ok(None);
    }
    let prefix = token.chars().take(12).collect::<String>();
    let verifier = token_verifier(token);
    let row: Option<ClientAuthRow> = sqlx::query_as(
        "SELECT c.member_id, c.id, tm.role, tm.status, c.status, c.scopes, cc.expires_at, cc.id,
                (cc.last_used_at IS NULL OR cc.last_used_at < datetime('now', ?)) AS touch_due
             FROM client_credentials cc
             JOIN clients c ON c.id = cc.client_id
             JOIN team_members tm ON tm.id = c.member_id
             WHERE cc.token_prefix = ?
               AND cc.verifier = ?
               AND cc.revoked_at IS NULL",
    )
    .bind(TOUCH_INTERVAL_SQL)
    .bind(&prefix)
    .bind(&verifier)
    .fetch_optional(pool)
    .await?;

    let Some((
        member_id,
        client_id,
        role,
        member_status,
        client_status,
        scopes,
        expires_at,
        credential_id,
        touch_due,
    )) = row
    else {
        return Ok(None);
    };
    if member_status != "active" || client_status != "active" {
        return Ok(None);
    }
    if let Some(expires_at) = expires_at {
        let valid: (i64,) =
            sqlx::query_as("SELECT CASE WHEN datetime(?) > CURRENT_TIMESTAMP THEN 1 ELSE 0 END")
                .bind(expires_at)
                .fetch_one(pool)
                .await?;
        if valid.0 != 1 {
            return Ok(None);
        }
    }

    let role = MemberRole::parse(&role)?;
    let requested: Vec<String> = serde_json::from_str(&scopes)?;
    // Asked only for a token that carries the scope, so other tokens cost no query.
    let manager = requested.iter().any(|scope| scope == GLOBAL_POLICY_SCOPE)
        && role != MemberRole::Owner
        && is_global_policy_manager(pool, &member_id).await?;
    let effective = requested
        .into_iter()
        .filter(|scope| role_or_grant_permits(role, manager, scope))
        .collect::<Vec<_>>();

    if touch_due {
        // Last-seen times are informational: a busy or locked database must
        // not turn a valid token into a failed request.
        let _ = touch_client(pool, &credential_id, &client_id, &member_id).await;
    }

    Ok(Some(ClientPrincipal {
        member_id,
        client_id,
        role,
        scopes: effective,
    }))
}

/// Records use of a client credential in one write transaction, by id.
async fn touch_client(
    pool: &SqlitePool,
    credential_id: &str,
    client_id: &str,
    member_id: &str,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE client_credentials SET last_used_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(credential_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE clients SET last_seen_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(client_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE team_members SET last_active_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(member_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn revoke_client_credential(pool: &SqlitePool, credential_id: &str) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE client_credentials
         SET revoked_at = CURRENT_TIMESTAMP
         WHERE id = ? AND revoked_at IS NULL",
    )
    .bind(credential_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Deletes a credential that is already revoked. `false` when it is still
/// active or does not exist.
pub async fn delete_revoked_client_credential(
    pool: &SqlitePool,
    credential_id: &str,
) -> Result<bool> {
    let result =
        sqlx::query("DELETE FROM client_credentials WHERE id = ? AND revoked_at IS NOT NULL")
            .bind(credential_id)
            .execute(pool)
            .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn add_client_credential(
    pool: &SqlitePool,
    id: &str,
    client_id: &str,
    token_prefix: &str,
    verifier: &str,
    expires_at: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO client_credentials
            (id, client_id, token_prefix, verifier, expires_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(client_id)
    .bind(token_prefix)
    .bind(verifier)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn revoke_client(pool: &SqlitePool, client_id: &str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE clients SET status = 'revoked', revoked_at = CURRENT_TIMESTAMP
         WHERE id = ? AND status = 'active'",
    )
    .bind(client_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE client_credentials SET revoked_at = CURRENT_TIMESTAMP
         WHERE client_id = ? AND revoked_at IS NULL",
    )
    .bind(client_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(result.rows_affected() == 1)
}

pub async fn discover_replica(
    pool: &SqlitePool,
    id: &str,
    display_name: &str,
    endpoint: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO replication_nodes
            (id, display_name, role, endpoint, trust_state, last_seen_at)
         VALUES (?, ?, 'replica', ?, 'pending', CURRENT_TIMESTAMP)
         ON CONFLICT(id) DO UPDATE SET
            display_name = excluded.display_name,
            endpoint = excluded.endpoint,
            last_seen_at = CURRENT_TIMESTAMP
         WHERE replication_nodes.trust_state != 'revoked'",
    )
    .bind(id)
    .bind(display_name)
    .bind(endpoint)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn register_trusted_replica(
    pool: &SqlitePool,
    node_id: &str,
    display_name: &str,
    endpoint: Option<&str>,
    project_id: &str,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let registration = sqlx::query(
        "INSERT INTO replication_nodes
            (id, display_name, role, endpoint, trust_state, approved_at, last_seen_at)
         VALUES (?, ?, 'replica', ?, 'trusted', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
         ON CONFLICT(id) DO UPDATE SET
            display_name = excluded.display_name,
            endpoint = COALESCE(excluded.endpoint, replication_nodes.endpoint),
            trust_state = 'trusted',
            approved_at = COALESCE(replication_nodes.approved_at, CURRENT_TIMESTAMP),
            last_seen_at = CURRENT_TIMESTAMP
         WHERE replication_nodes.trust_state != 'revoked'",
    )
    .bind(node_id)
    .bind(display_name)
    .bind(endpoint)
    .execute(&mut *tx)
    .await?;

    if registration.rows_affected() != 1 {
        bail!("replica is blocked");
    }

    // Enrollment grants access to a project the node never had. It never
    // clears a per-project revoke: only `grant_node_project` (an admin) can.
    sqlx::query(
        "INSERT INTO node_project_access (node_id, project_id, revoked_at)
         VALUES (?, ?, NULL)
         ON CONFLICT(node_id, project_id) DO NOTHING",
    )
    .bind(node_id)
    .bind(project_id)
    .execute(&mut *tx)
    .await?;
    let access_revoked: (bool,) = sqlx::query_as(
        "SELECT revoked_at IS NOT NULL FROM node_project_access
         WHERE node_id = ? AND project_id = ?",
    )
    .bind(node_id)
    .bind(project_id)
    .fetch_one(&mut *tx)
    .await?;
    if access_revoked.0 {
        // Dropping the transaction rolls back the node upsert as well.
        bail!("replica is blocked");
    }

    sqlx::query(
        "INSERT INTO security_audit_log (event_type, subject_type, subject_id, details)
        VALUES ('node.registered', 'node', ?, ?)",
    )
    .bind(node_id)
    .bind(serde_json::json!({"project_id":project_id}).to_string())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn approve_node(pool: &SqlitePool, node_id: &str, credential_id: &str) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE replication_nodes
         SET trust_state = 'trusted', credential_id = ?, approved_at = CURRENT_TIMESTAMP,
             revoked_at = NULL
         WHERE id = ? AND trust_state = 'pending'",
    )
    .bind(credential_id)
    .bind(node_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn issue_node_credential(
    pool: &SqlitePool,
    node_id: &str,
    expires_at: Option<&str>,
) -> Result<IssuedNodeCredential> {
    issue_node_credential_inner(pool, node_id, expires_at, false)
        .await?
        .ok_or_else(|| anyhow::anyhow!("node credential was not issued"))
}

/// Issue a node's first credential, or `None` when it already holds a live one.
///
/// The check and the insert are one statement in one write transaction, so
/// two pairings racing under the same node id cannot both get a credential.
pub async fn issue_first_node_credential(
    pool: &SqlitePool,
    node_id: &str,
) -> Result<Option<IssuedNodeCredential>> {
    issue_node_credential_inner(pool, node_id, None, true).await
}

async fn issue_node_credential_inner(
    pool: &SqlitePool,
    node_id: &str,
    expires_at: Option<&str>,
    only_if_unpaired: bool,
) -> Result<Option<IssuedNodeCredential>> {
    let trust: Option<(String,)> =
        sqlx::query_as("SELECT trust_state FROM replication_nodes WHERE id = ?")
            .bind(node_id)
            .fetch_optional(pool)
            .await?;
    match trust {
        Some((state,)) if state == "pending" || state == "trusted" => {}
        Some(_) => bail!("node is revoked"),
        None => bail!("node does not exist"),
    }

    let credential_id = Uuid::new_v4().to_string();
    let secret = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let token = format!("axn_{secret}");
    let token_prefix = token.chars().take(12).collect::<String>();
    let verifier = token_verifier(&token);
    let push_key = node_push_key(&token);

    // The insert is the transaction's first statement, so it takes the write
    // lock before it evaluates the "no live credential" condition: a
    // concurrent first pairing sees the row this one commits.
    let mut tx = pool.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO node_credentials
            (id, node_id, token_prefix, verifier, push_key, expires_at)
         SELECT ?, ?, ?, ?, ?, ?
         WHERE NOT ? OR NOT EXISTS(
             SELECT 1 FROM node_credentials
             WHERE node_id = ? AND revoked_at IS NULL
               AND (expires_at IS NULL OR datetime(expires_at) > CURRENT_TIMESTAMP))",
    )
    .bind(&credential_id)
    .bind(node_id)
    .bind(&token_prefix)
    .bind(&verifier)
    .bind(&push_key)
    .bind(expires_at)
    .bind(only_if_unpaired)
    .bind(node_id)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 0 {
        return Ok(None);
    }
    let result = sqlx::query(
        "UPDATE replication_nodes
         SET trust_state = 'trusted', credential_id = ?, approved_at = CURRENT_TIMESTAMP,
             revoked_at = NULL
         WHERE id = ? AND trust_state IN ('pending', 'trusted')",
    )
    .bind(&credential_id)
    .bind(node_id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() != 1 {
        bail!("node cannot be approved");
    }
    // A node has one live credential: issuing a new one retires the old ones,
    // so re-issuing after a suspected leak cuts the leaked token off.
    sqlx::query(
        "UPDATE node_credentials SET revoked_at = CURRENT_TIMESTAMP
         WHERE node_id = ? AND id != ? AND revoked_at IS NULL",
    )
    .bind(node_id)
    .bind(&credential_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Some(IssuedNodeCredential {
        credential_id,
        token,
        token_prefix,
    }))
}

pub async fn grant_node_project(pool: &SqlitePool, node_id: &str, project_id: &str) -> Result<()> {
    let trust: Option<(String,)> =
        sqlx::query_as("SELECT trust_state FROM replication_nodes WHERE id = ?")
            .bind(node_id)
            .fetch_optional(pool)
            .await?;
    if trust.is_none() {
        bail!("node does not exist");
    }
    sqlx::query(
        "INSERT INTO node_project_access (node_id, project_id, revoked_at)
         VALUES (?, ?, NULL)
         ON CONFLICT(node_id, project_id) DO UPDATE SET
            revoked_at = NULL,
            granted_at = CURRENT_TIMESTAMP",
    )
    .bind(node_id)
    .bind(project_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn revoke_node_project(
    pool: &SqlitePool,
    node_id: &str,
    project_id: &str,
) -> Result<bool> {
    let result = sqlx::query(
        "UPDATE node_project_access
         SET revoked_at = CURRENT_TIMESTAMP
         WHERE node_id = ? AND project_id = ? AND revoked_at IS NULL",
    )
    .bind(node_id)
    .bind(project_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn authenticate_node_token(
    pool: &SqlitePool,
    token: &str,
) -> Result<Option<NodePrincipal>> {
    if !token.starts_with("axn_") || token.len() < 40 {
        return Ok(None);
    }
    let prefix = token.chars().take(12).collect::<String>();
    let verifier = token_verifier(token);
    let row: Option<(String, String, Option<String>, String, bool)> = sqlx::query_as(
        "SELECT nc.node_id, rn.trust_state, nc.expires_at, nc.id,
                (nc.last_used_at IS NULL OR nc.last_used_at < datetime('now', ?)) AS touch_due
         FROM node_credentials nc
         JOIN replication_nodes rn ON rn.id = nc.node_id
         WHERE nc.token_prefix = ?
           AND nc.verifier = ?
           AND nc.revoked_at IS NULL",
    )
    .bind(TOUCH_INTERVAL_SQL)
    .bind(&prefix)
    .bind(&verifier)
    .fetch_optional(pool)
    .await?;

    let Some((node_id, trust_state, expires_at, credential_id, touch_due)) = row else {
        return Ok(None);
    };
    if trust_state != "trusted" {
        return Ok(None);
    }
    if let Some(expires_at) = expires_at {
        let valid: (i64,) =
            sqlx::query_as("SELECT CASE WHEN datetime(?) > CURRENT_TIMESTAMP THEN 1 ELSE 0 END")
                .bind(expires_at)
                .fetch_one(pool)
                .await?;
        if valid.0 != 1 {
            return Ok(None);
        }
    }

    if touch_due {
        // Informational, like client last-seen times: never fail auth on it.
        let _ = touch_node(pool, &credential_id, &node_id).await;
    }

    Ok(Some(NodePrincipal { node_id }))
}

/// Records use of a node credential in one write transaction, by id.
async fn touch_node(pool: &SqlitePool, credential_id: &str, node_id: &str) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE node_credentials SET last_used_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(credential_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE replication_nodes SET last_seen_at = CURRENT_TIMESTAMP WHERE id = ?")
        .bind(node_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn authenticate_node_token_for_project(
    pool: &SqlitePool,
    token: &str,
    project_id: &str,
) -> Result<Option<NodePrincipal>> {
    let Some(principal) = authenticate_node_token(pool, token).await? else {
        return Ok(None);
    };
    let access: Option<(i64,)> = sqlx::query_as(
        "SELECT 1 FROM node_project_access
         WHERE node_id = ? AND project_id = ? AND revoked_at IS NULL
         LIMIT 1",
    )
    .bind(&principal.node_id)
    .bind(project_id)
    .fetch_optional(pool)
    .await?;
    if access.is_none() {
        return Ok(None);
    }
    Ok(Some(principal))
}

/// Key that signs UDP push datagrams between a primary and one replica.
///
/// The replica computes it from its node credential; the primary stores it
/// in `node_credentials.push_key` when it issues that credential. It is a
/// keyed derivation of the token, separate from the stored verifier, so the
/// verifier alone does not give out the push key. The `push_key` column does:
/// whoever can read the access database can sign UDP hints, so it is kept as
/// secret as the database itself. A holder of only the shared project key
/// cannot compute it.
pub fn node_push_key(token: &str) -> String {
    blake3::derive_key("ax udp push v1", token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Whether the node holds a credential that is not revoked and not expired.
pub async fn node_has_live_credential(pool: &SqlitePool, node_id: &str) -> Result<bool> {
    let live: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node_credentials
         WHERE node_id = ? AND revoked_at IS NULL
           AND (expires_at IS NULL OR datetime(expires_at) > CURRENT_TIMESTAMP))",
    )
    .bind(node_id)
    .fetch_one(pool)
    .await?;
    Ok(live)
}

/// The push keys ([`node_push_key`]) of a trusted node's live credentials,
/// when the node may read `project_id`. Empty when it may not.
pub async fn node_push_keys_for_project(
    pool: &SqlitePool,
    node_id: &str,
    project_id: &str,
) -> Result<Vec<String>> {
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT nc.push_key FROM node_credentials nc
         JOIN replication_nodes rn ON rn.id = nc.node_id
         JOIN node_project_access a ON a.node_id = nc.node_id
         WHERE nc.push_key IS NOT NULL AND nc.node_id = ? AND a.project_id = ? AND a.revoked_at IS NULL
           AND rn.trust_state = 'trusted' AND nc.revoked_at IS NULL
           AND (nc.expires_at IS NULL OR datetime(nc.expires_at) > CURRENT_TIMESTAMP)
         ORDER BY nc.created_at DESC, nc.rowid DESC",
    )
    .bind(node_id)
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(keys)
}

/// Every (node, project, push key) that [`node_push_keys_for_project`] would
/// return, in one query: newest credential first per node.
pub async fn all_node_push_keys(pool: &SqlitePool) -> Result<Vec<(String, String, String)>> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT nc.node_id, a.project_id, nc.push_key FROM node_credentials nc
         JOIN replication_nodes rn ON rn.id = nc.node_id
         JOIN node_project_access a ON a.node_id = nc.node_id
         WHERE nc.push_key IS NOT NULL AND a.revoked_at IS NULL
           AND rn.trust_state = 'trusted' AND nc.revoked_at IS NULL
           AND (nc.expires_at IS NULL OR datetime(nc.expires_at) > CURRENT_TIMESTAMP)
         ORDER BY nc.node_id, nc.created_at DESC, nc.rowid DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

pub async fn revoke_node(pool: &SqlitePool, node_id: &str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE replication_nodes
         SET trust_state = 'revoked', revoked_at = CURRENT_TIMESTAMP
         WHERE id = ? AND trust_state != 'revoked'",
    )
    .bind(node_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE node_credentials
         SET revoked_at = CURRENT_TIMESTAMP
         WHERE node_id = ? AND revoked_at IS NULL",
    )
    .bind(node_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(result.rows_affected() == 1)
}

/// The nodes whose retained contributions to `project_id` leave the
/// published merge (AX-SPEC-INTELLIGENCE-001 P14 plan decision 2): every
/// node that is not trusted now (revoked machine-wide by `revoke_node`, or
/// `pending`) and every node whose access to this project is revoked
/// (`revoke_node_project`). Sorted and unique.
///
/// **Pending nodes stay excluded (P14-R10-F02).** `allow_node_reenrollment`
/// moves a revoked node to `pending` and clears its `revoked_at`; the node
/// must not come back into the merge before it is trusted again. The
/// `pending` state itself is the durable record: a node reaches it only by
/// discovery (never trusted, so it holds no contributions) or from
/// `revoked`, and leaves it only by being trusted again (`approve_node`,
/// re-enrollment through `register_trusted_replica` or a node credential).
/// No node moves from `trusted` back to `pending`. So the list is an
/// allow-list over known nodes: only `trusted` nodes with live project
/// access contribute. No schema change is needed.
///
/// It only reads. Nothing is deleted on revocation, so a re-grant
/// (`grant_node_project`) or a node trusted again after
/// `allow_node_reenrollment` takes the node off this list and its retained
/// contributions return.
pub async fn revoked_nodes_for_project(pool: &SqlitePool, project_id: &str) -> Result<Vec<String>> {
    let nodes: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM replication_nodes WHERE trust_state != 'trusted'
         UNION
         SELECT node_id FROM node_project_access
         WHERE project_id = ? AND revoked_at IS NOT NULL
         ORDER BY 1",
    )
    .bind(project_id)
    .fetch_all(pool)
    .await?;
    Ok(nodes)
}

pub async fn allow_node_reenrollment(pool: &SqlitePool, node_id: &str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE replication_nodes SET trust_state = 'pending', revoked_at = NULL,
        credential_id = NULL WHERE id = ? AND trust_state = 'revoked'",
    )
    .bind(node_id)
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 1 {
        sqlx::query("DELETE FROM removed_replication_nodes WHERE node_id=?")
            .bind(node_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(result.rows_affected() == 1)
}

pub async fn remove_revoked_node(pool: &SqlitePool, node_id: &str) -> Result<bool> {
    let result = sqlx::query("INSERT OR IGNORE INTO removed_replication_nodes(node_id) SELECT id FROM replication_nodes WHERE id=? AND trust_state='revoked'")
        .bind(node_id).execute(pool).await?;
    Ok(result.rows_affected() == 1)
}

pub async fn list_nodes(pool: &SqlitePool) -> Result<Vec<ReplicationNode>> {
    let rows: Vec<NodeRow> = sqlx::query_as(
        "SELECT id, display_name, role, endpoint, trust_state, credential_id,
                discovered_at, approved_at, revoked_at, last_seen_at, last_sync_at
         FROM replication_nodes WHERE NOT EXISTS (SELECT 1 FROM removed_replication_nodes r WHERE r.node_id=replication_nodes.id) ORDER BY discovered_at, id",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                display_name,
                role,
                endpoint,
                trust_state,
                credential_id,
                discovered_at,
                approved_at,
                revoked_at,
                last_seen_at,
                last_sync_at,
            )| ReplicationNode {
                id,
                display_name,
                role,
                endpoint,
                trust_state,
                credential_id,
                discovered_at,
                approved_at,
                revoked_at,
                last_seen_at,
                last_sync_at,
            },
        )
        .collect())
}

type LocalStatusRow = (String, String, Option<String>, Option<String>, String);

#[derive(Debug, Clone, Serialize)]
pub struct LocalReplicationStatus {
    pub node_id: String,
    pub role: String,
    pub primary_url: Option<String>,
    pub last_sync_at: Option<String>,
    pub sync_state: String,
}

pub async fn record_local_node(
    pool: &SqlitePool,
    node_id: &str,
    role: &str,
    primary_url: Option<&str>,
) -> Result<()> {
    sqlx::query("INSERT INTO local_replication_status (singleton, node_id, role, primary_url)
        VALUES (1, ?, ?, ?) ON CONFLICT(singleton) DO UPDATE SET
        last_sync_at = CASE WHEN local_replication_status.node_id = excluded.node_id THEN local_replication_status.last_sync_at ELSE NULL END,
        sync_state = CASE WHEN local_replication_status.node_id = excluded.node_id THEN local_replication_status.sync_state ELSE 'configured' END,
        node_id = excluded.node_id, role = excluded.role, primary_url = excluded.primary_url")
        .bind(node_id).bind(role).bind(primary_url).execute(pool).await?;
    Ok(())
}

pub async fn record_local_sync(pool: &SqlitePool, successful: bool) -> Result<()> {
    sqlx::query("UPDATE local_replication_status SET sync_state = ?,
        last_sync_at = CASE WHEN ? THEN CURRENT_TIMESTAMP ELSE last_sync_at END WHERE singleton = 1")
        .bind(if successful { "synced" } else { "degraded" }).bind(successful).execute(pool).await?;
    Ok(())
}

pub async fn local_replication_status(pool: &SqlitePool) -> Result<Option<LocalReplicationStatus>> {
    let row: Option<LocalStatusRow> = sqlx::query_as(
        "SELECT node_id, role, primary_url, last_sync_at, sync_state FROM local_replication_status WHERE singleton = 1"
    ).fetch_optional(pool).await?;
    Ok(row.map(
        |(node_id, role, primary_url, last_sync_at, sync_state)| LocalReplicationStatus {
            node_id,
            role,
            primary_url,
            last_sync_at,
            sync_state,
        },
    ))
}

pub async fn audit(
    pool: &SqlitePool,
    actor_member_id: Option<&str>,
    actor_client_id: Option<&str>,
    event_type: &str,
    subject_type: &str,
    subject_id: &str,
    details: &serde_json::Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO security_audit_log
            (actor_member_id, actor_client_id, event_type, subject_type, subject_id, details)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(actor_member_id)
    .bind(actor_client_id)
    .bind(event_type)
    .bind(subject_type)
    .bind(subject_id)
    .bind(details.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

/// The subject types of the AX administrative actions [`audit_list`] reads
/// (P13 plan decision 5, P13-AC03): settings changes, seeding writes,
/// learned-memory admin actions, the admin views, and the answer backend's
/// `backend` and `test` actions over remote MCP and REST (OD-40), with their
/// events `<subject>.<action>` and `<subject>.denied`. Rows of other
/// subjects that also name a project (plugins, server, sign-in, vault
/// folders, policy review) are operational and keep their own views.
pub const ADMIN_LOG_SUBJECTS: [&str; 5] =
    ["settings", "seeding", "learned_memory", "admin", "answer"];

/// Rows [`audit_list`] returns at most per page.
pub const AUDIT_LIST_MAX: u32 = 200;
/// Rows [`audit_list`] returns when the filter names no limit.
pub const AUDIT_LIST_DEFAULT: u32 = 50;

/// One `security_audit_log` row as [`audit_list`] reads it. `details` is the
/// stored JSON object (an unreadable one reads as `{}`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuditRow {
    pub id: i64,
    pub actor_member_id: Option<String>,
    pub actor_client_id: Option<String>,
    pub event_type: String,
    pub subject_type: String,
    pub subject_id: String,
    pub details: serde_json::Value,
    pub created_at: Option<String>,
}

/// Which rows [`audit_list`] reads: the rows of one project (`details.project`
/// equals `project`), newest first, optionally of one subject type or event
/// type, with an id below `before`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditFilter {
    pub project: String,
    pub subject_type: Option<String>,
    pub event_type: Option<String>,
    /// Only rows with a smaller id: the `next` of the previous page.
    pub before: Option<i64>,
    /// 1 to [`AUDIT_LIST_MAX`]; `None` or 0 is [`AUDIT_LIST_DEFAULT`].
    pub limit: Option<u32>,
}

/// One page of [`audit_list`]: `next` is the `before` of the following
/// page, `None` on the last one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AuditPage {
    pub rows: Vec<AuditRow>,
    pub next: Option<i64>,
}

type AuditDbRow = (
    i64,
    Option<String>,
    Option<String>,
    String,
    String,
    String,
    String,
    Option<String>,
);

/// The administrative audit rows of one project, newest first, paged by row
/// id (P13 plan decision 5). The project filter is in SQL: a row whose
/// `details` has no `project`, or another one, is never read, so
/// machine-level rows (access, sign-in without a project) and other
/// projects' rows stay out. Only rows of [`ADMIN_LOG_SUBJECTS`] whose event
/// is in the subject's namespace (`<subject>.`) are read, also in SQL, so a
/// page is never shortened by rows filtered out afterwards. An empty
/// project id matches nothing.
pub async fn audit_list(pool: &SqlitePool, filter: &AuditFilter) -> Result<AuditPage> {
    let limit = match filter.limit {
        None | Some(0) => AUDIT_LIST_DEFAULT,
        Some(n) => n.min(AUDIT_LIST_MAX),
    };
    if filter.project.is_empty() {
        return Ok(AuditPage {
            rows: Vec::new(),
            next: None,
        });
    }
    let rows: Vec<AuditDbRow> = sqlx::query_as(
        "SELECT id, actor_member_id, actor_client_id, event_type, subject_type, subject_id,
                details, created_at
         FROM security_audit_log
         WHERE CASE WHEN json_valid(details)
                    THEN json_type(details, '$.project') = 'text'
                         AND json_extract(details, '$.project') = ?
                    ELSE 0 END
           AND subject_type IN (?, ?, ?, ?, ?)
           AND substr(event_type, 1, length(subject_type) + 1) = subject_type || '.'
           AND (? IS NULL OR subject_type = ?)
           AND (? IS NULL OR event_type = ?)
           AND (? IS NULL OR id < ?)
         ORDER BY id DESC
         LIMIT ?",
    )
    .bind(filter.project.as_str())
    .bind(ADMIN_LOG_SUBJECTS[0])
    .bind(ADMIN_LOG_SUBJECTS[1])
    .bind(ADMIN_LOG_SUBJECTS[2])
    .bind(ADMIN_LOG_SUBJECTS[3])
    .bind(ADMIN_LOG_SUBJECTS[4])
    .bind(filter.subject_type.as_deref())
    .bind(filter.subject_type.as_deref())
    .bind(filter.event_type.as_deref())
    .bind(filter.event_type.as_deref())
    .bind(filter.before)
    .bind(filter.before)
    .bind(i64::from(limit) + 1)
    .fetch_all(pool)
    .await?;
    let more = rows.len() > limit as usize;
    let rows: Vec<AuditRow> = rows
        .into_iter()
        .take(limit as usize)
        .map(
            |(
                id,
                actor_member_id,
                actor_client_id,
                event_type,
                subject_type,
                subject_id,
                details,
                created_at,
            )| AuditRow {
                id,
                actor_member_id,
                actor_client_id,
                event_type,
                subject_type,
                subject_id,
                details: serde_json::from_str(&details)
                    .ok()
                    .filter(serde_json::Value::is_object)
                    .unwrap_or_else(|| serde_json::json!({})),
                created_at,
            },
        )
        .collect();
    let next = if more {
        rows.last().map(|row| row.id)
    } else {
        None
    };
    Ok(AuditPage { rows, next })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_and_init;

    #[test]
    fn approver_is_a_named_role_beside_owner() {
        assert_eq!(MemberRole::parse("approver").unwrap(), MemberRole::Approver);
        assert_eq!(MemberRole::Approver.as_str(), "approver");
        assert!(MemberRole::Approver.permits("context:read"));
        assert!(!MemberRole::Approver.permits("admin:team"));
    }

    #[tokio::test]
    async fn an_approver_is_stored_and_is_not_the_last_owner() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        create_member(&pool, "ada", "Ada", None, MemberRole::Approver)
            .await
            .unwrap();
        let members = list_members(&pool).await.unwrap();
        let ada = members.iter().find(|member| member.id == "ada").unwrap();
        assert_eq!(ada.role, MemberRole::Approver);
        assert!(ada.roles.contains(&MemberRole::Approver));
        assert!(delete_member(&pool, "owner").await.is_err());
    }

    #[tokio::test]
    async fn multiple_roles_migrate_and_last_owner_stays_safe() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("global.db");
        let pool = crate::open_and_init(&path).await.unwrap();
        bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        create_member(&pool, "teammate", "Teammate", None, MemberRole::Member)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO web_sessions(id,token_hash,member_id,expires_at)
             VALUES ('session-before-role-edit','mock-session','teammate',unixepoch()+3600)",
        )
        .execute(&pool)
        .await
        .unwrap();
        update_member_roles(
            &pool,
            "teammate",
            &[
                MemberRole::Readonly,
                MemberRole::Admin,
                MemberRole::Member,
                MemberRole::Admin,
            ],
            "active",
        )
        .await
        .unwrap();
        let revoked: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM web_sessions
             WHERE member_id='teammate' AND revoked_at IS NOT NULL",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(revoked.0, 1, "role changes revoke browser sessions");
        let members = list_members(&pool).await.unwrap();
        let member = members.iter().find(|m| m.id == "teammate").unwrap();
        assert_eq!(member.role, MemberRole::Admin);
        assert_eq!(member.roles.len(), 3);
        assert!(member.roles.contains(&MemberRole::Member));
        assert!(member.roles.contains(&MemberRole::Readonly));
        assert!(
            update_member_roles(&pool, "owner", &[MemberRole::Member], "active")
                .await
                .is_err()
        );
        crate::database::initialize_schema(&pool).await.unwrap();
        let after_restart = list_members(&pool).await.unwrap();
        assert_eq!(
            after_restart
                .iter()
                .find(|m| m.id == "teammate")
                .unwrap()
                .roles
                .len(),
            3
        );
        update_member_roles(&pool, "teammate", &[MemberRole::Owner], "active")
            .await
            .unwrap();
        update_member_roles(&pool, "owner", &[MemberRole::Member], "active")
            .await
            .unwrap();
        assert_eq!(
            list_members(&pool)
                .await
                .unwrap()
                .iter()
                .filter(|m| m.role == MemberRole::Owner)
                .count(),
            1
        );
    }

    #[test]
    fn each_role_holds_every_scope_of_the_roles_below_it() {
        // The single team_members.role column stands for the whole role set, so
        // the broadest role must cover every scope of the others.
        let mut order = [
            MemberRole::Readonly,
            MemberRole::Approver,
            MemberRole::Owner,
            MemberRole::Member,
            MemberRole::Admin,
        ];
        order.sort_by_key(|role| role.breadth_rank());
        for (i, high) in order.iter().enumerate() {
            for low in &order[i..] {
                for scope in low.default_scopes() {
                    assert!(high.permits(scope), "{high:?} lacks {scope} of {low:?}");
                }
            }
        }
    }

    #[tokio::test]
    async fn admin_plus_approver_keeps_admin_scopes() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        create_member(&pool, "ada", "Ada", None, MemberRole::Member)
            .await
            .unwrap();
        update_member_roles(
            &pool,
            "ada",
            &[MemberRole::Approver, MemberRole::Admin],
            "active",
        )
        .await
        .unwrap();
        let members = list_members(&pool).await.unwrap();
        let ada = members.iter().find(|m| m.id == "ada").unwrap();
        assert_eq!(ada.role, MemberRole::Admin);
        assert!(ada.roles.contains(&MemberRole::Approver));
        create_client(
            &pool,
            "ada-cli",
            "ada",
            "Ada CLI",
            "cli",
            &["admin:clients".to_string()],
        )
        .await
        .expect("an admin who also approves may create admin clients");
    }

    #[tokio::test]
    async fn opening_repairs_an_approver_projection_that_hid_admin() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("global.db");
        let pool = open_and_init(&path).await.unwrap();
        bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        create_member(&pool, "ada", "Ada", None, MemberRole::Approver)
            .await
            .unwrap();
        sqlx::query("INSERT INTO member_roles(member_id, role) VALUES ('ada', 'admin')")
            .execute(&pool)
            .await
            .unwrap();
        crate::database::initialize_schema(&pool).await.unwrap();
        let members = list_members(&pool).await.unwrap();
        let ada = members.iter().find(|m| m.id == "ada").unwrap();
        assert_eq!(ada.role, MemberRole::Admin);
    }

    #[tokio::test]
    async fn member_safety_and_effective_scopes() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        assert!(update_member(&pool, "owner", MemberRole::Member, "active")
            .await
            .is_err());
        assert!(update_member(&pool, "owner", MemberRole::Owner, "disabled")
            .await
            .is_err());
        create_member(&pool, "member", "Member", None, MemberRole::Member)
            .await
            .unwrap();
        assert!(
            create_client(&pool, "bad", "member", "Bad", "cli", &["admin:team".into()])
                .await
                .is_err()
        );
        create_client(
            &pool,
            "client",
            "member",
            "Client",
            "cli",
            &["memory:read".into(), "memory:write".into()],
        )
        .await
        .unwrap();
        let token = issue_client_credential(&pool, "client", None)
            .await
            .unwrap();
        update_member(&pool, "member", MemberRole::Readonly, "active")
            .await
            .unwrap();
        let principal = authenticate_client_token(&pool, &token.token)
            .await
            .unwrap()
            .unwrap();
        assert!(principal.allows("memory:read"));
        assert!(!principal.allows("memory:write"));
        assert!(
            update_client_scopes(&pool, "client", &["memory:write".into()])
                .await
                .is_err()
        );
        update_client_scopes(&pool, "client", &["context:read".into()])
            .await
            .unwrap();
        let principal = authenticate_client_token(&pool, &token.token)
            .await
            .unwrap()
            .unwrap();
        assert!(principal.allows("context:read"));
        assert!(!principal.allows("memory:read"));
        update_member(&pool, "member", MemberRole::Readonly, "disabled")
            .await
            .unwrap();
        assert!(authenticate_client_token(&pool, &token.token)
            .await
            .unwrap()
            .is_none());
        assert!(issue_client_credential(&pool, "client", None)
            .await
            .is_err());
    }

    async fn scalar(pool: &SqlitePool, sql: &'static str) -> Option<String> {
        sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
    }

    async fn client_fixture() -> (tempfile::TempDir, SqlitePool, IssuedClientCredential) {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        create_client(&pool, "c1", "owner", "c1", "cli", &["memory:read".into()])
            .await
            .unwrap();
        let issued = issue_client_credential(&pool, "c1", None).await.unwrap();
        (dir, pool, issued)
    }

    #[tokio::test]
    async fn client_auth_skips_recent_touches() {
        let (_dir, pool, issued) = client_fixture().await;
        authenticate_client_token(&pool, &issued.token)
            .await
            .unwrap()
            .unwrap();
        for sql in [
            "UPDATE client_credentials SET last_used_at = datetime('now', '-30 seconds')",
            "UPDATE clients SET last_seen_at = datetime('now', '-30 seconds')",
            "UPDATE team_members SET last_active_at = datetime('now', '-30 seconds')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let before = scalar(&pool, "SELECT last_used_at FROM client_credentials").await;
        authenticate_client_token(&pool, &issued.token)
            .await
            .unwrap()
            .unwrap();
        let after = scalar(&pool, "SELECT last_used_at FROM client_credentials").await;
        assert_eq!(before, after, "a touch within a minute wrote again");

        sqlx::query("UPDATE client_credentials SET last_used_at = datetime('now', '-5 minutes')")
            .execute(&pool)
            .await
            .unwrap();
        let stale = scalar(&pool, "SELECT last_used_at FROM client_credentials").await;
        authenticate_client_token(&pool, &issued.token)
            .await
            .unwrap()
            .unwrap();
        let fresh = scalar(&pool, "SELECT last_used_at FROM client_credentials").await;
        assert_ne!(stale, fresh, "an old touch must be refreshed");
    }

    #[tokio::test]
    async fn client_auth_survives_a_failed_touch() {
        let (_dir, pool, issued) = client_fixture().await;
        sqlx::query(
            "CREATE TRIGGER no_touch BEFORE UPDATE ON clients
             BEGIN SELECT RAISE(ABORT, 'database is locked'); END",
        )
        .execute(&pool)
        .await
        .unwrap();
        let principal = authenticate_client_token(&pool, &issued.token).await;
        assert!(
            matches!(principal, Ok(Some(_))),
            "a failed last-seen write rejected a valid token: {principal:?}"
        );
    }

    #[tokio::test]
    async fn the_stored_verifier_does_not_give_out_the_push_key() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        discover_replica(&pool, "n1", "Replica", None)
            .await
            .unwrap();
        let issued = issue_node_credential(&pool, "n1", None).await.unwrap();
        grant_node_project(&pool, "n1", "p1").await.unwrap();
        let (verifier,): (String,) =
            sqlx::query_as("SELECT verifier FROM node_credentials WHERE id = ?")
                .bind(&issued.credential_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        let key = node_push_key(&issued.token);
        assert_ne!(key, verifier, "the stored verifier signs UDP pushes");
        assert_ne!(
            node_push_key(&verifier),
            key,
            "the push key can be derived from the stored verifier"
        );
        assert_eq!(
            node_push_keys_for_project(&pool, "n1", "p1").await.unwrap(),
            vec![key.clone()]
        );
        assert_eq!(
            all_node_push_keys(&pool).await.unwrap(),
            vec![("n1".to_string(), "p1".to_string(), key)]
        );
    }

    #[tokio::test]
    async fn node_auth_survives_a_failed_touch() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        discover_replica(&pool, "n1", "Replica", None)
            .await
            .unwrap();
        let issued = issue_node_credential(&pool, "n1", None).await.unwrap();
        sqlx::query(
            "CREATE TRIGGER no_touch BEFORE UPDATE ON replication_nodes
             BEGIN SELECT RAISE(ABORT, 'database is locked'); END",
        )
        .execute(&pool)
        .await
        .unwrap();
        let principal = authenticate_node_token(&pool, &issued.token).await;
        assert!(matches!(principal, Ok(Some(_))), "{principal:?}");
    }

    #[tokio::test]
    async fn tokens_rotate_atomically_and_revoke_independently() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        for id in ["c1", "c2"] {
            create_client(&pool, id, "owner", id, "cli", &["memory:read".into()])
                .await
                .unwrap();
        }
        let first = issue_client_credential(&pool, "c1", None).await.unwrap();
        let second = issue_client_credential(&pool, "c1", None).await.unwrap();
        let other = issue_client_credential(&pool, "c2", None).await.unwrap();
        revoke_client_credential(&pool, &first.credential_id)
            .await
            .unwrap();
        assert!(authenticate_client_token(&pool, &first.token)
            .await
            .unwrap()
            .is_none());
        assert!(authenticate_client_token(&pool, &second.token)
            .await
            .unwrap()
            .is_some());
        let replacement = rotate_client_credential(&pool, "c1").await.unwrap();
        assert!(authenticate_client_token(&pool, &second.token)
            .await
            .unwrap()
            .is_none());
        assert!(authenticate_client_token(&pool, &replacement.token)
            .await
            .unwrap()
            .is_some());
        revoke_client(&pool, "c1").await.unwrap();
        assert!(authenticate_client_token(&pool, &replacement.token)
            .await
            .unwrap()
            .is_none());
        assert!(authenticate_client_token(&pool, &other.token)
            .await
            .unwrap()
            .is_some());
        assert!(rotate_client_credential(&pool, "c1").await.is_err());
        let expired = issue_client_credential(&pool, "c2", Some("2000-01-01"))
            .await
            .unwrap();
        assert!(authenticate_client_token(&pool, &expired.token)
            .await
            .unwrap()
            .is_none());
        let credentials =
            serde_json::to_string(&list_client_credentials(&pool).await.unwrap()).unwrap();
        assert!(!credentials.contains(&other.token));
        assert!(!credentials.contains("verifier"));
        let stored: (String,) =
            sqlx::query_as("SELECT verifier FROM client_credentials WHERE id = ?")
                .bind(other.credential_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_ne!(stored.0, other.token);
    }

    #[tokio::test]
    async fn authenticated_registration_cannot_restore_blocked_replica() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        register_trusted_replica(&pool, "n1", "Replica", Some("http://127.0.0.1:7070"), "p1")
            .await
            .unwrap();
        assert_eq!(list_nodes(&pool).await.unwrap()[0].trust_state, "trusted");
        assert!(!remove_revoked_node(&pool, "n1").await.unwrap());
        revoke_node(&pool, "n1").await.unwrap();
        assert!(remove_revoked_node(&pool, "n1").await.unwrap());
        assert!(list_nodes(&pool).await.unwrap().is_empty());
        discover_replica(&pool, "n1", "Replica", None)
            .await
            .unwrap();
        assert!(list_nodes(&pool).await.unwrap().is_empty());
        assert!(register_trusted_replica(&pool, "n1", "Replica", None, "p1")
            .await
            .is_err());
        let reopened = open_and_init(&dir.path().join("global.db")).await.unwrap();
        assert!(list_nodes(&reopened).await.unwrap().is_empty());
        assert!(issue_node_credential(&reopened, "n1", None).await.is_err());
        assert!(allow_node_reenrollment(&pool, "n1").await.unwrap());
        assert_eq!(list_nodes(&pool).await.unwrap()[0].trust_state, "pending");
        register_trusted_replica(&pool, "n1", "Replica", None, "p1")
            .await
            .unwrap();
        assert_eq!(list_nodes(&pool).await.unwrap()[0].trust_state, "trusted");
    }

    #[tokio::test]
    async fn enrollment_registration_does_not_restore_revoked_project_access() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        register_trusted_replica(&pool, "n1", "Replica", None, "p1")
            .await
            .unwrap();
        register_trusted_replica(&pool, "n1", "Replica", None, "p2")
            .await
            .unwrap();
        let credential = issue_node_credential(&pool, "n1", None).await.unwrap();
        assert!(revoke_node_project(&pool, "n1", "p1").await.unwrap());

        // The enrollment secret for p1 must not undo the per-project revoke.
        assert!(register_trusted_replica(&pool, "n1", "Replica", None, "p1")
            .await
            .is_err());
        assert!(
            authenticate_node_token_for_project(&pool, &credential.token, "p1")
                .await
                .unwrap()
                .is_none()
        );
        // Access to the other project, and repeat enrollment there, keep working.
        register_trusted_replica(&pool, "n1", "Replica", None, "p2")
            .await
            .unwrap();
        assert!(
            authenticate_node_token_for_project(&pool, &credential.token, "p2")
                .await
                .unwrap()
                .is_some()
        );
        // Only an explicit grant restores it.
        grant_node_project(&pool, "n1", "p1").await.unwrap();
        register_trusted_replica(&pool, "n1", "Replica", None, "p1")
            .await
            .unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_first_pairings_issue_one_credential() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        for round in 0..20 {
            let node = format!("n{round}");
            register_trusted_replica(&pool, &node, "Replica", None, "p1")
                .await
                .unwrap();
            let attempts: Vec<_> = (0..6)
                .map(|_| {
                    let pool = pool.clone();
                    let node = node.clone();
                    tokio::spawn(async move { issue_first_node_credential(&pool, &node).await })
                })
                .collect();
            let mut issued = Vec::new();
            for attempt in attempts {
                if let Some(credential) = attempt.await.unwrap().unwrap() {
                    issued.push(credential);
                }
            }
            // Exactly one racer pairs; the others see a paired node.
            assert_eq!(
                issued.len(),
                1,
                "round {round}: {} credentials",
                issued.len()
            );
            assert!(authenticate_node_token(&pool, &issued[0].token)
                .await
                .unwrap()
                .is_some());
        }
    }

    #[tokio::test]
    async fn issuing_a_node_credential_revokes_the_earlier_ones() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        register_trusted_replica(&pool, "n1", "Replica", None, "p1")
            .await
            .unwrap();
        register_trusted_replica(&pool, "n2", "Other", None, "p1")
            .await
            .unwrap();
        let first = issue_node_credential(&pool, "n1", None).await.unwrap();
        let other = issue_node_credential(&pool, "n2", None).await.unwrap();
        let second = issue_node_credential(&pool, "n1", None).await.unwrap();
        assert!(authenticate_node_token(&pool, &first.token)
            .await
            .unwrap()
            .is_none());
        assert!(authenticate_node_token(&pool, &second.token)
            .await
            .unwrap()
            .is_some());
        assert!(authenticate_node_token(&pool, &other.token)
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn access_lifecycle_persists_and_revokes() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();

        assert!(
            bootstrap_owner(&pool, "u1", "Owner", Some("owner@example.test"))
                .await
                .unwrap()
        );
        assert!(!bootstrap_owner(&pool, "u2", "Other", None).await.unwrap());

        create_client(
            &pool,
            "c1",
            "u1",
            "Cursor",
            "cursor",
            &["memory:read".into(), "memory:write".into()],
        )
        .await
        .unwrap();
        let issued = issue_client_credential(&pool, "c1", None).await.unwrap();
        assert!(issued.token.starts_with("axc_"));
        let principal = authenticate_client_token(&pool, &issued.token)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(principal.member_id, "u1");
        assert!(principal.allows("memory:read"));
        assert!(principal.allows("memory:write"));
        assert!(!principal.allows("admin:team"));

        assert_eq!(list_members(&pool).await.unwrap().len(), 1);
        assert_eq!(list_clients(&pool).await.unwrap()[0].scopes.len(), 2);
        assert!(revoke_client(&pool, "c1").await.unwrap());
        assert!(authenticate_client_token(&pool, &issued.token)
            .await
            .unwrap()
            .is_none());

        discover_replica(&pool, "n1", "Replica 1", Some("http://10.0.0.2:7070"))
            .await
            .unwrap();
        let node_credential = issue_node_credential(&pool, "n1", None).await.unwrap();
        grant_node_project(&pool, "n1", "project-a").await.unwrap();
        assert!(node_credential.token.starts_with("axn_"));
        assert_eq!(
            authenticate_node_token_for_project(&pool, &node_credential.token, "project-a")
                .await
                .unwrap()
                .unwrap()
                .node_id,
            "n1"
        );
        assert!(
            authenticate_node_token_for_project(&pool, &node_credential.token, "project-b")
                .await
                .unwrap()
                .is_none()
        );
        assert!(authenticate_client_token(&pool, &node_credential.token)
            .await
            .unwrap()
            .is_none());
        assert!(revoke_node(&pool, "n1").await.unwrap());
        assert!(authenticate_node_token(&pool, &node_credential.token)
            .await
            .unwrap()
            .is_none());
        assert_eq!(list_nodes(&pool).await.unwrap()[0].trust_state, "revoked");
    }

    #[tokio::test]
    async fn delete_member_removes_roles_and_keeps_the_last_owner() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::open_and_init(&dir.path().join("global.db"))
            .await
            .unwrap();
        bootstrap_owner(&pool, "owner", "Owner", None)
            .await
            .unwrap();
        create_member(&pool, "teammate", "Teammate", None, MemberRole::Member)
            .await
            .unwrap();
        update_member_roles(
            &pool,
            "teammate",
            &[MemberRole::Admin, MemberRole::Member],
            "active",
        )
        .await
        .unwrap();
        delete_member(&pool, "teammate").await.unwrap();
        let members = list_members(&pool).await.unwrap();
        assert!(members.iter().all(|member| member.id != "teammate"));
        let roles: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM member_roles WHERE member_id='teammate'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(roles, 0);
        assert!(delete_member(&pool, "owner").await.is_err());
        assert_eq!(list_members(&pool).await.unwrap().len(), 1);
    }

    /// P13 plan decision 5: the admin log of a project holds only rows whose
    /// `details.project` is that project, newest first, paged by id, with
    /// the subject and event filters applied in SQL.
    #[tokio::test]
    async fn audit_list_filters_by_project_and_pages_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::open_and_init(&dir.path().join("global.db"))
            .await
            .unwrap();
        let rows = [
            (
                "settings.set",
                "settings",
                serde_json::json!({"project": "alpha", "keys": ["a"]}),
            ),
            (
                "settings.set",
                "settings",
                serde_json::json!({"project": "beta", "keys": ["b"]}),
            ),
            (
                "seeding.apply",
                "seeding",
                serde_json::json!({"project": "alpha", "action": "apply"}),
            ),
            (
                "client.created",
                "client",
                serde_json::json!({"scopes": ["context:read"]}),
            ),
            (
                "node.registered",
                "node",
                serde_json::json!({"project_id": "alpha"}),
            ),
            (
                "settings.set",
                "settings",
                serde_json::json!({"project": "alpha", "keys": ["c"]}),
            ),
            ("odd", "settings", serde_json::json!({"project": ["alpha"]})),
            // P13-AC03: operational rows that name the project stay out,
            // and so does an event outside its subject's namespace.
            (
                "plugin.denied",
                "plugin",
                serde_json::json!({"project": "alpha", "action": "trust"}),
            ),
            (
                "server.stopped",
                "server",
                serde_json::json!({"project": "alpha"}),
            ),
            (
                "seeding.apply",
                "policy_review",
                serde_json::json!({"project": "alpha"}),
            ),
            (
                "plugin.trusted",
                "settings",
                serde_json::json!({"project": "alpha"}),
            ),
        ];
        for (event, subject, details) in &rows {
            audit(&pool, None, None, event, subject, "s", details)
                .await
                .unwrap();
        }
        sqlx::query(
            "INSERT INTO security_audit_log (event_type, subject_type, subject_id, details)
             VALUES ('broken', 'settings', 's', 'not json \"project\":\"alpha\"')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let filter = |limit: Option<u32>, before: Option<i64>| AuditFilter {
            project: "alpha".into(),
            limit,
            before,
            ..AuditFilter::default()
        };
        let all = audit_list(&pool, &filter(None, None)).await.unwrap();
        let events: Vec<&str> = all.rows.iter().map(|r| r.event_type.as_str()).collect();
        assert_eq!(events, ["settings.set", "seeding.apply", "settings.set"]);
        assert!(all.rows.windows(2).all(|w| w[0].id > w[1].id));
        assert!(all.rows.iter().all(|r| r.details["project"] == "alpha"));
        assert_eq!(all.next, None);

        let first = audit_list(&pool, &filter(Some(2), None)).await.unwrap();
        assert_eq!(first.rows.len(), 2);
        let next = first.next.expect("a second page");
        assert_eq!(next, first.rows[1].id);
        let second = audit_list(&pool, &filter(Some(2), Some(next)))
            .await
            .unwrap();
        assert_eq!(second.rows.len(), 1);
        assert_eq!(second.rows[0].details["keys"], serde_json::json!(["a"]));
        assert_eq!(second.next, None);

        let seeding = audit_list(
            &pool,
            &AuditFilter {
                subject_type: Some("seeding".into()),
                ..filter(None, None)
            },
        )
        .await
        .unwrap();
        assert_eq!(seeding.rows.len(), 1);
        let keyed = audit_list(
            &pool,
            &AuditFilter {
                event_type: Some("settings.set".into()),
                ..filter(None, None)
            },
        )
        .await
        .unwrap();
        assert_eq!(keyed.rows.len(), 2);

        let beta = audit_list(
            &pool,
            &AuditFilter {
                project: "beta".into(),
                ..AuditFilter::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(beta.rows.len(), 1);
        assert_eq!(beta.rows[0].details["keys"], serde_json::json!(["b"]));
        let nobody = audit_list(&pool, &AuditFilter::default()).await.unwrap();
        assert!(nobody.rows.is_empty());
        let capped = audit_list(&pool, &filter(Some(10_000), None))
            .await
            .unwrap();
        assert_eq!(capped.rows.len(), 3);
    }

    /// P14 plan decision 2: both kinds of revocation are listed, per
    /// project, and a re-grant or re-enrollment takes the node off the list.
    #[tokio::test]
    async fn revoked_nodes_for_project_lists_both_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
        assert!(revoked_nodes_for_project(&pool, "p1")
            .await
            .unwrap()
            .is_empty());
        for node in ["n1", "n2", "n3"] {
            register_trusted_replica(&pool, node, "Replica", None, "p1")
                .await
                .unwrap();
        }
        register_trusted_replica(&pool, "n1", "Replica", None, "p2")
            .await
            .unwrap();
        // n1: project access to p1 revoked; n2: the node revoked everywhere.
        assert!(revoke_node_project(&pool, "n1", "p1").await.unwrap());
        assert!(revoke_node(&pool, "n2").await.unwrap());
        assert_eq!(
            revoked_nodes_for_project(&pool, "p1").await.unwrap(),
            vec!["n1".to_string(), "n2".to_string()]
        );
        // A per-project revoke stays in its project; a node revoke is global.
        assert_eq!(
            revoked_nodes_for_project(&pool, "p2").await.unwrap(),
            vec!["n2".to_string()]
        );
        // Both kinds at once are listed once.
        assert!(revoke_node(&pool, "n1").await.unwrap());
        assert_eq!(
            revoked_nodes_for_project(&pool, "p1").await.unwrap(),
            vec!["n1".to_string(), "n2".to_string()]
        );
        // P14-R10-F02: allowing re-enrollment moves a revoked node to
        // `pending`, and it stays excluded until it is trusted again, even
        // after a per-project re-grant, in every project.
        assert!(allow_node_reenrollment(&pool, "n1").await.unwrap());
        grant_node_project(&pool, "n1", "p1").await.unwrap();
        let n1 = list_nodes(&pool)
            .await
            .unwrap()
            .into_iter()
            .find(|node| node.id == "n1")
            .expect("n1");
        assert_eq!(n1.trust_state, "pending");
        assert_eq!(
            revoked_nodes_for_project(&pool, "p1").await.unwrap(),
            vec!["n1".to_string(), "n2".to_string()]
        );
        assert_eq!(
            revoked_nodes_for_project(&pool, "p2").await.unwrap(),
            vec!["n1".to_string(), "n2".to_string()]
        );
        // Trusted again by re-enrollment: off the list; rows stay.
        register_trusted_replica(&pool, "n1", "Replica", None, "p1")
            .await
            .unwrap();
        assert_eq!(
            revoked_nodes_for_project(&pool, "p1").await.unwrap(),
            vec!["n2".to_string()]
        );
        assert!(allow_node_reenrollment(&pool, "n2").await.unwrap());
        assert_eq!(
            revoked_nodes_for_project(&pool, "p1").await.unwrap(),
            vec!["n2".to_string()],
            "pending after a revoke is still excluded"
        );
        register_trusted_replica(&pool, "n2", "Replica", None, "p1")
            .await
            .unwrap();
        assert!(revoked_nodes_for_project(&pool, "p1")
            .await
            .unwrap()
            .is_empty());
        // A node discovered but never trusted holds no contributions; it is
        // left out as well (fail closed).
        discover_replica(&pool, "n4", "Replica", None)
            .await
            .unwrap();
        assert_eq!(
            revoked_nodes_for_project(&pool, "p1").await.unwrap(),
            vec!["n4".to_string()]
        );
    }
}
