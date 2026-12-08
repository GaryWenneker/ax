//! Fallback under injected failures (P15.E). Owned by round R06, which
//! injects failing and hanging provider doubles and an open breaker
//! through `ax_memory::provider::ProviderExecutor`, as `ax-mcp`'s
//! `parity_matrix.rs` does, and counts how often recall falls back.
//! R01 fixes the fault names.

use serde::{Deserialize, Serialize};

/// A fault injected into a provider call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InjectedFault {
    Error,
    Hang,
    OpenBreaker,
}

/// How recall behaved under one fault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackOutcome {
    pub fault: InjectedFault,
    pub calls: u64,
    /// Calls answered by the fallback path.
    pub fell_back: u64,
    /// Calls that returned an error to the caller.
    pub errors: u64,
}
