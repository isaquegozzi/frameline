use std::path::PathBuf;

use thiserror::Error;

use crate::types::VideoCodec;

/// Errors returned by the `frameline-encode` encoding, decoding, and probing pipeline.
#[derive(Debug, Error)]
pub enum EncodeError {
    /// Operation was cancelled via the shared cancellation token.
    #[error("encode operation cancelled")]
    Cancelled,

    /// Invalid configuration parameters supplied by the caller.
    #[error("invalid encode configuration: {0}")]
    InvalidConfig(String),

    /// Caller passed an RGBA frame buffer whose byte length does not match `width * height * 4`.
    #[error("frame buffer size mismatch: expected {expected} bytes, got {actual} bytes")]
    FrameSizeMismatch { expected: usize, actual: usize },

    /// Failed to spawn an external media binary (`ffmpeg` or `ffprobe`).
    #[error("failed to spawn `{binary}`: {source}")]
    SpawnFailed {
        binary: &'static str,
        #[source]
        source: std::io::Error,
    },

    /// `ffmpeg` exited with a non-zero status code.
    #[error("ffmpeg failed (exit status {status:?}): {stderr}")]
    FfmpegFailed { status: Option<i32>, stderr: String },

    /// `ffprobe` exited with a non-zero status code.
    #[error("ffprobe failed (exit status {status:?}): {stderr}")]
    FfprobeFailed { status: Option<i32>, stderr: String },

    /// Failed to parse `ffprobe` JSON metadata.
    #[error("failed to parse ffprobe output: {0}")]
    ProbeParseError(String),

    /// Input media file does not contain any video stream.
    #[error("no video stream found in `{}`", .0.display())]
    NoVideoStream(PathBuf),

    /// No working hardware or software encoder was found for the requested codec.
    #[error("no available encoder found for codec {0:?}")]
    NoEncoderAvailable(VideoCodec),

    /// Attempted to write a frame after the encoder input pipe had already closed.
    #[error("encoder input pipe is already closed")]
    EncoderClosed,

    /// Underlying filesystem or pipe I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
