//! Parser for the SC-C07 native `claude agents --json` fallback.

use sb_state::ClaimInput;
use serde_json::Value;

use super::registry;

#[must_use]
pub fn parse(stdout: &[u8]) -> Option<Vec<Value>> {
    serde_json::from_slice(stdout).ok()
}

#[must_use]
pub fn find(entries: &[Value], pid: u32, session_id: &str) -> Option<ListingEntry> {
    entries
        .iter()
        .filter(|entry| registry::matches_identity(entry, pid, session_id, false))
        .find_map(|entry| match registry::status(entry) {
            registry::Record::Valid(claim) => Some(ListingEntry { claim }),
            _ => None,
        })
}

pub struct ListingEntry {
    pub claim: Option<ClaimInput>,
}
