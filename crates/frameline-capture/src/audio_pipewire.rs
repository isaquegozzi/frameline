use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use crate::CaptureError;

const WAV_HEADER_LEN: u64 = 44;
const STOP_WAIT_TIMEOUT: Duration = Duration::from_millis(2_000);
const STOP_POLL_INTERVAL: Duration = Duration::from_millis(15);

/// Output paths for isolated PipeWire desktop audio and microphone WAV recordings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioCaptureConfig {
    pub system_output: Option<PathBuf>,
    pub mic_output: Option<PathBuf>,
}

/// Completion flags indicating which audio streams produced non-empty WAV recordings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioCaptureSummary {
    pub system_recorded: bool,
    pub mic_recorded: bool,
}

/// PipeWire / PulseAudio capture source descriptor for Studio UI & Floating Pill selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_monitor: bool,
    pub is_default: bool,
}

struct AudioRecorderProcess {
    child: Child,
    output_path: PathBuf,
    label: &'static str,
}

/// Active handle managing isolated PipeWire/PulseAudio recorder subprocesses.
///
/// Dropping this handle without calling [`AudioCaptureHandle::stop`] still terminates child
/// processes cleanly so no background recorder is orphaned.
pub struct AudioCaptureHandle {
    system: Option<AudioRecorderProcess>,
    mic: Option<AudioRecorderProcess>,
}

impl std::fmt::Debug for AudioCaptureHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioCaptureHandle")
            .field("system_active", &self.system.is_some())
            .field("mic_active", &self.mic.is_some())
            .finish()
    }
}

enum PactlQuery {
    Value(String),
    CommandNotFound,
    Unavailable,
}

fn query_pactl_stdout(args: &[&str]) -> PactlQuery {
    match Command::new("pactl")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if text.is_empty() {
                PactlQuery::Unavailable
            } else {
                PactlQuery::Value(text)
            }
        }
        Ok(_) => PactlQuery::Unavailable,
        Err(err) if err.kind() == ErrorKind::NotFound => PactlQuery::CommandNotFound,
        Err(_) => PactlQuery::Unavailable,
    }
}

fn default_sink_name() -> PactlQuery {
    query_pactl_stdout(&["get-default-sink"])
}

fn default_source_name() -> PactlQuery {
    query_pactl_stdout(&["get-default-source"])
}

fn format_monitor_source(sink: &str) -> String {
    if sink.ends_with(".monitor") {
        sink.to_owned()
    } else {
        format!("{sink}.monitor")
    }
}

pub(crate) fn parse_short_sources(
    raw: &str,
    default_sink: Option<&str>,
    default_source: Option<&str>,
) -> Vec<AudioDeviceInfo> {
    let default_monitor = default_sink
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(format_monitor_source);
    let default_src = default_source.map(str::trim).filter(|s| !s.is_empty());

    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            let mut cols = trimmed.split('\t');
            let _index = cols.next()?;
            let source_name = cols.next()?.trim();
            if source_name.is_empty() {
                return None;
            }

            let is_monitor = source_name.ends_with(".monitor");
            let is_default = if is_monitor {
                default_monitor.as_deref() == Some(source_name)
                    || default_src == Some(source_name)
            } else {
                default_src == Some(source_name)
            };

            Some(AudioDeviceInfo {
                id: source_name.to_owned(),
                name: source_name.to_owned(),
                is_monitor,
                is_default,
            })
        })
        .collect()
}

/// Lists available PipeWire / PulseAudio capture sources (both sink monitors and microphones)
/// via `pactl list short sources`.
///
/// Returns an empty list gracefully if `pactl` or the audio daemon is unavailable.
pub fn list_audio_devices() -> Vec<AudioDeviceInfo> {
    let PactlQuery::Value(raw) = query_pactl_stdout(&["list", "short", "sources"]) else {
        return Vec::new();
    };
    let default_sink = match default_sink_name() {
        PactlQuery::Value(s) => Some(s),
        _ => None,
    };
    let default_source = match default_source_name() {
        PactlQuery::Value(s) => Some(s),
        _ => None,
    };

    parse_short_sources(&raw, default_sink.as_deref(), default_source.as_deref())
}

fn prepare_output_path(path: &Path) -> bool {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = fs::create_dir_all(parent)
    {
        warn!(
            path = %path.display(),
            "could not create parent directory for audio capture: {err}"
        );
        return false;
    }

    if path.exists() {
        let _ = fs::remove_file(path);
    }
    true
}

fn spawn_parecord(device: &str, output_path: &Path) -> Result<Child, std::io::Error> {
    Command::new("parecord")
        .arg("--format=s16le")
        .arg("--rate=48000")
        .arg("--channels=2")
        .arg("--latency-msec=20")
        .arg("--file-format=wav")
        .arg("-d")
        .arg(device)
        .arg(output_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

fn spawn_pw_record(
    device: Option<&str>,
    is_monitor: bool,
    output_path: &Path,
) -> Result<Child, std::io::Error> {
    let mut cmd = Command::new("pw-record");
    cmd.arg("--format=s16")
        .arg("--rate=48000")
        .arg("--channels=2")
        .arg("--latency=20ms")
        .arg("--container=wav");

    if is_monitor {
        cmd.arg("-P").arg("stream.capture.sink=true");
        if let Some(dev) = device {
            let target = dev.strip_suffix(".monitor").unwrap_or(dev);
            if !target.is_empty() {
                cmd.arg("--target").arg(target);
            }
        }
    } else if let Some(dev) = device
        && !dev.is_empty()
    {
        cmd.arg("--target").arg(dev);
    }

    cmd.arg(output_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

fn spawn_stream_recorder(
    label: &'static str,
    device_query: PactlQuery,
    is_monitor: bool,
    output_path: &Path,
) -> Option<AudioRecorderProcess> {
    if !prepare_output_path(output_path) {
        return None;
    }

    let device_opt = match device_query {
        PactlQuery::Value(raw) => {
            if is_monitor {
                Some(format_monitor_source(&raw))
            } else {
                Some(raw)
            }
        }
        PactlQuery::CommandNotFound => {
            debug!(
                stream = label,
                "pactl not found; attempting pw-record fallback with default PipeWire target"
            );
            None
        }
        PactlQuery::Unavailable => {
            warn!(
                stream = label,
                "no default audio device available via pactl; skipping audio stream"
            );
            return None;
        }
    };

    if let Some(ref device) = device_opt {
        match spawn_parecord(device, output_path) {
            Ok(child) => {
                debug!(
                    stream = label,
                    device,
                    pid = child.id(),
                    path = %output_path.display(),
                    "started parecord capture"
                );
                return Some(AudioRecorderProcess {
                    child,
                    output_path: output_path.to_path_buf(),
                    label,
                });
            }
            Err(err) => {
                warn!(
                    stream = label,
                    device,
                    "parecord spawn failed ({err}); falling back to pw-record"
                );
            }
        }
    }

    match spawn_pw_record(device_opt.as_deref(), is_monitor, output_path) {
        Ok(child) => {
            debug!(
                stream = label,
                pid = child.id(),
                path = %output_path.display(),
                "started pw-record fallback capture"
            );
            Some(AudioRecorderProcess {
                child,
                output_path: output_path.to_path_buf(),
                label,
            })
        }
        Err(err) => {
            warn!(
                stream = label,
                "pw-record fallback spawn failed ({err}); continuing without this audio stream"
            );
            None
        }
    }
}

fn send_sigint(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    let pid = child.id().to_string();
    let _ = Command::new("kill")
        .args(["-INT", &pid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn wait_for_exit_or_kill(proc: &mut AudioRecorderProcess, deadline: Instant) {
    loop {
        match proc.child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {
                if Instant::now() >= deadline {
                    warn!(
                        stream = proc.label,
                        pid = proc.child.id(),
                        "audio recorder did not exit after SIGINT; sending SIGKILL"
                    );
                    let _ = proc.child.kill();
                    let _ = proc.child.wait();
                    return;
                }
                thread::sleep(STOP_POLL_INTERVAL);
            }
            Err(err) => {
                warn!(
                    stream = proc.label,
                    "failed polling audio recorder status: {err}"
                );
                let _ = proc.child.kill();
                let _ = proc.child.wait();
                return;
            }
        }
    }
}

pub(crate) fn is_valid_recorded_wav(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if meta.len() <= WAV_HEADER_LEN {
        return false;
    }

    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 12];
    if file.read_exact(&mut header).is_err() {
        return false;
    }
    &header[0..4] == b"RIFF" && &header[8..12] == b"WAVE"
}

fn finalize_processes(
    system: Option<AudioRecorderProcess>,
    mic: Option<AudioRecorderProcess>,
) -> AudioCaptureSummary {
    let mut sys_proc = system;
    let mut mic_proc = mic;

    // Signal both streams together first so system and microphone tracks stop in sync.
    if let Some(ref mut proc) = sys_proc {
        send_sigint(&mut proc.child);
    }
    if let Some(ref mut proc) = mic_proc {
        send_sigint(&mut proc.child);
    }

    let deadline = Instant::now() + STOP_WAIT_TIMEOUT;

    let system_recorded = if let Some(mut proc) = sys_proc {
        wait_for_exit_or_kill(&mut proc, deadline);
        let ok = is_valid_recorded_wav(&proc.output_path);
        if !ok {
            let _ = fs::remove_file(&proc.output_path);
        }
        ok
    } else {
        false
    };

    let mic_recorded = if let Some(mut proc) = mic_proc {
        wait_for_exit_or_kill(&mut proc, deadline);
        let ok = is_valid_recorded_wav(&proc.output_path);
        if !ok {
            let _ = fs::remove_file(&proc.output_path);
        }
        ok
    } else {
        false
    };

    AudioCaptureSummary {
        system_recorded,
        mic_recorded,
    }
}

impl AudioCaptureHandle {
    /// Starts isolated system monitor and/or microphone capture according to `cfg`.
    ///
    /// Missing audio devices or failed recorder spawns degrade gracefully (recording `false` in
    /// [`AudioCaptureSummary`] on [`AudioCaptureHandle::stop`]) without aborting video capture.
    pub fn start(cfg: &AudioCaptureConfig) -> Result<Self, CaptureError> {
        let system = cfg.system_output.as_deref().and_then(|path| {
            spawn_stream_recorder("system_audio", default_sink_name(), true, path)
        });

        let mic = cfg.mic_output.as_deref().and_then(|path| {
            spawn_stream_recorder("microphone", default_source_name(), false, path)
        });

        Ok(Self { system, mic })
    }

    /// Gracefully stops active audio recorder processes via `SIGINT`, waits with a bounded timeout
    /// (falling back to `SIGKILL`), and verifies each produced WAV file exceeds the 44-byte header.
    pub fn stop(mut self) -> Result<AudioCaptureSummary, CaptureError> {
        let system = self.system.take();
        let mic = self.mic.take();
        Ok(finalize_processes(system, mic))
    }
}

impl Drop for AudioCaptureHandle {
    fn drop(&mut self) {
        let system = self.system.take();
        let mic = self.mic.take();
        if system.is_some() || mic.is_some() {
            let _ = finalize_processes(system, mic);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "frameline-audio-pipewire-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn parses_pactl_short_sources_accurately() {
        let sample = "\
62\talsa_output.usb-mic.analog-stereo.monitor\tPipeWire\ts24le 2ch 48000Hz\tSUSPENDED\n\
63\talsa_input.usb-mic.analog-stereo\tPipeWire\ts16le 2ch 48000Hz\tSUSPENDED\n\
65\talsa_output.pci-0000_08_00.6.analog-stereo.monitor\tPipeWire\ts32le 2ch 48000Hz\tRUNNING\n\
malformed-line-without-tabs\n\
";
        let devices = parse_short_sources(
            sample,
            Some("alsa_output.pci-0000_08_00.6.analog-stereo"),
            Some("alsa_input.usb-mic.analog-stereo"),
        );

        assert_eq!(devices.len(), 3);

        assert_eq!(devices[0].id, "alsa_output.usb-mic.analog-stereo.monitor");
        assert!(devices[0].is_monitor);
        assert!(!devices[0].is_default);

        assert_eq!(devices[1].id, "alsa_input.usb-mic.analog-stereo");
        assert!(!devices[1].is_monitor);
        assert!(devices[1].is_default);

        assert_eq!(
            devices[2].id,
            "alsa_output.pci-0000_08_00.6.analog-stereo.monitor"
        );
        assert!(devices[2].is_monitor);
        assert!(devices[2].is_default);
    }

    #[test]
    fn validates_wav_header_and_payload_threshold() {
        let dir = unique_temp_dir("wav-check");
        fs::create_dir_all(&dir).unwrap();

        let missing = dir.join("missing.wav");
        assert!(!is_valid_recorded_wav(&missing));

        let header_only = dir.join("header_only.wav");
        let mut hdr = vec![0u8; 44];
        hdr[0..4].copy_from_slice(b"RIFF");
        hdr[8..12].copy_from_slice(b"WAVE");
        fs::write(&header_only, &hdr).unwrap();
        assert!(!is_valid_recorded_wav(&header_only));

        let non_wav = dir.join("garbage.wav");
        fs::write(&non_wav, vec![0xAA; 128]).unwrap();
        assert!(!is_valid_recorded_wav(&non_wav));

        let valid_wav = dir.join("valid.wav");
        let mut valid = hdr;
        valid.extend_from_slice(&[0u8; 16]);
        fs::write(&valid_wav, &valid).unwrap();
        assert!(is_valid_recorded_wav(&valid_wav));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn noop_config_starts_and_stops_cleanly() {
        let handle = AudioCaptureHandle::start(&AudioCaptureConfig::default()).unwrap();
        let summary = handle.stop().unwrap();
        assert_eq!(
            summary,
            AudioCaptureSummary {
                system_recorded: false,
                mic_recorded: false,
            }
        );
    }

    #[test]
    fn list_audio_devices_and_250ms_capture_guard() {
        let devices = list_audio_devices();
        for dev in &devices {
            assert!(!dev.id.is_empty());
            assert!(!dev.name.is_empty());
            assert_eq!(dev.is_monitor, dev.id.ends_with(".monitor"));
        }

        let dir = unique_temp_dir("live-250ms");
        let system_path = dir.join("audio_system.wav");
        let mic_path = dir.join("audio_mic.wav");

        let cfg = AudioCaptureConfig {
            system_output: Some(system_path.clone()),
            mic_output: Some(mic_path.clone()),
        };

        let handle = AudioCaptureHandle::start(&cfg).unwrap();
        thread::sleep(Duration::from_millis(250));
        let summary = handle.stop().unwrap();

        // Guard assertions: non-flaky even when silent/suspended or in headless CI without audio.
        if summary.system_recorded {
            let meta = fs::metadata(&system_path).unwrap();
            assert!(meta.len() > WAV_HEADER_LEN);
            assert!(is_valid_recorded_wav(&system_path));
        }
        if summary.mic_recorded {
            let meta = fs::metadata(&mic_path).unwrap();
            assert!(meta.len() > WAV_HEADER_LEN);
            assert!(is_valid_recorded_wav(&mic_path));
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
