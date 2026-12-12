//! Gemini CLI: `~/.gemini/tmp/<project hash>/chats/session-*.json` (phase 2).

use std::path::PathBuf;

use super::{ChatTurn, SessionRef, SourceHome};

pub fn root(home: &SourceHome) -> PathBuf {
    home.home.join(".gemini").join("tmp")
}

pub fn scan(_home: &SourceHome, _since_ms: Option<i64>) -> Vec<SessionRef> {
    Vec::new()
}

pub fn read(_session: &SessionRef) -> Result<Vec<ChatTurn>, String> {
    Ok(Vec::new())
}
