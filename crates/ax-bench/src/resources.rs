//! Resource measurements (P15.F). Owned by round R07: RSS through
//! `ax_neural::rss::process_rss_bytes`, CPU seconds, binary size and store
//! sizes. External spend is always 0: nothing here calls a paid service
//! (SPEC §1.8).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One resource snapshot. A field that could not be read is `None`, and
/// the report lists it as not measured.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResourceSample {
    pub rss_bytes: Option<u64>,
    pub cpu_seconds: Option<f64>,
    pub binary_bytes: Option<u64>,
    /// Store name -> bytes on disk.
    pub store_bytes: BTreeMap<String, u64>,
    /// Always 0.0 in this baseline.
    pub external_spend_usd: f64,
}
