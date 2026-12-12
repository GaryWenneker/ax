//! Cursor IDE: `<app data>/Cursor/User/globalStorage/state.vscdb` (phase 2).

use std::path::PathBuf;

use super::{ChatTurn, SessionRef, SourceHome};

pub fn db_path(home: &SourceHome) -> PathBuf {
    home.app_data
        .join("Cursor")
        .join("User")
        .join("globalStorage")
        .join("state.vscdb")
}

pub async fn scan(_home: &SourceHome, _since_ms: Option<i64>) -> Result<Vec<SessionRef>, String> {
    Ok(Vec::new())
}

pub async fn read(_session: &SessionRef) -> Result<Vec<ChatTurn>, String> {
    Ok(Vec::new())
}
