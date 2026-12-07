#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod decoder;
pub mod encoder;
pub mod error;
pub mod probe;
pub mod synthetic;
pub mod types;

pub use decoder::RawVideoDecoder;
pub use encoder::StreamingEncoder;
pub use error::EncodeError;
pub use probe::{probe_available_hw_encoders, probe_media};
pub use synthetic::generate_synthetic_quadrant_video;
pub use types::{
    EncodeConfig, EncodeProgress, EncodeSummary, ExportPreset, HardwareEncoderKind, ProbeResult,
    VideoCodec,
};

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::encoder::build_ffmpeg_args;
    use crate::probe::{SelectedEncoder, parse_ffprobe_json, parse_hms_duration, parse_rational};

    fn unique_temp_path(stem: &str, ext: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let pid = std::process::id();
        std::env::temp_dir().join(format!("frameline_encode_{stem}_{pid}_{nanos}.{ext}"))
    }

    struct TempFileGuard(PathBuf);

    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn make_solid_gradient_frame(width: u32, height: u32, frame_idx: u64) -> Vec<u8> {
        let mut buf = vec![0u8; (width as usize) * (height as usize) * 4];
        let shift = ((frame_idx * 7) % 256) as u8;
        for y in 0..height {
            let g = ((y * 255) / height.max(1)) as u8;
            for x in 0..width {
                let r = ((x * 255) / width.max(1)) as u8;
                let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
                buf[idx] = r.wrapping_add(shift);
                buf[idx + 1] = g;
                buf[idx + 2] = 180u8.wrapping_sub(shift / 2);
                buf[idx + 3] = 255;
            }
        }
        buf
    }

    #[test]
    fn probe_encoders_detects_libx264_and_logs_hw() {
        let detected = probe_available_hw_encoders();
        eprintln!("Detected encoders on host: {detected:?}");

        assert!(
            detected.contains(&HardwareEncoderKind::SoftwareLibx264),
            "expected SoftwareLibx264 in detected encoders: {detected:?}"
        );
        assert!(
            detected.contains(&HardwareEncoderKind::GifTwoPass),
            "expected GifTwoPass in detected encoders: {detected:?}"
        );
        for kind in &detected {
            assert!(!kind.ffmpeg_name().is_empty());
        }
    }

    #[test]
    fn round_trip_mp4_encode_and_probe() {
        let out_path = unique_temp_path("roundtrip_mp4", "mp4");
        let _guard = TempFileGuard(out_path.clone());

        let width = 640u32;
        let height = 360u32;
        let fps = 30.0;
        let total_frames = 30u64;

        let config = EncodeConfig {
            width,
            height,
            fps,
            codec: VideoCodec::H264,
            crf: 18,
            preferred_hw: true,
            output_path: out_path.clone(),
            total_frames,
            audio_system_path: None,
            audio_mic_path: None,
            mic_gain_db: 0.0,
            system_gain_db: 0.0,
            mic_muted: false,
            system_muted: false,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let mut encoder = StreamingEncoder::start(config, cancel).unwrap();
        let mut last_progress = None;

        for i in 0..total_frames {
            let frame = make_solid_gradient_frame(width, height, i);
            let progress = encoder.write_frame(&frame).unwrap();
            assert_eq!(progress.frames_written, i + 1);
            assert_eq!(progress.total_frames, total_frames);
            last_progress = Some(progress);
        }

        let final_progress = last_progress.unwrap();
        assert!((final_progress.percent - 100.0).abs() < 0.01);

        let summary = encoder.finish().unwrap();
        eprintln!(
            "MP4 round-trip summary: encoder={}, frames={}, size={}B, avg_fps={:.1}",
            summary.encoder_used, summary.frames_written, summary.file_size_bytes, summary.avg_fps
        );
        assert_eq!(summary.frames_written, total_frames);
        assert!(summary.file_size_bytes > 500);
        assert_eq!(summary.output_path, out_path);

        let probe = probe_media(&out_path).unwrap();
        assert_eq!(probe.width, 640);
        assert_eq!(probe.height, 360);
        assert_eq!(probe.codec_name, "h264");
        assert!(
            probe.duration_sec >= 0.85,
            "expected duration >= 0.85s, got {}",
            probe.duration_sec
        );
        assert!((probe.fps() - 30.0).abs() < 0.5, "got fps {}", probe.fps());
        assert!(!probe.has_audio);

        // Round-trip decode via RawVideoDecoder verifying exact frame count & byte length.
        let mut decoder = RawVideoDecoder::open(&out_path, None, None, None).unwrap();
        assert_eq!(decoder.width(), 640);
        assert_eq!(decoder.height(), 360);
        assert_eq!(decoder.probe.codec_name, "h264");

        let expected_bytes = (width as usize) * (height as usize) * 4;
        let mut frame_buf = Vec::new();
        let mut decoded_count = 0u64;
        while decoder.read_next_frame(&mut frame_buf).unwrap() {
            assert_eq!(frame_buf.len(), expected_bytes);
            decoded_count += 1;
        }
        assert_eq!(decoded_count, total_frames);
        // Subsequent reads after EOF must continue returning Ok(false) cleanly.
        assert!(!decoder.read_next_frame(&mut frame_buf).unwrap());

        // Also verify scaled RawVideoDecoder output dimensions.
        let mut scaled = RawVideoDecoder::open(&out_path, Some(320), Some(180), None).unwrap();
        assert_eq!(scaled.width(), 320);
        assert_eq!(scaled.height(), 180);
        assert!(scaled.read_next_frame(&mut frame_buf).unwrap());
        assert_eq!(frame_buf.len(), 320 * 180 * 4);
    }

    #[test]
    fn round_trip_gif_two_pass_encode() {
        let out_path = unique_temp_path("roundtrip_gif", "gif");
        let _guard = TempFileGuard(out_path.clone());

        let width = 320u32;
        let height = 180u32;
        let total_frames = 15u64;

        let config = EncodeConfig {
            width,
            height,
            fps: 15.0,
            codec: VideoCodec::Gif,
            crf: 20,
            preferred_hw: false,
            output_path: out_path.clone(),
            total_frames,
            audio_system_path: None,
            audio_mic_path: None,
            mic_gain_db: 0.0,
            system_gain_db: 0.0,
            mic_muted: false,
            system_muted: false,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let mut encoder = StreamingEncoder::start(config, cancel).unwrap();
        for i in 0..total_frames {
            let frame = make_solid_gradient_frame(width, height, i);
            let _ = encoder.write_frame(&frame).unwrap();
        }
        let summary = encoder.finish().unwrap();
        assert_eq!(summary.encoder_used, "gif");
        assert_eq!(summary.frames_written, total_frames);
        assert!(
            summary.file_size_bytes > 100,
            "expected GIF size > 100 bytes, got {}",
            summary.file_size_bytes
        );

        let bytes = std::fs::read(&out_path).unwrap();
        assert!(bytes.len() > 100);
        assert_eq!(&bytes[..6], b"GIF89a");
    }

    #[test]
    fn clean_cancellation_returns_cancelled_error() {
        let out_path = unique_temp_path("cancelled", "mp4");
        let _guard = TempFileGuard(out_path.clone());

        let width = 320u32;
        let height = 180u32;
        let config = EncodeConfig {
            width,
            height,
            fps: 30.0,
            codec: VideoCodec::H264,
            crf: 23,
            preferred_hw: false,
            output_path: out_path.clone(),
            total_frames: 60,
            audio_system_path: None,
            audio_mic_path: None,
            mic_gain_db: 0.0,
            system_gain_db: 0.0,
            mic_muted: false,
            system_muted: false,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let mut encoder = StreamingEncoder::start(config.clone(), Arc::clone(&cancel)).unwrap();

        let frame = make_solid_gradient_frame(width, height, 0);
        let _ = encoder.write_frame(&frame).unwrap();

        cancel.store(true, Ordering::Relaxed);
        let err = encoder.write_frame(&frame).unwrap_err();
        assert!(
            matches!(err, EncodeError::Cancelled),
            "expected EncodeError::Cancelled, got {err:?}"
        );

        // Starting with an already-cancelled token must also return Cancelled immediately.
        let start_err = StreamingEncoder::start(config, cancel).err().unwrap();
        assert!(matches!(start_err, EncodeError::Cancelled));
    }

    #[test]
    fn synthetic_quadrant_video_round_trip_colors() {
        let out_path = unique_temp_path("quadrant", "mp4");
        let _guard = TempFileGuard(out_path.clone());

        generate_synthetic_quadrant_video(&out_path, 320, 180, 30, 0.5).unwrap();

        let probe = probe_media(&out_path).unwrap();
        assert_eq!(probe.width, 320);
        assert_eq!(probe.height, 180);
        assert_eq!(probe.codec_name, "h264");

        let mut decoder = RawVideoDecoder::open(&out_path, None, None, None).unwrap();
        let mut buf = Vec::new();
        assert!(decoder.read_next_frame(&mut buf).unwrap());

        let sample = |x: u32, y: u32| -> (u8, u8, u8) {
            let idx = ((y as usize) * 320 + (x as usize)) * 4;
            (buf[idx], buf[idx + 1], buf[idx + 2])
        };

        // Top-Left: Red dominant
        let (r, g, b) = sample(80, 45);
        assert!(r > 170 && g < 90 && b < 90, "TL expected red, got ({r},{g},{b})");

        // Top-Right: Green dominant
        let (r, g, b) = sample(240, 45);
        assert!(g > 150 && r < 100 && b < 110, "TR expected green, got ({r},{g},{b})");

        // Bottom-Left: Blue dominant
        let (r, g, b) = sample(80, 130);
        assert!(b > 170 && r < 100 && g < 130, "BL expected blue, got ({r},{g},{b})");

        // Bottom-Right: Yellow (high R & G, low B)
        let (r, g, b) = sample(240, 130);
        assert!(r > 180 && g > 160 && b < 100, "BR expected yellow, got ({r},{g},{b})");
    }

    #[test]
    fn dual_audio_mix_muxes_cleanly() {
        let sys_audio = unique_temp_path("sys_audio", "opus");
        let mic_audio = unique_temp_path("mic_audio", "opus");
        let out_mp4 = unique_temp_path("dual_audio", "mp4");
        let _g1 = TempFileGuard(sys_audio.clone());
        let _g2 = TempFileGuard(mic_audio.clone());
        let _g3 = TempFileGuard(out_mp4.clone());

        for (freq, dst) in [(440, &sys_audio), (880, &mic_audio)] {
            let status = Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("sine=frequency={freq}:duration=0.4"),
                    "-c:a",
                    "libopus",
                ])
                .arg(dst)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success());
        }

        let config = EncodeConfig {
            width: 320,
            height: 180,
            fps: 30.0,
            codec: VideoCodec::H264,
            crf: 22,
            preferred_hw: false,
            output_path: out_mp4.clone(),
            total_frames: 12,
            audio_system_path: Some(sys_audio),
            audio_mic_path: Some(mic_audio),
            mic_gain_db: 1.5,
            system_gain_db: -3.0,
            mic_muted: false,
            system_muted: false,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let mut encoder = StreamingEncoder::start(config, cancel).unwrap();
        for i in 0..12 {
            let frame = make_solid_gradient_frame(320, 180, i);
            let _ = encoder.write_frame(&frame).unwrap();
        }
        let summary = encoder.finish().unwrap();
        assert!(summary.file_size_bytes > 500);

        let probe = probe_media(&out_mp4).unwrap();
        assert!(probe.has_audio);
        assert_eq!(probe.width, 320);
        assert_eq!(probe.height, 180);
    }

    #[test]
    fn validation_and_helpers_behave_deterministically() {
        assert_eq!(ExportPreset::Web1080p.recommended_dimensions(), (1920, 1080));
        assert_eq!(ExportPreset::Crisp4k.recommended_dimensions(), (3840, 2160));
        assert_eq!(ExportPreset::CompactGif.recommended_codec(), VideoCodec::Gif);

        let mut cfg = EncodeConfig::from_preset(ExportPreset::Web1080p, PathBuf::from("out.mp4"));
        assert!(cfg.validate().is_ok());

        cfg.width = 641; // Odd width invalid for H.264 yuv420p
        assert!(matches!(cfg.validate(), Err(EncodeError::InvalidConfig(_))));

        assert_eq!(parse_rational("60000/1001"), Some((60000, 1001)));
        assert_eq!(parse_rational("30/1"), Some((30, 1)));
        assert_eq!(parse_rational("0/0"), None);
        assert_eq!(parse_hms_duration("00:01:30.500000000"), Some(90.5));

        let sample_json = r#"{
            "streams": [
                {
                    "codec_type": "video",
                    "codec_name": "hevc",
                    "width": 1920,
                    "height": 1080,
                    "avg_frame_rate": "60/1",
                    "r_frame_rate": "60/1",
                    "nb_frames": "300",
                    "tags": { "DURATION": "00:00:05.000000000" }
                },
                { "codec_type": "audio", "codec_name": "aac" }
            ],
            "format": {}
        }"#;
        let probed = parse_ffprobe_json(sample_json, Path::new("sample.mkv")).unwrap();
        assert_eq!(probed.width, 1920);
        assert_eq!(probed.height, 1080);
        assert_eq!(probed.codec_name, "hevc");
        assert_eq!(probed.nb_frames, Some(300));
        assert!((probed.duration_sec - 5.0).abs() < 1e-6);
        assert!((probed.fps() - 60.0).abs() < 1e-6);
        assert!(probed.has_audio);

        // Verify AudioMixConfig integration helper.
        let mix = frameline_core::AudioMixConfig {
            mic_gain_db: 2.5,
            mic_muted: true,
            system_gain_db: -4.0,
            system_muted: false,
        };
        let mixed = EncodeConfig::default().with_audio_mix(&mix);
        assert!((mixed.mic_gain_db - 2.5).abs() < f32::EPSILON);
        assert!(mixed.mic_muted);
        assert!((mixed.system_gain_db + 4.0).abs() < f32::EPSILON);
        assert!(!mixed.system_muted);

        // Verify serde round-trip on public enums and structs.
        let cfg_json = serde_json::to_string(&EncodeConfig::default()).unwrap();
        let cfg_back: EncodeConfig = serde_json::from_str(&cfg_json).unwrap();
        assert_eq!(cfg_back, EncodeConfig::default());

        // Verify VAAPI + audio builds unified -filter_complex without conflicting -vf.
        let vaapi_cfg = EncodeConfig {
            audio_mic_path: Some(PathBuf::from("mic.opus")),
            ..EncodeConfig::default()
        };
        let vaapi_args: Vec<String> = build_ffmpeg_args(
            &vaapi_cfg,
            &SelectedEncoder {
                kind: HardwareEncoderKind::Vaapi,
                ffmpeg_name: "h264_vaapi",
                vaapi_device: Some(PathBuf::from("/dev/dri/renderD128")),
            },
        )
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
        assert!(vaapi_args.contains(&"-filter_complex".to_owned()));
        assert!(!vaapi_args.contains(&"-vf".to_owned()));
    }

    #[test]
    fn frame_size_mismatch_and_hevc_round_trip() {
        let out_path = unique_temp_path("hevc_roundtrip", "mp4");
        let _guard = TempFileGuard(out_path.clone());

        let width = 320u32;
        let height = 180u32;
        let config = EncodeConfig {
            width,
            height,
            fps: 30.0,
            codec: VideoCodec::Hevc,
            crf: 22,
            preferred_hw: true,
            output_path: out_path.clone(),
            total_frames: 15,
            audio_system_path: None,
            audio_mic_path: None,
            mic_gain_db: 0.0,
            system_gain_db: 0.0,
            mic_muted: false,
            system_muted: false,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let mut encoder = StreamingEncoder::start(config, cancel).unwrap();

        // Wrong frame size must return FrameSizeMismatch without corrupting stream.
        let bad_err = encoder.write_frame(&[0u8; 16]).unwrap_err();
        assert!(matches!(
            bad_err,
            EncodeError::FrameSizeMismatch {
                expected: 230_400,
                actual: 16
            }
        ));

        for i in 0..15 {
            let frame = make_solid_gradient_frame(width, height, i);
            let _ = encoder.write_frame(&frame).unwrap();
        }

        let summary = encoder.finish().unwrap();
        assert_eq!(summary.frames_written, 15);
        assert!(summary.file_size_bytes > 500);

        let probe = probe_media(&out_path).unwrap();
        assert_eq!(probe.width, 320);
        assert_eq!(probe.height, 180);
        assert_eq!(probe.codec_name, "hevc");
    }
}
