use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::project::{ZoomBlock, ZoomSource, ZoomTarget};
use crate::spring::SpringPreset;
use crate::telemetry::{TelemetryEvent, TelemetryKind};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutoZoomConfig {
    pub cluster_gap_ns: u64,
    pub pre_roll_ns: u64,
    pub post_hold_ns: u64,
    pub merge_gap_ns: u64,
    pub min_block_ns: u64,
    pub default_scale: f32,
    pub preset: SpringPreset,
    /// Fallback dwell trigger when hardware click events are unavailable (Wayland without input group).
    pub dwell_min_ns: u64,
    pub dwell_speed_thresh: f32,
    pub dwell_travel_min: f32,
}

impl Default for AutoZoomConfig {
    fn default() -> Self {
        Self {
            cluster_gap_ns: 1_400_000_000,
            pre_roll_ns: 250_000_000,
            post_hold_ns: 900_000_000,
            merge_gap_ns: 600_000_000,
            min_block_ns: 1_200_000_000,
            default_scale: 2.0,
            preset: SpringPreset::Smooth,
            dwell_min_ns: 350_000_000,
            dwell_speed_thresh: 0.04,
            dwell_travel_min: 0.12,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct TriggerPoint {
    t_ns: u64,
    x: f32,
    y: f32,
}

/// Generates clustered, anti-seasickness auto-zoom blocks from telemetry events.
/// Uses clicks & keystrokes when present; falls back to window-focus & pointer-dwell
/// clusters on Wayland environments without optional `evdev` click permissions.
pub fn generate_auto_zoom_blocks(
    events: &[TelemetryEvent],
    duration_ns: u64,
    config: &AutoZoomConfig,
) -> Vec<ZoomBlock> {
    if events.is_empty() || duration_ns == 0 {
        return Vec::new();
    }

    let mut triggers: Vec<TriggerPoint> = events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                TelemetryKind::MouseDown { .. } | TelemetryKind::KeyPress { .. }
            )
        })
        .map(|e| TriggerPoint {
            t_ns: e.t_ns,
            x: e.x.clamp(0.0, 1.0),
            y: e.y.clamp(0.0, 1.0),
        })
        .collect();

    if triggers.is_empty() {
        // Wayland no-evdev fallback: window focus events + pointer dwell after deliberate travel.
        triggers = extract_fallback_triggers(events, config);
    }

    if triggers.is_empty() {
        return Vec::new();
    }

    triggers.sort_by_key(|t| t.t_ns);

    // Group nearby triggers into clusters so rapid clicks become 1 smooth zoom block.
    let mut clusters: Vec<Vec<TriggerPoint>> = Vec::new();
    for tr in triggers {
        if let Some(last_cluster) = clusters.last_mut()
            && let Some(last_tr) = last_cluster.last()
            && tr.t_ns.saturating_sub(last_tr.t_ns) <= config.cluster_gap_ns
        {
            last_cluster.push(tr);
            continue;
        }
        clusters.push(vec![tr]);
    }

    let mut blocks: Vec<ZoomBlock> = Vec::with_capacity(clusters.len());
    for cluster in clusters {
        let Some(first) = cluster.first() else {
            continue;
        };
        let Some(last) = cluster.last() else {
            continue;
        };

        let start_ns = first.t_ns.saturating_sub(config.pre_roll_ns);
        let mut end_ns = last
            .t_ns
            .saturating_add(config.post_hold_ns)
            .min(duration_ns);
        if end_ns.saturating_sub(start_ns) < config.min_block_ns {
            end_ns = start_ns.saturating_add(config.min_block_ns).min(duration_ns);
        }
        if end_ns <= start_ns {
            continue;
        }

        // If all clicks in cluster stay tight (< 0.14 norm span), anchor Fixed centroid;
        // otherwise use AutoCursor with dead-zone follow so camera glides cleanly across targets.
        let mut min_x = 1.0_f32;
        let mut max_x = 0.0_f32;
        let mut min_y = 1.0_f32;
        let mut max_y = 0.0_f32;
        let mut sum_x = 0.0_f32;
        let mut sum_y = 0.0_f32;
        for pt in &cluster {
            min_x = min_x.min(pt.x);
            max_x = max_x.max(pt.x);
            min_y = min_y.min(pt.y);
            max_y = max_y.max(pt.y);
            sum_x += pt.x;
            sum_y += pt.y;
        }
        let span = (max_x - min_x).hypot(max_y - min_y);
        let n = cluster.len() as f32;
        let target = if span < 0.14 {
            ZoomTarget::Fixed {
                x: (sum_x / n).clamp(0.0, 1.0),
                y: (sum_y / n).clamp(0.0, 1.0),
            }
        } else {
            ZoomTarget::AutoCursor
        };

        blocks.push(ZoomBlock {
            id: Uuid::new_v4(),
            start_ns,
            end_ns,
            scale: config.default_scale.clamp(1.1, 4.0),
            target,
            preset: config.preset,
            source: ZoomSource::Auto,
        });
    }

    // Merge blocks that overlap or are separated by less than `merge_gap_ns`.
    let mut merged: Vec<ZoomBlock> = Vec::with_capacity(blocks.len());
    for blk in blocks {
        if let Some(prev) = merged.last_mut()
            && blk.start_ns <= prev.end_ns.saturating_add(config.merge_gap_ns)
        {
            prev.end_ns = prev.end_ns.max(blk.end_ns);
            if prev.target != blk.target {
                prev.target = ZoomTarget::AutoCursor;
            }
            continue;
        }
        merged.push(blk);
    }

    merged
}

fn extract_fallback_triggers(
    events: &[TelemetryEvent],
    config: &AutoZoomConfig,
) -> Vec<TriggerPoint> {
    let mut out = Vec::new();
    for ev in events {
        if matches!(ev.kind, TelemetryKind::WindowFocus { .. }) && ev.visible {
            out.push(TriggerPoint {
                t_ns: ev.t_ns,
                x: ev.x.clamp(0.0, 1.0),
                y: ev.y.clamp(0.0, 1.0),
            });
        }
    }

    let mut travel_origin = (events[0].x, events[0].y);
    let mut has_traveled = false;
    let mut dwell_start_ns: Option<u64> = None;
    let mut dwell_emitted = false;

    for win in events.windows(2) {
        let a = &win[0];
        let b = &win[1];
        let dt_sec = (b.t_ns.saturating_sub(a.t_ns) as f32) * 1e-9;
        if dt_sec <= 1e-5 {
            continue;
        }
        let step_dist = (b.x - a.x).hypot(b.y - a.y);
        let speed = step_dist / dt_sec;

        if speed > config.dwell_speed_thresh {
            let total_travel = (b.x - travel_origin.0).hypot(b.y - travel_origin.1);
            if total_travel >= config.dwell_travel_min {
                has_traveled = true;
            }
            dwell_start_ns = None;
            dwell_emitted = false;
        } else if has_traveled && b.visible {
            let start = *dwell_start_ns.get_or_insert(b.t_ns);
            if !dwell_emitted && b.t_ns.saturating_sub(start) >= config.dwell_min_ns {
                out.push(TriggerPoint {
                    t_ns: start,
                    x: b.x.clamp(0.0, 1.0),
                    y: b.y.clamp(0.0, 1.0),
                });
                dwell_emitted = true;
                has_traveled = false;
                travel_origin = (b.x, b.y);
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::MouseButton;

    #[test]
    fn rapid_cluster_of_clicks_produces_one_smooth_zoom_block() {
        let events = vec![
            TelemetryEvent::mouse_down(1_000_000_000, 0.72, 0.25, MouseButton::Left),
            TelemetryEvent::mouse_down(1_300_000_000, 0.74, 0.26, MouseButton::Left),
            TelemetryEvent::mouse_down(1_600_000_000, 0.75, 0.24, MouseButton::Left),
            TelemetryEvent::mouse_down(1_950_000_000, 0.73, 0.27, MouseButton::Left),
            TelemetryEvent::mouse_down(2_200_000_000, 0.76, 0.25, MouseButton::Left),
        ];
        let blocks = generate_auto_zoom_blocks(&events, 5_000_000_000, &AutoZoomConfig::default());
        assert_eq!(
            blocks.len(),
            1,
            "5 clustered clicks should merge into 1 smooth zoom block, got {}",
            blocks.len()
        );
        assert!(blocks[0].start_ns < 1_000_000_000);
        assert!(blocks[0].end_ns >= 3_000_000_000);
    }

    #[test]
    fn dwell_fallback_triggers_zoom_without_click_events() {
        let mut events = Vec::new();
        // Travel smoothly from (0.1, 0.1) to (0.8, 0.2) over 0.5s, then dwell 0.6s
        for i in 0..=60 {
            let t_ns = i * 8_333_333;
            let f = (i as f32) / 60.0;
            events.push(TelemetryEvent::pointer_move(
                t_ns,
                0.1 + 0.7 * f,
                0.1 + 0.1 * f,
                true,
            ));
        }
        for i in 1..=80 {
            let t_ns = 500_000_000 + i * 8_333_333;
            events.push(TelemetryEvent::pointer_move(t_ns, 0.8, 0.2, true));
        }
        let blocks = generate_auto_zoom_blocks(&events, 3_000_000_000, &AutoZoomConfig::default());
        assert_eq!(blocks.len(), 1);
    }
}
