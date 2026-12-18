use super::*;
use crate::store::open_pool_at;

async fn setup() -> (tempfile::TempDir, SqlitePool) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let pool = open_pool_at(&dir.path().join("usage.db")).await.unwrap();
    (dir, pool)
}

fn writer() -> Writer {
    Writer {
        session: Some("chat-1".into()),
        turn: Some("turn-1".into()),
        agent: Some("copilot".into()),
    }
}

fn key(text: &str) -> EntityKey {
    EntityKey::parse(text).unwrap()
}

fn pr_snapshot() -> Value {
    json!({
        "status": "active",
        "isDraft": true,
        "title": "Add the footer",
        "isOwn": true,
        "sourceBranch": "feature/footer",
        "targetBranch": "main",
        "lastSourceCommit": "a1b2c3d4e5",
        "reviewers": [{"name": "Ann", "vote": 0}],
        "threads": {"active": 0, "resolved": 0, "human": 0},
        "workItems": ["1145699"],
        "sourceUpdated": "2026-12-15T08:00:00Z"
    })
}

#[test]
fn keys_parse_with_and_without_scope() {
    let k = key("pr:website/120876");
    assert_eq!(
        (k.kind, k.scope.as_str(), k.id.as_str()),
        (EntityKind::Pr, "website", "120876")
    );
    assert_eq!(k.text(), "pr:website/120876");
    let k = key("wi:Platform Team/1145699");
    assert_eq!(k.scope, "Platform Team");
    assert_eq!(key("pr:120876").scope, "");
    assert!(EntityKey::parse("issue:1").is_err());
    assert!(EntityKey::parse("pr:repo/").is_err());
    assert!(EntityKey::parse("pr:repo/1;drop").is_err());
}

#[tokio::test]
async fn a_put_that_changes_nothing_stores_no_event() {
    let (dir, pool) = setup().await;
    let k = key("pr:website/120876");
    let first = put(&pool, dir.path(), &k, &pr_snapshot(), None, &writer())
        .await
        .unwrap();
    assert!(first.created);
    assert_eq!(
        first.events.len(),
        1,
        "the first snapshot is one `tracked` event"
    );
    let again = put(&pool, dir.path(), &k, &pr_snapshot(), None, &writer())
        .await
        .unwrap();
    assert!(!again.created);
    assert!(again.events.is_empty(), "{:?}", again.events);
    let (_, events) = history(&pool, dir.path(), &k, &[], None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(events.len(), 1);
}

#[tokio::test]
async fn changed_fields_store_one_typed_event_each() {
    let (dir, pool) = setup().await;
    let k = key("pr:website/120876");
    put(&pool, dir.path(), &k, &pr_snapshot(), None, &writer())
        .await
        .unwrap();
    let next = json!({
        "isDraft": false,
        "reviewers": [{"name": "Ann", "vote": 10}, {"name": "Bob", "vote": 0}],
        "threads": {"active": 1, "resolved": 0, "human": 1},
        "lastSourceCommit": "ffffeeee0001"
    });
    let done = put(&pool, dir.path(), &k, &next, None, &writer())
        .await
        .unwrap();
    let kinds: Vec<&str> = done
        .events
        .iter()
        .filter_map(|e| e["type"].as_str())
        .collect();
    for want in [
        "published",
        "vote_changed",
        "reviewer_added",
        "comment_added",
        "pushed",
    ] {
        assert!(kinds.contains(&want), "{kinds:?}");
    }
    // Fields the put did not name are kept.
    let e = get(&pool, dir.path(), &k).await.unwrap().unwrap();
    assert_eq!(e.fields["title"], "Add the footer");
    assert_eq!(e.fields["isDraft"], false);
    // Each event names the chat and turn that wrote it.
    let (_, events) = history(&pool, dir.path(), &k, &["published".into()], None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event["session"], "chat-1");
    assert_eq!(events[0].event["turn"], "turn-1");
}

#[tokio::test]
async fn work_item_state_change_is_an_event() {
    let (dir, pool) = setup().await;
    let k = key("wi:Platform/1145699");
    let snap = json!({"state": "Committed", "title": "Footer", "assignee": "Ann", "parent": "1145000", "iteration": "Sprint 12", "changedDate": "2026-12-15T08:00:00Z"});
    put(&pool, dir.path(), &k, &snap, None, &writer())
        .await
        .unwrap();
    let done = put(
        &pool,
        dir.path(),
        &k,
        &json!({"state": "Done"}),
        None,
        &writer(),
    )
    .await
    .unwrap();
    assert_eq!(done.events[0]["type"], "state_changed");
    assert_eq!(done.events[0]["from"], "Committed");
    assert_eq!(done.events[0]["to"], "Done");
}

#[tokio::test]
async fn own_actions_answer_whether_a_request_was_sent() {
    let (dir, pool) = setup().await;
    let full = key("pr:website/120876");
    put(&pool, dir.path(), &full, &pr_snapshot(), None, &writer())
        .await
        .unwrap();
    // The short key finds the one tracked PR with that id.
    let short = key("pr:120876");
    record_action(
        &pool,
        dir.path(),
        &short,
        "review_request_sent",
        &json!({"channel": "teams", "postId": "1734250000000", "at": "2026-12-15T09:00:00Z"}),
        &writer(),
    )
    .await
    .unwrap();
    let (_, sent) = history(
        &pool,
        dir.path(),
        &short,
        &["review_request_sent".into()],
        None,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].event["channel"], "teams");
    assert_eq!(sent[0].event["postId"], "1734250000000");
    // Unknown types and fields are refused, and so is a secret.
    assert!(record_action(
        &pool,
        dir.path(),
        &short,
        "merged_it",
        &json!({}),
        &writer()
    )
    .await
    .is_err());
    assert!(record_action(
        &pool,
        dir.path(),
        &short,
        "note",
        &json!({"body": "x"}),
        &writer()
    )
    .await
    .is_err());
    assert!(record_action(
        &pool,
        dir.path(),
        &short,
        "note",
        &json!({"note": "password=hunter2hunter2"}),
        &writer()
    )
    .await
    .is_err());
}

#[tokio::test]
async fn comment_text_and_unknown_fields_are_refused() {
    let (dir, pool) = setup().await;
    let k = key("pr:website/1");
    let err = put(
        &pool,
        dir.path(),
        &k,
        &json!({"comments": ["looks good"]}),
        None,
        &writer(),
    )
    .await
    .unwrap_err();
    assert!(err.contains("Never comment text"), "{err}");
    assert!(
        put(
            &pool,
            dir.path(),
            &key("pr:1"),
            &json!({"status": "active"}),
            None,
            &writer()
        )
        .await
        .is_err(),
        "a put needs the full key"
    );
}

#[tokio::test]
async fn reads_return_the_age_and_staleness() {
    let (dir, pool) = setup().await;
    let k = key("pr:website/7");
    put(
        &pool,
        dir.path(),
        &k,
        &pr_snapshot(),
        Some("2026-12-15T08:00:00Z"),
        &writer(),
    )
    .await
    .unwrap();
    let got = track_call_in(
        &pool,
        dir.path(),
        &json!({"action": "get", "key": "pr:7", "maxAgeMin": 30}),
        Writer::default(),
    )
    .await
    .unwrap();
    assert_eq!(got["found"], true);
    assert_eq!(got["stale"], true);
    assert_eq!(got["entity"]["fetchedUtc"], "2026-12-15T08:00:00Z");
    assert!(got["entity"]["ageSeconds"].as_i64().unwrap() > 0);
    assert_eq!(got["entity"]["sourceUpdated"], "2026-12-15T08:00:00Z");
}

#[tokio::test]
async fn a_read_is_fast_on_a_local_store() {
    let (dir, pool) = setup().await;
    for i in 0..200 {
        let k = key(&format!("pr:website/{i}"));
        put(&pool, dir.path(), &k, &pr_snapshot(), None, &writer())
            .await
            .unwrap();
    }
    let started = std::time::Instant::now();
    let e = get(&pool, dir.path(), &key("pr:150")).await.unwrap();
    let (_, events) = history(&pool, dir.path(), &key("pr:150"), &[], None)
        .await
        .unwrap()
        .unwrap();
    let elapsed = started.elapsed();
    assert!(e.is_some() && !events.is_empty());
    assert!(elapsed.as_millis() < 50, "get + history took {elapsed:?}");
}

#[tokio::test]
async fn waiting_for_review_lists_open_own_prs_without_approval() {
    let (dir, pool) = setup().await;
    let waiting = key("pr:website/1");
    let approved = key("pr:website/2");
    let draft = key("pr:website/3");
    let mut snap = pr_snapshot();
    snap["isDraft"] = json!(false);
    snap["createdUtc"] = json!("2026-12-01T09:00:00Z");
    put(&pool, dir.path(), &waiting, &snap, None, &writer())
        .await
        .unwrap();
    let mut ok = snap.clone();
    ok["reviewers"] = json!([{"name": "Ann", "vote": 10}]);
    put(&pool, dir.path(), &approved, &ok, None, &writer())
        .await
        .unwrap();
    put(&pool, dir.path(), &draft, &pr_snapshot(), None, &writer())
        .await
        .unwrap();
    let q = ListQuery {
        kind: Some(EntityKind::Pr),
        own: Some(true),
        waiting_office_hours: Some(4.0),
        ..ListQuery::default()
    };
    let rows = list(&pool, dir.path(), &q).await.unwrap();
    let keys: Vec<&str> = rows.iter().map(|r| r.entity.key.as_str()).collect();
    assert_eq!(keys, vec!["pr:website/1"]);
    assert!(rows[0].waiting_office_hours.unwrap() >= 4.0);
}

#[test]
fn office_hours_count_weekdays_nine_to_five() {
    use chrono::{Local, TimeZone};
    let at = |y, m, d, h| {
        Local
            .with_ymd_and_hms(y, m, d, h, 0, 0)
            .unwrap()
            .timestamp_millis()
    };
    // Friday 16:00 to Monday 10:00: one hour on Friday, one on Monday.
    assert_eq!(
        office_hours_between(at(2026, 12, 18, 16), at(2026, 12, 21, 10)),
        2.0
    );
    // Inside one day.
    assert_eq!(
        office_hours_between(at(2026, 12, 16, 8), at(2026, 12, 16, 12)),
        3.0
    );
    assert_eq!(
        office_hours_between(at(2026, 12, 16, 12), at(2026, 12, 16, 8)),
        0.0
    );
}

#[tokio::test]
async fn tracker_events_show_between_dates_and_not_in_chat_search() {
    let (dir, pool) = setup().await;
    let k = key("pr:website/9");
    put(&pool, dir.path(), &k, &pr_snapshot(), None, &writer())
        .await
        .unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    let events = events_between(&pool, dir.path(), now - 60_000, now + 60_000, 50)
        .await
        .unwrap();
    assert_eq!(events.len(), 1);
    assert!(event_line(&events[0]).contains("pr:website/9"));
    // Chat search joins the chat scope only: entity conversations never show there.
    let search = crate::durable::ConversationSearch {
        query: "footer".into(),
        limit: 10,
        ..Default::default()
    };
    let hits = crate::durable::search_conversations_in(&pool, None, &search)
        .await
        .unwrap();
    assert!(hits.is_empty(), "{hits:?}");
}

#[tokio::test]
async fn the_preflight_pointer_names_tracked_entities_with_their_age() {
    let (dir, pool) = setup().await;
    put(
        &pool,
        dir.path(),
        &key("pr:website/120876"),
        &pr_snapshot(),
        None,
        &writer(),
    )
    .await
    .unwrap();
    let line = pointer_for_prompt(&pool, dir.path(), "Is PR 120876 ready to merge?")
        .await
        .unwrap();
    assert!(line.contains("pr:website/120876 cached"), "{line}");
    assert!(!line.contains('\n'));
    assert!(pointer_for_prompt(&pool, dir.path(), "Fix the footer")
        .await
        .is_none());
    assert!(pointer_for_prompt(&pool, dir.path(), "see #999999")
        .await
        .is_none());
}

#[tokio::test]
async fn a_write_touches_the_live_feed_stamp() {
    let (dir, pool) = setup().await;
    put(
        &pool,
        dir.path(),
        &key("wi:P/1"),
        &json!({"state": "New"}),
        None,
        &writer(),
    )
    .await
    .unwrap();
    assert!(dir.path().join(".ax").join(STAMP_FILE).is_file());
}
