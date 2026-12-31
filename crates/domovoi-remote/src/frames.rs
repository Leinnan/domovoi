//! RPC frames on an iroh stream.
//!
//! A connection made with [`crate::RPC_ALPN`] carries the RPC socket itself,
//! not HTTP: each bi-stream the client opens is one socket, and what crosses
//! it are frames, each its length (four bytes, big-endian) and then that
//! many bytes. What the bytes mean is the caller's business.

use crate::Error;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The longest frame read: one that claims more ends the stream.
pub const MAX_FRAME: usize = 256 * 1024 * 1024;
/// Frames up to this size coalesce the 4-byte length prefix and body into one write.
const COALESCE_WRITE_MAX: usize = 64 * 1024;
/// How long graceful stream close waits for the peer's acknowledgement.
const FINISH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// The reading half of an RPC stream.
pub struct FrameReader {
    recv: RecvStream,
    /// Held so the connection lives as long as either half does.
    _conn: Connection,
}

/// The writing half of an RPC stream.
pub struct FrameWriter {
    send: SendStream,
    _conn: Connection,
}

pub(crate) fn halves(
    conn: &Connection,
    send: SendStream,
    recv: RecvStream,
) -> (FrameReader, FrameWriter) {
    (
        FrameReader {
            recv,
            _conn: conn.clone(),
        },
        FrameWriter {
            send,
            _conn: conn.clone(),
        },
    )
}

impl FrameReader {
    /// The next frame, or `None` once the peer has ended the stream.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, Error> {
        let mut length = [0u8; 4];
        let mut read = 0;
        while read < length.len() {
            match AsyncReadExt::read(&mut self.recv, &mut length[read..]).await {
                Ok(0) if read == 0 => return Ok(None),
                Ok(0) => return Err(Error("reading a frame: the stream ended inside it".into())),
                Ok(n) => read += n,
                Err(e) => return Err(Error::msg("reading a frame", e)),
            }
        }
        let length = u32::from_be_bytes(length) as usize;
        if length > MAX_FRAME {
            return Err(Error(format!(
                "reading a frame: {length} bytes is more than a frame holds"
            )));
        }
        let mut frame = vec![0u8; length];
        AsyncReadExt::read_exact(&mut self.recv, &mut frame)
            .await
            .map_err(|e| Error::msg("reading a frame", e))?;
        Ok(Some(frame))
    }
}

impl FrameWriter {
    pub async fn send(&mut self, frame: &[u8]) -> Result<(), Error> {
        let length = u32::try_from(frame.len())
            .ok()
            .filter(|_| frame.len() <= MAX_FRAME)
            .ok_or_else(|| {
                Error(format!(
                    "writing a frame: {} bytes is more than a frame holds",
                    frame.len()
                ))
            })?;
        if frame.len() <= COALESCE_WRITE_MAX {
            let mut buf = Vec::with_capacity(4 + frame.len());
            buf.extend_from_slice(&length.to_be_bytes());
            buf.extend_from_slice(frame);
            return AsyncWriteExt::write_all(&mut self.send, &buf)
                .await
                .map_err(|e| Error::msg("writing a frame", e));
        }
        AsyncWriteExt::write_all(&mut self.send, &length.to_be_bytes())
            .await
            .map_err(|e| Error::msg("writing a frame", e))?;
        AsyncWriteExt::write_all(&mut self.send, frame)
            .await
            .map_err(|e| Error::msg("writing a frame", e))
    }

    /// Ends the stream once the peer has everything that was sent (or has
    /// gone or `FINISH_TIMEOUT` elapses): a dead peer never stalls teardown.
    pub async fn finish(mut self) {
        if self.send.finish().is_ok() {
            let _ = tokio::time::timeout(FINISH_TIMEOUT, self.send.stopped()).await;
        }
    }

    /// Resets the send side immediately without waiting for the peer.
    pub fn reset(mut self) {
        let _ = self.send.reset(0u32.into());
    }
}
