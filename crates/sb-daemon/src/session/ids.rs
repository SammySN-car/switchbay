//! Prefixed ULID entity IDs (`00 §3`): `ses_…`, `run_…`, 26 Crockford base32 characters.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Encodes a 128-bit ULID value as 26 Crockford base32 characters.
#[must_use]
pub fn encode_ulid(value: u128) -> String {
    (0..26)
        .map(|i| {
            let shift = 125 - 5 * i;
            let idx = usize::try_from((value >> shift) & 0x1f).unwrap_or(0);
            char::from(CROCKFORD[idx])
        })
        .collect()
}

fn random_80() -> u128 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    if let Ok(bytes) = sb_ipc::security::random_token_bytes::<10>() {
        return bytes
            .iter()
            .fold(0_u128, |acc, b| (acc << 8) | u128::from(*b));
    }
    // The system RNG failed: fall back to a process-unique counter.
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    (u128::from(std::process::id()) << 64) | u128::from(n)
}

/// A new ULID: 48-bit epoch milliseconds followed by 80 random bits.
#[must_use]
pub fn new_ulid() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
        & ((1_u128 << 48) - 1);
    encode_ulid((ms << 80) | (random_80() & ((1_u128 << 80) - 1)))
}

/// `ses_<ulid>`.
#[must_use]
pub fn new_session_id() -> String {
    format!("ses_{}", new_ulid())
}

/// `run_<ulid>`.
#[must_use]
pub fn new_run_id() -> String {
    format!("run_{}", new_ulid())
}

/// Generates an RFC 9562 version-four conversation identifier.
pub(super) fn new_vendor_uuid() -> Result<String, sb_ipc::security::SecurityError> {
    let mut bytes = sb_ipc::security::random_token_bytes::<16>()?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = format!("{:032x}", u128::from_be_bytes(bytes));
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

#[cfg(test)]
mod tests {
    use super::{encode_ulid, new_run_id, new_session_id};

    #[test]
    fn ids_are_prefixed_26_char_crockford() {
        for id in [new_session_id(), new_run_id()] {
            let (prefix, body) = id.split_at(4);
            assert!(prefix == "ses_" || prefix == "run_", "{id}");
            assert_eq!(body.len(), 26, "{id}");
            assert!(
                body.bytes()
                    .all(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&b)),
                "{id}"
            );
        }
        assert_ne!(new_session_id(), new_session_id());
    }

    #[test]
    fn encoding_matches_the_ulid_layout() {
        assert_eq!(encode_ulid(0), "00000000000000000000000000");
        assert_eq!(encode_ulid(u128::MAX), "7ZZZZZZZZZZZZZZZZZZZZZZZZZ");
        // The first 10 characters carry the 48-bit timestamp.
        assert_eq!(&encode_ulid(1_u128 << 80)[..10], "0000000001");
    }
}
