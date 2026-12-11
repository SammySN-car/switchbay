//! Binary IPC frame codec and per-stream terminal flow control (`03 §2`, `03 §8.2`).

use bytes::{Buf, BufMut, Bytes, BytesMut};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Maximum single frame length (`length` field = `type` byte + `payload`): 1 MiB.
pub const MAX_FRAME_LEN: usize = 1_048_576;

/// Maximum terminal input frame payload bytes (`03 §2`: 64 KiB).
pub const MAX_TERM_INPUT_LEN: usize = 65_536;

/// Flow-control unacked byte window (`03 §8.2`: 2 MiB).
pub const FLOW_WINDOW_BYTES: u64 = 2 * 1024 * 1024;

/// Normative frame type tags (`03 §2`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameType {
    /// UTF-8 JSON-RPC 2.0 request, response, or notification (`0x01`).
    Json = 0x01,
    /// Daemon -> UI terminal output bytes (`0x10`).
    TermOutput = 0x10,
    /// UI -> daemon terminal input bytes (`0x11`).
    TermInput = 0x11,
    /// UI -> daemon consumed byte sequence acknowledgment (`0x12`).
    TermAck = 0x12,
    /// Daemon -> UI full VT snapshot resync (`0x13`).
    TermSnapshot = 0x13,
}

impl TryFrom<u8> for FrameType {
    type Error = FrameError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x01 => Ok(Self::Json),
            0x10 => Ok(Self::TermOutput),
            0x11 => Ok(Self::TermInput),
            0x12 => Ok(Self::TermAck),
            0x13 => Ok(Self::TermSnapshot),
            other => Err(FrameError::InvalidFrameType(other)),
        }
    }
}

/// Decoded Switchbay IPC wire frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// JSON-RPC message bytes.
    Json(Bytes),
    /// Terminal live output chunk.
    TermOutput {
        /// Connection-scoped stream identifier.
        stream_id: u32,
        /// Byte offset of first payload byte.
        seq: u64,
        /// Raw terminal output bytes.
        bytes: Bytes,
    },
    /// Terminal user input chunk (<= 64 KiB).
    TermInput {
        /// Connection-scoped stream identifier.
        stream_id: u32,
        /// Raw terminal input bytes.
        bytes: Bytes,
    },
    /// Consumed byte offset ack.
    TermAck {
        /// Connection-scoped stream identifier.
        stream_id: u32,
        /// All bytes `< acked_seq` have been consumed.
        acked_seq: u64,
    },
    /// VT state snapshot resync.
    TermSnapshot {
        /// Connection-scoped stream identifier.
        stream_id: u32,
        /// Stream byte offset represented by this snapshot.
        seq: u64,
        /// Normalized VT replay stream bytes.
        bytes: Bytes,
    },
}

/// Frame encode/decode failures.
#[derive(Debug, Error)]
pub enum FrameError {
    /// Length header was `0` (missing type byte).
    #[error("empty frame (length 0)")]
    EmptyFrame,
    /// Length header exceeded [`MAX_FRAME_LEN`] (`1_048_576`).
    #[error("oversized frame: {0} bytes exceeds {MAX_FRAME_LEN}")]
    OversizedFrame(usize),
    /// Unknown frame type byte.
    #[error("invalid frame type: {0:#x}")]
    InvalidFrameType(u8),
    /// Frame payload shorter than required fixed header fields.
    #[error("truncated frame payload")]
    TruncatedPayload,
    /// `TERM_INPUT` payload exceeded [`MAX_TERM_INPUT_LEN`].
    #[error("TERM_INPUT too large: {0} bytes exceeds {MAX_TERM_INPUT_LEN}")]
    TermInputTooLarge(usize),
    /// Unexpected EOF mid-frame.
    #[error("unexpected EOF reading frame")]
    UnexpectedEof,
    /// Underlying async I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Encodes `frame` into `dst` atomically as `[u32 LE len][u8 type][payload]`.
///
/// # Errors
/// Returns [`FrameError::OversizedFrame`] or [`FrameError::TermInputTooLarge`] on limit violation.
pub fn encode_frame(frame: &Frame, dst: &mut BytesMut) -> Result<(), FrameError> {
    let body_len = match frame {
        Frame::Json(b) => 1 + b.len(),
        Frame::TermOutput { bytes, .. } | Frame::TermSnapshot { bytes, .. } => {
            1 + 4 + 8 + bytes.len()
        }
        Frame::TermInput { bytes, .. } => {
            if bytes.len() > MAX_TERM_INPUT_LEN {
                return Err(FrameError::TermInputTooLarge(bytes.len()));
            }
            1 + 4 + bytes.len()
        }
        Frame::TermAck { .. } => 1 + 4 + 8,
    };
    if body_len > MAX_FRAME_LEN {
        return Err(FrameError::OversizedFrame(body_len));
    }
    let len_u32 = u32::try_from(body_len).map_err(|_| FrameError::OversizedFrame(body_len))?;

    dst.reserve(4 + body_len);
    dst.put_u32_le(len_u32);
    match frame {
        Frame::Json(b) => {
            dst.put_u8(FrameType::Json as u8);
            dst.extend_from_slice(b);
        }
        Frame::TermOutput {
            stream_id,
            seq,
            bytes,
        } => {
            dst.put_u8(FrameType::TermOutput as u8);
            dst.put_u32_le(*stream_id);
            dst.put_u64_le(*seq);
            dst.extend_from_slice(bytes);
        }
        Frame::TermInput { stream_id, bytes } => {
            dst.put_u8(FrameType::TermInput as u8);
            dst.put_u32_le(*stream_id);
            dst.extend_from_slice(bytes);
        }
        Frame::TermAck {
            stream_id,
            acked_seq,
        } => {
            dst.put_u8(FrameType::TermAck as u8);
            dst.put_u32_le(*stream_id);
            dst.put_u64_le(*acked_seq);
        }
        Frame::TermSnapshot {
            stream_id,
            seq,
            bytes,
        } => {
            dst.put_u8(FrameType::TermSnapshot as u8);
            dst.put_u32_le(*stream_id);
            dst.put_u64_le(*seq);
            dst.extend_from_slice(bytes);
        }
    }
    Ok(())
}

/// Attempts to decode one complete frame from `src`, leaving partial trailing bytes untouched.
///
/// # Errors
/// Returns [`FrameError`] on invalid length headers, unknown type, or malformed payloads.
pub fn decode_frame(src: &mut BytesMut) -> Result<Option<Frame>, FrameError> {
    if src.len() < 4 {
        return Ok(None);
    }
    let mut len_bytes = [0_u8; 4];
    len_bytes.copy_from_slice(&src[..4]);
    let body_len = usize::try_from(u32::from_le_bytes(len_bytes))
        .map_err(|_| FrameError::OversizedFrame(usize::MAX))?;
    if body_len == 0 {
        return Err(FrameError::EmptyFrame);
    }
    if body_len > MAX_FRAME_LEN {
        return Err(FrameError::OversizedFrame(body_len));
    }
    if src.len() < 4 + body_len {
        return Ok(None);
    }

    src.advance(4);
    let mut frame_bytes = src.split_to(body_len).freeze();
    let kind = FrameType::try_from(frame_bytes[0])?;
    frame_bytes.advance(1);

    match kind {
        FrameType::Json => Ok(Some(Frame::Json(frame_bytes))),
        FrameType::TermOutput => {
            if frame_bytes.len() < 12 {
                return Err(FrameError::TruncatedPayload);
            }
            let stream_id = frame_bytes.get_u32_le();
            let seq = frame_bytes.get_u64_le();
            Ok(Some(Frame::TermOutput {
                stream_id,
                seq,
                bytes: frame_bytes,
            }))
        }
        FrameType::TermInput => {
            if frame_bytes.len() < 4 {
                return Err(FrameError::TruncatedPayload);
            }
            let stream_id = frame_bytes.get_u32_le();
            if frame_bytes.len() > MAX_TERM_INPUT_LEN {
                return Err(FrameError::TermInputTooLarge(frame_bytes.len()));
            }
            Ok(Some(Frame::TermInput {
                stream_id,
                bytes: frame_bytes,
            }))
        }
        FrameType::TermAck => {
            if frame_bytes.len() != 12 {
                return Err(FrameError::TruncatedPayload);
            }
            let stream_id = frame_bytes.get_u32_le();
            let acked_seq = frame_bytes.get_u64_le();
            Ok(Some(Frame::TermAck {
                stream_id,
                acked_seq,
            }))
        }
        FrameType::TermSnapshot => {
            if frame_bytes.len() < 12 {
                return Err(FrameError::TruncatedPayload);
            }
            let stream_id = frame_bytes.get_u32_le();
            let seq = frame_bytes.get_u64_le();
            Ok(Some(Frame::TermSnapshot {
                stream_id,
                seq,
                bytes: frame_bytes,
            }))
        }
    }
}

/// Reads one frame asynchronously from `reader`, returning `Ok(None)` on clean EOF at boundary.
///
/// # Errors
/// Returns [`FrameError`] on EOF mid-frame, oversize length, invalid header, or I/O error.
pub async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut BytesMut,
) -> Result<Option<Frame>, FrameError> {
    loop {
        if let Some(frame) = decode_frame(buf)? {
            return Ok(Some(frame));
        }
        let n = reader.read_buf(buf).await?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err(FrameError::UnexpectedEof);
        }
    }
}

/// Writes one complete frame atomically and flushes `writer`.
///
/// # Errors
/// Returns [`FrameError`] if encoding or writing fails.
pub async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    frame: &Frame,
) -> Result<(), FrameError> {
    let mut buf = BytesMut::new();
    encode_frame(frame, &mut buf)?;
    writer.write_all(&buf).await?;
    writer.flush().await?;
    Ok(())
}

/// Per-stream 2 MiB flow-control tracker with ring-lag snapshot resync (`03 §8.2`).
#[derive(Debug, Clone)]
pub struct TermFlowTracker {
    stream_id: u32,
    sent_seq: u64,
    acked_seq: u64,
    window_bytes: u64,
}

impl TermFlowTracker {
    /// Creates a flow tracker starting at `initial_seq` with the normative 2 MiB window.
    #[must_use]
    pub const fn new(stream_id: u32, initial_seq: u64) -> Self {
        Self {
            stream_id,
            sent_seq: initial_seq,
            acked_seq: initial_seq,
            window_bytes: FLOW_WINDOW_BYTES,
        }
    }

    /// Creates a flow tracker with a custom window (useful in tests).
    #[must_use]
    pub const fn with_window(stream_id: u32, initial_seq: u64, window_bytes: u64) -> Self {
        Self {
            stream_id,
            sent_seq: initial_seq,
            acked_seq: initial_seq,
            window_bytes,
        }
    }

    /// Returns `true` when the stream has credit for more output.
    #[must_use]
    pub const fn can_send(&self) -> bool {
        self.available_credit() > 0
    }

    /// Returns the number of additional bytes permitted before the next acknowledgement.
    #[must_use]
    pub const fn available_credit(&self) -> u64 {
        self.window_bytes
            .saturating_sub(self.sent_seq.saturating_sub(self.acked_seq))
    }

    /// Advances `acked_seq` monotonically when receiving `TERM_ACK`.
    pub fn on_ack(&mut self, acked_seq: u64) {
        if acked_seq > self.acked_seq {
            self.acked_seq = acked_seq.min(self.sent_seq);
        }
    }

    /// Returns a `TERM_OUTPUT` frame if within the 2 MiB flow window, or `None` when paused.
    pub fn try_prepare_output(&mut self, bytes: Bytes) -> Option<Frame> {
        let len = u64::try_from(bytes.len()).ok()?;
        if len == 0 || len > self.available_credit() {
            return None;
        }
        let seq = self.sent_seq;
        self.sent_seq = self.sent_seq.checked_add(len)?;
        Some(Frame::TermOutput {
            stream_id: self.stream_id,
            seq,
            bytes,
        })
    }

    /// Emits a `TERM_SNAPSHOT` when `sent_seq < ring_earliest_seq` (lagging behind ring).
    pub fn prepare_resync_if_behind(
        &mut self,
        ring_earliest_seq: u64,
        ring_latest_seq: u64,
        snapshot_bytes: Bytes,
    ) -> Option<Frame> {
        if self.sent_seq >= ring_earliest_seq {
            return None;
        }
        self.sent_seq = ring_latest_seq;
        self.acked_seq = ring_latest_seq;
        Some(Frame::TermSnapshot {
            stream_id: self.stream_id,
            seq: ring_latest_seq,
            bytes: snapshot_bytes,
        })
    }

    /// Returns current `(sent_seq, acked_seq)`.
    #[must_use]
    pub const fn cursors(&self) -> (u64, u64) {
        (self.sent_seq, self.acked_seq)
    }
}
