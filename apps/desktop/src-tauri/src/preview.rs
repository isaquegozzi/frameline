use std::collections::VecDeque;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use frameline_core::{
    CameraTrackEvaluator, Project, SmoothedCursorSample, TelemetryEvent, TelemetryKind,
    TimelineMapper, sample_cursor_at, smooth_telemetry_track,
};
use frameline_encode::{ProbeResult, RawVideoDecoder, probe_media};
use frameline_render::{FrameRenderInput, GpuAdapterInfo, StudioRenderer, compute_inner_frame_rect};

/// Maximum decoded source longest edge for real-time Studio preview.
/// Export always reads the full native source video separately.
const MAX_PREVIEW_DECODE_SIDE: u32 = 960;
/// Recycled ring buffer depth (~0.53s at 60fps; ~66 MB max at 540x960).
const MAX_RING_FRAMES: usize = 32;
/// Bounded lookahead prefetch depth so sequential 60fps playback never blocks on ffmpeg decode.
const PREFETCH_QUEUE_DEPTH: usize = 8;
/// Forward jump threshold before switching to fast `-ss` keyframe seek.
const MAX_SEQUENTIAL_SKIP_FRAMES: i64 = 24;
const DEFAULT_PREVIEW_MAX_SIDE: u32 = 960;

#[derive(Debug, Clone)]
pub struct ProjectSnapshot {
    pub revision: u64,
    pub video_path: PathBuf,
    pub project: Project,
    pub events: Arc<Vec<TelemetryEvent>>,
}

#[derive(Debug, Clone)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub render_ms: f64,
    pub src_t_ms: u64,
}

struct RingFrame {
    frame_idx: i64,
    rgba: Vec<u8>,
}

enum DecoderBackend {
    Raw(RawVideoDecoder),
    Seeked(SeekedFfmpegDecoder),
}

impl DecoderBackend {
    fn read_next_frame(&mut self, buf: &mut Vec<u8>) -> Result<bool> {
        match self {
            Self::Raw(dec) => dec
                .read_next_frame(buf)
                .map_err(|e| anyhow!("raw video decode failed: {e}")),
            Self::Seeked(dec) => dec.read_next_frame(buf),
        }
    }
}

struct SeekedFfmpegDecoder {
    frame_byte_len: usize,
    child: Option<Child>,
    stdout: Option<ChildStdout>,
    eof: bool,
}

impl SeekedFfmpegDecoder {
    fn open(path: &Path, start_sec: f64, width: u32, height: u32) -> Result<Self> {
        let frame_byte_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| anyhow!("decoded dimensions overflow: {width}x{height}"))?;

        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-hide_banner",
            "-v",
            "error",
            "-nostdin",
            "-threads",
            "2",
            "-ss",
            &format!("{:.6}", start_sec.max(0.0)),
            "-i",
        ])
        .arg(path)
        .args([
            "-vf",
            &format!("scale={width}:{height}:flags=fast_bilinear"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed spawning seeked ffmpeg for {}", path.display()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("failed attaching stdout pipe to seeked ffmpeg"))?;

        Ok(Self {
            frame_byte_len,
            child: Some(child),
            stdout: Some(stdout),
            eof: false,
        })
    }

    fn read_next_frame(&mut self, buf: &mut Vec<u8>) -> Result<bool> {
        if self.eof {
            return Ok(false);
        }
        let Some(stdout) = self.stdout.as_mut() else {
            self.eof = true;
            return Ok(false);
        };
        buf.resize(self.frame_byte_len, 0);
        let mut filled = 0_usize;
        while filled < self.frame_byte_len {
            match stdout.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => {
                    self.cleanup();
                    return Err(anyhow!("seeked ffmpeg read error: {err}"));
                }
            }
        }
        if filled == self.frame_byte_len {
            return Ok(true);
        }
        self.eof = true;
        self.cleanup();
        Ok(false)
    }

    fn cleanup(&mut self) {
        self.stdout = None;
        if let Some(mut child) = self.child.take() {
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
    }
}

impl Drop for SeekedFfmpegDecoder {
    fn drop(&mut self) {
        self.cleanup();
    }
}

/// Asynchronous bounded lookahead decoder worker.
/// Decodes upcoming source frames in parallel with GPU rendering & HTTP transfer so
/// sequential 60fps playback pulls pre-decoded RGBA frames in ~0.0 ms.
struct PrefetchDecoder {
    frame_rx: Option<Receiver<Result<Option<Vec<u8>>>>>,
    recycle_tx: Option<SyncSender<Vec<u8>>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl PrefetchDecoder {
    fn spawn(mut backend: DecoderBackend, frame_byte_len: usize) -> Result<Self> {
        let (frame_tx, frame_rx) =
            mpsc::sync_channel::<Result<Option<Vec<u8>>>>(PREFETCH_QUEUE_DEPTH);
        let (recycle_tx, recycle_rx) = mpsc::sync_channel::<Vec<u8>>(MAX_RING_FRAMES);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);

        let worker = thread::Builder::new()
            .name("frameline-preview-decode".to_owned())
            .spawn(move || {
                while !stop_worker.load(Ordering::Acquire) {
                    let mut buf = recycle_rx
                        .try_recv()
                        .unwrap_or_else(|_| Vec::with_capacity(frame_byte_len));
                    match backend.read_next_frame(&mut buf) {
                        Ok(true) => {
                            if frame_tx.send(Ok(Some(buf))).is_err() {
                                break;
                            }
                        }
                        Ok(false) => {
                            let _ = frame_tx.send(Ok(None));
                            break;
                        }
                        Err(err) => {
                            let _ = frame_tx.send(Err(err));
                            break;
                        }
                    }
                }
                // Dropping `backend` here cleanly kills & reaps the ffmpeg subprocess.
                drop(backend);
            })
            .context("failed spawning preview prefetch decoder thread")?;

        Ok(Self {
            frame_rx: Some(frame_rx),
            recycle_tx: Some(recycle_tx),
            stop,
            worker: Some(worker),
        })
    }

    fn next_frame(&mut self) -> Result<Option<Vec<u8>>> {
        let Some(rx) = self.frame_rx.as_ref() else {
            return Ok(None);
        };
        match rx.recv() {
            Ok(res) => res,
            Err(_) => Ok(None),
        }
    }

    fn recycle(&self, buf: Vec<u8>) {
        if let Some(tx) = self.recycle_tx.as_ref() {
            let _ = match tx.try_send(buf) {
                Ok(()) => Ok(()),
                Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => Err(()),
            };
        }
    }
}

impl Drop for PrefetchDecoder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Drop receivers/senders first so any blocked `frame_tx.send()` immediately unblocks.
        self.frame_rx = None;
        self.recycle_tx = None;
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

/// Bounded streaming source decoder with asynchronous lookahead prefetch and a recycled ring buffer.
/// Keeps RSS low on long 1080p/4K recordings while delivering ~0ms sequential decode waits and
/// fast `-ss` keyframe recovery on timeline jumps.
struct PreviewSourceCache {
    video_path: PathBuf,
    probe: ProbeResult,
    decode_w: u32,
    decode_h: u32,
    frame_byte_len: usize,
    src_fps: f64,
    decoder: Option<PrefetchDecoder>,
    decoder_eof: bool,
    current_idx: i64,
    ring: VecDeque<RingFrame>,
}

impl PreviewSourceCache {
    fn open(video_path: PathBuf) -> Result<Self> {
        let probe = probe_media(&video_path)
            .with_context(|| format!("failed probing source media {}", video_path.display()))?;
        let src_fps = probe.fps().max(1.0);
        let (decode_w, decode_h) = compute_decode_dims(probe.width, probe.height);

        let raw = RawVideoDecoder::open_with_scale_flags(
            &video_path,
            Some(decode_w),
            Some(decode_h),
            None,
            "fast_bilinear",
        )
        .with_context(|| format!("failed opening RawVideoDecoder {}", video_path.display()))?;
        let actual_w = raw.width();
        let actual_h = raw.height();
        let frame_byte_len = (actual_w as usize) * (actual_h as usize) * 4;
        let prefetch = PrefetchDecoder::spawn(DecoderBackend::Raw(raw), frame_byte_len)?;

        Ok(Self {
            video_path,
            probe,
            decode_w: actual_w,
            decode_h: actual_h,
            frame_byte_len,
            src_fps,
            decoder: Some(prefetch),
            decoder_eof: false,
            current_idx: -1,
            ring: VecDeque::with_capacity(MAX_RING_FRAMES),
        })
    }

    fn clear_ring(&mut self) {
        self.ring.clear();
    }

    fn reopen_for(&mut self, target_idx: i64) -> Result<()> {
        self.decoder = None;
        self.decoder_eof = false;
        self.clear_ring();

        if target_idx <= MAX_SEQUENTIAL_SKIP_FRAMES {
            let raw = RawVideoDecoder::open_with_scale_flags(
                &self.video_path,
                Some(self.decode_w),
                Some(self.decode_h),
                None,
                "fast_bilinear",
            )
            .with_context(|| format!("failed reopening decoder {}", self.video_path.display()))?;
            let prefetch =
                PrefetchDecoder::spawn(DecoderBackend::Raw(raw), self.frame_byte_len)?;
            self.decoder = Some(prefetch);
            self.current_idx = -1;
        } else {
            let start_sec = (target_idx as f64) / self.src_fps;
            let seeked = SeekedFfmpegDecoder::open(
                &self.video_path,
                start_sec,
                self.decode_w,
                self.decode_h,
            )?;
            let prefetch =
                PrefetchDecoder::spawn(DecoderBackend::Seeked(seeked), self.frame_byte_len)?;
            self.decoder = Some(prefetch);
            self.current_idx = target_idx - 1;
        }
        Ok(())
    }

    fn ensure_frame_in_ring(&mut self, target_idx: i64) -> Result<usize> {
        if let Some(pos) = self.ring.iter().position(|f| f.frame_idx == target_idx) {
            return Ok(pos);
        }

        if self.decoder_eof && target_idx >= self.current_idx && !self.ring.is_empty() {
            return Ok(self.ring.len() - 1);
        }

        let needs_reopen = self.decoder.is_none()
            || target_idx < self.current_idx
            || (target_idx - self.current_idx) > MAX_SEQUENTIAL_SKIP_FRAMES;
        if needs_reopen {
            self.reopen_for(target_idx)?;
        }

        while !self.decoder_eof && self.current_idx < target_idx {
            let next_opt = match self.decoder.as_mut() {
                Some(dec) => dec.next_frame()?,
                None => None,
            };
            if let Some(buf) = next_opt {
                self.current_idx += 1;
                if self.ring.len() >= MAX_RING_FRAMES
                    && let Some(evicted) = self.ring.pop_front()
                    && let Some(dec) = self.decoder.as_ref()
                {
                    dec.recycle(evicted.rgba);
                }
                self.ring.push_back(RingFrame {
                    frame_idx: self.current_idx,
                    rgba: buf,
                });
            } else {
                self.decoder_eof = true;
                break;
            }
        }

        if let Some(pos) = self.ring.iter().position(|f| f.frame_idx == target_idx) {
            return Ok(pos);
        }
        if !self.ring.is_empty() {
            return Ok(self.ring.len() - 1);
        }

        // If a fast seek landed past EOF, reopen at 0 and return the first available frame.
        if self.current_idx >= 0 {
            self.reopen_for(0)?;
            let first = match self.decoder.as_mut() {
                Some(dec) => dec.next_frame()?,
                None => None,
            };
            if let Some(buf) = first {
                self.current_idx = 0;
                self.ring.push_back(RingFrame {
                    frame_idx: 0,
                    rgba: buf,
                });
                return Ok(0);
            }
        }

        Err(anyhow!(
            "source video {} yielded zero decodable frames (probed {}x{})",
            self.video_path.display(),
            self.probe.width,
            self.probe.height
        ))
    }

    fn frame_at(&mut self, requested_idx: i64) -> Result<(i64, &[u8])> {
        let target_idx = requested_idx.max(0);
        let idx = self.ensure_frame_in_ring(target_idx)?;
        self.ring
            .get(idx)
            .map(|entry| (entry.frame_idx, entry.rgba.as_slice()))
            .ok_or_else(|| anyhow!("ring buffer index {idx} out of bounds"))
    }
}

/// Unified headless `wgpu` preview engine executing the exact same WGSL shader as final export.
/// The underlying [`StudioRenderer`] is lazily initialized on the first rendered frame so
/// application cold-start does not block on Vulkan/GPU driver initialization.
pub struct PreviewEngine {
    renderer: Option<StudioRenderer>,
    source_cache: Option<PreviewSourceCache>,
    cached_video_path: Option<PathBuf>,
    cached_revision: u64,
    cached_out_dims: (u32, u32),
    last_uploaded_source: Option<(PathBuf, i64, u32, u32)>,
    timeline_mapper: Option<TimelineMapper>,
    smoothed_cursor: Vec<SmoothedCursorSample>,
    camera_eval: Option<CameraTrackEvaluator>,
}

impl Default for PreviewEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewEngine {
    pub fn new() -> Self {
        Self {
            renderer: None,
            source_cache: None,
            cached_video_path: None,
            cached_revision: u64::MAX,
            cached_out_dims: (0, 0),
            last_uploaded_source: None,
            timeline_mapper: None,
            smoothed_cursor: Vec::new(),
            camera_eval: None,
        }
    }

    pub fn adapter_info(&self) -> Option<GpuAdapterInfo> {
        self.renderer.as_ref().map(StudioRenderer::adapter_info)
    }

    /// Drops decoded source buffers and invalidates evaluator caches when switching bundles.
    pub fn reset_source(&mut self) {
        self.source_cache = None;
        self.cached_video_path = None;
        self.cached_revision = u64::MAX;
        self.last_uploaded_source = None;
        self.timeline_mapper = None;
        self.smoothed_cursor.clear();
        self.camera_eval = None;
    }

    pub fn render_frame_at(
        &mut self,
        snapshot: &ProjectSnapshot,
        t_ms: u64,
        req_w: Option<u32>,
        req_h: Option<u32>,
    ) -> Result<PreviewFrame> {
        let started = Instant::now();
        let (out_w, out_h) = resolve_preview_dimensions(&snapshot.project, req_w, req_h);

        let needs_new_source = self.cached_video_path.as_ref() != Some(&snapshot.video_path)
            || self.source_cache.is_none();
        if needs_new_source {
            let cache = PreviewSourceCache::open(snapshot.video_path.clone())?;
            self.source_cache = Some(cache);
            self.cached_video_path = Some(snapshot.video_path.clone());
            self.cached_revision = u64::MAX;
            self.last_uploaded_source = None;
        }

        let (src_w, src_h, src_fps) = {
            let cache = self
                .source_cache
                .as_ref()
                .ok_or_else(|| anyhow!("preview source cache not initialized"))?;
            (cache.decode_w, cache.decode_h, cache.src_fps)
        };

        if let Some(renderer) = self.renderer.as_mut() {
            let prev_src = renderer.source_dimensions();
            renderer
                .resize(out_w, out_h, src_w, src_h)
                .map_err(|e| anyhow!("wgpu renderer resize failed: {e}"))?;
            if prev_src != (src_w, src_h) {
                self.last_uploaded_source = None;
            }
        } else {
            let renderer = StudioRenderer::new_headless(out_w, out_h, src_w, src_h)
                .context("failed initializing headless wgpu StudioRenderer")?;
            self.renderer = Some(renderer);
            self.last_uploaded_source = None;
        }

        if self.cached_revision != snapshot.revision
            || self.cached_out_dims != (out_w, out_h)
            || self.timeline_mapper.is_none()
            || self.camera_eval.is_none()
        {
            let mapper = TimelineMapper::from_timeline(&snapshot.project.timeline);
            let total_dur_ns = snapshot
                .project
                .source
                .duration_ns
                .max(mapper.total_output_duration_ns())
                .max(1);
            let smoothed = smooth_telemetry_track(
                &snapshot.events,
                &snapshot.project.cursor,
                120.0,
                total_dur_ns,
            );
            let inner_rect = compute_inner_frame_rect(
                out_w,
                out_h,
                src_w,
                src_h,
                snapshot.project.canvas.padding,
            );
            let inner_aspect = if inner_rect[3] > 0.0 {
                inner_rect[2] / inner_rect[3]
            } else {
                (out_w as f32) / (out_h.max(1) as f32)
            };
            let cam_eval = CameraTrackEvaluator::build(&snapshot.project, &smoothed, inner_aspect);

            self.timeline_mapper = Some(mapper);
            self.smoothed_cursor = smoothed;
            self.camera_eval = Some(cam_eval);
            self.cached_revision = snapshot.revision;
            self.cached_out_dims = (out_w, out_h);
        }

        let mapper = self
            .timeline_mapper
            .as_ref()
            .ok_or_else(|| anyhow!("timeline mapper missing"))?;
        let camera_eval = self
            .camera_eval
            .as_ref()
            .ok_or_else(|| anyhow!("camera evaluator missing"))?;

        let total_out_ns = mapper.total_output_duration_ns();
        let requested_out_ns = t_ms.saturating_mul(1_000_000).min(total_out_ns);
        let src_ns = mapper
            .map_output_to_source(requested_out_ns)
            .map(|s| s.src_ns)
            .unwrap_or(0);

        let desired_src_idx = ((src_ns as f64 / 1e9) * src_fps).floor().max(0.0) as i64;
        let source_cache = self
            .source_cache
            .as_mut()
            .ok_or_else(|| anyhow!("preview source cache missing"))?;
        let (actual_src_idx, src_rgba) = source_cache.frame_at(desired_src_idx)?;

        let upload_source = self.last_uploaded_source.as_ref().is_none_or(
            |(path, idx, w, h)| {
                path != &snapshot.video_path
                    || *idx != actual_src_idx
                    || *w != src_w
                    || *h != src_h
            },
        );

        let frame_dur_ns = (1e9 / src_fps.clamp(15.0, 120.0)).round() as u64;
        let camera = camera_eval.sample_frame(
            src_ns,
            frame_dur_ns,
            snapshot.project.camera.motion_blur.shutter_angle,
        );
        let cursor = sample_cursor_at(&self.smoothed_cursor, src_ns);
        let active_keystroke = active_keystroke_label(&snapshot.events, src_ns);
        let renderer = self
            .renderer
            .as_mut()
            .ok_or_else(|| anyhow!("wgpu renderer not initialized"))?;
        renderer.set_keystroke_overlay(active_keystroke.as_deref());

        let input = FrameRenderInput {
            src_rgba,
            src_width: src_w,
            src_height: src_h,
            camera,
            cursor,
            canvas: &snapshot.project.canvas,
            motion_blur: &snapshot.project.camera.motion_blur,
            cursor_config: &snapshot.project.cursor,
            is_export: false,
        };

        let mut out_rgba = Vec::with_capacity((out_w as usize) * (out_h as usize) * 4);
        let (rendered_w, rendered_h) = renderer
            .render_preview_rgba_with_upload(&input, upload_source, &mut out_rgba)
            .map_err(|e| anyhow!("wgpu preview render failed: {e}"))?;

        if upload_source {
            self.last_uploaded_source = Some((
                snapshot.video_path.clone(),
                actual_src_idx,
                src_w,
                src_h,
            ));
        }

        let render_ms = started.elapsed().as_secs_f64() * 1000.0;
        Ok(PreviewFrame {
            width: rendered_w,
            height: rendered_h,
            rgba: out_rgba,
            render_ms,
            src_t_ms: src_ns / 1_000_000,
        })
    }
}

pub fn encode_rgba_to_png_bytes(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| anyhow!("PNG header write error: {e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| anyhow!("PNG data encode error: {e}"))?;
    }
    Ok(out)
}

pub fn active_keystroke_label(events: &[TelemetryEvent], t_ns: u64) -> Option<String> {
    const DISPLAY_NS: u64 = 1_200_000_000;
    events.iter().rev().find_map(|ev| match &ev.kind {
        TelemetryKind::KeyPress { label, .. }
            if ev.t_ns <= t_ns && t_ns.saturating_sub(ev.t_ns) <= DISPLAY_NS =>
        {
            Some(label.clone())
        }
        _ => None,
    })
}

fn compute_decode_dims(src_w: u32, src_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (960, 540);
    }
    let longest = src_w.max(src_h);
    if longest <= MAX_PREVIEW_DECODE_SIDE {
        return ((src_w.max(2)) & !1, (src_h.max(2)) & !1);
    }
    let scale = f64::from(MAX_PREVIEW_DECODE_SIDE) / f64::from(longest);
    let w = ((f64::from(src_w) * scale).round() as u32).max(2) & !1;
    let h = ((f64::from(src_h) * scale).round() as u32).max(2) & !1;
    (w, h)
}

pub fn resolve_preview_dimensions(
    project: &Project,
    req_w: Option<u32>,
    req_h: Option<u32>,
) -> (u32, u32) {
    let ar = f64::from(project.canvas.aspect_ratio.ratio()).max(0.25);
    let clamp_even = |v: u32| (v.clamp(64, 1920)) & !1;

    match (req_w.filter(|&w| w > 0), req_h.filter(|&h| h > 0)) {
        (Some(w), Some(h)) => (clamp_even(w), clamp_even(h)),
        (Some(w), None) => {
            let cw = clamp_even(w);
            let ch = clamp_even((f64::from(cw) / ar).round() as u32);
            (cw, ch)
        }
        (None, Some(h)) => {
            let ch = clamp_even(h);
            let cw = clamp_even((f64::from(ch) * ar).round() as u32);
            (cw, ch)
        }
        (None, None) => {
            if ar >= 1.0 {
                let cw = clamp_even(DEFAULT_PREVIEW_MAX_SIDE);
                let ch = clamp_even((f64::from(cw) / ar).round() as u32);
                (cw, ch)
            } else {
                let ch = clamp_even(DEFAULT_PREVIEW_MAX_SIDE);
                let cw = clamp_even((f64::from(ch) * ar).round() as u32);
                (cw, ch)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_decode_dims_clamps_both_landscape_and_portrait() {
        assert_eq!(compute_decode_dims(1920, 1080), (960, 540));
        assert_eq!(compute_decode_dims(1080, 1920), (540, 960));
        assert_eq!(compute_decode_dims(3840, 2160), (960, 540));
        assert_eq!(compute_decode_dims(800, 600), (800, 600));
    }
}
