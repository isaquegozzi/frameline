use std::env;
use std::fs;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
#[cfg(target_os = "linux")]
use std::time::Duration;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use chrono::{Local, Utc};
use frameline_capture::{PortalProbeReport, default_backend};
use frameline_core::{
    AspectRatio, AutoZoomConfig, CameraTrackEvaluator, Project, ProjectBundle, TelemetryEvent,
    TimelineMapper, UndoStack, ZoomSource, generate_auto_zoom_blocks, sample_cursor_at,
    smooth_telemetry_track,
};
use frameline_encode::{
    EncodeConfig, EncodeError, ExportPreset, RawVideoDecoder, StreamingEncoder, VideoCodec,
    probe_available_hw_encoders,
};
use frameline_render::{FrameRenderInput, StudioRenderer, compute_inner_frame_rect};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::demo::{
    default_demo_bundle_dir, default_recordings_dir, list_user_recording_bundles,
    load_most_recent_user_recording, load_or_create_demo_bundle, load_or_create_initial_bundle,
    read_bundle_project_if_valid,
};
use crate::preview::{PreviewEngine, PreviewFrame, ProjectSnapshot, active_keystroke_label};

const UNDO_HISTORY_CAPACITY: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceDto {
    pub id: String,
    pub name: String,
    pub is_monitor: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuInfoDto {
    pub name: String,
    pub backend: String,
    pub device_type: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExportStatus {
    #[default]
    Idle,
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportProgressDto {
    pub is_exporting: bool,
    pub status: ExportStatus,
    pub frames_written: u64,
    pub total_frames: u64,
    pub percent: f32,
    pub fps: f64,
    pub elapsed_sec: f64,
    pub encoder_used: Option<String>,
    pub output_path: Option<String>,
    pub file_size_bytes: Option<u64>,
    pub error: Option<String>,
}

impl Default for ExportProgressDto {
    fn default() -> Self {
        Self {
            is_exporting: false,
            status: ExportStatus::Idle,
            frames_written: 0,
            total_frames: 0,
            percent: 0.0,
            fps: 0.0,
            elapsed_sec: 0.0,
            encoder_used: None,
            output_path: None,
            file_size_bytes: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExportStartOpts {
    /// Preset name: "web1080p", "crisp4k", "compact_gif", "webm", or "custom".
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub codec: Option<VideoCodec>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub fps: Option<f64>,
    #[serde(default)]
    pub crf: Option<u8>,
    #[serde(default)]
    pub preferred_hw: Option<bool>,
    #[serde(default)]
    pub output_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecordStartOpts {
    #[serde(default)]
    pub fps: Option<u32>,
    #[serde(default)]
    pub duration_sec: Option<f64>,
    #[serde(default)]
    pub capture_system_audio: bool,
    #[serde(default)]
    pub capture_mic: bool,
    #[serde(default)]
    pub auto_zoom: Option<bool>,
    #[serde(default)]
    pub output_dir: Option<String>,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub monitor_id: Option<String>,
    #[serde(default)]
    pub force_repick: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingSummaryDto {
    pub path: String,
    pub name: String,
    pub created_at: String,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub zoom_count: usize,
    pub is_demo: bool,
    pub is_current: bool,
}

#[derive(Debug, Clone)]
pub struct LivePreviewFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioStateDto {
    pub project: Project,
    pub bundle_path: String,
    pub project_revision: u64,
    pub can_undo: bool,
    pub can_redo: bool,
    pub duration_out_ms: u64,
    pub probe: Option<PortalProbeReport>,
    pub audio_devices: Vec<AudioDeviceDto>,
    pub gpu_info: Option<GpuInfoDto>,
    pub available_encoders: Vec<String>,
    pub recordings: Vec<RecordingSummaryDto>,
    pub is_recording: bool,
    pub recording_elapsed_ms: u64,
    pub recording_error: Option<String>,
    pub active_recording_monitor: Option<String>,
    pub active_recording_resolution: Option<[u32; 2]>,
    pub authorized_monitors: Vec<String>,
    pub export_progress: ExportProgressDto,
    pub last_export_path: Option<String>,
    pub preview_server_url: String,
}

pub struct StudioSession {
    pub bundle: ProjectBundle,
    pub events: Arc<Vec<TelemetryEvent>>,
    pub undo_stack: UndoStack<Project>,
    pub revision: u64,
    pub probe: Option<PortalProbeReport>,
    pub audio_devices: Vec<AudioDeviceDto>,
    pub gpu_info: Option<GpuInfoDto>,
    pub available_encoders: Vec<String>,
}

impl StudioSession {
    fn from_bundle(
        bundle: ProjectBundle,
        probe: Option<PortalProbeReport>,
        audio_devices: Vec<AudioDeviceDto>,
        gpu_info: Option<GpuInfoDto>,
        available_encoders: Vec<String>,
    ) -> Self {
        let events = Arc::new(bundle.events.clone());
        let undo_stack = UndoStack::new(bundle.project.clone(), UNDO_HISTORY_CAPACITY);
        Self {
            bundle,
            events,
            undo_stack,
            revision: 1,
            probe,
            audio_devices,
            gpu_info,
            available_encoders,
        }
    }

    fn replace_bundle(&mut self, bundle: ProjectBundle) {
        self.events = Arc::new(bundle.events.clone());
        self.undo_stack = UndoStack::new(bundle.project.clone(), UNDO_HISTORY_CAPACITY);
        self.bundle = bundle;
        self.revision = self.revision.saturating_add(1);
    }

    fn snapshot(&self) -> ProjectSnapshot {
        ProjectSnapshot {
            revision: self.revision,
            video_path: self.bundle.video_abs_path(),
            project: self.bundle.project.clone(),
            events: Arc::clone(&self.events),
        }
    }

    fn duration_out_ms(&self) -> u64 {
        let mapper = TimelineMapper::from_timeline(&self.bundle.project.timeline);
        mapper.total_output_duration_ns() / 1_000_000
    }
}

pub struct RecordingController {
    pub is_recording: bool,
    pub started_at: Option<Instant>,
    pub stop_flag: Arc<AtomicBool>,
    pub worker: Option<JoinHandle<Result<PathBuf, String>>>,
    pub last_error: Option<String>,
    pub active_monitor: Option<String>,
    pub active_resolution: Option<[u32; 2]>,
}

impl Default for RecordingController {
    fn default() -> Self {
        Self {
            is_recording: false,
            started_at: None,
            stop_flag: Arc::new(AtomicBool::new(false)),
            worker: None,
            last_error: None,
            active_monitor: None,
            active_resolution: None,
        }
    }
}

pub struct ExportController {
    pub progress: ExportProgressDto,
    pub cancel_flag: Arc<AtomicBool>,
    pub last_output_path: Option<PathBuf>,
    pub worker: Option<JoinHandle<()>>,
}

impl Default for ExportController {
    fn default() -> Self {
        Self {
            progress: ExportProgressDto::default(),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            last_output_path: None,
            worker: None,
        }
    }
}

pub struct AppState {
    pub session: Arc<Mutex<StudioSession>>,
    pub preview: Mutex<PreviewEngine>,
    pub recording: Mutex<RecordingController>,
    pub export: Mutex<ExportController>,
    pub live_preview: Arc<Mutex<Option<LivePreviewFrame>>>,
    pub preview_server_url: Mutex<String>,
    recordings_cache: Mutex<Option<(PathBuf, Vec<RecordingSummaryDto>)>>,
    gpu_info_synced: AtomicBool,
}

impl AppState {
    pub fn initialize() -> Result<Self> {
        let bundle = load_or_create_initial_bundle()
            .context("failed preparing initial Frameline project bundle")?;

        let preview = PreviewEngine::new();
        let initial_encoders = fast_default_encoders();

        let session = Arc::new(Mutex::new(StudioSession::from_bundle(
            bundle,
            None,
            Vec::new(),
            None,
            initial_encoders,
        )));

        spawn_startup_probes(Arc::downgrade(&session));

        Ok(Self {
            session,
            preview: Mutex::new(preview),
            recording: Mutex::new(RecordingController::default()),
            export: Mutex::new(ExportController::default()),
            live_preview: Arc::new(Mutex::new(None)),
            preview_server_url: Mutex::new(String::new()),
            recordings_cache: Mutex::new(None),
            gpu_info_synced: AtomicBool::new(false),
        })
    }

    pub fn invalidate_recordings_cache(&self) {
        if let Ok(mut cache) = self.recordings_cache.lock() {
            *cache = None;
        }
    }

    fn cached_recordings_list(&self, bundle_root: &Path) -> Vec<RecordingSummaryDto> {
        if let Ok(cache) = self.recordings_cache.lock()
            && let Some((cached_root, cached_list)) = cache.as_ref()
            && cached_root == bundle_root
        {
            return cached_list.clone();
        }
        let fresh = build_recordings_list(bundle_root);
        if let Ok(mut cache) = self.recordings_cache.lock() {
            *cache = Some((bundle_root.to_path_buf(), fresh.clone()));
        }
        fresh
    }

    pub fn latest_live_preview(&self) -> Option<LivePreviewFrame> {
        self.live_preview.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_preview_server_url(&self, url: String) {
        if let Ok(mut guard) = self.preview_server_url.lock() {
            *guard = url;
        }
    }

    pub fn get_preview_server_url(&self) -> String {
        self.preview_server_url
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn state_dto(&self) -> Result<StudioStateDto> {
        let preview_server_url = self.get_preview_server_url();

        let (
            is_recording,
            recording_elapsed_ms,
            recording_error,
            active_recording_monitor,
            active_recording_resolution,
        ) = {
            let rec = self
                .recording
                .lock()
                .map_err(|_| anyhow!("recording state mutex poisoned"))?;
            let elapsed = if rec.is_recording {
                rec.started_at
                    .map(|t| t.elapsed().as_millis() as u64)
                    .unwrap_or(0)
            } else {
                0
            };
            let active_mon = if rec.is_recording {
                rec.active_monitor.clone()
            } else {
                None
            };
            let active_res = if rec.is_recording {
                rec.active_resolution
            } else {
                None
            };
            (
                rec.is_recording,
                elapsed,
                rec.last_error.clone(),
                active_mon,
                active_res,
            )
        };

        let (export_progress, last_export_path) = {
            let exp = self
                .export
                .lock()
                .map_err(|_| anyhow!("export state mutex poisoned"))?;
            (
                exp.progress.clone(),
                exp.last_output_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned()),
            )
        };

        let (
            project,
            bundle_root,
            project_revision,
            can_undo,
            can_redo,
            duration_out_ms,
            probe,
            audio_devices,
            gpu_info,
            available_encoders,
        ) = {
            let session = self
                .session
                .lock()
                .map_err(|_| anyhow!("studio session mutex poisoned"))?;
            (
                session.bundle.project.clone(),
                session.bundle.root_dir.clone(),
                session.revision,
                session.undo_stack.can_undo(),
                session.undo_stack.can_redo(),
                session.duration_out_ms(),
                session.probe.clone(),
                session.audio_devices.clone(),
                session.gpu_info.clone(),
                session.available_encoders.clone(),
            )
        };

        let recordings = self.cached_recordings_list(&bundle_root);
        let authorized_monitors: Vec<String> = frameline_capture::list_saved_token_keys()
            .into_iter()
            .filter_map(|key| key.strip_prefix("display_").map(ToOwned::to_owned))
            .collect();

        Ok(StudioStateDto {
            project,
            bundle_path: bundle_root.to_string_lossy().into_owned(),
            project_revision,
            can_undo,
            can_redo,
            duration_out_ms,
            probe,
            audio_devices,
            gpu_info,
            available_encoders,
            recordings,
            is_recording,
            recording_elapsed_ms,
            recording_error,
            active_recording_monitor,
            active_recording_resolution,
            authorized_monitors,
            export_progress,
            last_export_path,
            preview_server_url,
        })
    }

    pub fn list_recordings(&self) -> Result<Vec<RecordingSummaryDto>> {
        let current_bundle_root = {
            let session = self
                .session
                .lock()
                .map_err(|_| anyhow!("studio session mutex poisoned"))?;
            session.bundle.root_dir.clone()
        };
        let fresh = build_recordings_list(&current_bundle_root);
        if let Ok(mut cache) = self.recordings_cache.lock() {
            *cache = Some((current_bundle_root, fresh.clone()));
        }
        Ok(fresh)
    }

    pub fn delete_recording(&self, path: &Path) -> Result<StudioStateDto> {
        let recordings_dir = default_recordings_dir().ok_or_else(|| {
            anyhow!("cannot resolve user recordings directory ~/Videos/Frameline")
        })?;
        let canonical_base = fs::canonicalize(&recordings_dir).with_context(|| {
            format!(
                "recordings directory does not exist: {}",
                recordings_dir.display()
            )
        })?;
        let canonical_target = fs::canonicalize(path)
            .with_context(|| format!("recording bundle not found: {}", path.display()))?;

        if !canonical_target.is_dir() {
            bail!(
                "refusing to delete non-directory path: {}",
                canonical_target.display()
            );
        }
        if canonical_target.extension().and_then(|e| e.to_str()) != Some("frameline") {
            bail!(
                "refusing to delete path without .frameline extension: {}",
                canonical_target.display()
            );
        }
        if canonical_target == canonical_base
            || canonical_target.parent() != Some(canonical_base.as_path())
            || !canonical_target.starts_with(&canonical_base)
        {
            bail!(
                "refusing to delete path outside {}: {}",
                canonical_base.display(),
                canonical_target.display()
            );
        }

        let demo_dir = default_demo_bundle_dir();
        let demo_canonical = fs::canonicalize(&demo_dir).unwrap_or(demo_dir);
        if canonical_target == demo_canonical
            || canonical_target.file_name().and_then(|n| n.to_str())
                == Some("studio-demo-v1.frameline")
        {
            bail!("refusing to delete the Studio Demo bundle");
        }

        let was_current = {
            let session = self
                .session
                .lock()
                .map_err(|_| anyhow!("studio session mutex poisoned"))?;
            let current_canonical = fs::canonicalize(&session.bundle.root_dir)
                .unwrap_or_else(|_| session.bundle.root_dir.clone());
            current_canonical == canonical_target
        };

        if was_current && let Ok(mut preview) = self.preview.lock() {
            preview.reset_source();
        }

        fs::remove_dir_all(&canonical_target).with_context(|| {
            format!(
                "failed deleting recording bundle {}",
                canonical_target.display()
            )
        })?;
        info!(path = %canonical_target.display(), "deleted recording bundle");

        if was_current {
            let replacement = match load_most_recent_user_recording() {
                Some(bundle) => bundle,
                None => load_or_create_demo_bundle()
                    .context("failed loading Studio Demo fallback after deleting active bundle")?,
            };
            {
                let mut session = self
                    .session
                    .lock()
                    .map_err(|_| anyhow!("studio session mutex poisoned"))?;
                session.replace_bundle(replacement);
            }
            if let Ok(mut preview) = self.preview.lock() {
                preview.reset_source();
            }
        }

        self.invalidate_recordings_cache();
        self.state_dto()
    }

    pub fn snapshot_project(&self) -> Result<ProjectSnapshot> {
        let session = self
            .session
            .lock()
            .map_err(|_| anyhow!("studio session mutex poisoned"))?;
        Ok(session.snapshot())
    }

    pub fn render_preview_frame(
        &self,
        t_ms: u64,
        req_w: Option<u32>,
        req_h: Option<u32>,
    ) -> Result<PreviewFrame> {
        let snapshot = self.snapshot_project()?;
        let (frame, maybe_adapter) = {
            let mut preview = self
                .preview
                .lock()
                .map_err(|_| anyhow!("preview engine mutex poisoned"))?;
            let frame = preview.render_frame_at(&snapshot, t_ms, req_w, req_h)?;
            let adapter = if !self.gpu_info_synced.load(Ordering::Relaxed) {
                preview.adapter_info()
            } else {
                None
            };
            (frame, adapter)
        };

        if let Some(adapter) = maybe_adapter
            && let Ok(mut session) = self.session.lock()
        {
            session.gpu_info = Some(GpuInfoDto {
                name: adapter.name,
                backend: adapter.backend,
                device_type: adapter.device_type,
            });
            self.gpu_info_synced.store(true, Ordering::Release);
        }

        Ok(frame)
    }

    pub fn update_project(&self, updated: Project) -> Result<StudioStateDto> {
        {
            let mut session = self
                .session
                .lock()
                .map_err(|_| anyhow!("studio session mutex poisoned"))?;
            if *session.undo_stack.current() != updated {
                session.undo_stack.push(updated.clone());
                session.bundle.project = updated;
                session.revision = session.revision.saturating_add(1);
                if let Err(err) =
                    save_project_json_only(&session.bundle.root_dir, &session.bundle.project)
                {
                    warn!(error = %err, "failed persisting project.json after update");
                }
            }
        }
        self.state_dto()
    }

    pub fn undo_project(&self) -> Result<StudioStateDto> {
        {
            let mut session = self
                .session
                .lock()
                .map_err(|_| anyhow!("studio session mutex poisoned"))?;
            if let Some(prev) = session.undo_stack.undo().cloned() {
                session.bundle.project = prev;
                session.revision = session.revision.saturating_add(1);
                if let Err(err) =
                    save_project_json_only(&session.bundle.root_dir, &session.bundle.project)
                {
                    warn!(error = %err, "failed persisting project.json after undo");
                }
            }
        }
        self.state_dto()
    }

    pub fn redo_project(&self) -> Result<StudioStateDto> {
        {
            let mut session = self
                .session
                .lock()
                .map_err(|_| anyhow!("studio session mutex poisoned"))?;
            if let Some(next) = session.undo_stack.redo().cloned() {
                session.bundle.project = next;
                session.revision = session.revision.saturating_add(1);
                if let Err(err) =
                    save_project_json_only(&session.bundle.root_dir, &session.bundle.project)
                {
                    warn!(error = %err, "failed persisting project.json after redo");
                }
            }
        }
        self.state_dto()
    }

    pub fn regenerate_auto_zoom(&self) -> Result<StudioStateDto> {
        {
            let mut session = self
                .session
                .lock()
                .map_err(|_| anyhow!("studio session mutex poisoned"))?;
            let duration_ns = session.bundle.project.source.duration_ns;
            let generated =
                generate_auto_zoom_blocks(&session.events, duration_ns, &AutoZoomConfig::default());

            let mut next_project = session.bundle.project.clone();
            let mut merged: Vec<_> = next_project
                .timeline
                .zoom_blocks
                .into_iter()
                .filter(|b| b.source == ZoomSource::Manual)
                .collect();
            merged.extend(generated);
            merged.sort_by_key(|b| b.start_ns);
            next_project.timeline.zoom_blocks = merged;

            if *session.undo_stack.current() != next_project {
                session.undo_stack.push(next_project.clone());
                session.bundle.project = next_project;
                session.revision = session.revision.saturating_add(1);
                if let Err(err) =
                    save_project_json_only(&session.bundle.root_dir, &session.bundle.project)
                {
                    warn!(error = %err, "failed persisting project.json after auto-zoom");
                }
            }
        }
        self.state_dto()
    }

    pub fn open_project_bundle(&self, path: &Path) -> Result<StudioStateDto> {
        let bundle = ProjectBundle::load(path)
            .with_context(|| format!("failed loading .frameline bundle at {}", path.display()))?;
        let video_path = bundle.video_abs_path();
        let video_ok = fs::metadata(&video_path)
            .map(|m| m.is_file() && m.len() > 0)
            .unwrap_or(false);
        if !video_ok {
            bail!(
                "bundle at {} is missing or has empty source media {}",
                path.display(),
                video_path.display()
            );
        }

        {
            let mut session = self
                .session
                .lock()
                .map_err(|_| anyhow!("studio session mutex poisoned"))?;
            session.replace_bundle(bundle);
        }
        if let Ok(mut preview) = self.preview.lock() {
            preview.reset_source();
        }
        self.invalidate_recordings_cache();
        self.state_dto()
    }

    pub fn get_export_progress(&self) -> ExportProgressDto {
        self.export
            .lock()
            .map(|e| e.progress.clone())
            .unwrap_or_default()
    }

    pub fn cancel_export(&self) -> Result<ExportProgressDto> {
        let exp = self
            .export
            .lock()
            .map_err(|_| anyhow!("export state mutex poisoned"))?;
        exp.cancel_flag.store(true, Ordering::SeqCst);
        Ok(exp.progress.clone())
    }

    pub fn start_export(self: &Arc<Self>, opts: ExportStartOpts) -> Result<ExportProgressDto> {
        let (bundle_root, project, events) = {
            let session = self
                .session
                .lock()
                .map_err(|_| anyhow!("studio session mutex poisoned"))?;
            (
                session.bundle.root_dir.clone(),
                session.bundle.project.clone(),
                Arc::clone(&session.events),
            )
        };

        let resolved = resolve_export_job(&project, &opts)?;
        if let Some(parent) = resolved.output_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed creating export directory {}", parent.display())
            })?;
        }

        let cancel_flag = Arc::new(AtomicBool::new(false));
        let initial_progress = ExportProgressDto {
            is_exporting: true,
            status: ExportStatus::Running,
            frames_written: 0,
            total_frames: 0,
            percent: 0.0,
            fps: 0.0,
            elapsed_sec: 0.0,
            encoder_used: None,
            output_path: Some(resolved.output_path.to_string_lossy().into_owned()),
            file_size_bytes: None,
            error: None,
        };

        let prev_worker = {
            let mut exp = self
                .export
                .lock()
                .map_err(|_| anyhow!("export state mutex poisoned"))?;
            if exp.progress.is_exporting {
                bail!("an export is already running");
            }
            exp.cancel_flag = Arc::clone(&cancel_flag);
            exp.progress = initial_progress.clone();
            exp.worker.take()
        };

        if let Some(handle) = prev_worker {
            let _ = handle.join();
        }

        let app_clone = Arc::clone(self);
        let handle = thread::Builder::new()
            .name("frameline-export".to_owned())
            .spawn(move || {
                run_export_worker(
                    app_clone,
                    bundle_root,
                    project,
                    events,
                    resolved,
                    cancel_flag,
                );
            })
            .context("failed spawning export worker thread")?;

        if let Ok(mut exp) = self.export.lock() {
            exp.worker = Some(handle);
        }

        Ok(initial_progress)
    }

    pub fn start_recording(self: &Arc<Self>, opts: RecordStartOpts) -> Result<StudioStateDto> {
        let finished_prev = {
            let mut rec = self
                .recording
                .lock()
                .map_err(|_| anyhow!("recording state mutex poisoned"))?;
            if rec.is_recording {
                bail!("recording is already active");
            }
            rec.worker.take()
        };
        if let Some(handle) = finished_prev {
            let _ = handle.join();
        }

        let bundle_dir = resolve_recording_bundle_dir(opts.output_dir.as_deref())?;
        let stop_flag = Arc::new(AtomicBool::new(false));

        if let Ok(mut lp) = self.live_preview.lock() {
            *lp = None;
        }

        {
            let mut rec = self
                .recording
                .lock()
                .map_err(|_| anyhow!("recording state mutex poisoned"))?;
            rec.is_recording = true;
            rec.started_at = Some(Instant::now());
            rec.stop_flag = Arc::clone(&stop_flag);
            rec.last_error = None;
            rec.active_monitor = None;
            rec.active_resolution = None;
        }

        let app_clone = Arc::clone(self);
        let stop_clone = Arc::clone(&stop_flag);
        let handle = thread::Builder::new()
            .name("frameline-capture".to_owned())
            .spawn(move || run_recording_worker(app_clone, bundle_dir, opts, stop_clone))
            .context("failed spawning capture worker thread")?;

        if let Ok(mut rec) = self.recording.lock() {
            rec.worker = Some(handle);
        }

        self.state_dto()
    }

    pub fn stop_recording(self: &Arc<Self>) -> Result<StudioStateDto> {
        let worker_opt = {
            let mut rec = self
                .recording
                .lock()
                .map_err(|_| anyhow!("recording state mutex poisoned"))?;
            rec.stop_flag.store(true, Ordering::SeqCst);
            rec.worker.take()
        };

        if let Some(handle) = worker_opt {
            match handle.join() {
                Ok(Ok(bundle_path)) => {
                    info!(path = %bundle_path.display(), "recording finished cleanly");
                }
                Ok(Err(err_msg)) => {
                    warn!(error = %err_msg, "recording ended with error");
                    if let Ok(mut rec) = self.recording.lock() {
                        rec.is_recording = false;
                        rec.started_at = None;
                        rec.active_monitor = None;
                        rec.active_resolution = None;
                        rec.last_error = Some(err_msg.clone());
                    }
                    bail!("{err_msg}");
                }
                Err(_) => {
                    if let Ok(mut rec) = self.recording.lock() {
                        rec.is_recording = false;
                        rec.started_at = None;
                        rec.active_monitor = None;
                        rec.active_resolution = None;
                        rec.last_error = Some("capture worker thread panicked".to_owned());
                    }
                    bail!("capture worker thread panicked");
                }
            }
        } else if let Ok(mut rec) = self.recording.lock() {
            rec.is_recording = false;
            rec.started_at = None;
            rec.active_monitor = None;
            rec.active_resolution = None;
        }

        self.state_dto()
    }

    pub fn reset_monitor_token(&self, monitor_id: Option<String>) -> Result<StudioStateDto> {
        match monitor_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(mon) => {
                let key = frameline_capture::monitor_token_key(mon);
                frameline_capture::clear_restore_token_for(&key)
                    .with_context(|| format!("failed clearing restore token for monitor {mon}"))?;
            }
            None => {
                for key in frameline_capture::list_saved_token_keys() {
                    if let Err(err) = frameline_capture::clear_restore_token_for(&key) {
                        warn!(key = %key, error = %err, "failed clearing saved restore token");
                    }
                }
                frameline_capture::token_store::clear_legacy_restore_token();
            }
        }
        self.state_dto()
    }

    pub fn copy_export_to_clipboard(&self, path: Option<String>) -> Result<String> {
        let target = match path.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) {
            Some(p) => PathBuf::from(p),
            None => {
                let exp = self
                    .export
                    .lock()
                    .map_err(|_| anyhow!("export state mutex poisoned"))?;
                exp.last_output_path.clone().ok_or_else(|| {
                    anyhow!("no exported file available to copy to clipboard yet")
                })?
            }
        };

        if !target.exists() {
            bail!("exported file does not exist: {}", target.display());
        }
        let canonical = fs::canonicalize(&target).unwrap_or(target);
        copy_file_uri_to_clipboard(&canonical)?;
        Ok(canonical.to_string_lossy().into_owned())
    }
}

fn build_recordings_list(current_bundle_root: &Path) -> Vec<RecordingSummaryDto> {
    let current_canonical = fs::canonicalize(current_bundle_root)
        .unwrap_or_else(|_| current_bundle_root.to_path_buf());
    let mut recordings: Vec<RecordingSummaryDto> = list_user_recording_bundles()
        .into_iter()
        .map(|(path, project)| {
            recording_summary_from_project(&path, &project, false, &current_canonical)
        })
        .collect();

    let demo_dir = default_demo_bundle_dir();
    if let Some(demo_project) = read_bundle_project_if_valid(&demo_dir) {
        let demo_canonical = fs::canonicalize(&demo_dir).unwrap_or_else(|_| demo_dir.clone());
        let already_included = recordings.iter().any(|item| {
            let p = Path::new(&item.path);
            fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()) == demo_canonical
        });
        if !already_included {
            recordings.push(recording_summary_from_project(
                &demo_dir,
                &demo_project,
                true,
                &current_canonical,
            ));
        }
    }

    recordings
}

fn recording_summary_from_project(
    bundle_dir: &Path,
    project: &Project,
    is_demo: bool,
    current_canonical: &Path,
) -> RecordingSummaryDto {
    let mapper = TimelineMapper::from_timeline(&project.timeline);
    let out_ns = mapper.total_output_duration_ns();
    let duration_ns = if out_ns > 0 {
        out_ns
    } else {
        project.source.duration_ns
    };
    let entry_canonical =
        fs::canonicalize(bundle_dir).unwrap_or_else(|_| bundle_dir.to_path_buf());

    RecordingSummaryDto {
        path: bundle_dir.to_string_lossy().into_owned(),
        name: project.name.clone(),
        created_at: project.created_at.to_rfc3339(),
        duration_ms: duration_ns / 1_000_000,
        width: project.source.width,
        height: project.source.height,
        fps: project.source.fps(),
        zoom_count: project.timeline.zoom_blocks.len(),
        is_demo,
        is_current: entry_canonical == current_canonical,
    }
}

fn fast_default_encoders() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        if Path::new("/dev/nvidia0").exists() {
            return vec!["h264_nvenc".to_owned(), "libx264".to_owned()];
        }
        vec!["libx264".to_owned()]
    }
    #[cfg(target_os = "macos")]
    {
        vec!["h264_videotoolbox".to_owned(), "libx264".to_owned()]
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        vec!["libx264".to_owned()]
    }
}

fn spawn_startup_probes(session_weak: Weak<Mutex<StudioSession>>) {
    let spawn_res = thread::Builder::new()
        .name("frameline-startup-probe".to_owned())
        .spawn(move || {
            let probe = match default_backend().probe() {
                Ok(report) => Some(report),
                Err(err) => {
                    warn!(error = %err, "desktop capture backend probe failed on startup");
                    None
                }
            };
            {
                let Some(session_arc) = session_weak.upgrade() else {
                    return;
                };
                if let Ok(mut session) = session_arc.lock() {
                    session.probe = probe;
                }
            }

            let audio_devices = collect_audio_devices();
            {
                let Some(session_arc) = session_weak.upgrade() else {
                    return;
                };
                if let Ok(mut session) = session_arc.lock() {
                    session.audio_devices = audio_devices;
                }
            }

            let available_encoders: Vec<String> = probe_available_hw_encoders()
                .into_iter()
                .map(|k| k.ffmpeg_name().to_owned())
                .collect();
            if !available_encoders.is_empty() {
                let Some(session_arc) = session_weak.upgrade() else {
                    return;
                };
                if let Ok(mut session) = session_arc.lock() {
                    session.available_encoders = available_encoders;
                }
            }
        });

    if let Err(err) = spawn_res {
        warn!(error = %err, "failed spawning background startup probe thread");
    }
}

fn save_project_json_only(root_dir: &Path, project: &Project) -> Result<()> {
    let json = serde_json::to_string_pretty(project)?;
    let path = ProjectBundle::project_json_path(root_dir);
    fs::write(&path, json)
        .with_context(|| format!("failed writing project JSON at {}", path.display()))?;
    Ok(())
}

fn collect_audio_devices() -> Vec<AudioDeviceDto> {
    #[cfg(target_os = "linux")]
    {
        frameline_capture::list_audio_devices()
            .into_iter()
            .map(|d| AudioDeviceDto {
                id: d.id,
                name: d.name,
                is_monitor: d.is_monitor,
                is_default: d.is_default,
            })
            .collect()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

struct ResolvedExportJob {
    output_path: PathBuf,
    width: u32,
    height: u32,
    fps: f64,
    codec: VideoCodec,
    crf: u8,
    preferred_hw: bool,
}

fn resolve_export_job(project: &Project, opts: &ExportStartOpts) -> Result<ResolvedExportJob> {
    let preset_key = opts
        .preset
        .as_deref()
        .map(|s| s.to_ascii_lowercase().replace(['-', '_', ' '], ""));

    let (default_codec, default_dims, default_fps, default_crf) = match preset_key.as_deref() {
        Some("crisp4k") | Some("4k") | Some("2160p") => (
            ExportPreset::Crisp4k.recommended_codec(),
            project.canvas.aspect_ratio.default_4k_dimensions(),
            ExportPreset::Crisp4k.recommended_fps(),
            ExportPreset::Crisp4k.recommended_crf(),
        ),
        Some("compactgif") | Some("gif") => (
            ExportPreset::CompactGif.recommended_codec(),
            gif_dimensions_for_aspect(project.canvas.aspect_ratio),
            ExportPreset::CompactGif.recommended_fps(),
            ExportPreset::CompactGif.recommended_crf(),
        ),
        Some("webm") | Some("vp9") => (
            VideoCodec::Vp9,
            project.canvas.aspect_ratio.default_1080_dimensions(),
            60.0,
            24,
        ),
        Some("custom") => (
            VideoCodec::H264,
            (project.canvas.output_width, project.canvas.output_height),
            project.source.fps().clamp(15.0, 120.0),
            18,
        ),
        _ => (
            ExportPreset::Web1080p.recommended_codec(),
            project.canvas.aspect_ratio.default_1080_dimensions(),
            ExportPreset::Web1080p.recommended_fps(),
            ExportPreset::Web1080p.recommended_crf(),
        ),
    };

    let codec = opts.codec.unwrap_or(default_codec);
    let width = (opts.width.unwrap_or(default_dims.0).clamp(160, 7680)) & !1;
    let height = (opts.height.unwrap_or(default_dims.1).clamp(160, 4320)) & !1;
    let fps = opts.fps.unwrap_or(default_fps).clamp(5.0, 120.0);
    let crf = opts.crf.unwrap_or(default_crf).clamp(0, 51);
    let preferred_hw = opts.preferred_hw.unwrap_or(true);

    let output_path = match opts
        .output_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(custom) => PathBuf::from(custom),
        None => {
            let dir = default_exports_dir();
            let slug = sanitize_filename_slug(&project.name);
            let ts = Utc::now().format("%Y%m%d-%H%M%S");
            let ext = codec.default_extension();
            dir.join(format!("{slug}-{ts}.{ext}"))
        }
    };

    Ok(ResolvedExportJob {
        output_path,
        width,
        height,
        fps,
        codec,
        crf,
        preferred_hw,
    })
}

fn gif_dimensions_for_aspect(aspect: AspectRatio) -> (u32, u32) {
    match aspect {
        AspectRatio::Ratio16x9 => (1280, 720),
        AspectRatio::Ratio1x1 => (720, 720),
        AspectRatio::Ratio4x3 => (960, 720),
        AspectRatio::Ratio9x16 => (720, 1280),
    }
}

fn sanitize_filename_slug(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "frameline-export".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn default_exports_dir() -> PathBuf {
    if let Some(home) = env::var_os("HOME") {
        let videos = PathBuf::from(home).join("Videos").join("Frameline");
        if fs::create_dir_all(&videos).is_ok() {
            return videos;
        }
    }
    env::temp_dir().join("frameline-exports")
}

fn resolve_recording_bundle_dir(override_dir: Option<&str>) -> Result<PathBuf> {
    if let Some(dir) = override_dir.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    let base = if let Some(home) = env::var_os("HOME") {
        let videos = PathBuf::from(home).join("Videos").join("Frameline");
        if fs::create_dir_all(&videos).is_ok() {
            videos
        } else {
            env::temp_dir().join("frameline-recordings")
        }
    } else {
        env::temp_dir().join("frameline-recordings")
    };
    let now = Local::now();
    let ts = now.format("%Y%m%d-%H%M%S");
    let candidate = base.join(format!("capture-{ts}.frameline"));
    if candidate.exists() {
        let ts_ms = now.format("%Y%m%d-%H%M%S-%3f");
        Ok(base.join(format!("capture-{ts_ms}.frameline")))
    } else {
        Ok(candidate)
    }
}

fn run_export_worker(
    app: Arc<AppState>,
    bundle_root: PathBuf,
    mut project: Project,
    events: Arc<Vec<TelemetryEvent>>,
    job: ResolvedExportJob,
    cancel_flag: Arc<AtomicBool>,
) {
    let result = execute_export(&app, &bundle_root, &mut project, &events, &job, &cancel_flag);
    match result {
        Ok(summary) => {
            if let Ok(mut exp) = app.export.lock() {
                exp.last_output_path = Some(summary.output_path.clone());
                exp.progress = ExportProgressDto {
                    is_exporting: false,
                    status: ExportStatus::Completed,
                    frames_written: summary.frames_written,
                    total_frames: summary.frames_written,
                    percent: 100.0,
                    fps: summary.avg_fps,
                    elapsed_sec: summary.elapsed_sec,
                    encoder_used: Some(summary.encoder_used),
                    output_path: Some(summary.output_path.to_string_lossy().into_owned()),
                    file_size_bytes: Some(summary.file_size_bytes),
                    error: None,
                };
            }
        }
        Err(ExportWorkerError::Cancelled) => {
            let _ = fs::remove_file(&job.output_path);
            if let Ok(mut exp) = app.export.lock() {
                exp.progress.is_exporting = false;
                exp.progress.status = ExportStatus::Cancelled;
                exp.progress.error = Some("Export cancelled".to_owned());
            }
        }
        Err(ExportWorkerError::Failed(msg)) => {
            warn!(error = %msg, "background export failed");
            if let Ok(mut exp) = app.export.lock() {
                exp.progress.is_exporting = false;
                exp.progress.status = ExportStatus::Failed;
                exp.progress.error = Some(msg);
            }
        }
    }
}

enum ExportWorkerError {
    Cancelled,
    Failed(String),
}

fn execute_export(
    app: &Arc<AppState>,
    bundle_root: &Path,
    project: &mut Project,
    events: &[TelemetryEvent],
    job: &ResolvedExportJob,
    cancel_flag: &Arc<AtomicBool>,
) -> std::result::Result<frameline_encode::EncodeSummary, ExportWorkerError> {
    let video_path = bundle_root.join(&project.source.video_path);
    if !video_path.exists() {
        return Err(ExportWorkerError::Failed(format!(
            "source video missing: {}",
            video_path.display()
        )));
    }

    let mut decoder = RawVideoDecoder::open(&video_path, None, None, None)
        .map_err(|e| ExportWorkerError::Failed(format!("failed opening video decoder: {e}")))?;
    let src_w = decoder.width();
    let src_h = decoder.height();
    let src_fps = decoder.probe.fps().max(1.0);

    project.canvas.output_width = job.width;
    project.canvas.output_height = job.height;

    let mapper = TimelineMapper::from_timeline(&project.timeline);
    let total_out_ns = mapper.total_output_duration_ns();
    if total_out_ns == 0 {
        return Err(ExportWorkerError::Failed(
            "timeline output duration is zero".to_owned(),
        ));
    }

    let total_out_frames = ((total_out_ns as f64 / 1e9) * job.fps).round().max(1.0) as u64;
    let frame_dur_ns = (1e9 / job.fps).round() as u64;

    if let Ok(mut exp) = app.export.lock() {
        exp.progress.total_frames = total_out_frames;
    }

    let smoothed_cursor = smooth_telemetry_track(
        events,
        &project.cursor,
        120.0,
        project.source.duration_ns.max(total_out_ns),
    );
    let inner_rect = compute_inner_frame_rect(
        job.width,
        job.height,
        src_w,
        src_h,
        project.canvas.padding,
    );
    let inner_aspect = if inner_rect[3] > 0.0 {
        inner_rect[2] / inner_rect[3]
    } else {
        (job.width as f32) / (job.height.max(1) as f32)
    };
    let camera_eval = CameraTrackEvaluator::build(project, &smoothed_cursor, inner_aspect);

    let mut renderer = StudioRenderer::new_headless(job.width, job.height, src_w, src_h)
        .map_err(|e| ExportWorkerError::Failed(format!("failed creating export renderer: {e}")))?;

    let mut enc_cfg = EncodeConfig::from_preset(ExportPreset::Custom, job.output_path.clone());
    enc_cfg.width = job.width;
    enc_cfg.height = job.height;
    enc_cfg.fps = job.fps;
    enc_cfg.codec = job.codec;
    enc_cfg.crf = job.crf;
    enc_cfg.preferred_hw = job.preferred_hw;
    enc_cfg.total_frames = total_out_frames;
    enc_cfg.apply_audio_mix(&project.audio);
    if let Some(sys) = &project.source.audio_system_path {
        let p = bundle_root.join(sys);
        if p.exists() {
            enc_cfg.audio_system_path = Some(p);
        }
    }
    if let Some(mic) = &project.source.audio_mic_path {
        let p = bundle_root.join(mic);
        if p.exists() {
            enc_cfg.audio_mic_path = Some(p);
        }
    }

    let mut encoder =
        StreamingEncoder::start(enc_cfg, Arc::clone(cancel_flag)).map_err(|e| match e {
            EncodeError::Cancelled => ExportWorkerError::Cancelled,
            other => ExportWorkerError::Failed(format!("failed starting encoder: {other}")),
        })?;

    let mut src_rgba = Vec::with_capacity((src_w as usize) * (src_h as usize) * 4);
    let mut out_rgba = Vec::with_capacity((job.width as usize) * (job.height as usize) * 4);
    let mut current_src_frame_idx: i64 = -1;
    let mut decoder_eof = false;

    for out_idx in 0..total_out_frames {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(ExportWorkerError::Cancelled);
        }

        let out_ns = out_idx.saturating_mul(frame_dur_ns);
        let mapped = mapper.map_output_to_source(out_ns).ok_or_else(|| {
            ExportWorkerError::Failed(format!("failed mapping output timestamp {out_ns}ns"))
        })?;
        let desired_src_idx = ((mapped.src_ns as f64 / 1e9) * src_fps).floor().max(0.0) as i64;

        while !decoder_eof && current_src_frame_idx < desired_src_idx {
            match decoder.read_next_frame(&mut src_rgba) {
                Ok(true) => current_src_frame_idx += 1,
                Ok(false) => decoder_eof = true,
                Err(e) => {
                    return Err(ExportWorkerError::Failed(format!(
                        "source decode error during export: {e}"
                    )));
                }
            }
        }
        if src_rgba.is_empty() {
            return Err(ExportWorkerError::Failed(
                "source decoder yielded zero frames".to_owned(),
            ));
        }

        let camera = camera_eval.sample_frame(
            mapped.src_ns,
            frame_dur_ns,
            project.camera.motion_blur.shutter_angle,
        );
        let cursor = sample_cursor_at(&smoothed_cursor, mapped.src_ns);
        let active_keystroke = active_keystroke_label(events, mapped.src_ns);
        renderer.set_keystroke_overlay(active_keystroke.as_deref());

        let input = FrameRenderInput {
            src_rgba: &src_rgba,
            src_width: src_w,
            src_height: src_h,
            camera,
            cursor,
            canvas: &project.canvas,
            motion_blur: &project.camera.motion_blur,
            cursor_config: &project.cursor,
            is_export: true,
        };

        renderer
            .render_frame_into(&input, &mut out_rgba)
            .map_err(|e| ExportWorkerError::Failed(format!("GPU render error: {e}")))?;

        let prog = encoder.write_frame(&out_rgba).map_err(|e| match e {
            EncodeError::Cancelled => ExportWorkerError::Cancelled,
            other => ExportWorkerError::Failed(format!("encoder write failed: {other}")),
        })?;

        if let Ok(mut exp) = app.export.lock() {
            exp.progress.frames_written = prog.frames_written;
            exp.progress.total_frames = prog.total_frames;
            exp.progress.percent = prog.percent;
            exp.progress.fps = prog.fps;
            exp.progress.elapsed_sec = prog.elapsed_sec;
        }
    }

    encoder.finish().map_err(|e| match e {
        EncodeError::Cancelled => ExportWorkerError::Cancelled,
        other => ExportWorkerError::Failed(format!("encoder finish failed: {other}")),
    })
}

/// Fast integer-step RGBA downsampler (target width `<= max_width`, preserving aspect ratio).
/// Uses a fast 2x2 box average within each `step x step` cell when `step >= 2` so live PipeWire
/// screen text remains crisp at ~15fps without heavy CPU overhead.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn downscale_rgba_preview(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    max_width: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    if src_w == 0 || src_h == 0 || max_width == 0 {
        return None;
    }
    let sw = src_w as usize;
    let sh = src_h as usize;
    let expected_len = sw.checked_mul(sh)?.checked_mul(4)?;
    if src.len() < expected_len {
        return None;
    }

    let step = src_w.div_ceil(max_width).max(1);
    if step == 1 {
        return Some((src_w, src_h, src[..expected_len].to_vec()));
    }

    let dst_w = (src_w / step).max(1);
    let dst_h = (src_h / step).max(1);
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let step_usize = step as usize;
    let row_stride = sw * 4;

    let mut out = vec![0_u8; dw.checked_mul(dh)?.checked_mul(4)?];
    for dy in 0..dh {
        let sy0 = (dy * step_usize).min(sh - 1);
        let sy1 = (sy0 + 1).min(sh - 1);
        let row0 = sy0 * row_stride;
        let row1 = sy1 * row_stride;
        let dst_row = dy * dw * 4;
        for dx in 0..dw {
            let sx0 = (dx * step_usize).min(sw - 1);
            let sx1 = (sx0 + 1).min(sw - 1);
            let i00 = row0 + sx0 * 4;
            let i10 = row0 + sx1 * 4;
            let i01 = row1 + sx0 * 4;
            let i11 = row1 + sx1 * 4;
            let di = dst_row + dx * 4;

            for c in 0..3 {
                let sum = u16::from(src[i00 + c])
                    + u16::from(src[i10 + c])
                    + u16::from(src[i01 + c])
                    + u16::from(src[i11 + c]);
                out[di + c] = ((sum + 2) >> 2) as u8;
            }
            out[di + 3] = 255;
        }
    }

    Some((dst_w, dst_h, out))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn apply_auto_aspect_ratio(project: &mut Project, src_width: u32, src_height: u32) {
    if src_height > src_width {
        project.canvas.aspect_ratio = AspectRatio::Ratio9x16;
        project.canvas.output_width = 1080;
        project.canvas.output_height = 1920;
    } else {
        project.canvas.aspect_ratio = AspectRatio::Ratio16x9;
        project.canvas.output_width = 1920;
        project.canvas.output_height = 1080;
    }
}

#[cfg(target_os = "linux")]
fn run_recording_worker(
    app: Arc<AppState>,
    bundle_dir: PathBuf,
    opts: RecordStartOpts,
    stop_flag: Arc<AtomicBool>,
) -> std::result::Result<PathBuf, String> {
    let outcome = run_linux_capture_inner(&app, &bundle_dir, &opts, &stop_flag);
    match outcome {
        Ok(bundle) => {
            let root = bundle.root_dir.clone();
            if let Ok(mut session) = app.session.lock() {
                session.replace_bundle(bundle);
            }
            if let Ok(mut preview) = app.preview.lock() {
                preview.reset_source();
            }
            app.invalidate_recordings_cache();
            if let Ok(mut rec) = app.recording.lock() {
                rec.is_recording = false;
                rec.started_at = None;
                rec.active_monitor = None;
                rec.active_resolution = None;
                rec.last_error = None;
            }
            Ok(root)
        }
        Err(err) => {
            let msg = err.to_string();
            if let Ok(mut rec) = app.recording.lock() {
                rec.is_recording = false;
                rec.started_at = None;
                rec.active_monitor = None;
                rec.active_resolution = None;
                rec.last_error = Some(msg.clone());
            }
            Err(msg)
        }
    }
}

#[cfg(target_os = "linux")]
fn run_linux_capture_inner(
    app: &Arc<AppState>,
    bundle_dir: &Path,
    opts: &RecordStartOpts,
    stop_flag: &Arc<AtomicBool>,
) -> Result<ProjectBundle> {
    use frameline_capture::{
        AudioCaptureConfig, AudioCaptureHandle, AudioCaptureSummary, CaptureConfig, CaptureError,
        CaptureSourceKind, capture_screencast_blocking, select_area_with_slurp,
    };
    use frameline_core::SourceMedia;
    use frameline_encode::probe_media;

    let live_preview = Arc::clone(&app.live_preview);

    struct LivePreviewClearGuard(Arc<Mutex<Option<LivePreviewFrame>>>);
    impl Drop for LivePreviewClearGuard {
        fn drop(&mut self) {
            if let Ok(mut slot) = self.0.lock() {
                *slot = None;
            }
        }
    }

    struct BundleCleanupGuard {
        dir: PathBuf,
        armed: bool,
    }
    impl BundleCleanupGuard {
        fn new(dir: &Path) -> Self {
            let safe_to_clean = dir.extension().and_then(|e| e.to_str()) == Some("frameline")
                && (!dir.exists() || !ProjectBundle::project_json_path(dir).exists());
            Self {
                dir: dir.to_path_buf(),
                armed: safe_to_clean,
            }
        }
        fn disarm(&mut self) {
            self.armed = false;
        }
    }
    impl Drop for BundleCleanupGuard {
        fn drop(&mut self) {
            if self.armed && self.dir.exists() {
                if let Err(err) = fs::remove_dir_all(&self.dir) {
                    warn!(
                        path = %self.dir.display(),
                        error = %err,
                        "failed cleaning up incomplete recording bundle directory"
                    );
                } else {
                    info!(
                        path = %self.dir.display(),
                        "cleaned up incomplete recording bundle directory"
                    );
                }
            }
        }
    }

    struct RecWorkerState {
        encoder: Option<StreamingEncoder>,
        audio_handle: Option<AudioCaptureHandle>,
        frames_emitted: u64,
        last_frame: Option<Vec<u8>>,
    }

    // Declare bundle_cleanup FIRST so it drops LAST (after audio_handle and encoder are reaped).
    let mut bundle_cleanup = BundleCleanupGuard::new(bundle_dir);

    if let Ok(mut slot) = live_preview.lock() {
        *slot = None;
    }
    let _live_preview_guard = LivePreviewClearGuard(Arc::clone(&live_preview));

    let source_kind_str = opts
        .source_kind
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase);
    let mut target_monitor = opts
        .monitor_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let mut crop_region = None;

    let source_kind = match source_kind_str.as_deref() {
        Some("window") => CaptureSourceKind::Window,
        Some("area") | Some("region") => {
            let (slurp_monitor, crop) = select_area_with_slurp()?;
            if stop_flag.load(Ordering::Acquire) {
                return Err(CaptureError::Cancelled.into());
            }
            if slurp_monitor.is_some() {
                target_monitor = slurp_monitor;
            }
            crop_region = Some(crop);
            CaptureSourceKind::Region
        }
        _ => CaptureSourceKind::Monitor,
    };

    let fps = opts.fps.unwrap_or(60).clamp(15, 120);
    let media_dir = bundle_dir.join("media");
    fs::create_dir_all(&media_dir)?;
    let raw_video_path = media_dir.join("screen.mkv");
    let sys_audio_path = opts
        .capture_system_audio
        .then(|| media_dir.join("audio_system.wav"));
    let mic_audio_path = opts
        .capture_mic
        .then(|| media_dir.join("audio_mic.wav"));

    let audio_cfg = (opts.capture_system_audio || opts.capture_mic).then_some(AudioCaptureConfig {
        system_output: sys_audio_path,
        mic_output: mic_audio_path,
    });

    let cfg = CaptureConfig {
        fps,
        duration_sec: opts.duration_sec,
        restore_token: None,
        prefer_hidden_cursor: true,
        capture_system_audio: opts.capture_system_audio,
        capture_mic: opts.capture_mic,
        source_kind,
        target_monitor,
        force_repick: opts.force_repick.unwrap_or(false),
        crop_region,
    };

    let cancel_enc = Arc::new(AtomicBool::new(false));
    let (frame_tx, frame_rx) =
        std::sync::mpsc::sync_channel::<frameline_capture::CapturedFrame>(8);

    // Offload FFmpeg encoding and live-preview downscaling to a dedicated thread so PipeWire's
    // real-time process() callback returns SHM buffers in microseconds (zero `Out of buffers`).
    let enc_worker_handle = {
        let cancel_enc_worker = Arc::clone(&cancel_enc);
        let live_preview_worker = Arc::clone(&live_preview);
        let app_worker = Arc::clone(app);
        let raw_path_worker = raw_video_path.clone();
        thread::Builder::new()
            .name("frameline-rec-encoder".to_owned())
            .spawn(move || -> Result<RecWorkerState, String> {
                let mut encoder: Option<StreamingEncoder> = None;
                let mut audio_handle: Option<AudioCaptureHandle> = None;
                let mut frames_emitted: u64 = 0;
                let mut last_frame: Option<Vec<u8>> = None;
                let mut last_preview_at: Option<Instant> = None;
                let mut preview_seq: u64 = 0;

                while let Ok(frame) = frame_rx.recv() {
                    if encoder.is_none() {
                        if let Ok(mut rec) = app_worker.recording.lock() {
                            rec.active_monitor = frame.monitor_name.clone();
                            rec.active_resolution = Some([frame.width, frame.height]);
                        }
                        let mut enc_cfg = EncodeConfig::from_preset(
                            ExportPreset::Custom,
                            raw_path_worker.clone(),
                        );
                        enc_cfg.width = frame.width & !1;
                        enc_cfg.height = frame.height & !1;
                        enc_cfg.fps = f64::from(fps);
                        enc_cfg.codec = VideoCodec::H264;
                        enc_cfg.crf = 14;
                        enc_cfg.preferred_hw = true;
                        let enc = match StreamingEncoder::start(
                            enc_cfg,
                            Arc::clone(&cancel_enc_worker),
                        ) {
                            Ok(enc) => enc,
                            Err(err) => {
                                if let Some(audio) = audio_handle.take() {
                                    let _ = audio.stop();
                                }
                                return Err(err.to_string());
                            }
                        };
                        encoder = Some(enc);

                        // Start audio capture ONLY once Frame 1 has arrived so portal cancellation
                        // or setup failures never spawn or orphan parecord/pw-record processes.
                        if let Some(ref a_cfg) = audio_cfg {
                            match AudioCaptureHandle::start(a_cfg) {
                                Ok(handle) => {
                                    audio_handle = Some(handle);
                                }
                                Err(err) => {
                                    warn!(
                                        error = %err,
                                        "failed starting audio capture on first frame; continuing video-only"
                                    );
                                }
                            }
                        }
                    }

                    // Publish downscaled live PipeWire preview (~15fps, <=640px wide) off-thread.
                    let now = Instant::now();
                    let should_publish_preview = last_preview_at
                        .is_none_or(|prev| now.duration_since(prev) >= Duration::from_millis(66));
                    if should_publish_preview
                        && let Some((pw, ph, preview_rgba)) =
                            downscale_rgba_preview(&frame.rgba, frame.width, frame.height, 640)
                    {
                        last_preview_at = Some(now);
                        preview_seq = preview_seq.saturating_add(1);
                        if let Ok(mut slot) = live_preview_worker.lock() {
                            *slot = Some(LivePreviewFrame {
                                width: pw,
                                height: ph,
                                rgba: preview_rgba,
                                seq: preview_seq,
                            });
                        }
                    }

                    // Wayland PipeWire delivers damage-driven VFR frames; pace to monotonic CFR
                    // slots while borrowing `last_frame` directly (zero 8.3 MB clone per frame!).
                    let target_idx = ((frame.pts_ns as f64 / 1e9) * f64::from(fps))
                        .floor()
                        .max(0.0) as u64;
                    if let (Some(prev), Some(enc)) = (last_frame.as_deref(), encoder.as_mut()) {
                        let fill_limit =
                            frames_emitted.saturating_add(u64::from(fps).saturating_mul(2));
                        let target_fill = target_idx.min(fill_limit);
                        while frames_emitted < target_fill {
                            if let Err(err) = enc.write_frame(prev) {
                                if let Some(audio) = audio_handle.take() {
                                    let _ = audio.stop();
                                }
                                cancel_enc_worker.store(true, Ordering::SeqCst);
                                drop(encoder.take());
                                return Err(err.to_string());
                            }
                            frames_emitted += 1;
                        }
                    }
                    if frames_emitted <= target_idx {
                        if let Some(enc) = encoder.as_mut()
                            && let Err(err) = enc.write_frame(&frame.rgba)
                        {
                            if let Some(audio) = audio_handle.take() {
                                let _ = audio.stop();
                            }
                            cancel_enc_worker.store(true, Ordering::SeqCst);
                            drop(encoder.take());
                            return Err(err.to_string());
                        }
                        frames_emitted += 1;
                    }
                    last_frame = Some(frame.rgba);
                }

                Ok(RecWorkerState {
                    encoder,
                    audio_handle,
                    frames_emitted,
                    last_frame,
                })
            })
            .context("failed spawning recording encoder worker thread")?
    };

    let capture_outcome = capture_screencast_blocking(cfg, Arc::clone(stop_flag), move |frame| {
        match frame_tx.try_send(frame) {
            Ok(()) => Ok(()),
            Err(std::sync::mpsc::TrySendError::Full(_)) => {
                // Drop transient frame instead of blocking PipeWire's SHM pool.
                Ok(())
            }
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => Err(CaptureError::Callback(
                "recording encoder worker exited unexpectedly".to_owned(),
            )),
        }
    });

    // Closure dropped here -> `frame_tx` closed -> encoder thread drains remaining frames & exits.
    let worker_result = match enc_worker_handle.join() {
        Ok(res) => res,
        Err(_) => Err("recording encoder worker thread panicked".to_owned()),
    };

    let (mut encoder, audio_handle, mut frames_emitted, last_frame, worker_err) =
        match worker_result {
            Ok(state) => (
                state.encoder,
                state.audio_handle,
                state.frames_emitted,
                state.last_frame,
                None,
            ),
            Err(msg) => (None, None, 0, None, Some(msg)),
        };

    let capture_res = match capture_outcome {
        Ok(res) => res,
        Err(err) => {
            if let Some(handle) = audio_handle {
                let _ = handle.stop();
            }
            cancel_enc.store(true, Ordering::SeqCst);
            drop(encoder.take());
            if let Some(enc_msg) = worker_err {
                bail!("{enc_msg}");
            }
            return Err(err.into());
        }
    };

    if let Some(enc_msg) = worker_err {
        if let Some(handle) = audio_handle {
            let _ = handle.stop();
        }
        cancel_enc.store(true, Ordering::SeqCst);
        drop(encoder.take());
        bail!("{enc_msg}");
    }

    let audio_summary = match audio_handle {
        Some(h) => h.stop()?,
        None => AudioCaptureSummary {
            system_recorded: false,
            mic_recorded: false,
        },
    };

    if capture_res.frame_count == 0 || frames_emitted == 0 {
        cancel_enc.store(true, Ordering::SeqCst);
        drop(encoder.take());
        bail!("capture ended without receiving any video frames");
    }

    let target_total = ((capture_res.duration_ns as f64 / 1e9) * f64::from(fps))
        .round()
        .max(1.0) as u64;
    if let (Some(prev), Some(enc)) = (last_frame.as_deref(), encoder.as_mut()) {
        while frames_emitted < target_total {
            enc.write_frame(prev)?;
            frames_emitted += 1;
        }
    }
    if let Some(enc) = encoder.take() {
        enc.finish()
            .context("failed finalizing captured screen.mkv")?;
    }

    let video_non_empty = fs::metadata(&raw_video_path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false);
    if !video_non_empty {
        bail!("capture ended without producing a valid screen.mkv");
    }

    let probed = probe_media(&raw_video_path)
        .context("failed probing captured screen.mkv after recording")?;

    let source = SourceMedia {
        video_path: "media/screen.mkv".to_owned(),
        width: probed.width,
        height: probed.height,
        fps_num: probed.fps_num,
        fps_den: probed.fps_den,
        duration_ns: (probed.duration_sec * 1e9).round() as u64,
        cursor_embedded: capture_res.cursor_embedded,
        audio_system_path: audio_summary
            .system_recorded
            .then(|| "media/audio_system.wav".to_owned()),
        audio_mic_path: audio_summary
            .mic_recorded
            .then(|| "media/audio_mic.wav".to_owned()),
        webcam_path: None,
    };

    let recording_name = format!("Recording {}", Local::now().format("%H:%M"));
    let mut project = Project::new(recording_name, source);
    apply_auto_aspect_ratio(&mut project, probed.width, probed.height);
    if opts.auto_zoom.unwrap_or(true) {
        project.timeline.zoom_blocks = generate_auto_zoom_blocks(
            &capture_res.events,
            project.source.duration_ns,
            &AutoZoomConfig::default(),
        );
    }

    let bundle = ProjectBundle::create_new(bundle_dir, project, capture_res.events)?;
    bundle_cleanup.disarm();
    Ok(bundle)
}

#[cfg(not(target_os = "linux"))]
fn run_recording_worker(
    app: Arc<AppState>,
    _bundle_dir: PathBuf,
    _opts: RecordStartOpts,
    _stop_flag: Arc<AtomicBool>,
) -> std::result::Result<PathBuf, String> {
    let msg = "live recording is currently implemented for Linux Wayland/PipeWire".to_owned();
    if let Ok(mut rec) = app.recording.lock() {
        rec.is_recording = false;
        rec.started_at = None;
        rec.active_monitor = None;
        rec.active_resolution = None;
        rec.last_error = Some(msg.clone());
    }
    Err(msg)
}

fn encode_file_uri(path: &Path) -> String {
    let raw = path.as_os_str().as_encoded_bytes();
    let mut uri = String::with_capacity(raw.len() + 16);
    uri.push_str("file://");
    for &b in raw {
        let is_unreserved = b.is_ascii_alphanumeric()
            || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            uri.push(char::from(b));
        } else {
            let hi = hex_nibble(b >> 4);
            let lo = hex_nibble(b & 0x0F);
            uri.push('%');
            uri.push(hi);
            uri.push(lo);
        }
    }
    uri.push_str("\r\n");
    uri
}

const fn hex_nibble(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => '0',
    }
}

fn copy_file_uri_to_clipboard(path: &Path) -> Result<()> {
    let uri_list = encode_file_uri(path);

    #[cfg(target_os = "linux")]
    {
        // Prefer wl-copy on Wayland with null stdout/stderr so its background clipboard
        // daemon never inherits parent pipes and blocks child.wait().
        if let Ok(mut child) = Command::new("wl-copy")
            .args(["--type", "text/uri-list"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(uri_list.as_bytes())?;
                stdin.flush()?;
            }
            let status = child.wait()?;
            if status.success() {
                return Ok(());
            }
        }

        // X11 fallback via xclip if wl-copy is absent or failed.
        if let Ok(mut child) = Command::new("xclip")
            .args(["-selection", "clipboard", "-t", "text/uri-list"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(uri_list.as_bytes())?;
                stdin.flush()?;
            }
            let status = child.wait()?;
            if status.success() {
                return Ok(());
            }
        }

        bail!("failed copying file URI to clipboard (install wl-copy on Wayland or xclip on X11)");
    }

    #[cfg(target_os = "macos")]
    {
        let mut child = Command::new("pbcopy")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("failed spawning pbcopy")?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(uri_list.as_bytes())?;
            stdin.flush()?;
        }
        let status = child.wait()?;
        if !status.success() {
            bail!("pbcopy exited with non-zero status");
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = uri_list;
        bail!("clipboard file URI copy is not implemented on this platform");
    }
}
