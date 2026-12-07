use crate::project::{CutSegment, SpeedSegment, Timeline};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceTimeSample {
    pub src_ns: u64,
    pub speed_rate: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ActiveSpan {
    src_start_ns: u64,
    src_end_ns: u64,
    out_start_ns: u64,
    out_end_ns: u64,
    speed_rate: f64,
}

/// Maps output timeline timestamps (`0..total_output_duration_ns`) onto source media timestamps
/// accounting for trim bounds, non-destructive cuts, and per-segment speed multipliers.
#[derive(Debug, Clone)]
pub struct TimelineMapper {
    spans: Vec<ActiveSpan>,
    total_output_ns: u64,
}

impl TimelineMapper {
    pub fn from_timeline(timeline: &Timeline) -> Self {
        let trim_start = timeline.trim_start_ns;
        let trim_end = timeline.trim_end_ns.max(trim_start);
        if trim_end <= trim_start {
            return Self {
                spans: Vec::new(),
                total_output_ns: 0,
            };
        }

        // 1. Subtract cuts from [trim_start, trim_end]
        let mut cuts: Vec<(u64, u64)> = timeline
            .cuts
            .iter()
            .filter_map(|c: &CutSegment| {
                let s = c.start_ns.max(trim_start);
                let e = c.end_ns.min(trim_end);
                (e > s).then_some((s, e))
            })
            .collect();
        cuts.sort_by_key(|c| c.0);

        let mut kept: Vec<(u64, u64)> = Vec::new();
        let mut cursor = trim_start;
        for (cs, ce) in cuts {
            if cs > cursor {
                kept.push((cursor, cs));
            }
            cursor = cursor.max(ce);
        }
        if cursor < trim_end {
            kept.push((cursor, trim_end));
        }

        // 2. Partition kept segments by speed boundaries
        let mut boundaries: Vec<u64> = Vec::new();
        for &(ks, ke) in &kept {
            boundaries.push(ks);
            boundaries.push(ke);
        }
        for sp in &timeline.speed_segments {
            if sp.start_ns >= trim_start && sp.start_ns <= trim_end {
                boundaries.push(sp.start_ns);
            }
            if sp.end_ns >= trim_start && sp.end_ns <= trim_end {
                boundaries.push(sp.end_ns);
            }
        }
        boundaries.sort_unstable();
        boundaries.dedup();

        let mut spans = Vec::new();
        let mut out_cursor = 0_u64;

        for pair in boundaries.windows(2) {
            let s = pair[0];
            let e = pair[1];
            if e <= s {
                continue;
            }
            let mid = s + (e - s) / 2;
            let is_kept = kept.iter().any(|&(ks, ke)| mid >= ks && mid < ke);
            if !is_kept {
                continue;
            }
            let rate = timeline
                .speed_segments
                .iter()
                .find(|sp: &&SpeedSegment| mid >= sp.start_ns && mid < sp.end_ns)
                .map_or(1.0, |sp| sp.rate.clamp(0.25, 4.0));
            let out_dur = (((e - s) as f64) / rate).round() as u64;
            if out_dur == 0 {
                continue;
            }
            spans.push(ActiveSpan {
                src_start_ns: s,
                src_end_ns: e,
                out_start_ns: out_cursor,
                out_end_ns: out_cursor.saturating_add(out_dur),
                speed_rate: rate,
            });
            out_cursor = out_cursor.saturating_add(out_dur);
        }

        Self {
            spans,
            total_output_ns: out_cursor,
        }
    }

    pub const fn total_output_duration_ns(&self) -> u64 {
        self.total_output_ns
    }

    pub fn map_output_to_source(&self, out_ns: u64) -> Option<SourceTimeSample> {
        if self.spans.is_empty() {
            return None;
        }
        let idx = self
            .spans
            .partition_point(|sp| sp.out_end_ns <= out_ns)
            .min(self.spans.len() - 1);
        let sp = self.spans[idx];
        let clamped_out = out_ns.clamp(sp.out_start_ns, sp.out_end_ns);
        let delta_out = clamped_out.saturating_sub(sp.out_start_ns);
        let delta_src = ((delta_out as f64) * sp.speed_rate).round() as u64;
        let src_ns = sp.src_start_ns.saturating_add(delta_src).min(sp.src_end_ns);
        Some(SourceTimeSample {
            src_ns,
            speed_rate: sp.speed_rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn timeline_handles_trim_cuts_and_2x_speed_accurately() {
        let mut tl = Timeline::full(10_000_000_000);
        tl.trim_start_ns = 1_000_000_000;
        tl.trim_end_ns = 9_000_000_000; // 8s kept
        tl.cuts.push(CutSegment {
            id: Uuid::new_v4(),
            start_ns: 3_000_000_000,
            end_ns: 5_000_000_000, // -2s -> 6s kept
        });
        tl.speed_segments.push(SpeedSegment {
            id: Uuid::new_v4(),
            start_ns: 5_000_000_000,
            end_ns: 9_000_000_000, // 4s at 2x -> 2s out
            rate: 2.0,
        });
        // Total output: [1..3] (2s) + [5..9]@2x (2s) = 4s
        let mapper = TimelineMapper::from_timeline(&tl);
        assert_eq!(mapper.total_output_duration_ns(), 4_000_000_000);

        let s1 = mapper.map_output_to_source(1_500_000_000).unwrap();
        assert_eq!(s1.src_ns, 2_500_000_000);
        assert!((s1.speed_rate - 1.0).abs() < 1e-6);

        let s2 = mapper.map_output_to_source(3_000_000_000).unwrap();
        assert_eq!(s2.src_ns, 7_000_000_000);
        assert!((s2.speed_rate - 2.0).abs() < 1e-6);
    }
}
