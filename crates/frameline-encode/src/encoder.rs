use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use tracing::{debug, info};

use crate::decoder::spawn_bounded_stderr_reader;
use crate::error::EncodeError;
use crate::probe::{SelectedEncoder, select_encoder};
use crate::types::{EncodeConfig, EncodeProgress, EncodeSummary, HardwareEncoderKind, VideoCodec};

/// Zero-temp-file raw-RGBA streaming video encoder backed by `ffmpeg`.
///
/// Streams raw RGBA frames over `stdin` directly into the best available hardware
/// or software encoder (`h264_nvenc`, `hevc_nvenc`, `h264_vaapi`, `h264_qsv`,
/// `h264_videotoolbox`, `h264_amf`, `libx264`, `libx265`, `libvpx-vp9`, or 2-pass GIF),
/// drains `stderr` on a dedicated reader thread so pipe buffers never deadlock, and
/// honors instant cooperative cancellation via an [`AtomicBool`].
pub struct StreamingEncoder {
    config: EncodeConfig,
    encoder_used: String,
    frame_byte_len: usize,
    cancel: Arc<AtomicBool>,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    stderr_thread: Option<JoinHandle<String>>,
    frames_written: u64,
    started_at: Instant,
}

impl StreamingEncoder {
    /// Starts an `ffmpeg` encoding subprocess configured for `config`.
    pub fn start(config: EncodeConfig, cancel: Arc<AtomicBool>) -> Result<Self, EncodeError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(EncodeError::Cancelled);
        }

        config.validate()?;
        let frame_byte_len = config.frame_byte_len()?;

        if let Some(parent) = config.output_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let selected = select_encoder(
            config.codec,
            config.preferred_hw,
            config.width,
            config.height,
        )?;
        let args = build_ffmpeg_args(&config, &selected);

        debug!(
            encoder = selected.ffmpeg_name,
            width = config.width,
            height = config.height,
            fps = config.fps,
            output = %config.output_path.display(),
            "starting streaming ffmpeg encoder"
        );

        let mut child = Command::new("ffmpeg")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| EncodeError::SpawnFailed {
                binary: "ffmpeg",
                source,
            })?;

        let stdin = child.stdin.take().ok_or_else(|| {
            EncodeError::InvalidConfig("failed to attach stdin pipe to ffmpeg encoder".to_owned())
        })?;

        let stderr_thread = child.stderr.take().map(spawn_bounded_stderr_reader);

        Ok(Self {
            config,
            encoder_used: selected.ffmpeg_name.to_owned(),
            frame_byte_len,
            cancel,
            child: Some(child),
            stdin: Some(stdin),
            stderr_thread,
            frames_written: 0,
            started_at: Instant::now(),
        })
    }

    /// Name of the active `ffmpeg` encoder backend (e.g. `"h264_nvenc"`, `"libx264"`, `"gif"`).
    pub fn encoder_used(&self) -> &str {
        &self.encoder_used
    }

    /// Writes a single tightly packed RGBA8 frame (`width * height * 4` bytes) to the encoder.
    pub fn write_frame(&mut self, rgba: &[u8]) -> Result<EncodeProgress, EncodeError> {
        if self.cancel.load(Ordering::Relaxed) {
            self.abort_child();
            return Err(EncodeError::Cancelled);
        }

        if rgba.len() != self.frame_byte_len {
            return Err(EncodeError::FrameSizeMismatch {
                expected: self.frame_byte_len,
                actual: rgba.len(),
            });
        }

        let Some(stdin) = self.stdin.as_mut() else {
            return Err(EncodeError::EncoderClosed);
        };

        if let Err(io_err) = stdin.write_all(rgba) {
            if self.cancel.load(Ordering::Relaxed) {
                self.abort_child();
                return Err(EncodeError::Cancelled);
            }

            // Close stdin and wait for ffmpeg so we surface its actual stderr diagnostics.
            self.stdin = None;
            let (status, stderr) = self.reap_and_collect_stderr(false);
            if let Some(exit) = status
                && !exit.success()
            {
                return Err(EncodeError::FfmpegFailed {
                    status: exit.code(),
                    stderr,
                });
            }
            return Err(EncodeError::Io(io_err));
        }

        self.frames_written += 1;

        let elapsed_sec = self.started_at.elapsed().as_secs_f64();
        let fps = if elapsed_sec > 0.0 {
            (self.frames_written as f64) / elapsed_sec
        } else {
            0.0
        };
        let percent = if self.config.total_frames > 0 {
            (((self.frames_written as f64) / (self.config.total_frames as f64)) * 100.0)
                .clamp(0.0, 100.0) as f32
        } else {
            0.0
        };

        Ok(EncodeProgress {
            frames_written: self.frames_written,
            total_frames: self.config.total_frames,
            percent,
            fps,
            elapsed_sec,
        })
    }

    /// Closes the frame stream, waits for `ffmpeg` to flush and finalize the container,
    /// verifies exit status, and returns the final [`EncodeSummary`].
    pub fn finish(self) -> Result<EncodeSummary, EncodeError> {
        let mut this = self;

        if this.cancel.load(Ordering::Relaxed) {
            this.abort_child();
            return Err(EncodeError::Cancelled);
        }

        // Drop stdin so ffmpeg observes EOF and finalizes the container (moov atom, GIF palette, etc.).
        this.stdin = None;

        let (status, stderr) = this.reap_and_collect_stderr(false);

        if this.cancel.load(Ordering::Relaxed) {
            return Err(EncodeError::Cancelled);
        }

        let Some(exit) = status else {
            return Err(EncodeError::FfmpegFailed {
                status: None,
                stderr: if stderr.is_empty() {
                    "ffmpeg process handle missing during finish".to_owned()
                } else {
                    stderr
                },
            });
        };

        if !exit.success() {
            return Err(EncodeError::FfmpegFailed {
                status: exit.code(),
                stderr,
            });
        }

        let file_size_bytes = std::fs::metadata(&this.config.output_path)?.len();
        let elapsed_sec = this.started_at.elapsed().as_secs_f64();
        let avg_fps = if elapsed_sec > 0.0 {
            (this.frames_written as f64) / elapsed_sec
        } else {
            0.0
        };

        info!(
            encoder = %this.encoder_used,
            frames = this.frames_written,
            elapsed_sec,
            avg_fps,
            file_size_bytes,
            output = %this.config.output_path.display(),
            "encode finished"
        );

        Ok(EncodeSummary {
            output_path: this.config.output_path.clone(),
            encoder_used: this.encoder_used.clone(),
            frames_written: this.frames_written,
            elapsed_sec,
            avg_fps,
            file_size_bytes,
        })
    }

    fn abort_child(&mut self) {
        self.stdin = None;
        let _ = self.reap_and_collect_stderr(true);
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
}

impl Drop for StreamingEncoder {
    fn drop(&mut self) {
        if self.child.is_some() || self.stderr_thread.is_some() {
            self.abort_child();
        }
    }
}

/// Builds the complete `ffmpeg` CLI argument vector for `config` and `selected`.
pub(crate) fn build_ffmpeg_args(config: &EncodeConfig, selected: &SelectedEncoder) -> Vec<OsString> {
    let mut args: Vec<OsString> = Vec::with_capacity(48);
    push_strs(&mut args, &["-hide_banner", "-v", "error", "-y"]);

    if selected.kind == HardwareEncoderKind::Vaapi
        && let Some(ref dev) = selected.vaapi_device
    {
        args.push(OsString::from("-vaapi_device"));
        args.push(dev.as_os_str().to_os_string());
    }

    // Raw RGBA video input on stdin.
    let size_arg = format!("{}x{}", config.width, config.height);
    let fps_arg = format_fps(config.fps);
    push_strs(
        &mut args,
        &[
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &size_arg,
            "-r",
            &fps_arg,
            "-i",
            "pipe:0",
        ],
    );

    // Optional audio inputs (ignored for GIF since GIF carries no audio track).
    let mut audio_tracks: Vec<(usize, f32)> = Vec::new();
    if config.codec != VideoCodec::Gif {
        let mut next_input_idx = 1usize;
        if let Some(ref sys_path) = config.audio_system_path
            && !config.system_muted
        {
            args.push(OsString::from("-i"));
            args.push(sys_path.as_os_str().to_os_string());
            audio_tracks.push((next_input_idx, config.system_gain_db));
            next_input_idx += 1;
        }
        if let Some(ref mic_path) = config.audio_mic_path
            && !config.mic_muted
        {
            args.push(OsString::from("-i"));
            args.push(mic_path.as_os_str().to_os_string());
            audio_tracks.push((next_input_idx, config.mic_gain_db));
        }
    }

    // Filtergraph and stream mapping.
    if config.codec == VideoCodec::Gif {
        push_strs(
            &mut args,
            &[
                "-vf",
                "split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=3",
                "-loop",
                "0",
                "-f",
                "gif",
            ],
        );
    } else if !audio_tracks.is_empty() {
        let mut graph_parts: Vec<String> = Vec::new();
        let video_map = if selected.kind == HardwareEncoderKind::Vaapi {
            graph_parts.push("[0:v]format=nv12,hwupload[vout]".to_owned());
            "[vout]"
        } else {
            "0:v:0"
        };

        if let [(idx, gain_db)] = audio_tracks.as_slice() {
            graph_parts.push(format!("[{idx}:a]volume={gain_db:.2}dB[aout]"));
        } else if let [(i0, g0), (i1, g1)] = audio_tracks.as_slice() {
            graph_parts.push(format!(
                "[{i0}:a]volume={g0:.2}dB[a0];[{i1}:a]volume={g1:.2}dB[a1];[a0][a1]amix=inputs=2:duration=longest:normalize=0[aout]"
            ));
        }

        let filter_complex = graph_parts.join(";");
        push_strs(
            &mut args,
            &["-filter_complex", &filter_complex, "-map", video_map, "-map", "[aout]"],
        );
    } else if selected.kind == HardwareEncoderKind::Vaapi {
        push_strs(&mut args, &["-vf", "format=nv12,hwupload"]);
    }

    // Video codec and quality flags.
    let crf_h26x = config.crf.min(51).to_string();
    let crf_vp9 = config.crf.min(63).to_string();
    let is_mp4_like = is_mp4_like_container(&config.output_path);

    match selected.kind {
        HardwareEncoderKind::Nvenc => {
            push_strs(
                &mut args,
                &[
                    "-c:v",
                    selected.ffmpeg_name,
                    "-preset",
                    "p4",
                    "-rc",
                    "vbr",
                    "-cq",
                    &crf_h26x,
                    "-b:v",
                    "0",
                    "-pix_fmt",
                    "yuv420p",
                ],
            );
        }
        HardwareEncoderKind::Vaapi => {
            push_strs(&mut args, &["-c:v", selected.ffmpeg_name, "-qp", &crf_h26x]);
        }
        HardwareEncoderKind::Qsv => {
            push_strs(
                &mut args,
                &[
                    "-c:v",
                    selected.ffmpeg_name,
                    "-global_quality",
                    &crf_h26x,
                    "-pix_fmt",
                    "nv12",
                ],
            );
        }
        HardwareEncoderKind::VideoToolbox => {
            // VideoToolbox uses 1..=100 where higher means better quality.
            let vt_q = (100u32.saturating_sub((u32::from(config.crf.min(51)) * 100) / 51))
                .clamp(20, 95)
                .to_string();
            push_strs(
                &mut args,
                &[
                    "-c:v",
                    selected.ffmpeg_name,
                    "-q:v",
                    &vt_q,
                    "-pix_fmt",
                    "yuv420p",
                ],
            );
        }
        HardwareEncoderKind::Amf => {
            push_strs(
                &mut args,
                &[
                    "-c:v",
                    selected.ffmpeg_name,
                    "-rc",
                    "cqp",
                    "-qp_i",
                    &crf_h26x,
                    "-qp_p",
                    &crf_h26x,
                    "-pix_fmt",
                    "yuv420p",
                ],
            );
        }
        HardwareEncoderKind::SoftwareLibx264 => {
            push_strs(
                &mut args,
                &[
                    "-c:v",
                    "libx264",
                    "-preset",
                    "medium",
                    "-crf",
                    &crf_h26x,
                    "-pix_fmt",
                    "yuv420p",
                ],
            );
        }
        HardwareEncoderKind::SoftwareLibx265 => {
            push_strs(
                &mut args,
                &[
                    "-c:v",
                    "libx265",
                    "-preset",
                    "medium",
                    "-crf",
                    &crf_h26x,
                    "-pix_fmt",
                    "yuv420p",
                ],
            );
        }
        HardwareEncoderKind::SoftwareLibvpx => {
            push_strs(
                &mut args,
                &[
                    "-c:v",
                    "libvpx-vp9",
                    "-b:v",
                    "0",
                    "-crf",
                    &crf_vp9,
                    "-row-mt",
                    "1",
                    "-pix_fmt",
                    "yuv420p",
                ],
            );
        }
        HardwareEncoderKind::GifTwoPass => {}
    }

    // Tag HEVC in MP4/MOV as `hvc1` for broad browser and QuickTime compatibility.
    if config.codec == VideoCodec::Hevc && is_mp4_like {
        push_strs(&mut args, &["-tag:v", "hvc1"]);
    }

    // Audio encoder flags when audio tracks are active.
    if !audio_tracks.is_empty() && config.codec != VideoCodec::Gif {
        if config.codec == VideoCodec::Vp9 || is_webm_container(&config.output_path) {
            push_strs(&mut args, &["-c:a", "libopus", "-b:a", "128k", "-shortest"]);
        } else {
            push_strs(&mut args, &["-c:a", "aac", "-b:a", "192k", "-shortest"]);
        }
    }

    // Streamable web-ready MP4/MOV header placement.
    if matches!(config.codec, VideoCodec::H264 | VideoCodec::Hevc) && is_mp4_like {
        push_strs(&mut args, &["-movflags", "+faststart"]);
    }

    args.push(config.output_path.as_os_str().to_os_string());
    args
}

fn push_strs(args: &mut Vec<OsString>, items: &[&str]) {
    args.extend(items.iter().map(OsString::from));
}

fn format_fps(fps: f64) -> String {
    if (fps.fract()).abs() < 1e-6 {
        format!("{}", fps.round() as u64)
    } else {
        let formatted = format!("{fps:.6}");
        formatted
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

fn is_mp4_like_container(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("mp4")
                || ext.eq_ignore_ascii_case("mov")
                || ext.eq_ignore_ascii_case("m4v")
        })
}

fn is_webm_container(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("webm"))
}
