//! Import agent chats written before (or outside) the ax hooks. The work is done
//! by [`crate::chat_sources`], one importer per vendor; this module keeps the
//! Claude Code names other code uses.

use std::path::PathBuf;

pub use crate::chat_sources::claude::{parse_claude_transcript, ImportedSession, ImportedTurn};
pub use crate::chat_sources::PlaceOf;

/// `~/.claude/projects`, where Claude Code keeps its session transcripts.
pub fn claude_transcripts_dir() -> Option<PathBuf> {
    crate::chat_sources::SourceHome::detect().map(|home| home.claude_projects)
}
