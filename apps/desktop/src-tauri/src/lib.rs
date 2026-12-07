#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod demo;
pub mod preview;
pub mod preview_server;
pub mod state;

use std::path::PathBuf;
use std::sync::Arc;

use frameline_core::Project;
use tauri::State;
use tracing::{error, info};

use crate::preview_server::{resolve_bind_port, start_preview_server};
use crate::state::{
    AppState, ExportProgressDto, ExportStartOpts, RecordStartOpts, RecordingSummaryDto,
    StudioStateDto,
};

#[tauri::command]
fn get_preview_server_url(state: State<'_, Arc<AppState>>) -> String {
    state.get_preview_server_url()
}

#[tauri::command]
fn get_studio_state(state: State<'_, Arc<AppState>>) -> Result<StudioStateDto, String> {
    state.state_dto().map_err(|e| e.to_string())
}

#[tauri::command]
fn update_project(
    state: State<'_, Arc<AppState>>,
    project: Project,
) -> Result<StudioStateDto, String> {
    state.update_project(project).map_err(|e| e.to_string())
}

#[tauri::command]
fn undo_project(state: State<'_, Arc<AppState>>) -> Result<StudioStateDto, String> {
    state.undo_project().map_err(|e| e.to_string())
}

#[tauri::command]
fn redo_project(state: State<'_, Arc<AppState>>) -> Result<StudioStateDto, String> {
    state.redo_project().map_err(|e| e.to_string())
}

#[tauri::command]
fn regenerate_auto_zoom(state: State<'_, Arc<AppState>>) -> Result<StudioStateDto, String> {
    state.regenerate_auto_zoom().map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_project_bundle(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<StudioStateDto, String> {
    let app = Arc::clone(state.inner());
    let bundle_path = PathBuf::from(path);
    tokio::task::spawn_blocking(move || app.open_project_bundle(&bundle_path))
        .await
        .map_err(|e| format!("open bundle task failed: {e}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_recordings(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<RecordingSummaryDto>, String> {
    let app = Arc::clone(state.inner());
    tokio::task::spawn_blocking(move || app.list_recordings())
        .await
        .map_err(|e| format!("list recordings task failed: {e}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_recording(
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<StudioStateDto, String> {
    let app = Arc::clone(state.inner());
    let bundle_path = PathBuf::from(path);
    tokio::task::spawn_blocking(move || app.delete_recording(&bundle_path))
        .await
        .map_err(|e| format!("delete recording task failed: {e}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn start_recording(
    state: State<'_, Arc<AppState>>,
    opts: Option<RecordStartOpts>,
) -> Result<StudioStateDto, String> {
    state
        .inner()
        .start_recording(opts.unwrap_or_default())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn stop_recording(state: State<'_, Arc<AppState>>) -> Result<StudioStateDto, String> {
    let app = Arc::clone(state.inner());
    tokio::task::spawn_blocking(move || app.stop_recording())
        .await
        .map_err(|e| format!("stop recording task failed: {e}"))?
        .map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "snake_case")]
#[allow(non_snake_case)]
fn reset_monitor_token(
    state: State<'_, Arc<AppState>>,
    monitor_id: Option<String>,
    monitorId: Option<String>,
) -> Result<StudioStateDto, String> {
    state
        .reset_monitor_token(monitor_id.or(monitorId))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn start_export(
    state: State<'_, Arc<AppState>>,
    opts: Option<ExportStartOpts>,
) -> Result<(), String> {
    let _ = state
        .inner()
        .start_export(opts.unwrap_or_default())
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn get_export_progress(state: State<'_, Arc<AppState>>) -> ExportProgressDto {
    state.get_export_progress()
}

#[tauri::command]
fn cancel_export(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let _ = state.cancel_export().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn copy_export_to_clipboard(
    state: State<'_, Arc<AppState>>,
    path: Option<String>,
) -> Result<String, String> {
    let app = Arc::clone(state.inner());
    tokio::task::spawn_blocking(move || app.copy_export_to_clipboard(path))
        .await
        .map_err(|e| format!("clipboard copy task failed: {e}"))?
        .map_err(|e| e.to_string())
}

pub fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .try_init();
}

pub fn run() -> anyhow::Result<()> {
    init_tracing();

    let app_state = Arc::new(AppState::initialize()?);
    let server_state = Arc::clone(&app_state);
    let bind_port = resolve_bind_port(0);

    // Boot the local fast binary preview HTTP server before the WebView opens so
    // `get_preview_server_url()` is immediately populated on first frontend mount.
    let (bound_addr, _server_task) = tauri::async_runtime::block_on(async move {
        start_preview_server(server_state, bind_port).await
    })?;
    info!(addr = %bound_addr, "Frameline desktop preview endpoint ready");

    let builder = tauri::Builder::default()
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            get_preview_server_url,
            get_studio_state,
            update_project,
            undo_project,
            redo_project,
            regenerate_auto_zoom,
            open_project_bundle,
            list_recordings,
            delete_recording,
            start_recording,
            stop_recording,
            reset_monitor_token,
            start_export,
            get_export_progress,
            cancel_export,
            copy_export_to_clipboard,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        error!(error = %err, "Tauri application exited with error");
        return Err(anyhow::anyhow!("Tauri runtime error: {err}"));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use frameline_core::{AspectRatio, BackgroundStyle, GradientPreset, Project, SourceMedia};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use crate::preview::resolve_preview_dimensions;
    use crate::preview_server::{sanitize_monitor_name, start_preview_server};
    use crate::state::{
        AppState, ExportProgressDto, ExportStatus, LivePreviewFrame, RecordingSummaryDto,
        StudioStateDto, apply_auto_aspect_ratio, downscale_rgba_preview,
    };

    async fn send_http(
        addr: std::net::SocketAddr,
        method: &str,
        target: &str,
        body: Option<&[u8]>,
    ) -> (u16, String, Vec<u8>) {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let payload = body.unwrap_or(&[]);
        let req = format!(
            "{method} {target} HTTP/1.1\r\n\
             Host: localhost\r\n\
             Content-Type: application/json\r\n\
             Content-Length: {}\r\n\
             Connection: close\r\n\r\n",
            payload.len()
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        if !payload.is_empty() {
            stream.write_all(payload).await.unwrap();
        }
        stream.flush().await.unwrap();

        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.unwrap();
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let headers = String::from_utf8_lossy(&raw[..split]).into_owned();
        let status_line = headers.lines().next().unwrap();
        let status_code = status_line
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let resp_body = raw[split + 4..].to_vec();
        (status_code, headers, resp_body)
    }

    #[test]
    fn preview_dimensions_respect_all_aspect_ratios_and_even_bounds() {
        let source = SourceMedia {
            video_path: "media/screen.mkv".to_owned(),
            width: 1920,
            height: 1080,
            fps_num: 60,
            fps_den: 1,
            duration_ns: 5_000_000_000,
            cursor_embedded: false,
            audio_system_path: None,
            audio_mic_path: None,
            webcam_path: None,
        };
        let mut project = Project::new("aspect-test", source);

        for (ratio, expect_w_gt_h) in [
            (AspectRatio::Ratio16x9, Some(true)),
            (AspectRatio::Ratio4x3, Some(true)),
            (AspectRatio::Ratio1x1, None),
            (AspectRatio::Ratio9x16, Some(false)),
        ] {
            project.canvas.aspect_ratio = ratio;
            let (w, h) = resolve_preview_dimensions(&project, None, None);
            assert!(w >= 64 && h >= 64);
            assert_eq!(w % 2, 0);
            assert_eq!(h % 2, 0);
            match expect_w_gt_h {
                Some(true) => assert!(w > h, "expected landscape for {ratio:?}, got {w}x{h}"),
                Some(false) => assert!(h > w, "expected portrait for {ratio:?}, got {w}x{h}"),
                None => assert_eq!(w, h, "expected square for {ratio:?}, got {w}x{h}"),
            }
        }
    }

    #[test]
    fn downscale_rgba_preview_preserves_aspect_ratio_and_bounds() {
        let src_1080p = vec![120_u8; 1920 * 1080 * 4];
        let (w, h, rgba) = downscale_rgba_preview(&src_1080p, 1920, 1080, 640).unwrap();
        assert_eq!((w, h), (640, 360));
        assert_eq!(rgba.len(), 640 * 360 * 4);
        assert_eq!(rgba[0], 120);
        assert_eq!(rgba[3], 255);

        let src_1440p = vec![80_u8; 2560 * 1440 * 4];
        let (w2, h2, rgba2) = downscale_rgba_preview(&src_1440p, 2560, 1440, 640).unwrap();
        assert_eq!((w2, h2), (640, 360));
        assert_eq!(rgba2.len(), 640 * 360 * 4);

        let src_portrait = vec![64_u8; 1080 * 1920 * 4];
        let (wp, hp, rgbap) = downscale_rgba_preview(&src_portrait, 1080, 1920, 640).unwrap();
        assert_eq!((wp, hp), (540, 960));
        assert_eq!(rgbap.len(), 540 * 960 * 4);

        let src_small = vec![42_u8; 320 * 180 * 4];
        let (ws, hs, rgbas) = downscale_rgba_preview(&src_small, 320, 180, 640).unwrap();
        assert_eq!((ws, hs), (320, 180));
        assert_eq!(rgbas.len(), 320 * 180 * 4);

        // Reject invalid dimensions or truncated source buffers safely.
        assert!(downscale_rgba_preview(&src_small, 0, 180, 640).is_none());
        assert!(downscale_rgba_preview(&src_small[..100], 320, 180, 640).is_none());
    }

    #[test]
    fn auto_aspect_ratio_matches_portrait_and_landscape_captures() {
        let source = SourceMedia {
            video_path: "media/screen.mkv".to_owned(),
            width: 1080,
            height: 1920,
            fps_num: 60,
            fps_den: 1,
            duration_ns: 3_000_000_000,
            cursor_embedded: false,
            audio_system_path: None,
            audio_mic_path: None,
            webcam_path: None,
        };
        let mut portrait_project = Project::new("portrait", source.clone());
        apply_auto_aspect_ratio(&mut portrait_project, 1080, 1920);
        assert_eq!(portrait_project.canvas.aspect_ratio, AspectRatio::Ratio9x16);
        assert_eq!(portrait_project.canvas.output_width, 1080);
        assert_eq!(portrait_project.canvas.output_height, 1920);

        let mut landscape_project = Project::new("landscape", source);
        apply_auto_aspect_ratio(&mut landscape_project, 1920, 1080);
        assert_eq!(
            landscape_project.canvas.aspect_ratio,
            AspectRatio::Ratio16x9
        );
        assert_eq!(landscape_project.canvas.output_width, 1920);
        assert_eq!(landscape_project.canvas.output_height, 1080);
    }

    #[test]
    fn monitor_name_sanitizer_accepts_only_safe_chars() {
        assert_eq!(
            sanitize_monitor_name(Some("HDMI-A-1")),
            Some("HDMI-A-1".to_owned())
        );
        assert_eq!(
            sanitize_monitor_name(Some("DP_2")),
            Some("DP_2".to_owned())
        );
        assert_eq!(sanitize_monitor_name(Some("")), None);
        assert_eq!(sanitize_monitor_name(Some("  ")), None);
        assert_eq!(sanitize_monitor_name(Some("../etc/passwd")), None);
        assert_eq!(sanitize_monitor_name(Some("DP-1;rm -rf /")), None);
        assert_eq!(sanitize_monitor_name(None), None);
    }

    #[tokio::test]
    async fn preview_server_renders_wgpu_frames_mutates_state_and_exports_mp4() {
        let state = std::sync::Arc::new(AppState::initialize().unwrap());
        let (addr, server_handle) = start_preview_server(std::sync::Arc::clone(&state), 0)
            .await
            .unwrap();

        // Ensure demo bundle exists and is open for deterministic timeline assertions even if
        // the developer machine already has shorter user recordings in ~/Videos/Frameline/.
        let demo_bundle = crate::demo::load_or_create_demo_bundle().unwrap();
        let demo_path_str = demo_bundle.root_dir.to_string_lossy().into_owned();
        let open_demo_body = serde_json::to_vec(&serde_json::json!({ "path": demo_path_str })).unwrap();
        let (sopen, _, _) = send_http(addr, "POST", "/api/project/open", Some(&open_demo_body)).await;
        assert_eq!(sopen, 200);

        // 1. Verify /api/state returns real loaded project + recordings + encoders + CORS headers.
        let (status, headers, body) = send_http(addr, "GET", "/api/state", None).await;
        assert_eq!(status, 200);
        assert!(headers.contains("Access-Control-Allow-Origin: *"));
        assert!(headers.contains("Access-Control-Expose-Headers:"));
        assert!(headers.contains("X-Frameline-Seq"));
        let st: StudioStateDto = serde_json::from_slice(&body).unwrap();
        assert!(st.duration_out_ms >= 4_500);
        assert!(!st.can_undo);
        assert!(!st.can_redo);
        assert!(!st.project.timeline.zoom_blocks.is_empty());
        assert!(!st.available_encoders.is_empty());
        assert!(
            st.recordings.iter().any(|r| r.is_demo && r.is_current),
            "expected Studio Demo entry to be listed and marked current"
        );

        // 1b. Verify /api/recordings, /api/live-preview, /api/thumbnail, /api/monitor-preview, and safe delete refusal.
        let (srec, _, rec_body) = send_http(addr, "GET", "/api/recordings", None).await;
        assert_eq!(srec, 200);
        let recs: Vec<RecordingSummaryDto> = serde_json::from_slice(&rec_body).unwrap();
        assert!(recs.iter().any(|r| r.is_demo));

        let (slp0, _, _) = send_http(addr, "GET", "/api/live-preview", None).await;
        assert_eq!(slp0, 204);
        {
            let mut slot = state.live_preview.lock().unwrap();
            *slot = Some(LivePreviewFrame {
                width: 4,
                height: 2,
                rgba: vec![200_u8; 4 * 2 * 4],
                seq: 7,
            });
        }
        let (slp1, hlp1, blp1) = send_http(addr, "GET", "/api/live-preview", None).await;
        assert_eq!(slp1, 200);
        assert!(hlp1.contains("X-Frameline-Width: 4"));
        assert!(hlp1.contains("X-Frameline-Height: 2"));
        assert!(hlp1.contains("X-Frameline-Seq: 7"));
        assert_eq!(blp1.len(), 4 * 2 * 4);
        {
            let mut slot = state.live_preview.lock().unwrap();
            *slot = None;
        }
        let (slp2, _, _) = send_http(addr, "GET", "/api/live-preview", None).await;
        assert_eq!(slp2, 204);

        let encoded_demo_path = demo_path_str.replace('/', "%2F").replace(' ', "%20");
        let (sth, _, th_png) = send_http(
            addr,
            "GET",
            &format!("/api/thumbnail?path={encoded_demo_path}"),
            None,
        )
        .await;
        assert_eq!(sth, 200);
        assert!(th_png.len() > 200);
        assert_eq!(&th_png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(
            demo_bundle
                .root_dir
                .join("cache")
                .join("thumbnails")
                .join("cover.png")
                .exists()
        );

        let (sth_bad, _, _) = send_http(addr, "GET", "/api/thumbnail?path=%2Fetc%2Fpasswd", None).await;
        assert_eq!(sth_bad, 400);

        // Verify /api/filmstrip generates and caches a real JPEG sprite (10x1 tiles).
        let cached_filmstrip = demo_bundle
            .root_dir
            .join("cache")
            .join("thumbnails")
            .join("filmstrip.jpg");
        let _ = std::fs::remove_file(&cached_filmstrip);
        let (sfs, hfs, fs_jpg) = send_http(
            addr,
            "GET",
            &format!("/api/filmstrip?path={encoded_demo_path}"),
            None,
        )
        .await;
        assert_eq!(sfs, 200);
        assert!(hfs.contains("Content-Type: image/jpeg"));
        assert!(fs_jpg.len() > 1_000, "expected non-trivial JPEG filmstrip sprite");
        assert_eq!(&fs_jpg[..3], &[0xFF, 0xD8, 0xFF]);
        assert!(cached_filmstrip.exists());
        let fs_probe = frameline_encode::probe_media(&cached_filmstrip).unwrap();
        assert_eq!(fs_probe.width, 1600);
        assert_eq!(fs_probe.height, 90);
        // Second fetch hits cached JPEG cleanly.
        let (sfs2, _, fs_jpg2) = send_http(
            addr,
            "GET",
            &format!("/api/filmstrip?path={encoded_demo_path}"),
            None,
        )
        .await;
        assert_eq!(sfs2, 200);
        assert_eq!(fs_jpg, fs_jpg2);

        let (sfs_bad, _, _) = send_http(addr, "GET", "/api/filmstrip?path=%2Fetc%2Fpasswd", None).await;
        assert_eq!(sfs_bad, 400);

        // Verify /api/record/reset-tokens endpoint responds cleanly without deleting unrelated real tokens.
        let reset_nonexistent =
            serde_json::to_vec(&serde_json::json!({ "monitor_id": "TEST-NONEXISTENT-99" })).unwrap();
        let (srst, _, rst_body) = send_http(
            addr,
            "POST",
            "/api/record/reset-tokens",
            Some(&reset_nonexistent),
        )
        .await;
        assert_eq!(srst, 200);
        let rst_dto: StudioStateDto = serde_json::from_slice(&rst_body).unwrap();
        assert!(rst_dto.active_recording_monitor.is_none());
        assert!(rst_dto.active_recording_resolution.is_none());

        let del_demo_body = serde_json::to_vec(&serde_json::json!({ "path": demo_path_str })).unwrap();
        let (sdel_demo, _, _) =
            send_http(addr, "POST", "/api/recordings/delete", Some(&del_demo_body)).await;
        assert_eq!(sdel_demo, 400, "must refuse deleting demo bundle");

        let del_tmp_body = serde_json::to_vec(&serde_json::json!({ "path": "/tmp" })).unwrap();
        let (sdel_tmp, _, _) =
            send_http(addr, "POST", "/api/recordings/delete", Some(&del_tmp_body)).await;
        assert_eq!(sdel_tmp, 400, "must refuse deleting non-frameline arbitrary dir");

        let (smp, _, mp_body) = send_http(addr, "GET", "/api/monitor-preview", None).await;
        assert!(
            smp == 200 || smp == 204,
            "expected 200 or 204 from /api/monitor-preview, got {smp}"
        );
        if smp == 200 {
            assert!(mp_body.len() >= 8);
            assert_eq!(&mp_body[..8], b"\x89PNG\r\n\x1a\n");
        }

        #[cfg(target_os = "linux")]
        if let Ok(monitors) = frameline_capture::hyprland_ipc::query_monitors() {
            if let Some(first) = monitors.first()
                && monitors.iter().any(|m| m.focused)
            {
                assert!(first.focused, "focused monitor must be sorted first");
            }
            if let Some(portrait) = monitors.iter().find(|m| m.transform % 2 == 1) {
                let (sph, _, ph_body) = send_http(
                    addr,
                    "GET",
                    &format!("/api/monitor-preview?monitor={}", portrait.name),
                    None,
                )
                .await;
                if sph == 200 {
                    let reader = png::Decoder::new(&ph_body[..]).read_info().unwrap();
                    let info = reader.info();
                    assert!(
                        info.height > info.width,
                        "expected portrait PNG for {}, got {}x{}",
                        portrait.name,
                        info.width,
                        info.height
                    );
                }
            }
        }

        // 2. Render raw binary RGBA preview frames at t=0ms, t=2600ms, and backward seek t=120ms.
        let (s0, h0, f0) = send_http(addr, "GET", "/frame?t_ms=0&w=640&h=360", None).await;
        assert_eq!(s0, 200);
        assert!(h0.contains("X-Frameline-Width: 640"));
        assert!(h0.contains("X-Frameline-Height: 360"));
        assert_eq!(f0.len(), 640 * 360 * 4);

        // Lazy wgpu renderer should now have populated gpu_info in /api/state.
        let (sgpu, _, gpub) = send_http(addr, "GET", "/api/state", None).await;
        assert_eq!(sgpu, 200);
        let st_after_gpu: StudioStateDto = serde_json::from_slice(&gpub).unwrap();
        assert!(st_after_gpu.gpu_info.is_some());

        let (s1, _, f1) = send_http(addr, "GET", "/frame?t_ms=2600&w=640&h=360", None).await;
        assert_eq!(s1, 200);
        assert_eq!(f1.len(), 640 * 360 * 4);
        assert_ne!(f0, f1, "frame at t=2600ms should differ from t=0ms");

        let (s2, _, f2) = send_http(addr, "GET", "/frame?t_ms=120&w=640&h=360", None).await;
        assert_eq!(s2, 200);
        assert_eq!(f2.len(), 640 * 360 * 4);

        // 3. Render PNG snapshot + base64 data URL.
        let (sp, _, png_bytes) =
            send_http(addr, "GET", "/frame.png?t_ms=2500&w=640&h=360", None).await;
        assert_eq!(sp, 200);
        assert!(png_bytes.len() > 1000);
        assert_eq!(&png_bytes[..8], b"\x89PNG\r\n\x1a\n");

        let (sd, _, data_url_body) = send_http(
            addr,
            "GET",
            "/frame.png?t_ms=2500&w=320&h=180&format=data_url",
            None,
        )
        .await;
        assert_eq!(sd, 200);
        let data_json: serde_json::Value = serde_json::from_slice(&data_url_body).unwrap();
        assert!(
            data_json["data_url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );

        // 4. Update project -> Undo -> Redo -> Auto-Zoom.
        let mut modified = st.project.clone();
        modified.canvas.background = BackgroundStyle::Gradient {
            preset: GradientPreset::CedarAmber,
        };
        let mod_json = serde_json::to_vec(&modified).unwrap();
        let (su, _, ub) = send_http(addr, "POST", "/api/project", Some(&mod_json)).await;
        assert_eq!(su, 200);
        let after_update: StudioStateDto = serde_json::from_slice(&ub).unwrap();
        assert!(after_update.can_undo);
        assert!(!after_update.can_redo);
        assert_eq!(
            after_update.project.canvas.background,
            BackgroundStyle::Gradient {
                preset: GradientPreset::CedarAmber
            }
        );

        let (sun, _, unb) = send_http(addr, "POST", "/api/undo", None).await;
        assert_eq!(sun, 200);
        let after_undo: StudioStateDto = serde_json::from_slice(&unb).unwrap();
        assert!(!after_undo.can_undo);
        assert!(after_undo.can_redo);
        assert_eq!(after_undo.project.canvas.background, st.project.canvas.background);

        let (sre, _, reb) = send_http(addr, "POST", "/api/redo", None).await;
        assert_eq!(sre, 200);
        let after_redo: StudioStateDto = serde_json::from_slice(&reb).unwrap();
        assert!(after_redo.can_undo);
        assert_eq!(
            after_redo.project.canvas.background,
            BackgroundStyle::Gradient {
                preset: GradientPreset::CedarAmber
            }
        );

        // Restore original backdrop so demo cache stays clean.
        let _ = send_http(addr, "POST", "/api/undo", None).await;

        let (saz, _, azb) = send_http(addr, "POST", "/api/auto-zoom", None).await;
        assert_eq!(saz, 200);
        let after_az: StudioStateDto = serde_json::from_slice(&azb).unwrap();
        assert!(!after_az.project.timeline.zoom_blocks.is_empty());

        // 5. Real GPU + NVENC export smoke test to temp MP4.
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let out_mp4 = std::env::temp_dir().join(format!("frameline_desktop_test_{nanos}.mp4"));
        let export_req = serde_json::json!({
            "preset": "custom",
            "width": 640,
            "height": 360,
            "fps": 30.0,
            "output_path": out_mp4.to_string_lossy(),
        });
        let exp_body = serde_json::to_vec(&export_req).unwrap();
        let (se, _, _) = send_http(addr, "POST", "/api/export", Some(&exp_body)).await;
        assert_eq!(se, 200);

        let mut final_prog = ExportProgressDto::default();
        for _ in 0..200 {
            let (spg, _, pgb) = send_http(addr, "GET", "/api/export/progress", None).await;
            assert_eq!(spg, 200);
            final_prog = serde_json::from_slice(&pgb).unwrap();
            if !final_prog.is_exporting {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            final_prog.status,
            ExportStatus::Completed,
            "export failed: {:?}",
            final_prog.error
        );
        assert!(final_prog.file_size_bytes.unwrap_or(0) > 10_000);
        let probed = frameline_encode::probe_media(&out_mp4).unwrap();
        assert_eq!(probed.width, 640);
        assert_eq!(probed.height, 360);
        let _ = std::fs::remove_file(&out_mp4);

        server_handle.abort();
    }
}
