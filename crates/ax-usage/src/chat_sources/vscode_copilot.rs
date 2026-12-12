//! VS Code Copilot Chat: `<app data>/Code/User/workspaceStorage/*/chatSessions/*.jsonl`
//! and `globalStorage/emptyWindowChatSessions/*.jsonl` (phase 2).

use std::path::PathBuf;

use super::{ChatTurn, SessionRef, SourceHome};

pub fn roots(home: &SourceHome) -> Vec<PathBuf> {
    let user = home.app_data.join("Code").join("User");
    vec![
        user.join("workspaceStorage"),
        user.join("globalStorage").join("emptyWindowChatSessions"),
    ]
}

pub fn scan(_home: &SourceHome, _since_ms: Option<i64>) -> Vec<SessionRef> {
    Vec::new()
}

pub fn read(_session: &SessionRef) -> Result<Vec<ChatTurn>, String> {
    Ok(Vec::new())
}
