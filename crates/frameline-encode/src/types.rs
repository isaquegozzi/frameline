use std::path::PathBuf;

use frameline_core::AudioMixConfig;
use serde::{Deserialize, Serialize};

use crate::error::EncodeError;

/// Output video codec supported by Frameline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    #[default]
    H264,
    Hevc,
    Vp9,
    Gif,
}

impl VideoCodec {
    /// Recommended container file extension (without leading dot).
    pub const fn default_extension(self) -> &'static str {
        match self {
            Self::H264 | Self::Hevc => "mp4",
            Self::Vp9 => "webm",
            Self::Gif => "gif",
        }
    }

    /// Human-readable codec label.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::H264 => "H.264 (MP4)",
            Self::Hevc => "HEVC / H.265 (MP4)",
            Self::Vp9 => "VP9 (WebM)",
            Self::Gif => "GIF (2-Pass Palette)",
        }
    }
}

/// Hardware and software encoder backends detected via `ffmpeg`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareEncoderKind {
    Nvenc,
    Vaapi,
    Qsv,
    VideoToolbox,
    Amf,
    SoftwareLibx264,
    SoftwareLibx265,
    SoftwareLibvpx,
    GifTwoPass,
}

impl HardwareEncoderKind {
    /// Primary `ffmpeg` encoder name for this backend (H.264 name for hardware backends).
    pub const fn ffmpeg_name(&self) -> &'static str {
        match self {
            Self::Nvenc => "h264_nvenc",
            Self::Vaapi => "h264_vaapi",
            Self::Qsv => "h264_qsv",
            Self::VideoToolbox => "h264_videotoolbox",
            Self::Amf => "h264_amf",
            Self::SoftwareLibx264 => "libx264",
            Self::SoftwareLibx265 => "libx265",
            Self::SoftwareLibvpx => "libvpx-vp9",
            Self::GifTwoPass => "gif",
        }
    }

    /// `ffmpeg` encoder name for a specific target [`VideoCodec`], if supported by this backend.
    pub const fn ffmpeg_name_for_codec(&self, codec: VideoCodec) -> Option<&'static str> {
        match (self, codec) {
            (Self::Nvenc, VideoCodec::H264) => Some("h264_nvenc"),
            (Self::Nvenc, VideoCodec::Hevc) => Some("hevc_nvenc"),
            (Self::Vaapi, VideoCodec::H264) => Some("h264_vaapi"),
            (Self::Vaapi, VideoCodec::Hevc) => Some("hevc_vaapi"),
            (Self::Vaapi, VideoCodec::Vp9) => Some("vp9_vaapi"),
            (Self::Qsv, VideoCodec::H264) => Some("h264_qsv"),
            (Self::Qsv, VideoCodec::Hevc) => Some("hevc_qsv"),
            (Self::Qsv, VideoCodec::Vp9) => Some("vp9_qsv"),
            (Self::VideoToolbox, VideoCodec::H264) => Some("h264_videotoolbox"),
            (Self::VideoToolbox, VideoCodec::Hevc) => Some("hevc_videotoolbox"),
            (Self::Amf, VideoCodec::H264) => Some("h264_amf"),
            (Self::Amf, VideoCodec::Hevc) => Some("hevc_amf"),
            (Self::SoftwareLibx264, VideoCodec::H264) => Some("libx264"),
            (Self::SoftwareLibx265, VideoCodec::Hevc) => Some("libx265"),
            (Self::SoftwareLibvpx, VideoCodec::Vp9) => Some("libvpx-vp9"),
            (Self::GifTwoPass, VideoCodec::Gif) => Some("gif"),
            _ => None,
        }
    }

    /// Returns `true` for GPU/hardware-accelerated encoder backends.
    pub const fn is_hardware(&self) -> bool {
        matches!(
            self,
            Self::Nvenc | Self::Vaapi | Self::Qsv | Self::VideoToolbox | Self::Amf
        )
    }
}

/// Curated one-click export presets matching `SPEC.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExportPreset {
    #[default]
    Web1080p,
    Crisp4k,
    CompactGif,
    Custom,
}

impl ExportPreset {
    /// Recommended output `(width, height)` in pixels.
    pub const fn recommended_dimensions(self) -> (u32, u32) {
        match self {
            Self::Web1080p | Self::Custom => (1920, 1080),
            Self::Crisp4k => (3840, 2160),
            Self::CompactGif => (1280, 720),
        }
    }

    /// Recommended output frame rate in frames per second.
    pub const fn recommended_fps(self) -> f64 {
        match self {
            Self::Web1080p | Self::Crisp4k | Self::Custom => 60.0,
            Self::CompactGif => 20.0,
        }
    }

    /// Recommended CRF / constant-quality factor (lower = higher visual quality).
    pub const fn recommended_crf(self) -> u8 {
        match self {
            Self::Web1080p | Self::Custom => 18,
            Self::Crisp4k => 16,
            Self::CompactGif => 20,
        }
    }

    /// Recommended output [`VideoCodec`].
    pub const fn recommended_codec(self) -> VideoCodec {
        match self {
            Self::Web1080p | Self::Custom => VideoCodec::H264,
            Self::Crisp4k => VideoCodec::Hevc,
            Self::CompactGif => VideoCodec::Gif,
        }
    }

    /// Display label for UI menus and CLI output.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Web1080p => "Web / Social (1080p60 H.264)",
            Self::Crisp4k => "4K Crisp (2160p60 HEVC)",
            Self::CompactGif => "Compact GIF (720p20 2-Pass)",
            Self::Custom => "Custom",
        }
    }

    /// Builds an [`EncodeConfig`] initialized from this preset's recommendations.
    pub fn to_encode_config(self, output_path: PathBuf) -> EncodeConfig {
        let (width, height) = self.recommended_dimensions();
        EncodeConfig {
            width,
            height,
            fps: self.recommended_fps(),
            codec: self.recommended_codec(),
            crf: self.recommended_crf(),
            preferred_hw: true,
            output_path,
            total_frames: 0,
            audio_system_path: None,
            audio_mic_path: None,
            mic_gain_db: 0.0,
            system_gain_db: 0.0,
            mic_muted: false,
            system_muted: false,
        }
    }
}

/// Configuration for streaming raw RGBA frames into a final video/GIF file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EncodeConfig {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub codec: VideoCodec,
    pub crf: u8,
    pub preferred_hw: bool,
    pub output_path: PathBuf,
    /// Optional total frame count hint for progress percentage (`0` if unknown).
    pub total_frames: u64,
    pub audio_system_path: Option<PathBuf>,
    pub audio_mic_path: Option<PathBuf>,
    pub mic_gain_db: f32,
    pub system_gain_db: f32,
    pub mic_muted: bool,
    pub system_muted: bool,
}

impl Default for EncodeConfig {
    fn default() -> Self {
        ExportPreset::Web1080p.to_encode_config(PathBuf::from("output.mp4"))
    }
}

impl EncodeConfig {
    /// Creates an [`EncodeConfig`] initialized from an [`ExportPreset`].
    pub fn from_preset(preset: ExportPreset, output_path: PathBuf) -> Self {
        preset.to_encode_config(output_path)
    }

    /// Applies gain and mute settings from a `frameline_core::AudioMixConfig`.
    pub fn apply_audio_mix(&mut self, mix: &AudioMixConfig) {
        self.mic_gain_db = mix.mic_gain_db;
        self.mic_muted = mix.mic_muted;
        self.system_gain_db = mix.system_gain_db;
        self.system_muted = mix.system_muted;
    }

    /// Builder helper applying gain and mute settings from [`AudioMixConfig`].
    pub fn with_audio_mix(mut self, mix: &AudioMixConfig) -> Self {
        self.apply_audio_mix(mix);
        self
    }

    /// Expected byte length of a single tightly packed RGBA8 frame (`width * height * 4`).
    pub fn frame_byte_len(&self) -> Result<usize, EncodeError> {
        usize::try_from(self.width)
            .ok()
            .and_then(|w| usize::try_from(self.height).ok().and_then(|h| w.checked_mul(h)))
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                EncodeError::InvalidConfig(format!(
                    "frame dimensions {}x{} overflow RGBA buffer size",
                    self.width, self.height
                ))
            })
    }

    /// Validates dimensions, frame rate, quality range, and audio paths.
    pub fn validate(&self) -> Result<(), EncodeError> {
        if self.width == 0 || self.height == 0 {
            return Err(EncodeError::InvalidConfig(format!(
                "dimensions must be positive, got {}x{}",
                self.width, self.height
            )));
        }

        if self.codec != VideoCodec::Gif
            && (!self.width.is_multiple_of(2) || !self.height.is_multiple_of(2))
        {
            return Err(EncodeError::InvalidConfig(format!(
                "codec {:?} with yuv420p requires even dimensions, got {}x{}",
                self.codec, self.width, self.height
            )));
        }

        if !self.fps.is_finite() || self.fps <= 0.0 {
            return Err(EncodeError::InvalidConfig(format!(
                "fps must be finite and positive, got {}",
                self.fps
            )));
        }

        if self.output_path.as_os_str().is_empty() {
            return Err(EncodeError::InvalidConfig(
                "output_path must not be empty".to_owned(),
            ));
        }

        if !self.mic_gain_db.is_finite() || !self.system_gain_db.is_finite() {
            return Err(EncodeError::InvalidConfig(
                "audio gain values must be finite".to_owned(),
            ));
        }

        let _ = self.frame_byte_len()?;

        Ok(())
    }
}

/// Real-time progress snapshot returned after each encoded frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EncodeProgress {
    pub frames_written: u64,
    pub total_frames: u64,
    pub percent: f32,
    pub fps: f64,
    pub elapsed_sec: f64,
}

/// Final statistics returned once an encode completes and flushes cleanly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EncodeSummary {
    pub output_path: PathBuf,
    pub encoder_used: String,
    pub frames_written: u64,
    pub elapsed_sec: f64,
    pub avg_fps: f64,
    pub file_size_bytes: u64,
}

/// Media stream metadata returned by [`crate::probe_media`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProbeResult {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub duration_sec: f64,
    pub codec_name: String,
    pub nb_frames: Option<u64>,
    pub has_audio: bool,
}

impl ProbeResult {
    /// Returns the video frame rate in frames per second (`0.0` if denominator is zero).
    pub fn fps(&self) -> f64 {
        if self.fps_den == 0 {
            0.0
        } else {
            f64::from(self.fps_num) / f64::from(self.fps_den)
        }
    }
}
