use frameline_core::{
    AspectRatio, BackgroundStyle, CameraFrameSample, CameraState, CanvasStyle, CursorConfig,
    CursorKind, CursorVisualStyle, GradientPreset, MotionBlurConfig, SmoothedCursorSample,
};

use crate::{
    FrameRenderInput, RenderError, StudioRenderer, compute_inner_frame_rect,
};

/// Generates a crisp 4-quadrant RGBA8 test image:
/// - Top-left:     Red    (255,   0,   0, 255)
/// - Top-right:    Green  (  0, 255,   0, 255)
/// - Bottom-left:  Blue   (  0,   0, 255, 255)
/// - Bottom-right: Yellow (255, 255,   0, 255)
fn make_quadrant_image(width: u32, height: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity((width * height * 4) as usize);
    let half_w = width / 2;
    let half_h = height / 2;
    for y in 0..height {
        for x in 0..width {
            let rgba: [u8; 4] = match (x < half_w, y < half_h) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255, 255, 0, 255],
            };
            buf.extend_from_slice(&rgba);
        }
    }
    buf
}

fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

fn luma(px: [u8; 4]) -> f32 {
    0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2])
}

fn static_camera(state: CameraState) -> CameraFrameSample {
    CameraFrameSample {
        current: state,
        prev_shutter: state,
        next_shutter: state,
    }
}

#[test]
fn compute_inner_frame_rect_handles_landscape_square_and_vertical() {
    // 16:9 landscape output with 16:9 source: centered, exact 16:9 aspect inside padded box
    let r16 = compute_inner_frame_rect(1920, 1080, 1920, 1080, 0.08);
    let pad = 1080.0 * 0.08;
    assert!(r16[0] >= pad - 1e-3);
    assert!((r16[1] - pad).abs() < 1e-3);
    assert!(((r16[2] / r16[3]) - (16.0 / 9.0)).abs() < 1e-3);
    assert!(((r16[0] + r16[2] * 0.5) - 960.0).abs() < 1e-3);
    assert!(((r16[1] + r16[3] * 0.5) - 540.0).abs() < 1e-3);

    // 1:1 square canvas fills padded box cleanly
    let r1 = compute_inner_frame_rect(1080, 1080, 1920, 1080, 0.08);
    assert!((r1[0] - pad).abs() < 1e-3);
    assert!((r1[1] - pad).abs() < 1e-3);
    assert!((r1[2] - (1080.0 - 2.0 * pad)).abs() < 1e-3);
    assert!((r1[3] - (1080.0 - 2.0 * pad)).abs() < 1e-3);

    // 9:16 vertical canvas fills padded box cleanly
    let r9 = compute_inner_frame_rect(1080, 1920, 1920, 1080, 0.08);
    assert!((r9[0] - pad).abs() < 1e-3);
    assert!((r9[1] - pad).abs() < 1e-3);
    assert!((r9[2] - (1080.0 - 2.0 * pad)).abs() < 1e-3);
    assert!((r9[3] - (1920.0 - 2.0 * pad)).abs() < 1e-3);
}

#[test]
fn unzoomed_quadrant_render_verifies_padding_rounded_corners_shadow_and_quadrants() {
    let w = 640_u32;
    let h = 360_u32;
    let mut renderer = StudioRenderer::new_headless(w, h, w, h).unwrap();
    let info = renderer.adapter_info();
    eprintln!(
        "[frameline-render test] GPU adapter: {} | backend={} | type={}",
        info.name, info.backend, info.device_type
    );
    assert!(!info.name.is_empty());

    let src = make_quadrant_image(w, h);
    let canvas = CanvasStyle {
        aspect_ratio: AspectRatio::Ratio16x9,
        output_width: w,
        output_height: h,
        background: BackgroundStyle::Solid {
            rgba: [0.35, 0.42, 0.55, 1.0],
        },
        padding: 0.10,
        corner_radius_px: 20.0,
        shadow_opacity: 0.65,
        shadow_blur_px: 28.0,
        shadow_offset_y_px: 12.0,
        inset_border_opacity: 0.14,
    };
    let mb = MotionBlurConfig::default();
    let cursor_cfg = CursorConfig {
        enabled: false,
        ..CursorConfig::default()
    };

    let input = FrameRenderInput {
        src_rgba: &src,
        src_width: w,
        src_height: h,
        camera: static_camera(CameraState::default()),
        cursor: SmoothedCursorSample::default(),
        canvas: &canvas,
        motion_blur: &mb,
        cursor_config: &cursor_cfg,
        is_export: false,
    };

    let out = renderer.render_frame(&input).unwrap();
    assert_eq!(out.len(), (w * h * 4) as usize);

    let rect = compute_inner_frame_rect(w, h, w, h, canvas.padding);
    let expected_bg = [
        (0.35_f32 * 255.0).round() as i32,
        (0.42_f32 * 255.0).round() as i32,
        (0.55_f32 * 255.0).round() as i32,
    ];

    // 1. Outer corner (4, 4) matches studio backdrop (padding works)
    let corner = pixel_at(&out, w, 4, 4);
    assert!(
        (i32::from(corner[0]) - expected_bg[0]).abs() <= 4
            && (i32::from(corner[1]) - expected_bg[1]).abs() <= 4
            && (i32::from(corner[2]) - expected_bg[2]).abs() <= 4,
        "outer corner (4,4) should match backdrop {expected_bg:?}, got {corner:?}"
    );

    // 2. Top-left bounding box corner just outside rounded SDF is backdrop (not Red screen pixel)
    let rx0 = rect[0].ceil() as u32;
    let ry0 = rect[1].ceil() as u32;
    let rounded_corner_px = pixel_at(&out, w, rx0 + 1, ry0 + 1);
    assert!(
        rounded_corner_px[0] < 150 && rounded_corner_px[2] > 90,
        "rounded corner outside SDF at ({}, {}) should be backdrop, not Red screen: {rounded_corner_px:?}",
        rx0 + 1,
        ry0 + 1
    );

    // 3. Center sits at exact quadrant intersection: offsets +/- 30px from center sample each quadrant
    let cx = w / 2;
    let cy = h / 2;
    let tl = pixel_at(&out, w, cx - 30, cy - 30);
    let tr = pixel_at(&out, w, cx + 30, cy - 30);
    let bl = pixel_at(&out, w, cx - 30, cy + 30);
    let br = pixel_at(&out, w, cx + 30, cy + 30);
    assert!(tl[0] > 230 && tl[1] < 20 && tl[2] < 20, "top-left should be Red: {tl:?}");
    assert!(tr[1] > 230 && tr[0] < 20 && tr[2] < 20, "top-right should be Green: {tr:?}");
    assert!(bl[2] > 230 && bl[0] < 20 && bl[1] < 20, "bottom-left should be Blue: {bl:?}");
    assert!(br[0] > 230 && br[1] > 230 && br[2] < 20, "bottom-right should be Yellow: {br:?}");

    // 4. Shadow region just below screen bottom edge is darker than top backdrop
    let top_bg = pixel_at(&out, w, cx, 6);
    let bottom_edge_y = (rect[1] + rect[3]).ceil() as u32;
    let shadow_px = pixel_at(&out, w, cx, (bottom_edge_y + 6).min(h - 1));
    assert!(
        luma(shadow_px) + 15.0 < luma(top_bg),
        "shadow below screen bottom ({shadow_px:?}, luma={}) should be noticeably darker than top backdrop ({top_bg:?}, luma={})",
        luma(shadow_px),
        luma(top_bg),
    );
}

#[test]
fn zoomed_render_maps_virtual_camera_to_green_quadrant() {
    let w = 640_u32;
    let h = 360_u32;
    let mut renderer = StudioRenderer::new_headless(w, h, w, h).unwrap();
    let src = make_quadrant_image(w, h);
    let canvas = CanvasStyle {
        background: BackgroundStyle::Gradient {
            preset: GradientPreset::AlpineSlate,
        },
        ..CanvasStyle::default()
    };
    let mb = MotionBlurConfig::default();
    let cursor_cfg = CursorConfig {
        enabled: false,
        ..CursorConfig::default()
    };

    let scale = 2.2_f32;
    let zoomed_cam = CameraState {
        center_x: 0.75,
        center_y: 0.25,
        zoom: scale,
        view_w: 1.0 / scale,
        view_h: 1.0 / scale,
    };

    let input = FrameRenderInput {
        src_rgba: &src,
        src_width: w,
        src_height: h,
        camera: static_camera(zoomed_cam),
        cursor: SmoothedCursorSample::default(),
        canvas: &canvas,
        motion_blur: &mb,
        cursor_config: &cursor_cfg,
        is_export: true,
    };

    let out = renderer.render_frame(&input).unwrap();
    let center = pixel_at(&out, w, w / 2, h / 2);
    assert!(
        center[1] > 200 && center[0] < 40 && center[2] < 40,
        "center pixel at zoom=2.2 center=(0.75,0.25) must be strongly Green, got {center:?}"
    );
}

#[test]
fn cursor_overlay_renders_crisp_white_outline_at_center_and_supports_all_styles() {
    let w = 640_u32;
    let h = 360_u32;
    let mut renderer = StudioRenderer::new_headless(w, h, w, h).unwrap();
    let black_src = vec![0_u8; (w * h * 4) as usize];
    let canvas = CanvasStyle {
        padding: 0.08,
        ..CanvasStyle::default()
    };
    let mb = MotionBlurConfig::default();

    for style in [
        CursorVisualStyle::StudioCrisp,
        CursorVisualStyle::HighContrast,
        CursorVisualStyle::MinimalDot,
    ] {
        let cursor_cfg = CursorConfig {
            enabled: true,
            scale: 1.35,
            click_ripple: true,
            velocity_tilt: true,
            style,
            ..CursorConfig::default()
        };
        let cursor = SmoothedCursorSample {
            t_ns: 0,
            x: 0.5,
            y: 0.5,
            vx: 0.0,
            vy: 0.0,
            visible: true,
            opacity: 1.0,
            scale: 1.35,
            click_ripple_progress: 0.35,
            click_x: 0.5,
            click_y: 0.5,
            tilt_rad: 0.05,
            kind: CursorKind::Default,
        };

        let input = FrameRenderInput {
            src_rgba: &black_src,
            src_width: w,
            src_height: h,
            camera: static_camera(CameraState::default()),
            cursor,
            canvas: &canvas,
            motion_blur: &mb,
            cursor_config: &cursor_cfg,
            is_export: false,
        };

        let out = renderer.render_frame(&input).unwrap();
        let cx = w / 2;
        let cy = h / 2;

        // Inspect a small patch around center for crisp bright white cursor outline pixels
        let mut bright_white_count = 0_u32;
        let radius = if style == CursorVisualStyle::MinimalDot {
            14_u32
        } else {
            6_u32
        };
        for dy in 0..=(radius * 2) {
            for dx in 0..=(radius * 2) {
                let px = pixel_at(&out, w, cx - radius + dx, cy - radius + dy);
                if px[0] > 210 && px[1] > 210 && px[2] > 210 {
                    bright_white_count += 1;
                }
            }
        }
        assert!(
            bright_white_count > 0,
            "expected bright white cursor pixels near center for style {style:?}, found 0"
        );
    }
}

#[test]
fn motion_blur_blends_across_seam_when_panning_and_stays_sharp_when_static() {
    let w = 640_u32;
    let h = 360_u32;
    let mut renderer = StudioRenderer::new_headless(w, h, w, h).unwrap();
    let src = make_quadrant_image(w, h);
    let canvas = CanvasStyle {
        padding: 0.05,
        ..CanvasStyle::default()
    };
    let cursor_cfg = CursorConfig {
        enabled: false,
        ..CursorConfig::default()
    };
    let mb = MotionBlurConfig {
        enabled: true,
        shutter_angle: 0.5,
        preview_samples: 8,
        export_samples: 12,
        velocity_threshold: 0.002,
    };

    // Moving horizontally across the Red/Green vertical seam (y = 0.25, x = 0.50)
    let pan_cam = CameraFrameSample {
        current: CameraState {
            center_x: 0.50,
            center_y: 0.25,
            zoom: 2.0,
            view_w: 0.5,
            view_h: 0.5,
        },
        prev_shutter: CameraState {
            center_x: 0.44,
            center_y: 0.25,
            zoom: 2.0,
            view_w: 0.5,
            view_h: 0.5,
        },
        next_shutter: CameraState {
            center_x: 0.56,
            center_y: 0.25,
            zoom: 2.0,
            view_w: 0.5,
            view_h: 0.5,
        },
    };

    let out_blur = renderer
        .render_frame(&FrameRenderInput {
            src_rgba: &src,
            src_width: w,
            src_height: h,
            camera: pan_cam,
            cursor: SmoothedCursorSample::default(),
            canvas: &canvas,
            motion_blur: &mb,
            cursor_config: &cursor_cfg,
            is_export: true,
        })
        .unwrap();

    // Right at center seam, motion blur mixes Red + Green so both R and G are elevated
    let seam_px = pixel_at(&out_blur, w, w / 2, h / 2);
    assert!(
        seam_px[0] > 70 && seam_px[1] > 70 && seam_px[2] < 30,
        "expected directional motion blur to blend Red & Green across seam, got {seam_px:?}"
    );

    // Stationary camera at the exact same position must remain razor-sharp (zero softness)
    let out_static = renderer
        .render_frame(&FrameRenderInput {
            src_rgba: &src,
            src_width: w,
            src_height: h,
            camera: static_camera(pan_cam.current),
            cursor: SmoothedCursorSample::default(),
            canvas: &canvas,
            motion_blur: &mb,
            cursor_config: &cursor_cfg,
            is_export: true,
        })
        .unwrap();
    let left_of_seam = pixel_at(&out_static, w, w / 2 - 4, h / 2);
    let right_of_seam = pixel_at(&out_static, w, w / 2 + 4, h / 2);
    assert!(
        left_of_seam[0] > 230 && left_of_seam[1] < 20,
        "static camera left of seam should be crisp Red, got {left_of_seam:?}"
    );
    assert!(
        right_of_seam[1] > 230 && right_of_seam[0] < 20,
        "static camera right of seam should be crisp Green, got {right_of_seam:?}"
    );
}

#[test]
fn continuous_60_frame_loop_reuses_renderer_and_output_buffer_without_reallocation() {
    let w = 640_u32;
    let h = 360_u32;
    let mut renderer = StudioRenderer::new_headless(w, h, w, h).unwrap();
    let src = make_quadrant_image(w, h);
    let canvas = CanvasStyle::default();
    let mb = MotionBlurConfig::default();
    let cursor_cfg = CursorConfig::default();

    let expected_len = (w * h * 4) as usize;
    let mut out_rgba = Vec::with_capacity(expected_len);
    let initial_ptr = out_rgba.as_ptr();
    let initial_cap = out_rgba.capacity();

    for frame in 0..60_u32 {
        let t = frame as f32 / 59.0;
        let zoom = (1.0 + 1.2 * (t * std::f32::consts::PI).sin()).max(1.0);
        let view = (1.0 / zoom).clamp(0.1, 1.0);
        let (cx, cy) = frameline_core::clamp_camera_center(0.3 + 0.4 * t, 0.3 + 0.4 * (1.0 - t), view, view);
        let cam = CameraState {
            center_x: cx,
            center_y: cy,
            zoom,
            view_w: view,
            view_h: view,
        };
        let cursor = SmoothedCursorSample {
            t_ns: u64::from(frame) * 16_666_667,
            x: cx,
            y: cy,
            visible: true,
            opacity: 1.0,
            scale: 1.35,
            click_ripple_progress: if frame < 20 { frame as f32 / 20.0 } else { 0.0 },
            click_x: cx,
            click_y: cy,
            tilt_rad: 0.08 * (t - 0.5),
            ..SmoothedCursorSample::default()
        };

        // Repeated no-op resize must succeed cleanly
        renderer.resize(w, h, w, h).unwrap();
        renderer
            .render_frame_into(
                &FrameRenderInput {
                    src_rgba: &src,
                    src_width: w,
                    src_height: h,
                    camera: static_camera(cam),
                    cursor,
                    canvas: &canvas,
                    motion_blur: &mb,
                    cursor_config: &cursor_cfg,
                    is_export: false,
                },
                &mut out_rgba,
            )
            .unwrap();

        assert_eq!(out_rgba.len(), expected_len);
        assert_eq!(
            out_rgba.as_ptr(),
            initial_ptr,
            "output buffer unexpectedly reallocated on frame {frame}"
        );
        assert_eq!(out_rgba.capacity(), initial_cap);
    }

    // Verify resize to non-256-aligned width (e.g. 300x200 -> unpadded row=1200, padded=1280) works
    let nw = 300_u32;
    let nh = 200_u32;
    renderer.resize(nw, nh, w, h).unwrap();
    let resized_out = renderer
        .render_frame(&FrameRenderInput {
            src_rgba: &src,
            src_width: w,
            src_height: h,
            camera: static_camera(CameraState::default()),
            cursor: SmoothedCursorSample::default(),
            canvas: &canvas,
            motion_blur: &mb,
            cursor_config: &cursor_cfg,
            is_export: false,
        })
        .unwrap();
    assert_eq!(resized_out.len(), (nw * nh * 4) as usize);

    // Verify invalid dimensions return RenderError cleanly (no panic)
    assert!(matches!(
        renderer.resize(0, 100, w, h),
        Err(RenderError::InvalidDimensions { .. })
    ));
}

#[test]
fn save_rgba_png_writes_valid_decodable_png() {
    let w = 64_u32;
    let h = 64_u32;
    let rgba = make_quadrant_image(w, h);
    let out_path = std::env::temp_dir().join("frameline_render_test_quadrant.png");

    StudioRenderer::save_rgba_png(&out_path, w, h, &rgba).unwrap();

    let file = std::fs::File::open(&out_path).unwrap();
    let decoder = png::Decoder::new(file);
    let mut reader = decoder.read_info().unwrap();
    let mut decoded = vec![0_u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut decoded).unwrap();
    assert_eq!(info.width, w);
    assert_eq!(info.height, h);
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(&decoded[..info.buffer_size()], rgba.as_slice());

    let _ = std::fs::remove_file(&out_path);
}

#[test]
fn wallpaper_backdrop_loads_png_with_blur_caches_disk_io_and_falls_back_gracefully() {
    let w = 640_u32;
    let h = 360_u32;
    let mut renderer = StudioRenderer::new_headless(w, h, w, h).unwrap();

    // Generate a vivid split wallpaper PNG: left half magenta, right half cyan.
    let wp_w = 320_u32;
    let wp_h = 180_u32;
    let mut wp_rgba = Vec::with_capacity((wp_w * wp_h * 4) as usize);
    for _y in 0..wp_h {
        for x in 0..wp_w {
            if x < wp_w / 2 {
                wp_rgba.extend_from_slice(&[240, 20, 180, 255]);
            } else {
                wp_rgba.extend_from_slice(&[10, 220, 240, 255]);
            }
        }
    }

    let pid = std::process::id();
    let wp_path = std::env::temp_dir().join(format!("frameline_test_wallpaper_{pid}.png"));
    StudioRenderer::save_rgba_png(&wp_path, wp_w, wp_h, &wp_rgba).unwrap();

    let black_src = vec![0_u8; (w * h * 4) as usize];
    let mb = MotionBlurConfig::default();
    let cursor_cfg = CursorConfig {
        enabled: false,
        ..CursorConfig::default()
    };

    let wp_canvas_blur = CanvasStyle {
        aspect_ratio: AspectRatio::Ratio16x9,
        output_width: w,
        output_height: h,
        background: BackgroundStyle::Wallpaper {
            path: wp_path.to_string_lossy().into_owned(),
            blur_px: 12.0,
        },
        padding: 0.12,
        shadow_opacity: 0.0,
        ..CanvasStyle::default()
    };

    let blurred_out = renderer
        .render_frame(&FrameRenderInput {
            src_rgba: &black_src,
            src_width: w,
            src_height: h,
            camera: static_camera(CameraState::default()),
            cursor: SmoothedCursorSample::default(),
            canvas: &wp_canvas_blur,
            motion_blur: &mb,
            cursor_config: &cursor_cfg,
            is_export: true,
        })
        .unwrap();

    // Outer top backdrop pixels reflect the wallpaper colors clearly.
    let left_bg = pixel_at(&blurred_out, w, 24, 10);
    let right_bg = pixel_at(&blurred_out, w, w - 24, 10);
    let seam_bg = pixel_at(&blurred_out, w, w / 2, 10);
    let near_seam_left = pixel_at(&blurred_out, w, w / 2 - 4, 10);

    assert!(
        left_bg[0] > 210 && left_bg[1] < 50 && left_bg[2] > 150,
        "left wallpaper backdrop should be vivid magenta, got {left_bg:?}"
    );
    assert!(
        right_bg[0] < 40 && right_bg[1] > 190 && right_bg[2] > 210,
        "right wallpaper backdrop should be vivid cyan, got {right_bg:?}"
    );
    assert!(
        seam_bg[0] > 80 && seam_bg[1] > 80 && seam_bg[2] > 170,
        "blurred seam between magenta and cyan should smoothly blend both channels, got {seam_bg:?}"
    );

    // Compare against unblurred wallpaper (blur_px = 0.0): cache must be reused (load count == 1).
    let wp_canvas_sharp = CanvasStyle {
        background: BackgroundStyle::Wallpaper {
            path: wp_path.to_string_lossy().into_owned(),
            blur_px: 0.0,
        },
        ..wp_canvas_blur.clone()
    };
    let sharp_out = renderer
        .render_frame(&FrameRenderInput {
            src_rgba: &black_src,
            src_width: w,
            src_height: h,
            camera: static_camera(CameraState::default()),
            cursor: SmoothedCursorSample::default(),
            canvas: &wp_canvas_sharp,
            motion_blur: &mb,
            cursor_config: &cursor_cfg,
            is_export: true,
        })
        .unwrap();

    assert_eq!(
        renderer.wallpaper_load_count(),
        1,
        "wallpaper PNG must be cached across frames without reloading from disk"
    );

    let sharp_near_seam_left = pixel_at(&sharp_out, w, w / 2 - 4, 10);
    assert!(
        near_seam_left[1] > sharp_near_seam_left[1] + 20,
        "blur_px=12 should bleed cyan green channel across seam ({near_seam_left:?}) vs sharp ({sharp_near_seam_left:?})"
    );

    // Invalid / missing PNG path must fall back gracefully to ObsidianMist gradient without error.
    let bad_path = std::env::temp_dir().join(format!("frameline_test_bad_wallpaper_{pid}.png"));
    std::fs::write(&bad_path, b"not a valid png file").unwrap();

    let fallback_canvas = CanvasStyle {
        background: BackgroundStyle::Wallpaper {
            path: bad_path.to_string_lossy().into_owned(),
            blur_px: 12.0,
        },
        ..wp_canvas_blur.clone()
    };
    let fallback_out = renderer
        .render_frame(&FrameRenderInput {
            src_rgba: &black_src,
            src_width: w,
            src_height: h,
            camera: static_camera(CameraState::default()),
            cursor: SmoothedCursorSample::default(),
            canvas: &fallback_canvas,
            motion_blur: &mb,
            cursor_config: &cursor_cfg,
            is_export: true,
        })
        .unwrap();

    let obsidian_canvas = CanvasStyle {
        background: BackgroundStyle::Gradient {
            preset: GradientPreset::ObsidianMist,
        },
        ..wp_canvas_blur
    };
    let obsidian_out = renderer
        .render_frame(&FrameRenderInput {
            src_rgba: &black_src,
            src_width: w,
            src_height: h,
            camera: static_camera(CameraState::default()),
            cursor: SmoothedCursorSample::default(),
            canvas: &obsidian_canvas,
            motion_blur: &mb,
            cursor_config: &cursor_cfg,
            is_export: true,
        })
        .unwrap();

    assert_eq!(
        fallback_out, obsidian_out,
        "invalid PNG wallpaper must fall back identically to GradientPreset::ObsidianMist"
    );

    // Verify non-RGBA (24-bit RGB) square wallpaper loads and cover-crops cleanly without error.
    let rgb_path = std::env::temp_dir().join(format!("frameline_test_rgb_wp_{pid}.png"));
    {
        let file = std::fs::File::create(&rgb_path).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 64, 64);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let rgb_data = [20_u8, 190, 90].repeat(64 * 64);
        writer.write_image_data(&rgb_data).unwrap();
    }
    let rgb_wp_canvas = CanvasStyle {
        background: BackgroundStyle::Wallpaper {
            path: rgb_path.to_string_lossy().into_owned(),
            blur_px: 8.0,
        },
        ..obsidian_canvas
    };
    let rgb_out = renderer
        .render_frame(&FrameRenderInput {
            src_rgba: &black_src,
            src_width: w,
            src_height: h,
            camera: static_camera(CameraState::default()),
            cursor: SmoothedCursorSample::default(),
            canvas: &rgb_wp_canvas,
            motion_blur: &mb,
            cursor_config: &cursor_cfg,
            is_export: false,
        })
        .unwrap();
    let rgb_corner = pixel_at(&rgb_out, w, 16, 10);
    assert!(
        rgb_corner[0] < 45 && rgb_corner[1] > 170 && rgb_corner[2] > 70,
        "24-bit RGB PNG wallpaper should decode and render green-teal backdrop, got {rgb_corner:?}"
    );
    assert_eq!(renderer.wallpaper_load_count(), 2);

    let _ = std::fs::remove_file(&wp_path);
    let _ = std::fs::remove_file(&bad_path);
    let _ = std::fs::remove_file(&rgb_path);
}

#[test]
fn keystroke_hud_overlay_renders_pill_and_white_glyphs_at_bottom_center_and_clears_cleanly() {
    let w = 640_u32;
    let h = 360_u32;
    let mut renderer = StudioRenderer::new_headless(w, h, w, h).unwrap();
    assert_eq!(renderer.output_dimensions(), (w, h));
    assert_eq!(renderer.source_dimensions(), (w, h));
    assert_eq!(renderer.keystroke_overlay(), None);

    // Mid-tone screen + bright solid backdrop so both dark #131519 pill and #F3F4F6 white glyphs stand out.
    let mut mid_src = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        mid_src.extend_from_slice(&[130, 140, 150, 255]);
    }
    let canvas = CanvasStyle {
        aspect_ratio: AspectRatio::Ratio16x9,
        output_width: w,
        output_height: h,
        background: BackgroundStyle::Solid {
            rgba: [0.68, 0.72, 0.78, 1.0],
        },
        padding: 0.08,
        shadow_opacity: 0.0,
        ..CanvasStyle::default()
    };
    let mb = MotionBlurConfig::default();
    let cursor_cfg = CursorConfig {
        enabled: false,
        ..CursorConfig::default()
    };
    let input = FrameRenderInput {
        src_rgba: &mid_src,
        src_width: w,
        src_height: h,
        camera: static_camera(CameraState::default()),
        cursor: SmoothedCursorSample::default(),
        canvas: &canvas,
        motion_blur: &mb,
        cursor_config: &cursor_cfg,
        is_export: false,
    };

    let baseline = renderer.render_frame(&input).unwrap();

    // Calling set_keystroke_overlay twice with the same text must only upload once.
    renderer.set_keystroke_overlay(Some("CTRL + K"));
    renderer.set_keystroke_overlay(Some("  CTRL + K "));
    assert_eq!(renderer.keystroke_overlay(), Some("CTRL + K"));
    assert_eq!(renderer.hud_upload_count(), 1);

    let with_hud = renderer.render_frame(&input).unwrap();

    // Inspect bottom-center region around (w/2, h - 54).
    let cx = w / 2;
    let cy = h - 54;
    let mut dark_pill_pixels = 0_u32;
    let mut white_glyph_pixels = 0_u32;
    for y in (cy - 22)..=(cy + 22) {
        for x in (cx - 90)..=(cx + 90) {
            let px = pixel_at(&with_hud, w, x, y);
            let base = pixel_at(&baseline, w, x, y);
            if luma(px) < 60.0 && luma(base) > 120.0 {
                dark_pill_pixels += 1;
            }
            if px[0] > 230 && px[1] > 230 && px[2] > 230 && base[0] < 210 {
                white_glyph_pixels += 1;
            }
        }
    }

    assert!(
        dark_pill_pixels > 500,
        "expected dark translucent pill interior at bottom-center, found {dark_pill_pixels} dark pixels"
    );
    assert!(
        white_glyph_pixels > 150,
        "expected crisp #F3F4F6 glyph pixels inside keystroke pill, found {white_glyph_pixels} white pixels"
    );

    // Top-left corner far from bottom-center HUD must remain untouched.
    assert_eq!(pixel_at(&with_hud, w, 12, 12), pixel_at(&baseline, w, 12, 12));

    // Long mixed-case labels should switch to compact scale / truncate without panicking.
    renderer.set_keystroke_overlay(Some("Ctrl + Shift + Alt + Super + Backspace + Space"));
    assert_eq!(renderer.hud_upload_count(), 2);
    let long_hud = renderer.render_frame(&input).unwrap();
    assert_eq!(long_hud.len(), (w * h * 4) as usize);

    // Clearing the overlay must restore the baseline frame pixel-for-pixel.
    renderer.set_keystroke_overlay(None);
    assert_eq!(renderer.keystroke_overlay(), None);
    let cleared = renderer.render_frame(&input).unwrap();
    assert_eq!(
        cleared, baseline,
        "clearing keystroke overlay with None must remove HUD cleanly"
    );
}

#[test]
fn preview_and_single_frame_png_helpers_work_cleanly() {
    let w = 320_u32;
    let h = 180_u32;
    let mut renderer = StudioRenderer::new_headless(w, h, w, h).unwrap();
    let src = make_quadrant_image(w, h);
    let canvas = CanvasStyle::default();
    let mb = MotionBlurConfig::default();
    let cursor_cfg = CursorConfig::default();
    let input = FrameRenderInput {
        src_rgba: &src,
        src_width: w,
        src_height: h,
        camera: static_camera(CameraState::default()),
        cursor: SmoothedCursorSample::default(),
        canvas: &canvas,
        motion_blur: &mb,
        cursor_config: &cursor_cfg,
        is_export: true,
    };

    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    let initial_ptr = buf.as_ptr();
    let dims = renderer.render_preview_rgba(&input, &mut buf).unwrap();
    assert_eq!(dims, (w, h));
    assert_eq!(buf.len(), (w * h * 4) as usize);
    assert_eq!(buf.as_ptr(), initial_ptr);

    let pid = std::process::id();
    let png_path = std::env::temp_dir().join(format!("frameline_render_single_frame_{pid}.png"));
    renderer.render_frame_to_png(&input, &png_path).unwrap();

    let file = std::fs::File::open(&png_path).unwrap();
    let decoder = png::Decoder::new(file);
    let mut reader = decoder.read_info().unwrap();
    let mut decoded = vec![0_u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut decoded).unwrap();
    assert_eq!((info.width, info.height), (w, h));
    assert_eq!(info.color_type, png::ColorType::Rgba);

    let _ = std::fs::remove_file(&png_path);
}
