#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
#[cfg(target_os = "linux")]
use std::time::Duration;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand, ValueEnum};
#[cfg(target_os = "linux")]
use frameline_capture::CaptureConfig;
use frameline_capture::{CaptureSourceInfo, default_backend};
#[cfg(target_os = "linux")]
use frameline_core::{AutoZoomConfig, MonitorGeometry, generate_auto_zoom_blocks};
use frameline_core::{
    AspectRatio, BackgroundStyle, CameraTrackEvaluator, GradientPreset, MouseButton, Project,
    ProjectBundle, SourceMedia, TelemetryEvent, TelemetryKind, TimelineMapper, ZoomBlock,
    ZoomSource, ZoomTarget, sample_cursor_at, smooth_telemetry_track,
};
use frameline_encode::{
    EncodeConfig, ExportPreset, RawVideoDecoder, StreamingEncoder, VideoCodec,
    generate_synthetic_quadrant_video, probe_available_hw_encoders, probe_media,
};
use frameline_render::{FrameRenderInput, StudioRenderer, compute_inner_frame_rect};
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(
    name = "frameline",
    version,
    about = "Frameline — Native Rust + wgpu screen studio & headless compositor CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliPreset {
    Web1080p,
    Crisp4k,
    CompactGif,
    Webm,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Inspect Linux Wayland portal, Hyprland monitors, GPU Vulkan adapter, and hardware encoders
    Probe {
        #[arg(long)]
        json: bool,
    },
    /// Inspect a .frameline non-destructive project bundle
    Inspect { project_dir: PathBuf },
    /// Render a .frameline bundle through the wgpu GPU compositor to MP4, WebM, or 2-pass GIF
    Render {
        project_dir: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, value_enum)]
        preset: Option<CliPreset>,
        #[arg(long)]
        width: Option<u32>,
        #[arg(long)]
        height: Option<u32>,
        #[arg(long)]
        fps: Option<f64>,
        #[arg(long)]
        software_only: bool,
        /// Optional directory to dump golden PNG keyframes (t=0.0s, mid, end)
        #[arg(long)]
        keyframes_dir: Option<PathBuf>,
    },
    /// Capture real Linux Wayland desktop via xdg-desktop-portal + PipeWire into a .frameline bundle
    Capture {
        #[arg(short, long)]
        output: PathBuf,
        #[arg(long, default_value_t = 5.0)]
        duration: f64,
        #[arg(long, default_value_t = 60)]
        fps: u32,
        #[arg(long)]
        restore_token: Option<String>,
        #[arg(long)]
        auto_zoom: bool,
        #[arg(long)]
        system_audio: bool,
        #[arg(long)]
        mic: bool,
        /// Optional immediate render target (.mp4 / .gif) right after capture completes
        #[arg(long)]
        render: Option<PathBuf>,
    },
    /// Run the automated Phase 1 validation spike (portal probe + Hyprland IPC + 5s 1080p60 wgpu + NVENC + ffprobe + pixel assertions + 600-frame RSS test)
    Spike {
        #[arg(long, default_value = "/tmp/frameline-spike")]
        out_dir: PathBuf,
        #[arg(long, default_value_t = 600)]
        stress_frames: u32,
    },
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Probe { json } => cmd_probe(json),
        Commands::Inspect { project_dir } => cmd_inspect(&project_dir),
        Commands::Render {
            project_dir,
            output,
            preset,
            width,
            height,
            fps,
            software_only,
            keyframes_dir,
        } => cmd_render(
            &project_dir,
            &output,
            preset,
            width,
            height,
            fps,
            !software_only,
            keyframes_dir.as_deref(),
        ),
        Commands::Capture {
            output,
            duration,
            fps,
            restore_token,
            auto_zoom,
            system_audio,
            mic,
            render,
        } => cmd_capture(
            &output,
            duration,
            fps,
            restore_token,
            auto_zoom,
            system_audio,
            mic,
            render.as_deref(),
        ),
        Commands::Spike {
            out_dir,
            stress_frames,
        } => cmd_spike(&out_dir, stress_frames),
    }
}

fn cmd_probe(as_json: bool) -> Result<()> {
    let backend = default_backend();
    let portal = backend
        .probe()
        .context("failed probing desktop capture backend")?;
    let renderer = StudioRenderer::new_headless(320, 180, 320, 180)
        .context("failed initializing headless wgpu renderer")?;
    let gpu = renderer.adapter_info();
    let encoders = probe_available_hw_encoders();

    if as_json {
        let payload = serde_json::json!({
            "portal": {
                "available_cursor_modes": portal.available_cursor_modes,
                "available_source_types": portal.available_source_types,
                "supports_cursor_metadata": portal.supports_cursor_metadata,
                "hyprland_ipc_available": portal.hyprland_ipc_available,
                "chosen_strategy": format!("{:?}", portal.chosen_strategy),
                "monitors": portal.monitors,
            },
            "gpu": {
                "name": gpu.name,
                "backend": gpu.backend,
                "device_type": gpu.device_type,
            },
            "encoders": encoders.iter().map(|e| e.ffmpeg_name()).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    println!("=== Frameline Environment Probe ===");
    println!(
        "GPU Adapter     : {} ({}, {})",
        gpu.name, gpu.backend, gpu.device_type
    );
    println!(
        "Encoders Ready  : {}",
        encoders
            .iter()
            .map(|e| e.ffmpeg_name())
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "Portal Caps     : cursor_modes={} (metadata={}), source_types={}",
        portal.available_cursor_modes,
        portal.supports_cursor_metadata,
        portal.available_source_types
    );
    println!(
        "Hyprland IPC    : {} | Strategy: {:?}",
        portal.hyprland_ipc_available, portal.chosen_strategy
    );
    for m in &portal.monitors {
        print_monitor(m);
    }
    Ok(())
}

fn print_monitor(m: &CaptureSourceInfo) {
    println!(
        "  Monitor {:<10} {}x{} @ ({:.0},{:.0}) scale={:.2} transform={} focused={}",
        m.name, m.width, m.height, m.x, m.y, m.scale, m.transform, m.focused
    );
}

fn cmd_inspect(project_dir: &Path) -> Result<()> {
    let bundle = ProjectBundle::load(project_dir)
        .with_context(|| format!("failed loading project bundle at {}", project_dir.display()))?;
    let p = &bundle.project;
    let video_path = bundle.video_abs_path();
    let media_probe = if video_path.exists() {
        Some(probe_media(&video_path)?)
    } else {
        None
    };
    let mapper = TimelineMapper::from_timeline(&p.timeline);

    println!("=== Frameline Project Inspect ===");
    println!("Bundle          : {}", bundle.root_dir.display());
    println!("Name / ID       : {} ({})", p.name, p.id);
    println!(
        "Source Video    : {} ({}x{} @ {:.2} fps, {:.2}s, cursor_embedded={})",
        p.source.video_path,
        p.source.width,
        p.source.height,
        p.source.fps(),
        p.source.duration_ns as f64 / 1e9,
        p.source.cursor_embedded
    );
    if let Some(mp) = media_probe {
        println!(
            "ffprobe Verified: {}x{} {} @ {:.2} fps, {:.2}s, audio={}",
            mp.width, mp.height, mp.codec_name, mp.fps(), mp.duration_sec, mp.has_audio
        );
    }
    println!(
        "Output Timeline : {:.2}s ({} cuts, {} speed segments, {} zoom blocks)",
        mapper.total_output_duration_ns() as f64 / 1e9,
        p.timeline.cuts.len(),
        p.timeline.speed_segments.len(),
        p.timeline.zoom_blocks.len()
    );
    println!("Telemetry Events: {}", bundle.events.len());
    println!(
        "Canvas          : {:?} ({}x{}), padding={:.0}%, radius={:.0}px",
        p.canvas.aspect_ratio,
        p.canvas.output_width,
        p.canvas.output_height,
        p.canvas.padding * 100.0,
        p.canvas.corner_radius_px
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn cmd_render(
    project_dir: &Path,
    output: &Path,
    preset: Option<CliPreset>,
    width_override: Option<u32>,
    height_override: Option<u32>,
    fps_override: Option<f64>,
    preferred_hw: bool,
    keyframes_dir: Option<&Path>,
) -> Result<()> {
    let mut bundle = ProjectBundle::load(project_dir)
        .with_context(|| format!("failed loading bundle at {}", project_dir.display()))?;

    let (codec, preset_w, preset_h, preset_fps, crf) = match preset {
        Some(CliPreset::Web1080p) => {
            let p = ExportPreset::Web1080p;
            let (w, h) = p.recommended_dimensions();
            (
                p.recommended_codec(),
                Some(w),
                Some(h),
                Some(p.recommended_fps()),
                p.recommended_crf(),
            )
        }
        Some(CliPreset::Crisp4k) => {
            let p = ExportPreset::Crisp4k;
            let (w, h) = p.recommended_dimensions();
            (
                p.recommended_codec(),
                Some(w),
                Some(h),
                Some(p.recommended_fps()),
                p.recommended_crf(),
            )
        }
        Some(CliPreset::CompactGif) => {
            let p = ExportPreset::CompactGif;
            let (w, h) = p.recommended_dimensions();
            (
                p.recommended_codec(),
                Some(w),
                Some(h),
                Some(p.recommended_fps()),
                p.recommended_crf(),
            )
        }
        Some(CliPreset::Webm) => (VideoCodec::Vp9, None, None, None, 24),
        None => {
            let ext = output
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("mp4")
                .to_ascii_lowercase();
            let codec = match ext.as_str() {
                "gif" => VideoCodec::Gif,
                "webm" => VideoCodec::Vp9,
                _ => VideoCodec::H264,
            };
            (codec, None, None, None, 18)
        }
    };

    let out_w = width_override
        .or(preset_w)
        .unwrap_or(bundle.project.canvas.output_width)
        & !1;
    let out_h = height_override
        .or(preset_h)
        .unwrap_or(bundle.project.canvas.output_height)
        & !1;
    let out_fps = fps_override
        .or(preset_fps)
        .unwrap_or_else(|| bundle.project.source.fps())
        .clamp(10.0, 120.0);

    bundle.project.canvas.output_width = out_w;
    bundle.project.canvas.output_height = out_h;

    let summary = render_bundle_to_file(
        &bundle,
        output,
        out_w,
        out_h,
        out_fps,
        codec,
        crf,
        preferred_hw,
        keyframes_dir,
        &[],
    )?;

    println!(
        "Rendered {} frames to {} using {} in {:.2}s ({:.1} fps, {:.2} MB)",
        summary.frames_written,
        summary.output_path.display(),
        summary.encoder_used,
        summary.elapsed_sec,
        summary.avg_fps,
        summary.file_size_bytes as f64 / (1024.0 * 1024.0)
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn render_bundle_to_file(
    bundle: &ProjectBundle,
    output: &Path,
    out_w: u32,
    out_h: u32,
    out_fps: f64,
    codec: VideoCodec,
    crf: u8,
    preferred_hw: bool,
    keyframes_dir: Option<&Path>,
    keyframe_timestamps_ms: &[u64],
) -> Result<frameline_encode::EncodeSummary> {
    let project = &bundle.project;
    let video_path = bundle.video_abs_path();
    if !video_path.exists() {
        bail!("source video does not exist: {}", video_path.display());
    }

    let mut decoder = RawVideoDecoder::open(&video_path, None, None, None)
        .with_context(|| format!("failed opening decoder for {}", video_path.display()))?;
    let src_w = decoder.width();
    let src_h = decoder.height();
    let src_fps = decoder.probe.fps().max(1.0);

    let mapper = TimelineMapper::from_timeline(&project.timeline);
    let total_out_ns = mapper.total_output_duration_ns();
    if total_out_ns == 0 {
        bail!("timeline output duration is zero");
    }
    let total_out_frames = ((total_out_ns as f64 / 1e9) * out_fps).round().max(1.0) as u64;
    let frame_dur_ns = (1e9 / out_fps).round() as u64;

    let smoothed_cursor = smooth_telemetry_track(
        &bundle.events,
        &project.cursor,
        120.0,
        project.source.duration_ns.max(total_out_ns),
    );
    let inner_rect = compute_inner_frame_rect(out_w, out_h, src_w, src_h, project.canvas.padding);
    let inner_aspect = if inner_rect[3] > 0.0 {
        inner_rect[2] / inner_rect[3]
    } else {
        out_w as f32 / out_h as f32
    };
    let camera_eval = CameraTrackEvaluator::build(project, &smoothed_cursor, inner_aspect);

    let mut renderer = StudioRenderer::new_headless(out_w, out_h, src_w, src_h)
        .context("failed creating StudioRenderer")?;

    let mut enc_cfg = EncodeConfig::from_preset(ExportPreset::Custom, output.to_path_buf());
    enc_cfg.width = out_w;
    enc_cfg.height = out_h;
    enc_cfg.fps = out_fps;
    enc_cfg.codec = codec;
    enc_cfg.crf = crf;
    enc_cfg.preferred_hw = preferred_hw;
    enc_cfg.total_frames = total_out_frames;
    enc_cfg.apply_audio_mix(&project.audio);
    if let Some(sys) = &project.source.audio_system_path {
        let p = bundle.root_dir.join(sys);
        if p.exists() {
            enc_cfg.audio_system_path = Some(p);
        }
    }
    if let Some(mic) = &project.source.audio_mic_path {
        let p = bundle.root_dir.join(mic);
        if p.exists() {
            enc_cfg.audio_mic_path = Some(p);
        }
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let mut encoder =
        StreamingEncoder::start(enc_cfg, cancel).context("failed starting StreamingEncoder")?;

    if let Some(kf_dir) = keyframes_dir {
        fs::create_dir_all(kf_dir)?;
    }

    let mut src_rgba = Vec::with_capacity((src_w as usize) * (src_h as usize) * 4);
    let mut out_rgba = Vec::with_capacity((out_w as usize) * (out_h as usize) * 4);
    let mut current_src_frame_idx: i64 = -1;
    let mut decoder_eof = false;

    let mut saved_kf_flags = vec![false; keyframe_timestamps_ms.len()];

    for out_idx in 0..total_out_frames {
        let out_ns = out_idx.saturating_mul(frame_dur_ns);
        let mapped = mapper
            .map_output_to_source(out_ns)
            .ok_or_else(|| anyhow!("failed mapping output timestamp {out_ns}ns"))?;
        let desired_src_idx = ((mapped.src_ns as f64 / 1e9) * src_fps).floor().max(0.0) as i64;

        while !decoder_eof && current_src_frame_idx < desired_src_idx {
            if decoder.read_next_frame(&mut src_rgba)? {
                current_src_frame_idx += 1;
            } else {
                decoder_eof = true;
            }
        }
        if src_rgba.is_empty() {
            bail!("source decoder yielded 0 frames");
        }

        let camera = camera_eval.sample_frame(
            mapped.src_ns,
            frame_dur_ns,
            project.camera.motion_blur.shutter_angle,
        );
        let cursor = sample_cursor_at(&smoothed_cursor, mapped.src_ns);

        let active_keystroke = active_keystroke_label(&bundle.events, mapped.src_ns);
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

        renderer.render_frame_into(&input, &mut out_rgba)?;
        encoder.write_frame(&out_rgba)?;

        if let Some(kf_dir) = keyframes_dir {
            let out_ms = out_ns / 1_000_000;
            for (k_i, &target_ms) in keyframe_timestamps_ms.iter().enumerate() {
                if !saved_kf_flags[k_i] && out_ms >= target_ms {
                    let kf_path = kf_dir.join(format!("keyframe_{target_ms:04}ms.png"));
                    StudioRenderer::save_rgba_png(&kf_path, out_w, out_h, &out_rgba)?;
                    saved_kf_flags[k_i] = true;
                }
            }
        }
    }

    let summary = encoder.finish()?;
    Ok(summary)
}

fn active_keystroke_label(events: &[TelemetryEvent], t_ns: u64) -> Option<String> {
    const DISPLAY_NS: u64 = 1_200_000_000;
    events
        .iter()
        .rev()
        .find_map(|ev| match &ev.kind {
            TelemetryKind::KeyPress { label, .. }
                if ev.t_ns <= t_ns && t_ns.saturating_sub(ev.t_ns) <= DISPLAY_NS =>
            {
                Some(label.clone())
            }
            _ => None,
        })
}

#[cfg(target_os = "linux")]
#[allow(clippy::too_many_arguments)]
fn cmd_capture(
    output_bundle_dir: &Path,
    duration_sec: f64,
    fps: u32,
    restore_token: Option<String>,
    auto_zoom: bool,
    system_audio: bool,
    mic: bool,
    render_out: Option<&Path>,
) -> Result<()> {
    let media_dir = output_bundle_dir.join("media");
    fs::create_dir_all(&media_dir)?;
    let raw_video_path = media_dir.join("screen.mkv");
    let sys_audio_path = system_audio.then(|| media_dir.join("audio_system.wav"));
    let mic_audio_path = mic.then(|| media_dir.join("audio_mic.wav"));

    let cfg = CaptureConfig {
        fps,
        duration_sec: Some(duration_sec),
        restore_token,
        prefer_hidden_cursor: true,
        capture_system_audio: system_audio,
        capture_mic: mic,
        ..CaptureConfig::default()
    };

    let stop = Arc::new(AtomicBool::new(false));
    let cancel_enc = Arc::new(AtomicBool::new(false));
    struct PacedCaptureState {
        encoder: Option<StreamingEncoder>,
        frames_emitted: u64,
        last_frame: Option<Vec<u8>>,
    }
    let state_slot: Arc<std::sync::Mutex<PacedCaptureState>> =
        Arc::new(std::sync::Mutex::new(PacedCaptureState {
            encoder: None,
            frames_emitted: 0,
            last_frame: None,
        }));
    let state_cb = Arc::clone(&state_slot);
    let raw_path_clone = raw_video_path.clone();

    let audio_handle = if system_audio || mic {
        Some(frameline_capture::AudioCaptureHandle::start(
            &frameline_capture::AudioCaptureConfig {
                system_output: sys_audio_path.clone(),
                mic_output: mic_audio_path.clone(),
            },
        )?)
    } else {
        None
    };

    println!(
        "Starting Wayland PipeWire capture ({duration_sec:.1}s @ {fps}fps, sys_audio={system_audio}, mic={mic}) — approve source in desktop picker if prompted..."
    );

    let capture_res = frameline_capture::capture_screencast_blocking(
        cfg,
        Arc::clone(&stop),
        move |frame| {
            let mut st = state_cb
                .lock()
                .map_err(|_| frameline_capture::CaptureError::Callback("capture state mutex poisoned".into()))?;
            if st.encoder.is_none() {
                let mut enc_cfg =
                    EncodeConfig::from_preset(ExportPreset::Custom, raw_path_clone.clone());
                enc_cfg.width = frame.width;
                enc_cfg.height = frame.height;
                enc_cfg.fps = f64::from(fps);
                enc_cfg.codec = VideoCodec::H264;
                enc_cfg.crf = 14; // Near-lossless archival master for non-destructive editing
                enc_cfg.preferred_hw = true;
                let enc = StreamingEncoder::start(enc_cfg, Arc::clone(&cancel_enc))
                    .map_err(|e| frameline_capture::CaptureError::Callback(e.to_string()))?;
                st.encoder = Some(enc);
            }

            // Wayland PipeWire streams are damage-driven VFR: duplicate the previous frame
            // for elapsed CFR slots so video duration stays 100% locked to monotonic telemetry & audio.
            let target_idx = ((frame.pts_ns as f64 / 1e9) * f64::from(fps)).floor().max(0.0) as u64;
            if let Some(prev) = st.last_frame.clone() {
                let fill_limit = st.frames_emitted.saturating_add(u64::from(fps).saturating_mul(2));
                let target_fill = target_idx.min(fill_limit);
                while st.frames_emitted < target_fill {
                    if let Some(enc) = st.encoder.as_mut() {
                        enc.write_frame(&prev)
                            .map_err(|e| frameline_capture::CaptureError::Callback(e.to_string()))?;
                    }
                    st.frames_emitted += 1;
                }
            }

            if st.frames_emitted <= target_idx {
                if let Some(enc) = st.encoder.as_mut() {
                    enc.write_frame(&frame.rgba)
                        .map_err(|e| frameline_capture::CaptureError::Callback(e.to_string()))?;
                }
                st.frames_emitted += 1;
            }
            st.last_frame = Some(frame.rgba);
            Ok(())
        },
    )?;

    let audio_summary = match audio_handle {
        Some(h) => h.stop()?,
        None => frameline_capture::AudioCaptureSummary {
            system_recorded: false,
            mic_recorded: false,
        },
    };

    {
        let mut st = state_slot
            .lock()
            .map_err(|_| anyhow!("capture state mutex poisoned while finishing"))?;
        let target_total = ((capture_res.duration_ns as f64 / 1e9) * f64::from(fps))
            .round()
            .max(1.0) as u64;
        if let Some(prev) = st.last_frame.clone() {
            while st.frames_emitted < target_total {
                if let Some(enc) = st.encoder.as_mut() {
                    enc.write_frame(&prev)?;
                }
                st.frames_emitted += 1;
            }
        }
        if let Some(enc) = st.encoder.take() {
            enc.finish()
                .context("failed finalizing captured screen.mkv")?;
        }
    }

    let probed = probe_media(&raw_video_path)
        .context("failed probing captured raw screen.mkv after recording")?;

    let source = SourceMedia {
        video_path: "media/screen.mkv".to_string(),
        width: probed.width,
        height: probed.height,
        fps_num: probed.fps_num,
        fps_den: probed.fps_den,
        duration_ns: (probed.duration_sec * 1e9).round() as u64,
        cursor_embedded: capture_res.cursor_embedded,
        audio_system_path: audio_summary
            .system_recorded
            .then(|| "media/audio_system.wav".to_string()),
        audio_mic_path: audio_summary
            .mic_recorded
            .then(|| "media/audio_mic.wav".to_string()),
        webcam_path: None,
    };
    let mut project = Project::new("Wayland Capture", source);
    if auto_zoom {
        project.timeline.zoom_blocks = generate_auto_zoom_blocks(
            &capture_res.events,
            project.source.duration_ns,
            &AutoZoomConfig::default(),
        );
    }
    let bundle = ProjectBundle::create_new(output_bundle_dir, project, capture_res.events)?;
    println!(
        "Saved .frameline bundle: {} ({} frames, {} telemetry events, strategy={:?})",
        bundle.root_dir.display(),
        capture_res.frame_count,
        bundle.events.len(),
        capture_res.strategy
    );
    if let Some(tok) = capture_res.restore_token {
        println!("Portal restore_token: {tok}");
    }

    if let Some(render_target) = render_out {
        let sum = render_bundle_to_file(
            &bundle,
            render_target,
            1920,
            1080,
            60.0,
            VideoCodec::H264,
            18,
            true,
            None,
            &[],
        )?;
        println!(
            "Rendered captured project to {} ({} frames @ {:.1} fps via {})",
            sum.output_path.display(),
            sum.frames_written,
            sum.avg_fps,
            sum.encoder_used
        );
    }

    Ok(())
}

#[cfg(not(target_os = "linux"))]
#[allow(clippy::too_many_arguments)]
fn cmd_capture(
    _output_bundle_dir: &Path,
    _duration_sec: f64,
    _fps: u32,
    _restore_token: Option<String>,
    _auto_zoom: bool,
    _system_audio: bool,
    _mic: bool,
    _render_out: Option<&Path>,
) -> Result<()> {
    bail!("live capture CLI is currently implemented for Linux Wayland/PipeWire")
}

fn read_process_rss_kb() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb_str = rest.split_whitespace().next()?;
            return kb_str.parse::<u64>().ok();
        }
    }
    None
}

fn read_png_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>)> {
    let file = fs::File::open(path)?;
    let decoder = png::Decoder::new(file);
    let mut reader = decoder.read_info()?;
    let mut buf = vec![0_u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    Ok((info.width, info.height, buf))
}

fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

fn cmd_spike(out_dir: &Path, stress_frames: u32) -> Result<()> {
    println!("=== Frameline Phase 1 Validation Spike ===");
    fs::create_dir_all(out_dir)?;

    // 1. Non-modal portal + Hyprland IPC + GPU + encoder probe
    let backend = default_backend();
    let portal = backend.probe()?;
    let encoders = probe_available_hw_encoders();
    println!(
        "[1/5] Portal Probe: cursor_modes={} (metadata={}), hyprland_ipc={}, strategy={:?}, encoders={:?}",
        portal.available_cursor_modes,
        portal.supports_cursor_metadata,
        portal.hyprland_ipc_available,
        portal.chosen_strategy,
        encoders.iter().map(|e| e.ffmpeg_name()).collect::<Vec<_>>()
    );

    // 2. Live Hyprland IPC cursor telemetry verification (0.3s @ 120Hz)
    #[cfg(target_os = "linux")]
    if portal.hyprland_ipc_available {
        let mon = portal
            .monitors
            .iter()
            .find(|m| m.focused)
            .or_else(|| portal.monitors.first())
            .map(CaptureSourceInfo::to_monitor_geometry)
            .unwrap_or(MonitorGeometry {
                x: 0.0,
                y: 0.0,
                physical_width: 1920,
                physical_height: 1080,
                scale: 1.0,
                transform: 0,
            });
        let live_samples = frameline_capture::hyprland_ipc::sample_cursor_for_duration(
            mon,
            Duration::from_millis(300),
            120,
        )?;
        let first = live_samples
            .first()
            .map(|e| (e.x, e.y, e.visible))
            .unwrap_or((0.0, 0.0, false));
        println!(
            "[2/5] Live Hyprland IPC 120Hz Telemetry: captured {} samples in 300ms (first UV=({:.3}, {:.3}), visible={})",
            live_samples.len(),
            first.0,
            first.1,
            first.2
        );
    } else {
        println!("[2/5] Hyprland IPC unavailable on this host — skipped live cursor sample");
    }

    // 3. Build 5-second 1920x1080@60fps synthetic .frameline project with spring zoom on upper-right Green quadrant
    let bundle_dir = out_dir.join("spike.frameline");
    fs::create_dir_all(bundle_dir.join("media"))?;
    let src_video = bundle_dir.join("media").join("screen.mkv");
    generate_synthetic_quadrant_video(&src_video, 1920, 1080, 60, 5.0)?;
    let src_probe = probe_media(&src_video)?;

    // Build smooth cursor trajectory moving to (0.75, 0.25) and clicking at t=1.0s
    let mut events = Vec::new();
    for i in 0..=600_u64 {
        let t_ns = i * 8_333_333; // 120 Hz over 5s
        let t_sec = t_ns as f32 / 1e9;
        let (x, y) = if t_sec < 0.8 {
            let f = t_sec / 0.8;
            (0.25 + 0.50 * f, 0.70 - 0.45 * f)
        } else if t_sec < 3.0 {
            (0.75, 0.25)
        } else {
            let f = ((t_sec - 3.0) / 1.0).clamp(0.0, 1.0);
            (0.75 - 0.25 * f, 0.25 + 0.25 * f)
        };
        events.push(TelemetryEvent::pointer_move(t_ns, x, y, true));
    }
    events.push(TelemetryEvent::mouse_down(
        1_000_000_000,
        0.75,
        0.25,
        MouseButton::Left,
    ));
    events.push(TelemetryEvent::mouse_up(
        1_120_000_000,
        0.75,
        0.25,
        MouseButton::Left,
    ));
    events.sort_by_key(|e| e.t_ns);

    let source = SourceMedia {
        video_path: "media/screen.mkv".to_string(),
        width: src_probe.width,
        height: src_probe.height,
        fps_num: src_probe.fps_num,
        fps_den: src_probe.fps_den,
        duration_ns: 5_000_000_000,
        cursor_embedded: false,
        audio_system_path: None,
        audio_mic_path: None,
        webcam_path: None,
    };
    let mut project = Project::new("Frameline Validation Spike", source);
    project.canvas.background = BackgroundStyle::Gradient {
        preset: GradientPreset::AlpineSlate,
    };
    project.canvas.aspect_ratio = AspectRatio::Ratio16x9;
    project.timeline.zoom_blocks = vec![ZoomBlock {
        id: Uuid::new_v4(),
        start_ns: 900_000_000,
        end_ns: 2_800_000_000,
        scale: 2.2,
        target: ZoomTarget::Fixed { x: 0.75, y: 0.25 },
        preset: frameline_core::SpringPreset::Smooth,
        source: ZoomSource::Auto,
    }];

    let bundle = ProjectBundle::create_new(&bundle_dir, project, events)?;

    // 4. Render 5s 1920x1080@60fps via wgpu + NVENC + dump keyframes
    let out_mp4 = out_dir.join("spike_out.mp4");
    let kf_dir = out_dir.join("keyframes");
    let kf_times = [0_u64, 1150, 1800, 4500];
    let summary = render_bundle_to_file(
        &bundle,
        &out_mp4,
        1920,
        1080,
        60.0,
        VideoCodec::H264,
        18,
        true,
        Some(&kf_dir),
        &kf_times,
    )?;

    let out_probe = probe_media(&out_mp4)?;
    println!(
        "[3/5] GPU Render + Export: {} frames -> {} ({}x{} {} @ {:.2}fps, {:.2}s, encoder={}, avg_fps={:.1}, {:.2} MB)",
        summary.frames_written,
        out_mp4.display(),
        out_probe.width,
        out_probe.height,
        out_probe.codec_name,
        out_probe.fps(),
        out_probe.duration_sec,
        summary.encoder_used,
        summary.avg_fps,
        summary.file_size_bytes as f64 / (1024.0 * 1024.0)
    );

    // Mathematical assertions on ffprobe & golden keyframes
    if out_probe.width != 1920 || out_probe.height != 1080 {
        bail!("expected 1920x1080 output, got {}x{}", out_probe.width, out_probe.height);
    }
    if (out_probe.fps() - 60.0).abs() > 1.0 {
        bail!("expected ~60fps output, got {:.2}", out_probe.fps());
    }
    if (out_probe.duration_sec - 5.0).abs() > 0.25 {
        bail!("expected ~5.0s duration, got {:.2}s", out_probe.duration_sec);
    }

    // Verify keyframe pixels mathematically:
    // t=0ms (unzoomed): outer corner (10,10) is studio backdrop; upper-left of inner frame is Red; upper-right is Green
    let (w0, h0, kf0) = read_png_rgba(&kf_dir.join("keyframe_0000ms.png"))?;
    let corner0 = pixel_at(&kf0, w0, 10, 10);
    let tl0 = pixel_at(&kf0, w0, w0 / 3, h0 / 3);
    let tr0 = pixel_at(&kf0, w0, (w0 * 2) / 3, h0 / 3);
    if !(tl0[0] > 160 && tl0[1] < 90) {
        bail!("t=0ms upper-left inner pixel expected Red quadrant, got {tl0:?}");
    }
    if !(tr0[1] > 160 && tr0[0] < 90) {
        bail!("t=0ms upper-right inner pixel expected Green quadrant, got {tr0:?}");
    }
    if !(corner0[2] > corner0[0] && corner0[1] < 140) {
        bail!("t=0ms outer corner expected AlpineSlate backdrop, got {corner0:?}");
    }

    // t=1800ms (zoomed 2.2x centered on (0.75, 0.25) = Green quadrant):
    // Sample slightly off-center (w/2 + 60, h/2 + 60) to avoid the crisp cursor right at center!
    let (w18, h18, kf18) = read_png_rgba(&kf_dir.join("keyframe_1800ms.png"))?;
    let zoomed_px = pixel_at(&kf18, w18, w18 / 2 + 60, h18 / 2 + 60);
    if !(zoomed_px[1] > 160 && zoomed_px[0] < 90 && zoomed_px[2] < 90) {
        bail!("t=1800ms zoomed center-offset expected Green quadrant, got {zoomed_px:?}");
    }

    // t=4500ms (zoomed back out to 1.0x): upper-left inner pixel must be Red again!
    let (w45, h45, kf45) = read_png_rgba(&kf_dir.join("keyframe_4500ms.png"))?;
    let tl45 = pixel_at(&kf45, w45, w45 / 3, h45 / 3);
    if !(tl45[0] > 160 && tl45[1] < 90) {
        bail!("t=4500ms unzoomed upper-left expected Red quadrant again, got {tl45:?}");
    }

    println!(
        "[4/5] Golden Keyframe Pixel Assertions: PASS (t=0s backdrop={corner0:?} TL={tl0:?} TR={tr0:?} | t=1.8s zoomed={zoomed_px:?} | t=4.5s TL={tl45:?})"
    );

    // 5. GPU Memory Stability Stress Test (600+ frames headless loop)
    let mut stress_renderer = StudioRenderer::new_headless(1280, 720, 1280, 720)?;
    let dummy_src = vec![42_u8; 1280 * 720 * 4];
    let mut dummy_out = Vec::with_capacity(1280 * 720 * 4);
    let stress_input = FrameRenderInput {
        src_rgba: &dummy_src,
        src_width: 1280,
        src_height: 720,
        camera: frameline_core::CameraFrameSample {
            current: frameline_core::CameraState::default(),
            prev_shutter: frameline_core::CameraState::default(),
            next_shutter: frameline_core::CameraState::default(),
        },
        cursor: frameline_core::SmoothedCursorSample::default(),
        canvas: &bundle.project.canvas,
        motion_blur: &bundle.project.camera.motion_blur,
        cursor_config: &bundle.project.cursor,
        is_export: false,
    };

    // Warmup 10 frames before measuring RSS baseline
    for _ in 0..10 {
        stress_renderer.render_frame_into(&stress_input, &mut dummy_out)?;
    }
    let rss_start_kb = read_process_rss_kb().unwrap_or(0);
    let t0 = Instant::now();
    for _ in 0..stress_frames {
        stress_renderer.render_frame_into(&stress_input, &mut dummy_out)?;
    }
    let stress_sec = t0.elapsed().as_secs_f64();
    let rss_end_kb = read_process_rss_kb().unwrap_or(0);
    let rss_delta_mb = (rss_end_kb as f64 - rss_start_kb as f64) / 1024.0;
    println!(
        "[5/5] GPU Stress Test ({stress_frames} frames @ 720p): {:.1} fps ({:.2} ms/frame) | RSS start={:.1} MB, end={:.1} MB (delta={:+.2} MB)",
        f64::from(stress_frames) / stress_sec.max(1e-6),
        (stress_sec * 1000.0) / f64::from(stress_frames.max(1)),
        rss_start_kb as f64 / 1024.0,
        rss_end_kb as f64 / 1024.0,
        rss_delta_mb
    );

    if rss_delta_mb > 32.0 {
        bail!("detected potential memory leak in GPU render loop: RSS grew by {rss_delta_mb:.2} MB");
    }

    println!("=== SPIKE PASSED 100% ===");
    Ok(())
}
