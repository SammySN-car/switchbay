//! Raw output ring with absolute sequence numbers (`04 §10`, `03 §8` `fromSeq` reattach).

use std::collections::VecDeque;

/// Default `terminal.raw_ring_bytes` (4 MiB).
pub const DEFAULT_RAW_RING_BYTES: usize = 4 * 1024 * 1024;
/// Smallest allowed ring (1 MiB).
pub const MIN_RAW_RING_BYTES: usize = 1024 * 1024;
/// Largest allowed ring (64 MiB).
pub const MAX_RAW_RING_BYTES: usize = 64 * 1024 * 1024;

/// Byte ring keeping the newest `capacity` output bytes. Byte `n` of the stream (0-based) has
/// sequence number `n`; [`RawRing::end_seq`] is the total number of bytes ever pushed.
#[derive(Debug, Clone)]
pub struct RawRing {
    buf: VecDeque<u8>,
    capacity: usize,
    start_seq: u64,
}

/// `fromSeq` lies before the oldest retained byte: the caller needs a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Evicted {
    /// Oldest sequence number still in the ring.
    pub oldest: u64,
}

impl RawRing {
    /// Creates a ring of `capacity` bytes, clamped to 1–64 MiB.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self::with_exact_capacity(capacity.clamp(MIN_RAW_RING_BYTES, MAX_RAW_RING_BYTES))
    }

    /// Creates a ring of exactly `capacity` bytes (≥ 1), for tests and tools.
    #[must_use]
    pub fn with_exact_capacity(capacity: usize) -> Self {
        Self {
            buf: VecDeque::new(),
            capacity: capacity.max(1),
            start_seq: 0,
        }
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Sequence number of the oldest retained byte.
    #[must_use]
    pub fn start_seq(&self) -> u64 {
        self.start_seq
    }

    /// Sequence number one past the newest byte (total bytes pushed).
    #[must_use]
    pub fn end_seq(&self) -> u64 {
        self.start_seq + self.buf.len() as u64
    }

    /// Appends `bytes`; returns the sequence number of the first appended byte.
    pub fn push(&mut self, bytes: &[u8]) -> u64 {
        let first = self.end_seq();
        let keep = if bytes.len() > self.capacity {
            &bytes[bytes.len() - self.capacity..]
        } else {
            bytes
        };
        let skipped = (bytes.len() - keep.len()) as u64;
        let overflow = (self.buf.len() + keep.len()).saturating_sub(self.capacity);
        if skipped > 0 {
            self.start_seq += self.buf.len() as u64 + skipped;
            self.buf.clear();
        } else if overflow > 0 {
            self.buf.drain(..overflow);
            self.start_seq += overflow as u64;
        }
        self.buf.extend(keep);
        first
    }

    /// Bytes from `from_seq` to the end.
    ///
    /// # Errors
    /// [`Evicted`] when `from_seq` is older than the oldest retained byte.
    pub fn read_from(&self, from_seq: u64) -> Result<Vec<u8>, Evicted> {
        self.read_chunk(from_seq, usize::MAX)
    }

    /// Copies at most `limit` retained bytes starting at the requested absolute offset.
    ///
    /// # Errors
    /// [`Evicted`] when the requested offset precedes the retained range.
    pub fn read_chunk(&self, from_seq: u64, limit: usize) -> Result<Vec<u8>, Evicted> {
        if from_seq < self.start_seq {
            return Err(Evicted {
                oldest: self.start_seq,
            });
        }
        let end = self.end_seq();
        let from = from_seq.min(end);
        let offset = usize::try_from(from - self.start_seq).unwrap_or(usize::MAX);
        let len = limit.min(self.buf.len() - offset);
        let (first, second) = self.buf.as_slices();
        let from_first = len.min(first.len().saturating_sub(offset));
        let mut bytes = Vec::with_capacity(len);
        if from_first > 0 {
            bytes.extend_from_slice(&first[offset..offset + from_first]);
        }
        let second_offset = offset.saturating_sub(first.len());
        bytes.extend_from_slice(&second[second_offset..second_offset + len - from_first]);
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_newest_bytes_with_absolute_sequence_numbers() {
        let mut r = RawRing::with_exact_capacity(8);
        assert_eq!(r.push(b"abcd"), 0);
        assert_eq!(r.push(b"efgh"), 4);
        assert_eq!(r.read_from(2).expect("in ring"), b"cdefgh");
        assert_eq!(r.push(b"ij"), 8);
        assert_eq!(r.start_seq(), 2);
        assert_eq!(r.end_seq(), 10);
        assert_eq!(r.read_chunk(6, 3).expect("wraparound"), b"ghi");
        assert_eq!(r.read_chunk(9, 20).expect("last byte"), b"j");
        assert_eq!(r.read_chunk(3, 0).expect("empty"), b"");
        assert_eq!(r.read_from(1), Err(Evicted { oldest: 2 }));
        assert_eq!(r.read_from(10).expect("end"), b"");
        assert_eq!(r.read_from(99).expect("past end"), b"");
        assert_eq!(r.push(b"0123456789ABC"), 10);
        assert_eq!(r.start_seq(), 15);
        assert_eq!(r.read_from(15).expect("tail"), b"56789ABC");
        assert_eq!(RawRing::new(0).capacity(), MIN_RAW_RING_BYTES);
        assert_eq!(RawRing::new(usize::MAX).capacity(), MAX_RAW_RING_BYTES);
    }
}
