//! Built-in agent chat runner (LLM streaming).

use ax_reasoning::{resolve_offload, ExploreOffloadMeta};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatEvent {
    Token { text: String },
    ToolStart { name: String },
    ToolEnd { name: String, output: String },
    System { text: String },
    Done { session_id: String },
    Error { message: String },
}

pub struct ChatRunner {
    pub session_id: String,
    pub agent_mode: String,
    pub profile_id: Option<String>,
}

impl ChatRunner {
    pub fn new(session_id: impl Into<String>, agent_mode: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            agent_mode: agent_mode.into(),
            profile_id: None,
        }
    }

    pub fn with_profile(mut self, profile_id: impl Into<String>) -> Self {
        self.profile_id = Some(profile_id.into());
        self
    }

    /// Stream a single-turn reply using ax-reasoning offload config.
    pub async fn stream_reply(&self, prompt: &str, context: &str) -> Result<String, String> {
        let cfg = resolve_offload();
        if !cfg.enabled {
            return Ok(format!(
                "Built-in agent is ready but no LLM endpoint is configured.\n\n\
                 Your prompt: {prompt}\n\n\
                 Configure an endpoint with:\n\
                 `ax offload set-endpoint https://api.openai.com/v1 --key-env OPENAI_API_KEY`\n\n\
                 Or use an external agent (Cursor / Claude Code) in Settings → AI Agents."
            ));
        }

        let meta = ExploreOffloadMeta {
            source: "agent-terminal",
            project: None,
        };

        let answer = ax_reasoning::synthesize_offload(prompt, context, Some(&meta))
            .await
            .ok_or_else(|| match ax_reasoning::last_offload_error() {
                Some(err) => format!("LLM request failed: {err}"),
                None => String::from(
                    "LLM request failed — check your API key and endpoint in ~/.ax/config.json",
                ),
            })?;

        Ok(answer)
    }
}

pub fn chunk_text(text: &str, chunk_size: usize) -> Vec<String> {
    // A zero size would never move forward.
    let chunk_size = chunk_size.max(1);
    if text.len() <= chunk_size {
        return vec![text.to_string()];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < text.len() {
        // Never split a multibyte char: cut at the last boundary within the
        // size, or, when the size is smaller than the char, after the char.
        let mut end = ax_utils::floor_char_boundary(text, start + chunk_size);
        if end <= start {
            end = ax_utils::ceil_char_boundary(text, start + 1);
        }
        chunks.push(text[start..end].to_string());
        start = end;
    }
    chunks
}

#[cfg(test)]
mod chunk_tests {
    use super::chunk_text;

    #[test]
    fn chunks_smaller_than_a_character_never_split_it() {
        let chunks = chunk_text("héllo", 1);
        assert_eq!(chunks.concat(), "héllo");
        assert!(chunks.contains(&"é".to_string()), "{chunks:?}");
    }

    #[test]
    fn a_zero_chunk_size_still_ends() {
        let chunks = chunk_text("abc", 0);
        assert_eq!(chunks.concat(), "abc");
    }
}
