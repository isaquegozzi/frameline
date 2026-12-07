use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result};
use frameline_core::project::CURRENT_SCHEMA_VERSION;
use frameline_core::{
    AutoZoomConfig, BackgroundStyle, CursorKind, GradientPreset, MouseButton, Project,
    ProjectBundle, SourceMedia, TelemetryEvent, TelemetryKind, generate_auto_zoom_blocks,
};
use frameline_encode::{EncodeConfig, StreamingEncoder, VideoCodec, probe_media};
use tracing::{info, warn};

const DEMO_WIDTH: u32 = 1280;
const DEMO_HEIGHT: u32 = 720;
const DEMO_FPS: u32 = 60;
const DEMO_DURATION_SEC: f64 = 5.0;
const DEMO_TOTAL_FRAMES: u64 = 300;
const DEMO_DURATION_NS: u64 = 5_000_000_000;

/// Loads an initial ready-to-edit `.frameline` project bundle so the Studio always launches
/// with real GPU-rendered `wgpu` footage.
///
/// Resolution order:
/// 1. Explicit `FRAMELINE_PROJECT` or `FRAMELINE_BUNDLE` environment variable if valid.
/// 2. Most recent valid user recording in `~/Videos/Frameline/*.frameline`.
/// 3. Cached synthesized IDE studio demo bundle (5s 1280x720@60fps with cursor + clicks + auto-zoom).
/// 4. Synthesize the studio demo bundle once on first launch.
/// 5. Fallback to `/tmp/frameline-spike/spike.frameline` if present.
pub fn load_or_create_initial_bundle() -> Result<ProjectBundle> {
    for env_key in ["FRAMELINE_PROJECT", "FRAMELINE_BUNDLE"] {
        if let Some(raw) = env::var_os(env_key) {
            let path = PathBuf::from(raw);
            if path.exists() {
                match ProjectBundle::load(&path) {
                    Ok(bundle) if is_non_empty_file(&bundle.video_abs_path()) => {
                        info!(path = %path.display(), env_key, "loaded initial bundle from env");
                        return Ok(bundle);
                    }
                    Ok(_) => {
                        warn!(path = %path.display(), "env bundle missing or empty source video");
                    }
                    Err(err) => {
                        warn!(path = %path.display(), error = %err, "failed loading env bundle");
                    }
                }
            }
        }
    }

    if let Some(bundle) = load_most_recent_user_recording() {
        info!(
            path = %bundle.root_dir.display(),
            "loaded most recent user recording bundle on startup"
        );
        return Ok(bundle);
    }

    load_or_create_demo_bundle()
}

/// Loads the cached Studio Demo bundle, synthesizing it once if missing, or falls back to
/// `/tmp/frameline-spike/spike.frameline` if synthesis is unavailable.
pub fn load_or_create_demo_bundle() -> Result<ProjectBundle> {
    let demo_dir = default_demo_bundle_dir();
    if let Ok(bundle) = ProjectBundle::load(&demo_dir)
        && is_non_empty_file(&bundle.video_abs_path())
    {
        info!(path = %demo_dir.display(), "loaded cached studio demo bundle");
        return Ok(bundle);
    }

    match synthesize_studio_demo_bundle(&demo_dir) {
        Ok(bundle) => {
            info!(path = %demo_dir.display(), "synthesized studio IDE demo bundle");
            return Ok(bundle);
        }
        Err(err) => {
            warn!(error = %err, "failed synthesizing IDE demo bundle; trying spike fallback");
        }
    }

    let spike_dir = PathBuf::from("/tmp/frameline-spike/spike.frameline");
    if spike_dir.exists() {
        let bundle = ProjectBundle::load(&spike_dir)
            .with_context(|| format!("failed loading fallback bundle {}", spike_dir.display()))?;
        info!(path = %spike_dir.display(), "loaded fallback spike bundle");
        return Ok(bundle);
    }

    Err(anyhow::anyhow!(
        "failed to synthesize demo bundle and no fallback bundle found"
    ))
}

/// Returns the default user recordings library directory (`~/Videos/Frameline`).
pub fn default_recordings_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|home| PathBuf::from(home).join("Videos").join("Frameline"))
}

/// Returns the cached Studio Demo bundle path (`studio-demo-v1.frameline`).
pub fn default_demo_bundle_dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CACHE_HOME") {
        let base = PathBuf::from(xdg);
        if !base.as_os_str().is_empty() {
            return base.join("frameline").join("studio-demo-v1.frameline");
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let base = PathBuf::from(home);
        if !base.as_os_str().is_empty() {
            return base
                .join(".cache")
                .join("frameline")
                .join("studio-demo-v1.frameline");
        }
    }
    env::temp_dir().join("frameline-studio-demo-v1.frameline")
}

/// Reads and validates a `.frameline` bundle's `project.json` without parsing telemetry.
/// Returns `Some(Project)` only if `project.json` is valid and `media/screen.mkv` exists with size > 0.
pub fn read_bundle_project_if_valid(bundle_dir: &Path) -> Option<Project> {
    if !bundle_dir.is_dir() {
        return None;
    }
    if bundle_dir.extension().and_then(|e| e.to_str()) != Some("frameline") {
        return None;
    }

    let screen_mkv = bundle_dir.join("media").join("screen.mkv");
    if !is_non_empty_file(&screen_mkv) {
        return None;
    }

    let project_json = ProjectBundle::project_json_path(bundle_dir);
    let raw = fs::read_to_string(&project_json).ok()?;
    let project: Project = serde_json::from_str(&raw).ok()?;
    if project.schema_version > CURRENT_SCHEMA_VERSION {
        return None;
    }

    let source_video = bundle_dir.join(&project.source.video_path);
    if !is_non_empty_file(&source_video) {
        return None;
    }

    Some(project)
}

/// Scans `~/Videos/Frameline/*.frameline` and returns all valid user recordings sorted newest-first.
pub fn list_user_recording_bundles() -> Vec<(PathBuf, Project)> {
    let Some(dir) = default_recordings_dir() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };

    let mut bundles = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if let Some(project) = read_bundle_project_if_valid(&path) {
            bundles.push((path, project));
        }
    }

    bundles.sort_by(|a, b| b.1.created_at.cmp(&a.1.created_at).then_with(|| b.0.cmp(&a.0)));
    bundles
}

/// Loads the newest valid user recording bundle from `~/Videos/Frameline/*.frameline`.
pub fn load_most_recent_user_recording() -> Option<ProjectBundle> {
    for (path, _) in list_user_recording_bundles() {
        match ProjectBundle::load(&path) {
            Ok(bundle) if is_non_empty_file(&bundle.video_abs_path()) => {
                return Some(bundle);
            }
            Ok(_) => {
                warn!(path = %path.display(), "skipping recording bundle with missing/empty video");
            }
            Err(err) => {
                warn!(path = %path.display(), error = %err, "skipping unreadable recording bundle");
            }
        }
    }
    None
}

fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_file() && meta.len() > 0)
        .unwrap_or(false)
}

/// Synthesizes a 5-second `1280x720@60fps` developer IDE screen-recording demo bundle with
/// realistic dark-mode UI chrome, syntax-highlighted code lines, live terminal output,
/// command palette reveal (`Ctrl + K`), smooth 120 Hz cursor telemetry, clicks, and auto-zoom.
pub fn synthesize_studio_demo_bundle(bundle_dir: &Path) -> Result<ProjectBundle> {
    let media_dir = bundle_dir.join("media");
    fs::create_dir_all(&media_dir)
        .with_context(|| format!("failed creating {}", media_dir.display()))?;

    let video_path = media_dir.join("screen.mkv");
    encode_ide_demo_video(&video_path)?;

    let probed = probe_media(&video_path)
        .with_context(|| format!("failed probing synthesized demo {}", video_path.display()))?;

    let duration_ns = if probed.duration_sec > 0.1 {
        (probed.duration_sec * 1e9).round() as u64
    } else {
        DEMO_DURATION_NS
    };

    let source = SourceMedia {
        video_path: "media/screen.mkv".to_owned(),
        width: probed.width,
        height: probed.height,
        fps_num: if probed.fps_num > 0 {
            probed.fps_num
        } else {
            DEMO_FPS
        },
        fps_den: if probed.fps_den > 0 {
            probed.fps_den
        } else {
            1
        },
        duration_ns,
        cursor_embedded: false,
        audio_system_path: None,
        audio_mic_path: None,
        webcam_path: None,
    };

    let events = build_demo_telemetry();
    let mut project = Project::new("Frameline Studio Demo", source);
    project.canvas.background = BackgroundStyle::Gradient {
        preset: GradientPreset::AlpineSlate,
    };
    project.canvas.padding = 0.08;
    project.canvas.corner_radius_px = 18.0;
    project.canvas.shadow_opacity = 0.55;
    project.canvas.shadow_blur_px = 42.0;
    project.canvas.shadow_offset_y_px = 16.0;
    project.cursor.enabled = true;
    project.cursor.scale = 1.35;
    project.cursor.click_ripple = true;
    project.cursor.velocity_tilt = true;

    project.timeline.zoom_blocks =
        generate_auto_zoom_blocks(&events, duration_ns, &AutoZoomConfig::default());

    let bundle = ProjectBundle::create_new(bundle_dir, project, events)
        .with_context(|| format!("failed saving demo bundle at {}", bundle_dir.display()))?;
    Ok(bundle)
}

fn encode_ide_demo_video(output_path: &Path) -> Result<()> {
    let config = EncodeConfig {
        width: DEMO_WIDTH,
        height: DEMO_HEIGHT,
        fps: f64::from(DEMO_FPS),
        codec: VideoCodec::H264,
        crf: 18,
        preferred_hw: true,
        output_path: output_path.to_path_buf(),
        total_frames: DEMO_TOTAL_FRAMES,
        audio_system_path: None,
        audio_mic_path: None,
        mic_gain_db: 0.0,
        system_gain_db: 0.0,
        mic_muted: false,
        system_muted: false,
    };

    let frame_len = config.frame_byte_len()?;
    let base_frame = build_ide_base_frame(DEMO_WIDTH, DEMO_HEIGHT, frame_len);
    let mut frame = vec![0_u8; frame_len];

    let cancel = Arc::new(AtomicBool::new(false));
    let mut encoder = StreamingEncoder::start(config, cancel)
        .context("failed starting encoder for synthetic studio demo")?;

    for idx in 0..DEMO_TOTAL_FRAMES {
        frame.copy_from_slice(&base_frame);
        let t_sec = (idx as f64) / f64::from(DEMO_FPS);
        draw_dynamic_ide_overlays(&mut frame, DEMO_WIDTH, DEMO_HEIGHT, t_sec, idx);
        let _ = encoder.write_frame(&frame)?;
    }

    let _ = encoder.finish()?;
    Ok(())
}

fn build_demo_telemetry() -> Vec<TelemetryEvent> {
    // Keyframe waypoints (t_sec, x, y, cursor_kind) synced to the IDE UI regions.
    const WAYPOINTS: &[(f64, f32, f32, CursorKind)] = &[
        (0.00, 0.14, 0.30, CursorKind::Default),
        (0.55, 0.14, 0.30, CursorKind::Pointer),
        (1.05, 0.44, 0.36, CursorKind::Text),
        (1.55, 0.48, 0.38, CursorKind::Text),
        (2.05, 0.87, 0.05, CursorKind::Pointer),
        (2.35, 0.84, 0.08, CursorKind::Pointer),
        (2.85, 0.54, 0.34, CursorKind::Pointer),
        (3.35, 0.56, 0.37, CursorKind::Default),
        (4.10, 0.52, 0.78, CursorKind::Default),
        (5.00, 0.55, 0.76, CursorKind::Default),
    ];

    let sample_fps = 120.0_f64;
    let total_samples = (DEMO_DURATION_SEC * sample_fps).round() as u64;
    let mut events = Vec::with_capacity((total_samples as usize) + 16);

    for i in 0..=total_samples {
        let t_sec = (i as f64) / sample_fps;
        let t_ns = (t_sec * 1e9).round() as u64;
        let (x, y, kind) = eval_waypoints(WAYPOINTS, t_sec);
        events.push(TelemetryEvent {
            t_ns,
            x,
            y,
            visible: true,
            cursor_kind: kind,
            kind: TelemetryKind::Move,
        });
    }

    // Click 1: select code block in editor (t = 1.05s)
    events.push(TelemetryEvent::mouse_down(
        1_050_000_000,
        0.44,
        0.36,
        MouseButton::Left,
    ));
    events.push(TelemetryEvent::mouse_up(
        1_140_000_000,
        0.44,
        0.36,
        MouseButton::Left,
    ));

    // Click 2: trigger "Run Build" button top-right (t = 2.08s)
    events.push(TelemetryEvent::mouse_down(
        2_080_000_000,
        0.87,
        0.05,
        MouseButton::Left,
    ));
    events.push(TelemetryEvent::mouse_up(
        2_170_000_000,
        0.87,
        0.05,
        MouseButton::Left,
    ));

    // Keystroke chord: open Command Palette (t = 2.40s)
    events.push(TelemetryEvent {
        t_ns: 2_400_000_000,
        x: 0.68,
        y: 0.24,
        visible: true,
        cursor_kind: CursorKind::Default,
        kind: TelemetryKind::KeyPress {
            combo: "Ctrl+K".to_owned(),
            label: "Ctrl + K".to_owned(),
        },
    });

    // Click 3: choose command palette item (t = 2.95s)
    events.push(TelemetryEvent::mouse_down(
        2_950_000_000,
        0.54,
        0.34,
        MouseButton::Left,
    ));
    events.push(TelemetryEvent::mouse_up(
        3_040_000_000,
        0.54,
        0.34,
        MouseButton::Left,
    ));

    events.sort_by_key(|e| e.t_ns);
    events
}

fn eval_waypoints(waypoints: &[(f64, f32, f32, CursorKind)], t_sec: f64) -> (f32, f32, CursorKind) {
    let Some(first) = waypoints.first() else {
        return (0.5, 0.5, CursorKind::Default);
    };
    if t_sec <= first.0 {
        return (first.1, first.2, first.3);
    }
    for pair in waypoints.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if t_sec <= b.0 {
            let span = (b.0 - a.0).max(1e-6);
            let raw = ((t_sec - a.0) / span).clamp(0.0, 1.0) as f32;
            // Cubic ease-in-out for natural human pointer acceleration.
            let ease = if raw < 0.5 {
                4.0 * raw * raw * raw
            } else {
                1.0 - (-2.0 * raw + 2.0).powi(3) * 0.5
            };
            let x = a.1 + (b.1 - a.1) * ease;
            let y = a.2 + (b.2 - a.2) * ease;
            return (x, y, if raw < 0.7 { a.3 } else { b.3 });
        }
    }
    let last = waypoints.last().copied().unwrap_or(*first);
    (last.1, last.2, last.3)
}

struct CanvasBuf<'a> {
    pixels: &'a mut [u8],
    w: u32,
    h: u32,
}

impl<'a> CanvasBuf<'a> {
    fn new(pixels: &'a mut [u8], w: u32, h: u32) -> Self {
        Self { pixels, w, h }
    }

    fn fill_rect(&mut self, x0: u32, y0: u32, w: u32, h: u32, rgba: [u8; 4]) {
        let x_end = x0.saturating_add(w).min(self.w);
        let y_end = y0.saturating_add(h).min(self.h);
        if x0 >= x_end || y0 >= y_end {
            return;
        }
        let alpha = u16::from(rgba[3]);
        let inv_alpha = 255_u16.saturating_sub(alpha);

        for y in y0..y_end {
            let row_start = (y as usize) * (self.w as usize) * 4;
            for x in x0..x_end {
                let idx = row_start + (x as usize) * 4;
                if idx + 3 >= self.pixels.len() {
                    continue;
                }
                if alpha == 255 {
                    self.pixels[idx..idx + 4].copy_from_slice(&rgba);
                } else {
                    self.pixels[idx] = ((u16::from(self.pixels[idx]) * inv_alpha
                        + u16::from(rgba[0]) * alpha)
                        / 255) as u8;
                    self.pixels[idx + 1] = ((u16::from(self.pixels[idx + 1]) * inv_alpha
                        + u16::from(rgba[1]) * alpha)
                        / 255) as u8;
                    self.pixels[idx + 2] = ((u16::from(self.pixels[idx + 2]) * inv_alpha
                        + u16::from(rgba[2]) * alpha)
                        / 255) as u8;
                    self.pixels[idx + 3] = 255;
                }
            }
        }
    }

    fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, rgba: [u8; 4]) {
        let r2 = radius * radius;
        let x0 = (cx - radius).max(0) as u32;
        let y0 = (cy - radius).max(0) as u32;
        let x1 = (cx + radius + 1).min(self.w as i32).max(0) as u32;
        let y1 = (cy + radius + 1).min(self.h as i32).max(0) as u32;

        for y in y0..y1 {
            let dy = (y as i32) - cy;
            let row_start = (y as usize) * (self.w as usize) * 4;
            for x in x0..x1 {
                let dx = (x as i32) - cx;
                if dx * dx + dy * dy <= r2 {
                    let idx = row_start + (x as usize) * 4;
                    if idx + 3 < self.pixels.len() {
                        self.pixels[idx..idx + 4].copy_from_slice(&rgba);
                    }
                }
            }
        }
    }
}

type CodeToken = ([u8; 4], u32);
type CodeLine = (u32, &'static [CodeToken]);

fn build_ide_base_frame(w: u32, h: u32, frame_len: usize) -> Vec<u8> {
    let mut buf = vec![0_u8; frame_len];
    let mut c = CanvasBuf::new(&mut buf, w, h);

    // Base editor canvas (#11141B)
    c.fill_rect(0, 0, w, h, [17, 20, 27, 255]);

    // Top titlebar (#161A23) + bottom hairline
    c.fill_rect(0, 0, w, 44, [22, 26, 35, 255]);
    c.fill_rect(0, 44, w, 1, [38, 44, 58, 255]);

    // Window controls (subtle studio dots)
    c.fill_circle(22, 22, 6, [214, 92, 92, 255]);
    c.fill_circle(42, 22, 6, [222, 180, 92, 255]);
    c.fill_circle(62, 22, 6, [98, 192, 128, 255]);

    // Editor file tabs
    c.fill_rect(240, 8, 196, 36, [17, 20, 27, 255]);
    c.fill_rect(240, 8, 196, 2, [132, 178, 248, 255]);
    c.fill_rect(256, 21, 12, 10, [132, 178, 248, 255]);
    c.fill_rect(276, 22, 118, 7, [218, 226, 240, 255]);

    c.fill_rect(444, 12, 152, 28, [26, 31, 42, 255]);
    c.fill_rect(460, 22, 96, 7, [120, 130, 148, 255]);

    // Top-right "Run Build" primary pill button
    c.fill_rect(1044, 10, 136, 24, [38, 54, 82, 255]);
    c.fill_rect(1044, 10, 136, 1, [112, 156, 228, 255]);
    c.fill_rect(1062, 18, 10, 8, [146, 224, 168, 255]);
    c.fill_rect(1080, 19, 80, 6, [232, 240, 252, 255]);

    // Secondary status badge right
    c.fill_rect(1192, 10, 72, 24, [28, 33, 44, 255]);
    c.fill_rect(1206, 19, 44, 6, [146, 158, 178, 255]);

    // Left file-explorer sidebar (#0D1016) + right hairline
    c.fill_rect(0, 45, 232, h - 45, [13, 16, 22, 255]);
    c.fill_rect(232, 45, 1, h - 45, [34, 40, 52, 255]);

    // Sidebar section header & file tree rows
    c.fill_rect(20, 66, 94, 7, [104, 114, 134, 255]);
    let tree_rows: &[(u32, u32, [u8; 4], bool)] = &[
        (0, 110, [154, 170, 196, 255], false),
        (1, 132, [132, 178, 248, 255], false),
        (2, 124, [232, 240, 252, 255], true),
        (2, 98, [146, 158, 178, 255], false),
        (2, 118, [146, 158, 178, 255], false),
        (1, 104, [132, 178, 248, 255], false),
        (2, 128, [146, 158, 178, 255], false),
        (2, 88, [146, 158, 178, 255], false),
        (1, 112, [132, 178, 248, 255], false),
        (2, 102, [146, 158, 178, 255], false),
        (2, 122, [146, 158, 178, 255], false),
    ];
    for (idx, &(indent, len, col, active)) in tree_rows.iter().enumerate() {
        let y = 92 + (idx as u32) * 30;
        if active {
            c.fill_rect(10, y - 6, 212, 24, [26, 36, 54, 255]);
            c.fill_rect(10, y - 6, 3, 24, [132, 178, 248, 255]);
        }
        let x = 22 + indent * 16;
        c.fill_rect(x, y + 1, 9, 9, [78, 92, 116, 255]);
        c.fill_rect(x + 16, y + 2, len.min(180), 7, col);
    }

    // Editor gutter + realistic syntax-highlighted code lines
    c.fill_rect(233, 45, 52, 468, [15, 18, 24, 255]);
    c.fill_rect(285, 45, 1, 468, [30, 35, 46, 255]);

    const C_KW: [u8; 4] = [148, 186, 252, 255];
    const C_FN: [u8; 4] = [234, 200, 126, 255];
    const C_TY: [u8; 4] = [126, 214, 174, 255];
    const C_STR: [u8; 4] = [228, 152, 134, 255];
    const C_ID: [u8; 4] = [206, 214, 228, 255];
    const C_CMT: [u8; 4] = [94, 104, 124, 255];

    let code_lines: &[CodeLine] = &[
        (0, &[(C_CMT, 280)]),
        (0, &[(C_KW, 42), (C_ID, 84), (C_TY, 92), (C_ID, 44)]),
        (
            0,
            &[(C_KW, 34), (C_KW, 28), (C_FN, 146), (C_ID, 96), (C_TY, 68)],
        ),
        (1, &[(C_KW, 34), (C_ID, 78), (C_FN, 112), (C_STR, 126)]),
        (1, &[(C_KW, 34), (C_ID, 64), (C_TY, 108), (C_ID, 76)]),
        (
            1,
            &[(C_ID, 92), (C_FN, 124), (C_ID, 56), (C_TY, 84), (C_ID, 68)],
        ),
        (2, &[(C_ID, 66), (C_STR, 140), (C_ID, 54), (C_FN, 82)]),
        (2, &[(C_ID, 82), (C_TY, 118), (C_ID, 72)]),
        (1, &[(C_CMT, 230)]),
        (
            1,
            &[(C_KW, 34), (C_ID, 88), (C_FN, 136), (C_ID, 94), (C_TY, 64)],
        ),
        (2, &[(C_ID, 74), (C_FN, 108), (C_STR, 132), (C_ID, 48)]),
        (2, &[(C_KW, 52), (C_ID, 96), (C_TY, 78), (C_ID, 62)]),
        (1, &[(C_ID, 128), (C_FN, 94), (C_ID, 102)]),
        (0, &[(C_ID, 24)]),
        (0, &[(C_CMT, 248)]),
        (0, &[(C_KW, 44), (C_TY, 116), (C_ID, 72), (C_FN, 104)]),
    ];

    for (line_idx, &(indent, tokens)) in code_lines.iter().enumerate() {
        let y = 66 + (line_idx as u32) * 27;
        // Line number pill in gutter
        c.fill_rect(250, y + 2, 20, 6, [72, 80, 98, 255]);
        let mut x = 304 + indent * 28;
        for &(col, seg_w) in tokens {
            c.fill_rect(x, y, seg_w, 9, col);
            x = x.saturating_add(seg_w + 12);
        }
    }

    // Minimap accent strip on far right of editor
    c.fill_rect(1172, 54, 96, 446, [14, 17, 23, 255]);
    for i in 0..24_u32 {
        let my = 66 + i * 16;
        let mw = 28 + ((i * 19) % 52);
        let col = if i % 4 == 0 {
            [74, 96, 136, 255]
        } else {
            [44, 52, 68, 255]
        };
        c.fill_rect(1184, my, mw, 4, col);
    }

    // Bottom integrated terminal panel (#0B0D12)
    c.fill_rect(233, 512, w - 233, 1, [38, 44, 58, 255]);
    c.fill_rect(233, 513, w - 233, h - 513, [11, 13, 18, 255]);

    // Terminal header bar
    c.fill_rect(252, 525, 72, 7, [214, 224, 240, 255]);
    c.fill_rect(252, 539, 72, 2, [132, 178, 248, 255]);
    c.fill_rect(344, 525, 64, 7, [98, 108, 126, 255]);
    c.fill_rect(428, 525, 76, 7, [98, 108, 126, 255]);

    // Static terminal prompt lines
    c.fill_rect(252, 560, 14, 8, [126, 214, 174, 255]);
    c.fill_rect(274, 560, 224, 8, [196, 206, 224, 255]);
    c.fill_rect(252, 586, 86, 8, [148, 186, 252, 255]);
    c.fill_rect(348, 586, 260, 8, [148, 158, 176, 255]);

    // Subtle status footer bar
    c.fill_rect(0, h - 24, w, 24, [18, 22, 30, 255]);
    c.fill_rect(16, h - 15, 74, 6, [132, 178, 248, 255]);
    c.fill_rect(106, h - 15, 58, 6, [116, 126, 144, 255]);
    c.fill_rect(w - 168, h - 15, 148, 6, [116, 126, 144, 255]);

    buf
}

fn draw_dynamic_ide_overlays(buf: &mut [u8], w: u32, h: u32, t_sec: f64, frame_idx: u64) {
    let mut c = CanvasBuf::new(buf, w, h);

    // Active line highlight in editor after click 1 (t >= 1.05s)
    if t_sec >= 1.05 {
        c.fill_rect(286, 222, 876, 27, [40, 58, 92, 92]);
        c.fill_rect(286, 222, 3, 27, [148, 186, 252, 255]);
    }

    // Top-right "Run Build" button hover/active glow around t = 1.95..2.35s
    if (1.95..=2.35).contains(&t_sec) {
        c.fill_rect(1044, 10, 136, 24, [58, 86, 134, 255]);
        c.fill_rect(1044, 10, 136, 1, [168, 206, 255, 255]);
        c.fill_rect(1062, 18, 10, 8, [158, 242, 182, 255]);
        c.fill_rect(1080, 19, 80, 6, [246, 250, 255, 255]);
    }

    // Animated terminal build progress bar after t = 2.08s
    let build_prog = ((t_sec - 2.08) / 1.55).clamp(0.0, 1.0);
    if t_sec >= 2.08 {
        c.fill_rect(252, 616, 380, 10, [26, 31, 42, 255]);
        let fill_w = (380.0 * build_prog).round() as u32;
        let bar_col = if build_prog >= 0.99 {
            [114, 214, 152, 255]
        } else {
            [132, 178, 248, 255]
        };
        c.fill_rect(252, 616, fill_w, 10, bar_col);
    }

    // Completed build badge in terminal (t >= 3.60s)
    if t_sec >= 3.60 {
        c.fill_rect(252, 642, 74, 18, [26, 62, 44, 255]);
        c.fill_rect(266, 648, 46, 6, [140, 232, 172, 255]);
        c.fill_rect(340, 647, 290, 8, [202, 214, 232, 255]);
    } else if (frame_idx / 24).is_multiple_of(2) {
        // Blinking terminal caret
        c.fill_rect(252, 644, 8, 14, [186, 206, 242, 255]);
    }

    // Sleek Command Palette modal when Ctrl+K fires (t = 2.40s .. 3.55s)
    if (2.40..=3.55).contains(&t_sec) {
        // Subtle backdrop scrim over editor
        c.fill_rect(233, 45, w - 233, h - 69, [8, 10, 14, 96]);

        // Soft palette drop shadow
        c.fill_rect(384, 128, 520, 244, [4, 6, 10, 150]);

        // Palette card (#171B24) with crisp 1px border
        c.fill_rect(376, 118, 520, 240, [23, 27, 36, 255]);
        c.fill_rect(376, 118, 520, 1, [74, 86, 110, 255]);
        c.fill_rect(376, 357, 520, 1, [54, 62, 80, 255]);
        c.fill_rect(376, 118, 1, 240, [54, 62, 80, 255]);
        c.fill_rect(895, 118, 1, 240, [54, 62, 80, 255]);

        // Search input well inside palette
        c.fill_rect(392, 134, 488, 36, [14, 17, 24, 255]);
        c.fill_rect(408, 148, 168, 8, [224, 232, 246, 255]);
        if (frame_idx / 18).is_multiple_of(2) {
            c.fill_rect(582, 144, 2, 16, [148, 186, 252, 255]);
        }

        // Command palette result rows (row 2 highlighted around click t = 2.95s)
        let selected_row: usize = if t_sec >= 2.75 { 1 } else { 0 };
        for row in 0..4_usize {
            let ry = 184 + (row as u32) * 40;
            if row == selected_row {
                c.fill_rect(388, ry, 496, 32, [34, 48, 72, 255]);
                c.fill_rect(388, ry, 3, 32, [148, 186, 252, 255]);
            }
            let text_col = if row == selected_row {
                [238, 244, 255, 255]
            } else {
                [152, 164, 184, 255]
            };
            let bar_w = 156 + ((row as u32 * 43) % 110);
            c.fill_rect(408, ry + 11, 10, 10, [112, 148, 212, 255]);
            c.fill_rect(430, ry + 12, bar_w, 8, text_col);
            // Shortcut chip right
            c.fill_rect(816, ry + 8, 52, 16, [28, 34, 46, 255]);
            c.fill_rect(826, ry + 13, 32, 6, [132, 144, 166, 255]);
        }
    }
}
