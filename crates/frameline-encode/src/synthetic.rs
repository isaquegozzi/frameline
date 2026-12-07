use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::encoder::StreamingEncoder;
use crate::error::EncodeError;
use crate::types::{EncodeConfig, VideoCodec};

/// Quadrant RGBA8 colors chosen to stay sharply separable after YUV420p conversion.
const COLOR_RED: [u8; 4] = [224, 44, 44, 255];
const COLOR_GREEN: [u8; 4] = [44, 204, 72, 255];
const COLOR_BLUE: [u8; 4] = [44, 96, 228, 255];
const COLOR_YELLOW: [u8; 4] = [236, 208, 44, 255];
const COLOR_CROSSHAIR: [u8; 4] = [24, 28, 36, 255];
const COLOR_BAR_TRACK: [u8; 4] = [18, 20, 26, 255];
const COLOR_BAR_FILL: [u8; 4] = [244, 247, 255, 255];
const COLOR_BAR_HEAD: [u8; 4] = [56, 214, 248, 255];

/// Generates a crisp deterministic 4-quadrant synthetic test video directly via
/// [`StreamingEncoder`]:
/// - Top-Left: Red
/// - Top-Right: Green
/// - Bottom-Left: Blue
/// - Bottom-Right: Yellow
/// - Subtle grid lines, crisp center crosshair, and a smooth moving bottom time bar.
///
/// Container codec is inferred from `path` extension (`.webm` -> VP9, `.gif` -> 2-pass GIF,
/// `.mp4`/`.mkv`/other -> H.264).
pub fn generate_synthetic_quadrant_video(
    path: &Path,
    width: u32,
    height: u32,
    fps: u32,
    duration_sec: f64,
) -> Result<(), EncodeError> {
    if width == 0 || height == 0 {
        return Err(EncodeError::InvalidConfig(format!(
            "synthetic video dimensions must be positive, got {width}x{height}"
        )));
    }
    if fps == 0 {
        return Err(EncodeError::InvalidConfig(
            "synthetic video fps must be positive".to_owned(),
        ));
    }
    if !duration_sec.is_finite() || duration_sec <= 0.0 {
        return Err(EncodeError::InvalidConfig(format!(
            "synthetic video duration_sec must be finite and positive, got {duration_sec}"
        )));
    }

    let total_frames = ((duration_sec * f64::from(fps)).round().max(1.0)) as u64;
    let codec = infer_codec_from_path(path);

    let config = EncodeConfig {
        width,
        height,
        fps: f64::from(fps),
        codec,
        crf: 18,
        preferred_hw: true,
        output_path: path.to_path_buf(),
        total_frames,
        audio_system_path: None,
        audio_mic_path: None,
        mic_gain_db: 0.0,
        system_gain_db: 0.0,
        mic_muted: false,
        system_muted: false,
    };

    let frame_byte_len = config.frame_byte_len()?;
    let cancel = Arc::new(AtomicBool::new(false));
    let mut encoder = StreamingEncoder::start(config, cancel)?;

    let base_frame = build_quadrant_base_frame(width, height, frame_byte_len);
    let mut frame = vec![0u8; frame_byte_len];

    for frame_idx in 0..total_frames {
        frame.copy_from_slice(&base_frame);
        draw_time_indicator_bar(&mut frame, width, height, frame_idx, total_frames);
        let _ = encoder.write_frame(&frame)?;
    }

    let _ = encoder.finish()?;
    Ok(())
}

fn infer_codec_from_path(path: &Path) -> VideoCodec {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("webm") => VideoCodec::Vp9,
        Some(ext) if ext.eq_ignore_ascii_case("gif") => VideoCodec::Gif,
        _ => VideoCodec::H264,
    }
}

fn build_quadrant_base_frame(width: u32, height: u32, frame_byte_len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; frame_byte_len];
    let mid_x = width / 2;
    let mid_y = height / 2;
    let grid_step_x = (width / 16).max(32);
    let grid_step_y = (height / 12).max(32);
    let w_usize = width as usize;

    for y in 0..height {
        let is_center_h = y + 1 == mid_y || y == mid_y;
        let is_grid_h = y > 0 && y % grid_step_y == 0;
        let row_offset = (y as usize) * w_usize * 4;

        for x in 0..width {
            let is_center_v = x + 1 == mid_x || x == mid_x;
            let is_grid_v = x > 0 && x % grid_step_x == 0;

            let mut px = if is_center_h || is_center_v {
                COLOR_CROSSHAIR
            } else if x < mid_x && y < mid_y {
                COLOR_RED
            } else if x >= mid_x && y < mid_y {
                COLOR_GREEN
            } else if x < mid_x {
                COLOR_BLUE
            } else {
                COLOR_YELLOW
            };

            if !(is_center_h || is_center_v) && (is_grid_h || is_grid_v) {
                // Subtle hairline grid tint (~18% darkened toward neutral dark).
                px[0] = ((u16::from(px[0]) * 82) / 100) as u8;
                px[1] = ((u16::from(px[1]) * 82) / 100) as u8;
                px[2] = ((u16::from(px[2]) * 82) / 100) as u8;
            }

            let offset = row_offset + (x as usize) * 4;
            buf[offset..offset + 4].copy_from_slice(&px);
        }
    }

    buf
}

fn draw_time_indicator_bar(
    frame: &mut [u8],
    width: u32,
    height: u32,
    frame_idx: u64,
    total_frames: u64,
) {
    let bar_h = (height / 24).clamp(6, 24).min(height);
    let y_start = height.saturating_sub(bar_h);
    let denom = total_frames.max(1);
    let fill_x = ((((frame_idx + 1).min(denom)) * u64::from(width)) / denom) as u32;
    let marker_half = (width / 160).max(2);
    let marker_start = fill_x.saturating_sub(marker_half);
    let marker_end = (fill_x + marker_half).min(width);
    let w_usize = width as usize;

    for y in y_start..height {
        let row_offset = (y as usize) * w_usize * 4;
        for x in 0..width {
            let px = if x >= marker_start && x < marker_end {
                COLOR_BAR_HEAD
            } else if x < fill_x {
                COLOR_BAR_FILL
            } else {
                COLOR_BAR_TRACK
            };
            let offset = row_offset + (x as usize) * 4;
            frame[offset..offset + 4].copy_from_slice(&px);
        }
    }
}
