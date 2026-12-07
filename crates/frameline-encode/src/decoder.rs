use std::io::{ErrorKind, Read};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::thread::{self, JoinHandle};

use crate::error::EncodeError;
use crate::probe::probe_media;
use crate::types::ProbeResult;

const MAX_STDERR_BYTES: usize = 64 * 1024;

/// Streaming raw RGBA video frame decoder backed by an `ffmpeg` subprocess pipe.
///
/// Decodes source media directly into caller-provided `Vec<u8>` buffers without
/// writing any temporary files, and cleans up its child process cleanly on [`Drop`].
pub struct RawVideoDecoder {
    /// Original probed metadata of the opened input media file.
    pub probe: ProbeResult,
    width: u32,
    height: u32,
    frame_byte_len: usize,
    child: Option<Child>,
    stdout: Option<ChildStdout>,
    stderr_thread: Option<JoinHandle<String>>,
    frames_read: u64,
    eof: bool,
}

impl RawVideoDecoder {
    /// Opens `path` and spawns `ffmpeg` to decode frames as tightly packed RGBA8 pixels.
    ///
    /// Optional `target_width`, `target_height`, and `target_fps` apply `-vf scale=...,fps=...`.
    /// When only one of `target_width` or `target_height` is supplied, the missing dimension
    /// is computed to preserve the probed source aspect ratio.
    pub fn open(
        path: &Path,
        target_width: Option<u32>,
        target_height: Option<u32>,
        target_fps: Option<f64>,
    ) -> Result<Self, EncodeError> {
        Self::open_with_scale_flags(path, target_width, target_height, target_fps, "lanczos")
    }

    /// Opens `path` with explicit libswscale `scale_flags` (e.g. `"fast_bilinear"` for
    /// real-time Studio preview or `"lanczos"` for final high-quality export).
    pub fn open_with_scale_flags(
        path: &Path,
        target_width: Option<u32>,
        target_height: Option<u32>,
        target_fps: Option<f64>,
        scale_flags: &str,
    ) -> Result<Self, EncodeError> {
        let probe = probe_media(path)?;

        let (width, height) = resolve_target_dimensions(&probe, target_width, target_height)?;

        if let Some(fps) = target_fps
            && (!fps.is_finite() || fps <= 0.0)
        {
            return Err(EncodeError::InvalidConfig(format!(
                "decoder target_fps must be finite and positive, got {fps}"
            )));
        }

        let frame_byte_len = usize::try_from(width)
            .ok()
            .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                EncodeError::InvalidConfig(format!(
                    "decoded frame dimensions {width}x{height} overflow RGBA buffer size"
                ))
            })?;

        let safe_flags = if scale_flags
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'+')
            && !scale_flags.is_empty()
        {
            scale_flags
        } else {
            "lanczos"
        };

        let mut filters = Vec::new();
        if width != probe.width || height != probe.height {
            filters.push(format!("scale={width}:{height}:flags={safe_flags}"));
        }
        if let Some(fps) = target_fps {
            filters.push(format!("fps={fps:.6}"));
        }

        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-hide_banner", "-v", "error", "-nostdin", "-threads", "2", "-i"])
            .arg(path);

        if !filters.is_empty() {
            cmd.arg("-vf").arg(filters.join(","));
        }

        cmd.args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|source| EncodeError::SpawnFailed {
            binary: "ffmpeg",
            source,
        })?;

        let stdout = child.stdout.take().ok_or_else(|| {
            EncodeError::InvalidConfig("failed to attach stdout pipe to ffmpeg decoder".to_owned())
        })?;

        let stderr_thread = child.stderr.take().map(spawn_bounded_stderr_reader);

        Ok(Self {
            probe,
            width,
            height,
            frame_byte_len,
            child: Some(child),
            stdout: Some(stdout),
            stderr_thread,
            frames_read: 0,
            eof: false,
        })
    }

    /// Decoded output frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Decoded output frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Exact byte size of each decoded RGBA8 frame (`width * height * 4`).
    pub fn frame_byte_len(&self) -> usize {
        self.frame_byte_len
    }

    /// Number of complete frames read so far.
    pub fn frames_read(&self) -> u64 {
        self.frames_read
    }

    /// Reads the next complete RGBA8 frame (`width * height * 4` bytes) into `buf`.
    ///
    /// Returns `Ok(true)` when a full frame was decoded, or `Ok(false)` cleanly on EOF.
    pub fn read_next_frame(&mut self, buf: &mut Vec<u8>) -> Result<bool, EncodeError> {
        if self.eof {
            return Ok(false);
        }

        let Some(stdout) = self.stdout.as_mut() else {
            self.eof = true;
            return Ok(false);
        };

        buf.resize(self.frame_byte_len, 0);

        let mut filled = 0usize;
        while filled < self.frame_byte_len {
            match stdout.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => {
                    self.cleanup_child(true);
                    return Err(EncodeError::Io(err));
                }
            }
        }

        if filled == self.frame_byte_len {
            self.frames_read += 1;
            return Ok(true);
        }

        // Reached EOF on stdout: close stdout, reap child, and inspect exit status.
        self.eof = true;
        self.stdout = None;
        let (status, stderr) = self.reap_and_collect_stderr(false);

        if filled == 0 {
            if let Some(exit) = status
                && !exit.success()
            {
                return Err(EncodeError::FfmpegFailed {
                    status: exit.code(),
                    stderr,
                });
            }
            buf.clear();
            return Ok(false);
        }

        // Partial trailing frame indicates either ffmpeg failure or truncated stream.
        if let Some(exit) = status
            && !exit.success()
        {
            return Err(EncodeError::FfmpegFailed {
                status: exit.code(),
                stderr,
            });
        }

        Err(EncodeError::FrameSizeMismatch {
            expected: self.frame_byte_len,
            actual: filled,
        })
    }

    fn reap_and_collect_stderr(
        &mut self,
        force_kill: bool,
    ) -> (Option<std::process::ExitStatus>, String) {
        let status = if let Some(mut child) = self.child.take() {
            if force_kill && child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            child.wait().ok()
        } else {
            None
        };

        let stderr = self
            .stderr_thread
            .take()
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default();

        (status, stderr)
    }

    fn cleanup_child(&mut self, force_kill: bool) {
        self.stdout = None;
        let _ = self.reap_and_collect_stderr(force_kill);
    }
}

impl Drop for RawVideoDecoder {
    fn drop(&mut self) {
        // Drop stdout first so ffmpeg receives SIGPIPE if still producing frames,
        // then terminate & reap to guarantee zero zombie processes.
        self.cleanup_child(true);
    }
}

fn resolve_target_dimensions(
    probe: &ProbeResult,
    target_width: Option<u32>,
    target_height: Option<u32>,
) -> Result<(u32, u32), EncodeError> {
    let dims = match (target_width, target_height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => {
            let scaled_h = (f64::from(w) * f64::from(probe.height) / f64::from(probe.width))
                .round()
                .max(1.0) as u32;
            (w, scaled_h)
        }
        (None, Some(h)) => {
            let scaled_w = (f64::from(h) * f64::from(probe.width) / f64::from(probe.height))
                .round()
                .max(1.0) as u32;
            (scaled_w, h)
        }
        (None, None) => (probe.width, probe.height),
    };

    if dims.0 == 0 || dims.1 == 0 {
        return Err(EncodeError::InvalidConfig(format!(
            "decoder target dimensions must be positive, got {}x{}",
            dims.0, dims.1
        )));
    }

    Ok(dims)
}

pub(crate) fn spawn_bounded_stderr_reader<R: Read + Send + 'static>(
    mut reader: R,
) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut collected = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if collected.len() < MAX_STDERR_BYTES {
                        let remaining = MAX_STDERR_BYTES - collected.len();
                        let take = n.min(remaining);
                        collected.extend_from_slice(&chunk[..take]);
                    }
                    // Continue draining to EOF even after cap so child never blocks on pipe write.
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        String::from_utf8_lossy(&collected).trim().to_owned()
    })
}
