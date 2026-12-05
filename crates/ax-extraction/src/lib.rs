//! Tree-sitter extraction engine for ax.

pub mod contracts;
pub mod extraction_version;
pub mod function_ref;
pub mod generated_detection;
pub mod grammars;
pub mod index_rules;
pub mod languages;
pub mod markdown;
pub mod orchestrator;
pub mod parse_pool;
pub mod test_mapper;
pub mod ts_grammars;

pub use extraction_version::EXTRACTION_VERSION;
pub use function_ref::{CaptureMode, FnRefCandidate};
pub use grammars::{extension_map, is_language_supported, language_for_extension};
pub use index_rules::{retain_indexed_paths, IndexPathFilter};
pub use orchestrator::{
    builtin_skip_dirs, ignore_report, indexed_dot_dirs, reindex_damaged_files,
    ExtractionOrchestrator, IgnoreFileReport, IgnoreReport, IndexOptions,
};
pub use parse_pool::ParsePool;
pub use ts_grammars::{has_ts_grammar, ts_language_for};

use ax_types::{ExtractionResult, Language};
use tree_sitter::Tree;

/// Language-specific AST extractor.
pub trait LanguageExtractor: Send + Sync {
    fn language(&self) -> Language;
    fn extensions(&self) -> &[&str];
    fn extract(&self, source: &[u8], tree: &Tree, path: &str) -> ExtractionResult;
}
