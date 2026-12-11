//! Who may change the rules and skills of the global level
//! (docs/specs/global-policy-managers/SPEC.md, part A).

use serde_json::json;
use sqlx::SqlitePool;

use crate::access::{self, MemberRole, GLOBAL_POLICY_SCOPE};
use crate::open_and_init;
use crate::policy::{self, PolicyKind};

/// An owner and one member of every other role.
async fn team(dir: &tempfile::TempDir) -> SqlitePool {
    let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
    access::bootstrap_owner(&pool, "owner", "Owner", None)
        .await
        .unwrap();
    for (id, role) in [
        ("admin", MemberRole::Admin),
        ("approver", MemberRole::Approver),
        ("member", MemberRole::Member),
        ("reader", MemberRole::Readonly),
    ] {
        access::create_member(&pool, id, id, None, role)
            .await
            .unwrap();
    }
    pool
}

async fn may(pool: &SqlitePool, member: &str) -> bool {
    access::may_manage_global_policy(pool, member)
        .await
        .unwrap()
}

fn scopes(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn a1_a2_the_owner_holds_the_capability_and_nobody_else_does() {
    let dir = tempfile::tempdir().unwrap();
    let pool = team(&dir).await;
    assert!(may(&pool, "owner").await);
    for other in ["admin", "approver", "member", "reader", "nobody"] {
        assert!(!may(&pool, other).await, "{other}");
    }
    assert!(access::list_global_policy_managers(&pool)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn a3_an_appointment_gives_the_capability_and_a_revoke_takes_it() {
    let dir = tempfile::tempdir().unwrap();
    let pool = team(&dir).await;
    assert!(
        access::grant_global_policy_manager(&pool, "member", "owner")
            .await
            .unwrap()
    );
    // A second appointment changes nothing.
    assert!(
        !access::grant_global_policy_manager(&pool, "member", "owner")
            .await
            .unwrap()
    );
    assert!(may(&pool, "member").await);
    assert!(!may(&pool, "admin").await);
    let managers = access::list_global_policy_managers(&pool).await.unwrap();
    assert_eq!(managers.len(), 1);
    assert_eq!(managers[0].member_id, "member");
    assert_eq!(managers[0].granted_by.as_deref(), Some("owner"));

    assert!(access::revoke_global_policy_manager(&pool, "member")
        .await
        .unwrap());
    assert!(!access::revoke_global_policy_manager(&pool, "member")
        .await
        .unwrap());
    assert!(!may(&pool, "member").await);
}

#[tokio::test]
async fn a4_only_an_active_writing_member_can_be_appointed() {
    let dir = tempfile::tempdir().unwrap();
    let pool = team(&dir).await;
    access::update_member(&pool, "approver", MemberRole::Approver, "disabled")
        .await
        .unwrap();
    for refused in ["nobody", "reader", "approver", "owner"] {
        assert!(
            access::grant_global_policy_manager(&pool, refused, "owner")
                .await
                .is_err(),
            "{refused}"
        );
    }
    assert!(access::list_global_policy_managers(&pool)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn a5_a_disabled_or_read_only_manager_loses_the_capability() {
    let dir = tempfile::tempdir().unwrap();
    let pool = team(&dir).await;
    for id in ["admin", "member"] {
        access::grant_global_policy_manager(&pool, id, "owner")
            .await
            .unwrap();
    }
    access::update_member(&pool, "admin", MemberRole::Admin, "disabled")
        .await
        .unwrap();
    access::update_member(&pool, "member", MemberRole::Readonly, "active")
        .await
        .unwrap();
    assert!(!may(&pool, "admin").await);
    assert!(!may(&pool, "member").await);
    // The appointment itself stays: enabling the member again restores it.
    access::update_member(&pool, "admin", MemberRole::Admin, "active")
        .await
        .unwrap();
    assert!(may(&pool, "admin").await);
}

#[tokio::test]
async fn a6_deleting_a_member_removes_the_appointment() {
    let dir = tempfile::tempdir().unwrap();
    let pool = team(&dir).await;
    access::grant_global_policy_manager(&pool, "member", "owner")
        .await
        .unwrap();
    access::delete_member(&pool, "member").await.unwrap();
    let (left,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM global_policy_managers")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a7_the_scope_is_within_reach_of_owners_and_managers_only() {
    let dir = tempfile::tempdir().unwrap();
    let pool = team(&dir).await;
    let wanted = scopes(&["memory:read", GLOBAL_POLICY_SCOPE]);
    access::create_client(&pool, "c-owner", "owner", "Owner CLI", "cli", &wanted)
        .await
        .unwrap();
    for other in ["admin", "member", "reader"] {
        let refused = access::create_client(&pool, "c-x", other, "x", "cli", &wanted).await;
        assert!(
            refused.is_err_and(|e| e.to_string().contains("exceeds")),
            "{other}"
        );
    }
    // A client that exists cannot be widened either, until its member is appointed.
    access::create_client(
        &pool,
        "c-member",
        "member",
        "Member CLI",
        "cli",
        &scopes(&["memory:read"]),
    )
    .await
    .unwrap();
    assert!(access::update_client_scopes(&pool, "c-member", &wanted)
        .await
        .is_err());
    access::grant_global_policy_manager(&pool, "member", "owner")
        .await
        .unwrap();
    access::update_client_scopes(&pool, "c-member", &wanted)
        .await
        .unwrap();
}

#[tokio::test]
async fn a8_a_revoke_takes_the_scope_from_a_token_that_is_already_out() {
    let dir = tempfile::tempdir().unwrap();
    let pool = team(&dir).await;
    access::grant_global_policy_manager(&pool, "member", "owner")
        .await
        .unwrap();
    access::create_client(
        &pool,
        "c-member",
        "member",
        "Member CLI",
        "cli",
        &scopes(&["memory:read", GLOBAL_POLICY_SCOPE]),
    )
    .await
    .unwrap();
    let token = access::issue_client_credential(&pool, "c-member", None)
        .await
        .unwrap()
        .token;
    let listed = |pool: SqlitePool| async move {
        access::list_clients(&pool)
            .await
            .unwrap()
            .into_iter()
            .find(|c| c.id == "c-member")
            .unwrap()
            .scopes
    };

    let before = access::authenticate_client_token(&pool, &token)
        .await
        .unwrap()
        .unwrap();
    assert!(before.allows(GLOBAL_POLICY_SCOPE));
    assert!(listed(pool.clone())
        .await
        .contains(&GLOBAL_POLICY_SCOPE.to_string()));

    access::revoke_global_policy_manager(&pool, "member")
        .await
        .unwrap();
    let after = access::authenticate_client_token(&pool, &token)
        .await
        .unwrap()
        .unwrap();
    assert!(!after.allows(GLOBAL_POLICY_SCOPE));
    // N3: the scopes that follow the role are untouched.
    assert!(after.allows("memory:read"));
    assert_eq!(listed(pool.clone()).await, scopes(&["memory:read"]));
}

#[tokio::test]
async fn a9_a_database_from_before_this_change_gains_the_table_and_keeps_its_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("global.db");
    let pool = open_and_init(&path).await.unwrap();
    access::bootstrap_owner(&pool, "owner", "Owner", None)
        .await
        .unwrap();
    access::create_member(&pool, "member", "Member", None, MemberRole::Member)
        .await
        .unwrap();
    let pid = policy::ensure_project(&pool, &dir.path().join("proj"))
        .await
        .unwrap();
    policy::upsert_policy_item(
        &pool,
        pid,
        PolicyKind::Rules,
        "kept",
        &json!({"id": "kept", "body": "Stays."}),
    )
    .await
    .unwrap();
    // The file as an older ax left it.
    sqlx::query("DROP TABLE global_policy_managers")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let pool = open_and_init(&path).await.unwrap();
    assert!(may(&pool, "owner").await);
    assert!(!may(&pool, "member").await);
    assert_eq!(access::list_members(&pool).await.unwrap().len(), 2);
    let kept = policy::load_policy_item(&pool, pid, PolicyKind::Rules, "kept")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept["body"], "Stays.");
    access::grant_global_policy_manager(&pool, "member", "owner")
        .await
        .unwrap();
    assert!(may(&pool, "member").await);
}

#[tokio::test]
async fn a10_a_global_delete_removes_every_global_row_and_no_mirror() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
    let mut pids = Vec::new();
    for name in ["one", "two", "three"] {
        pids.push(
            policy::ensure_project(&pool, &dir.path().join(name))
                .await
                .unwrap(),
        );
    }
    for pid in &pids {
        policy::upsert_policy_item(
            &pool,
            *pid,
            PolicyKind::Rules,
            "shared",
            &json!({"id": "shared", "body": format!("copy {pid}")}),
        )
        .await
        .unwrap();
    }
    sqlx::query("UPDATE global_policy_rules SET level = 'mirror' WHERE project_id = ?")
        .bind(pids[2])
        .execute(&pool)
        .await
        .unwrap();
    policy::upsert_policy_item(
        &pool,
        pids[0],
        PolicyKind::Rules,
        "other",
        &json!({"id": "other", "body": "Untouched."}),
    )
    .await
    .unwrap();
    let before = policy::list_revisions(&pool, PolicyKind::Rules, "shared")
        .await
        .unwrap()
        .len();

    let removed = policy::delete_global_policy_item(&pool, PolicyKind::Rules, "shared", "test")
        .await
        .unwrap();
    assert_eq!(removed, 2);
    let left: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT project_id, item_id, level FROM global_policy_rules ORDER BY item_id, project_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        left,
        vec![
            (pids[0], "other".to_string(), "global".to_string()),
            (pids[2], "shared".to_string(), "mirror".to_string()),
        ]
    );
    let after = policy::list_revisions(&pool, PolicyKind::Rules, "shared")
        .await
        .unwrap();
    assert_eq!(after.len(), before + 2);
    assert!(after.iter().take(2).all(|r| r.source == "test"));
    // Nothing with that name: nothing removed, no error.
    assert_eq!(
        policy::delete_global_policy_item(&pool, PolicyKind::Rules, "absent", "test")
            .await
            .unwrap(),
        0
    );
}

/// B8, closed: the expected version is compared inside the write transaction,
/// so of two writers that read the same version exactly one wins.
#[tokio::test]
async fn b8_two_writers_on_the_same_version_cannot_both_win() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open_and_init(&dir.path().join("global.db")).await.unwrap();
    let pid = policy::ensure_project(&pool, &dir.path().join("machine"))
        .await
        .unwrap();
    let write = |body: &'static str, expected: Option<i64>| {
        let pool = pool.clone();
        async move {
            policy::upsert_policy_item_expecting(
                &pool,
                pid,
                PolicyKind::Rules,
                "raced",
                &json!({"id": "raced", "body": body}),
                "test",
                expected,
            )
            .await
        }
    };
    assert_eq!(write("First.", Some(0)).await.unwrap(), Some(1));

    let mut tasks = Vec::new();
    for body in ["A.", "B.", "C.", "D.", "E.", "F."] {
        tasks.push(tokio::spawn(write(body, Some(1))));
    }
    let mut won = 0;
    for task in tasks {
        match task.await.unwrap() {
            Ok(version) => {
                assert_eq!(version, Some(2));
                won += 1;
            }
            Err(e) => {
                let conflict = e
                    .downcast_ref::<policy::VersionConflict>()
                    .unwrap_or_else(|| panic!("not a conflict: {e:#}"));
                assert_eq!(conflict.expected, 1);
                assert_eq!(conflict.current, 2);
            }
        }
    }
    assert_eq!(won, 1);
    assert_eq!(
        policy::current_version(&pool, PolicyKind::Rules, "raced")
            .await
            .unwrap(),
        2
    );

    // A delete on a stale version is refused and removes nothing.
    let stale = policy::delete_global_policy_item_expecting(
        &pool,
        PolicyKind::Rules,
        "raced",
        "test",
        Some(1),
    )
    .await
    .unwrap_err();
    assert!(stale.downcast_ref::<policy::VersionConflict>().is_some());
    assert_eq!(
        policy::delete_global_policy_item_expecting(
            &pool,
            PolicyKind::Rules,
            "raced",
            "test",
            Some(2),
        )
        .await
        .unwrap(),
        1
    );
    // Without an expected version the old calls behave as before.
    assert_eq!(write("Again.", None).await.unwrap(), Some(4));
}
