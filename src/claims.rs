//! The part of `scripts/data/claims.py` the gate uses: `upright_ok`.

use crate::pyv::{PyResult, truthy};
use serde_json::Value;

/// check 10: a claim may print upright only with measured:true and a source + sha.
pub fn upright_ok(claim: &Value) -> PyResult<bool> {
    let g = |k: &str| crate::pyops::get(claim, k).map(truthy);
    Ok(g("measured")? && g("source")? && g("sha")?)
}
