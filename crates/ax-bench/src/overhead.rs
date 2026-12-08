//! Disabled-feature overhead (P15.E, plan decision 5). Owned by round R06:
//! interleaved A/B runs within one process, same binary and seed, at 100k
//! rows and on the fixture. The P01 figures are indicative only (OD-38
//! answer 1). R01 fixes the toggles and the sample shape.

use serde::{Deserialize, Serialize};

/// What an A/B run switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbToggle {
    /// Learned memory off vs on with no model.
    LearnedMemory,
    /// Provider routing off vs on.
    Routing,
}

/// Which side of an A/B pair a sample is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbSide {
    Off,
    On,
}

/// One timed call of an interleaved A/B run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbSample {
    pub toggle: AbToggle,
    pub side: AbSide,
    /// Position in the interleaved order (A, B, A, B, ...).
    pub sequence: u64,
    pub repetition: u32,
    pub latency_ms: f64,
}
