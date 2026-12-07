use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

use serde::Deserialize;
use tracing::{debug, trace, warn};

use crate::error::EncodeError;
use crate::types::{HardwareEncoderKind, ProbeResult, VideoCodec};

/// Hardware encoder choice resolved for a specific encode job.
#[derive(Debug, Clone)]
pub(crate) struct SelectedEncoder {
    pub kind: HardwareEncoderKind,
    pub ffmpeg_name: &'static str,
    pub vaapi_device: Option<PathBuf>,
}

static PROBE_CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
static LISTED_ENCODERS_CACHE: OnceLock<HashSet<String>> = OnceLock::new();

/// Probes `ffmpeg -hide_banner -encoders` and validates candidate hardware encoders
/// (`h264_nvenc`, `h264_vaapi`, `h264_qsv`, `h264_videotoolbox`, `h264_amf`) via a
/// lightweight `lavfi` null test (`duration=0.1:size=256x256:rate=30`), returning only
/// empirically working hardware encoders followed by available software fallbacks.
pub fn probe_available_hw_encoders() -> Vec<HardwareEncoderKind> {
    let listed = match query_listed_ffmpeg_encoders() {
        Ok(set) => set,
        Err(err) => {
            warn!(error = %err, "failed to query ffmpeg encoders");
            return Vec::new();
        }
    };

    let mut available = Vec::new();
    let vaapi_device = detect_vaapi_render_device();

    for candidate in platform_hw_priority() {
        let name = candidate.ffmpeg_name();
        if !listed.contains(name) {
            trace!(encoder = name, "hardware encoder not compiled into ffmpeg");
            continue;
        }

        let works = run_encoder_lavfi_probe(name, *candidate == HardwareEncoderKind::Vaapi, vaapi_device.as_deref());
        record_encoder_probe_cache(name, works);

        if works {
            debug!(encoder = name, "hardware encoder validated via lavfi null probe");
            available.push(*candidate);
        } else {
            trace!(encoder = name, "hardware encoder compiled in but unavailable on this host");
        }
    }

    for software in [
        HardwareEncoderKind::SoftwareLibx264,
        HardwareEncoderKind::SoftwareLibx265,
        HardwareEncoderKind::SoftwareLibvpx,
        HardwareEncoderKind::GifTwoPass,
    ] {
        if listed.contains(software.ffmpeg_name()) {
            available.push(software);
        }
    }

    available
}

/// Selects the optimal working encoder for `codec`, preferring hardware acceleration when
/// `preferred_hw` is `true` and dimensions satisfy hardware minimums.
pub(crate) fn select_encoder(
    codec: VideoCodec,
    preferred_hw: bool,
    width: u32,
    height: u32,
) -> Result<SelectedEncoder, EncodeError> {
    let listed = cached_listed_encoders()?;

    if codec == VideoCodec::Gif {
        if listed.contains("gif") {
            return Ok(SelectedEncoder {
                kind: HardwareEncoderKind::GifTwoPass,
                ffmpeg_name: "gif",
                vaapi_device: None,
            });
        }
        return Err(EncodeError::NoEncoderAvailable(VideoCodec::Gif));
    }

    let vaapi_device = detect_vaapi_render_device();

    // Hardware encoders (notably NVENC) enforce minimum dimensions (~145x49 / 160x128).
    let hw_dimensions_ok = width >= 160 && height >= 128;

    if preferred_hw && hw_dimensions_ok {
        for candidate in platform_hw_priority() {
            let Some(ffmpeg_name) = candidate.ffmpeg_name_for_codec(codec) else {
                continue;
            };
            if !listed.contains(ffmpeg_name) {
                continue;
            }
            let is_vaapi = *candidate == HardwareEncoderKind::Vaapi;
            if is_encoder_validated(ffmpeg_name, is_vaapi, vaapi_device.as_deref()) {
                return Ok(SelectedEncoder {
                    kind: *candidate,
                    ffmpeg_name,
                    vaapi_device: if is_vaapi { vaapi_device } else { None },
                });
            }
        }
    }

    let fallback = match codec {
        VideoCodec::H264 => HardwareEncoderKind::SoftwareLibx264,
        VideoCodec::Hevc => HardwareEncoderKind::SoftwareLibx265,
        VideoCodec::Vp9 => HardwareEncoderKind::SoftwareLibvpx,
        VideoCodec::Gif => HardwareEncoderKind::GifTwoPass,
    };
    let fallback_name = fallback.ffmpeg_name();
    if listed.contains(fallback_name) {
        return Ok(SelectedEncoder {
            kind: fallback,
            ffmpeg_name: fallback_name,
            vaapi_device: None,
        });
    }

    Err(EncodeError::NoEncoderAvailable(codec))
}

/// Platform-ordered hardware encoder preference list (matches ADR-001 Section 4).
const fn platform_hw_priority() -> &'static [HardwareEncoderKind] {
    #[cfg(target_os = "macos")]
    {
        &[
            HardwareEncoderKind::VideoToolbox,
            HardwareEncoderKind::Nvenc,
            HardwareEncoderKind::Vaapi,
            HardwareEncoderKind::Qsv,
            HardwareEncoderKind::Amf,
        ]
    }
    #[cfg(target_os = "windows")]
    {
        &[
            HardwareEncoderKind::Nvenc,
            HardwareEncoderKind::Amf,
            HardwareEncoderKind::Qsv,
            HardwareEncoderKind::Vaapi,
            HardwareEncoderKind::VideoToolbox,
        ]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        &[
            HardwareEncoderKind::Nvenc,
            HardwareEncoderKind::Vaapi,
            HardwareEncoderKind::Qsv,
            HardwareEncoderKind::Amf,
            HardwareEncoderKind::VideoToolbox,
        ]
    }
}

fn cached_listed_encoders() -> Result<&'static HashSet<String>, EncodeError> {
    if let Some(cached) = LISTED_ENCODERS_CACHE.get() {
        return Ok(cached);
    }
    let fresh = query_listed_ffmpeg_encoders()?;
    Ok(LISTED_ENCODERS_CACHE.get_or_init(|| fresh))
}

fn query_listed_ffmpeg_encoders() -> Result<HashSet<String>, EncodeError> {
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|source| EncodeError::SpawnFailed {
            binary: "ffmpeg",
            source,
        })?;

    if !output.status.success() {
        return Err(EncodeError::FfmpegFailed {
            status: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_ffmpeg_encoder_list(&stdout))
}

pub(crate) fn parse_ffmpeg_encoder_list(stdout: &str) -> HashSet<String> {
    let mut encoders = HashSet::new();
    let mut past_header = false;

    for line in stdout.lines() {
        let trimmed = line.trim();
        if !past_header {
            if trimmed.starts_with("------") {
                past_header = true;
            }
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(flags) = parts.next() else {
            continue;
        };
        if flags.len() < 2 {
            continue;
        }
        if let Some(name) = parts.next() {
            encoders.insert(name.to_owned());
        }
    }

    encoders
}

fn record_encoder_probe_cache(name: &str, works: bool) {
    let cache = PROBE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = match cache.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.insert(name.to_owned(), works);
}

fn is_encoder_validated(name: &str, is_vaapi: bool, vaapi_device: Option<&Path>) -> bool {
    let cache = PROBE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let guard = match cache.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(&cached) = guard.get(name) {
            return cached;
        }
    }

    let works = run_encoder_lavfi_probe(name, is_vaapi, vaapi_device);
    record_encoder_probe_cache(name, works);
    works
}

fn run_encoder_lavfi_probe(
    ffmpeg_name: &str,
    is_vaapi: bool,
    vaapi_device: Option<&Path>,
) -> bool {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-v", "error", "-nostdin"]);

    if is_vaapi {
        let Some(dev) = vaapi_device else {
            return false;
        };
        cmd.arg("-vaapi_device").arg(dev);
    }

    cmd.args([
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=0.1:size=256x256:rate=30",
    ]);

    if is_vaapi {
        cmd.args(["-vf", "format=nv12,hwupload"]);
    } else {
        cmd.args(["-pix_fmt", "yuv420p"]);
    }

    cmd.args(["-c:v", ffmpeg_name, "-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// Discovers the first DRM render node (`/dev/dri/renderD*`) on Linux for VAAPI.
pub(crate) fn detect_vaapi_render_device() -> Option<PathBuf> {
    let default_node = PathBuf::from("/dev/dri/renderD128");
    if default_node.exists() {
        return Some(default_node);
    }

    let entries = std::fs::read_dir("/dev/dri").ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with("renderD"))
        })
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

/// Probes a video/media file via `ffprobe -v error -show_streams -show_format -of json`.
pub fn probe_media(path: &Path) -> Result<ProbeResult, EncodeError> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|source| EncodeError::SpawnFailed {
            binary: "ffprobe",
            source,
        })?;

    if !output.status.success() {
        return Err(EncodeError::FfprobeFailed {
            status: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }

    let json = String::from_utf8(output.stdout).map_err(|err| {
        EncodeError::ProbeParseError(format!("ffprobe stdout was not valid UTF-8: {err}"))
    })?;

    parse_ffprobe_json(&json, path)
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
    nb_frames: Option<String>,
    #[serde(default)]
    tags: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
}

pub(crate) fn parse_ffprobe_json(json: &str, path: &Path) -> Result<ProbeResult, EncodeError> {
    let parsed: FfprobeOutput = serde_json::from_str(json)
        .map_err(|err| EncodeError::ProbeParseError(format!("invalid ffprobe JSON: {err}")))?;

    let has_audio = parsed
        .streams
        .iter()
        .any(|stream| stream.codec_type.as_deref() == Some("audio"));

    let video = parsed
        .streams
        .iter()
        .find(|stream| stream.codec_type.as_deref() == Some("video"))
        .ok_or_else(|| EncodeError::NoVideoStream(path.to_path_buf()))?;

    let width = video
        .width
        .filter(|&w| w > 0)
        .ok_or_else(|| EncodeError::ProbeParseError("missing or zero video width".to_owned()))?;
    let height = video
        .height
        .filter(|&h| h > 0)
        .ok_or_else(|| EncodeError::ProbeParseError("missing or zero video height".to_owned()))?;

    let (fps_num, fps_den) = video
        .avg_frame_rate
        .as_deref()
        .and_then(parse_rational)
        .or_else(|| video.r_frame_rate.as_deref().and_then(parse_rational))
        .unwrap_or((0, 1));

    let nb_frames = video
        .nb_frames
        .as_deref()
        .and_then(|raw| raw.trim().parse::<u64>().ok());

    let codec_name = video
        .codec_name
        .clone()
        .unwrap_or_else(|| "unknown".to_owned());

    let duration_sec = video
        .duration
        .as_deref()
        .and_then(parse_positive_f64)
        .or_else(|| {
            parsed
                .format
                .as_ref()
                .and_then(|fmt| fmt.duration.as_deref())
                .and_then(parse_positive_f64)
        })
        .or_else(|| {
            video
                .tags
                .get("DURATION")
                .or_else(|| video.tags.get("duration"))
                .and_then(|raw| parse_hms_duration(raw))
        })
        .or_else(|| {
            if fps_num > 0 && fps_den > 0 {
                nb_frames.map(|n| (n as f64) * f64::from(fps_den) / f64::from(fps_num))
            } else {
                None
            }
        })
        .unwrap_or(0.0);

    Ok(ProbeResult {
        width,
        height,
        fps_num,
        fps_den,
        duration_sec,
        codec_name,
        nb_frames,
        has_audio,
    })
}

fn parse_positive_f64(raw: &str) -> Option<f64> {
    let value = raw.trim().parse::<f64>().ok()?;
    if value.is_finite() && value > 0.0 {
        Some(value)
    } else {
        None
    }
}

pub(crate) fn parse_rational(raw: &str) -> Option<(u32, u32)> {
    let trimmed = raw.trim();
    if let Some((num_s, den_s)) = trimmed.split_once('/') {
        let num = num_s.trim().parse::<u64>().ok()?;
        let den = den_s.trim().parse::<u64>().ok()?;
        if num == 0 || den == 0 {
            return None;
        }
        let g = gcd_u64(num, den);
        let rn = u32::try_from(num / g).ok()?;
        let rd = u32::try_from(den / g).ok()?;
        Some((rn, rd))
    } else {
        let num = trimmed.parse::<u32>().ok()?;
        if num == 0 {
            None
        } else {
            Some((num, 1))
        }
    }
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

/// Parses Matroska/WebM tag durations such as `"00:01:23.450000000"`.
pub(crate) fn parse_hms_duration(raw: &str) -> Option<f64> {
    let mut parts = raw.trim().split(':');
    let hours: f64 = parts.next()?.parse().ok()?;
    let mins: f64 = parts.next()?.parse().ok()?;
    let secs: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let total = hours * 3600.0 + mins * 60.0 + secs;
    if total.is_finite() && total > 0.0 {
        Some(total)
    } else {
        None
    }
}
