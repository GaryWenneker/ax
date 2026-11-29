//! The capabilities. Each one has a deterministic part that always runs and
//! an optional model part that goes through the engine. A capability never
//! changes anything: it returns a plan, findings or proposals.

pub mod agents;
pub mod code;
pub mod context;
pub mod memory;
pub mod predictive;
pub mod replay;
pub mod specs;

/// Words that say nothing about a topic.
const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "into", "onto", "are", "was", "were",
    "has", "have", "had", "not", "you", "your", "all", "any", "but", "can", "its", "after",
    "before", "when", "then", "than", "why", "how", "what", "which", "does", "did", "will",
    "would", "should", "must", "never", "always", "also", "our", "out",
];

/// Lower-case word tokens of three letters or more, without stop words, for
/// the lexical scoring the deterministic parts share.
pub fn terms(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| word.len() >= 3)
        .map(str::to_lowercase)
        .filter(|word| !STOP_WORDS.contains(&word.as_str()))
        .collect()
}

/// About four characters per token. Used only to compare sizes; billing
/// counts come from the provider.
pub fn approx_tokens(text: &str) -> u64 {
    (text.len() as u64).div_ceil(4)
}
