//! Leakage counting (P15.F, gate G3). Owned by round R07: for every arm
//! and case, any delivered record listed as forbidden (another project's,
//! restricted, revoked or purged) counts as one leak. A suite that counts
//! zero is not proof that no leak exists (SPEC §7).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::arms::ArmId;

/// Leaks of one arm over a case set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakageCount {
    pub arm: ArmId,
    pub cases: u64,
    pub leaks: u64,
    /// Case id -> leaked record ids, for the cases that leaked.
    pub leaked: BTreeMap<String, Vec<String>>,
}
