//! `ax_sign_ins` on the remote server: the browser sign-ins of the built-in
//! authorization server for the project of the connection, and the decision
//! on each.
//!
//! A person who connects a client with the built-in sign-in waits on a page
//! that shows a request id. Somebody with the admin grant on this project
//! approves or denies that request here. A headless Ax has no other place for
//! this decision. The built-in server issues context and write access only, so
//! an approval never hands out the admin grant.

use serde_json::{json, Value};

use super::oauth::OAuthStore;

const DECISIONS: [&str; 4] = ["approve", "deny", "revoke", "remove"];

pub fn definition() -> Value {
    json!({
        "name": "ax_sign_ins",
        "description": "Remote MCP only, with the built-in sign-in. Lists the browser sign-ins for this project: the client, the access it asks for, its state and when it expires, and signInUrl, the address a client signs in at. action=approve or deny decides a waiting sign-in (match its id with the id on the page of the person who asks). action=revoke ends an approved one; action=remove deletes a revoked, denied or expired one.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["list", "approve", "deny", "revoke", "remove"], "description": "Default list."},
                "id": {"type": "string", "description": "The request id, for every action except list."}
            },
            "additionalProperties": false
        }
    })
}

/// Whether these arguments decide on a sign-in.
pub fn writes(args: &Value) -> bool {
    args.get("action")
        .and_then(Value::as_str)
        .is_some_and(|action| DECISIONS.contains(&action))
}

/// A request id as the built-in server makes them: short, and nothing that
/// could be mistaken for a pattern or a path.
fn valid_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Runs `ax_sign_ins` for `project` against the store of this server.
pub async fn tool(store: &OAuthStore, project: &str, args: &Value) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    // The server adds a chat id to every tool; it means nothing here.
    if arguments
        .keys()
        .any(|key| !matches!(key.as_str(), "session" | "action" | "id"))
    {
        return Err("ax_sign_ins takes action and id only".into());
    }
    let action = match arguments.get("action") {
        None => "list",
        Some(Value::String(action)) if action == "list" || DECISIONS.contains(&action.as_str()) => {
            action.as_str()
        }
        Some(_) => return Err("action must be list, approve, deny, revoke or remove".into()),
    };
    let mut changed = None;
    if action == "list" {
        if arguments.contains_key("id") {
            return Err("id is only for approve, deny, revoke and remove".into());
        }
    } else {
        let id = arguments
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| valid_id(id))
            .ok_or("id is required")?;
        if action == "revoke" && !known(store, project, id).await? {
            // The store's revoke changes no row for an unknown id and says so
            // with the words for a decision that came too late.
            return Err("No sign-in with that id in this project".into());
        }
        store.decide(project, id, action).await?;
        changed = Some(id.to_owned());
    }
    let requests = store.requests(project).await?;
    let pending = requests
        .iter()
        .filter(|request| request["status"] == "pending" && request["revoked"] == json!(false))
        .count();
    let text = match (&changed, action) {
        (Some(_), "approve") => "Sign-in approved".to_string(),
        (Some(_), "deny") => "Sign-in denied".to_string(),
        (Some(_), "revoke") => "Sign-in revoked".to_string(),
        (Some(_), _) => "Sign-in removed".to_string(),
        (None, _) if requests.is_empty() => "No sign-ins for this project".to_string(),
        (None, _) => format!("{} sign-ins, {pending} waiting", requests.len()),
    };
    let mut answer = json!({
        "text": text,
        "count": requests.len(),
        "pending": pending,
        "requests": requests,
        // Where a client starts a browser sign-in for this project. A client
        // that connects to another address of this server never gets here.
        "signInUrl": format!("{}/projects/{project}/mcp", store.origin),
    });
    if let Some(id) = changed {
        answer["changed"] = json!(id);
        answer["decision"] = json!(action);
    }
    Ok(answer)
}

async fn known(store: &OAuthStore, project: &str, id: &str) -> Result<bool, String> {
    Ok(store
        .requests(project)
        .await?
        .iter()
        .any(|request| request["id"] == id))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store() -> OAuthStore {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let store = OAuthStore::with_pool(pool, "https://ax.example")
            .await
            .unwrap();
        sqlx::query("INSERT INTO remote_oauth_clients VALUES ('https://ax.example','c1','Laptop IDE','[]',0,0)")
            .execute(&store.pool)
            .await
            .unwrap();
        store
    }

    /// A waiting sign-in for `project` that expires `ttl` seconds from now.
    async fn request(store: &OAuthStore, id: &str, project: &str, ttl: i64) {
        let expires = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
            + ttl;
        sqlx::query("INSERT INTO remote_oauth_requests(origin,id,nonce_hash,client_id,redirect,state,challenge,scope,project,resource,expires) VALUES ('https://ax.example',?,?,'c1','http://127.0.0.1:8765/callback','state-secret','challenge-secret','ax:context',?,'https://ax.example',?)")
            .bind(id)
            .bind(format!("nonce-{id}"))
            .bind(project)
            .bind(expires)
            .execute(&store.pool)
            .await
            .unwrap();
    }

    fn status(answer: &Value, id: &str) -> String {
        answer["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|request| request["id"] == id)
            .map(|request| request["status"].as_str().unwrap().to_owned())
            .unwrap_or_else(|| "absent".into())
    }

    #[tokio::test]
    async fn a_project_sees_its_own_sign_ins_and_nothing_secret() {
        let store = store().await;
        assert_eq!(
            tool(&store, "alpha", &json!({})).await.unwrap()["text"],
            "No sign-ins for this project"
        );
        request(&store, "req-a", "alpha", 600).await;
        request(&store, "req-b", "beta", 600).await;
        let out = tool(&store, "alpha", &json!({"session":"axs_1"}))
            .await
            .unwrap();
        assert_eq!(out["count"], json!(1));
        assert_eq!(out["pending"], json!(1));
        assert_eq!(out["text"], "1 sign-ins, 1 waiting");
        assert_eq!(out["requests"][0]["id"], "req-a");
        assert_eq!(out["requests"][0]["clientName"], "Laptop IDE");
        assert_eq!(out["requests"][0]["scope"], "ax:context");
        assert_eq!(out["signInUrl"], "https://ax.example/projects/alpha/mcp");
        let whole = out.to_string();
        for hidden in ["req-b", "nonce-", "state-secret", "challenge-secret"] {
            assert!(!whole.contains(hidden), "{hidden} in {whole}");
        }
    }

    #[tokio::test]
    async fn a_waiting_sign_in_is_approved_or_denied_once_and_only_in_its_project() {
        let store = store().await;
        request(&store, "req-a", "alpha", 600).await;
        request(&store, "req-d", "alpha", 600).await;
        // Another project cannot decide it.
        for action in ["approve", "deny", "revoke", "remove"] {
            assert!(
                tool(&store, "beta", &json!({"action":action,"id":"req-a"}))
                    .await
                    .is_err(),
                "{action}"
            );
        }
        assert_eq!(
            status(&tool(&store, "alpha", &json!({})).await.unwrap(), "req-a"),
            "pending"
        );

        let out = tool(&store, "alpha", &json!({"action":"approve","id":"req-a"}))
            .await
            .unwrap();
        assert_eq!(out["text"], "Sign-in approved");
        assert_eq!(out["changed"], "req-a");
        assert_eq!(out["decision"], "approve");
        assert_eq!(status(&out, "req-a"), "approved");
        assert_eq!(out["pending"], json!(1), "the other one still waits");
        // A decision is final: it cannot be made again or turned around.
        for action in ["approve", "deny"] {
            assert_eq!(
                tool(&store, "alpha", &json!({"action":action,"id":"req-a"}))
                    .await
                    .unwrap_err(),
                "Authorization request is expired or no longer pending"
            );
        }
        let out = tool(&store, "alpha", &json!({"action":"deny","id":"req-d"}))
            .await
            .unwrap();
        assert_eq!(status(&out, "req-d"), "denied");
        assert_eq!(out["pending"], json!(0));
    }

    #[tokio::test]
    async fn an_expired_sign_in_cannot_be_approved() {
        let store = store().await;
        request(&store, "req-old", "alpha", -5).await;
        assert!(
            tool(&store, "alpha", &json!({"action":"approve","id":"req-old"}))
                .await
                .is_err()
        );
        let out = tool(&store, "alpha", &json!({})).await.unwrap();
        assert_eq!(status(&out, "req-old"), "expired");
        assert_eq!(out["pending"], json!(0));
    }

    #[tokio::test]
    async fn an_approved_sign_in_is_revoked_and_then_removed() {
        let store = store().await;
        request(&store, "req-a", "alpha", 600).await;
        tool(&store, "alpha", &json!({"action":"approve","id":"req-a"}))
            .await
            .unwrap();
        // Only what is no longer in use can be removed.
        assert!(
            tool(&store, "alpha", &json!({"action":"remove","id":"req-a"}))
                .await
                .is_err()
        );
        let out = tool(&store, "alpha", &json!({"action":"revoke","id":"req-a"}))
            .await
            .unwrap();
        assert_eq!(out["text"], "Sign-in revoked");
        assert_eq!(out["requests"][0]["revoked"], json!(true));
        let out = tool(&store, "alpha", &json!({"action":"remove","id":"req-a"}))
            .await
            .unwrap();
        assert_eq!(out["text"], "Sign-in removed");
        assert_eq!(status(&out, "req-a"), "absent");
        assert_eq!(
            tool(&store, "alpha", &json!({"action":"revoke","id":"req-a"}))
                .await
                .unwrap_err(),
            "No sign-in with that id in this project"
        );
    }

    #[tokio::test]
    async fn arguments_it_does_not_know_are_refused_and_change_nothing() {
        let store = store().await;
        request(&store, "req-a", "alpha", 600).await;
        for args in [
            json!({"action":"grant","id":"req-a"}),
            json!({"action":7}),
            json!({"action":"approve"}),
            json!({"action":"approve","id":""}),
            json!({"action":"approve","id":7}),
            json!({"action":"approve","id":"req-a' OR 1=1"}),
            json!({"action":"approve","id":"x".repeat(129)}),
            json!({"action":"list","id":"req-a"}),
            json!({"id":"req-a"}),
            json!({"action":"approve","id":"req-a","project":"beta"}),
            json!({"action":"approve","id":"req-a","scope":"ax:admin"}),
            json!([]),
        ] {
            assert!(tool(&store, "alpha", &args).await.is_err(), "{args}");
        }
        assert_eq!(
            status(&tool(&store, "alpha", &json!({})).await.unwrap(), "req-a"),
            "pending"
        );
        assert!(!writes(&json!({})) && !writes(&json!({"action":"list"})));
        for action in DECISIONS {
            assert!(writes(&json!({"action":action})), "{action}");
        }
    }
}
