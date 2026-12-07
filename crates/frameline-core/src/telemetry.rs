use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TelemetryError {
    #[error("I/O error reading/writing telemetry: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON parse error on line {line}: {source}")]
    Json {
        line: usize,
        #[source]
        source: serde_json::Error,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CursorKind {
    #[default]
    Default,
    Pointer,
    Text,
    Crosshair,
    Move,
    ResizeNs,
    ResizeEw,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TelemetryKind {
    Move,
    MouseDown { button: MouseButton },
    MouseUp { button: MouseButton },
    Scroll { dx: f32, dy: f32 },
    KeyPress { combo: String, label: String },
    WindowFocus { title: String, app_id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryEvent {
    pub t_ns: u64,
    pub x: f32,
    pub y: f32,
    pub visible: bool,
    #[serde(default)]
    pub cursor_kind: CursorKind,
    pub kind: TelemetryKind,
}

impl TelemetryEvent {
    pub fn pointer_move(t_ns: u64, x: f32, y: f32, visible: bool) -> Self {
        Self {
            t_ns,
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
            visible,
            cursor_kind: CursorKind::Default,
            kind: TelemetryKind::Move,
        }
    }

    pub fn mouse_down(t_ns: u64, x: f32, y: f32, button: MouseButton) -> Self {
        Self {
            t_ns,
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
            visible: true,
            cursor_kind: CursorKind::Default,
            kind: TelemetryKind::MouseDown { button },
        }
    }

    pub fn mouse_up(t_ns: u64, x: f32, y: f32, button: MouseButton) -> Self {
        Self {
            t_ns,
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
            visible: true,
            cursor_kind: CursorKind::Default,
            kind: TelemetryKind::MouseUp { button },
        }
    }
}

/// Physical and logical monitor geometry for transforming global Wayland/Hyprland
/// pointer coordinates into normalized `[0.0, 1.0]` stream UV coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MonitorGeometry {
    pub x: f64,
    pub y: f64,
    pub physical_width: u32,
    pub physical_height: u32,
    pub scale: f64,
    /// wl_output transform (0=normal, 1=90deg, 2=180deg, 3=270deg, 4..7=flipped variants).
    pub transform: u8,
}

impl MonitorGeometry {
    pub fn logical_size(&self) -> (f64, f64) {
        let scale = if self.scale.is_finite() && self.scale > 0.05 {
            self.scale
        } else {
            1.0
        };
        let lw = f64::from(self.physical_width) / scale;
        let lh = f64::from(self.physical_height) / scale;
        if self.transform % 2 == 1 {
            (lh, lw)
        } else {
            (lw, lh)
        }
    }
}

/// Maps global compositor pointer coordinates `(gx, gy)` into normalized `[0.0, 1.0]`
/// stream coordinates for `monitor`, returning `(u, v, inside_monitor)`.
pub fn normalize_cursor_pos(gx: f64, gy: f64, monitor: &MonitorGeometry) -> (f32, f32, bool) {
    let (lw, lh) = monitor.logical_size();
    if lw <= 0.0 || lh <= 0.0 || !gx.is_finite() || !gy.is_finite() {
        return (0.5, 0.5, false);
    }
    let u = (gx - monitor.x) / lw;
    let v = (gy - monitor.y) / lh;
    let inside = (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v);
    (u.clamp(0.0, 1.0) as f32, v.clamp(0.0, 1.0) as f32, inside)
}

pub fn write_events_jsonl(path: &Path, events: &[TelemetryEvent]) -> Result<(), TelemetryError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);
    for (idx, event) in events.iter().enumerate() {
        serde_json::to_writer(&mut writer, event).map_err(|source| TelemetryError::Json {
            line: idx + 1,
            source,
        })?;
        writer.write_all(b"\n")?;
    }
    writer.flush()?;
    Ok(())
}

pub fn read_events_jsonl(path: &Path) -> Result<Vec<TelemetryEvent>, TelemetryError> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut events = Vec::new();
    for (idx, line) in reader.lines().enumerate() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ev: TelemetryEvent =
            serde_json::from_str(trimmed).map_err(|source| TelemetryError::Json {
                line: idx + 1,
                source,
            })?;
        events.push(ev);
    }
    events.sort_by_key(|e| e.t_ns);
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_fractional_scaled_and_rotated_monitors() {
        // Matches DP-1 on this host: 1920x1080 @ scale=1.25 -> logical 1536x864 at x=1080
        let dp1 = MonitorGeometry {
            x: 1080.0,
            y: 0.0,
            physical_width: 1920,
            physical_height: 1080,
            scale: 1.25,
            transform: 0,
        };
        let (u, v, inside) = normalize_cursor_pos(1080.0 + 768.0, 432.0, &dp1);
        assert!(inside);
        assert!((u - 0.5).abs() < 1e-5);
        assert!((v - 0.5).abs() < 1e-5);

        // Matches HDMI-A-1 rotated 90 deg (transform=1): logical 1080x1920 at x=0
        let hdmi = MonitorGeometry {
            x: 0.0,
            y: 0.0,
            physical_width: 1920,
            physical_height: 1080,
            scale: 1.0,
            transform: 1,
        };
        let (u2, v2, inside2) = normalize_cursor_pos(540.0, 960.0, &hdmi);
        assert!(inside2);
        assert!((u2 - 0.5).abs() < 1e-5);
        assert!((v2 - 0.5).abs() < 1e-5);

        // Pointer on DP-1 is outside HDMI-A-1
        let (_, _, inside_other) = normalize_cursor_pos(1500.0, 400.0, &hdmi);
        assert!(!inside_other);
    }
}
