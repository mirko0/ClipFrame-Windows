//! Zoom-and-pan: segments of the video shown enlarged, centred on the pointer (followed
//! smoothly) or on a fixed point, easing in and out; and suggestions made from clicks.

use serde::{Deserialize, Serialize};

use crate::record::timeline::Timeline;

/// How long a zoom takes to ease in and out.
pub const RAMP_MS: u64 = 450;
/// Smallest zoom factor.
pub const MIN_SCALE: f32 = 1.1;
/// Largest zoom factor.
pub const MAX_SCALE: f32 = 4.0;
/// Factor of suggested zooms.
pub const SUGGESTED_SCALE: f32 = 2.0;
/// Clicks closer than this belong to one suggested zoom.
const CLUSTER_GAP_MS: u64 = 2_500;
/// A suggestion starts this long before its first click…
const LEAD_MS: u64 = 700;
/// …and ends this long after its last.
const TAIL_MS: u64 = 1_800;
/// The pointer is averaged over this window when followed (steadies the camera).
const FOLLOW_WINDOW_MS: u64 = 500;

/// What a zoom centres on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ZoomTarget {
    /// Follows the pointer.
    Cursor,
    /// A fixed point of the video.
    Point {
        /// Horizontal centre.
        x: f32,
        /// Vertical centre.
        y: f32,
    },
}

/// One zoom segment, in source milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Zoom {
    /// When it starts easing in.
    pub start: u64,
    /// When it has eased out.
    pub end: u64,
    /// Enlargement at full zoom.
    pub scale: f32,
    /// Where it centres.
    pub target: ZoomTarget,
}

/// The part of the video shown (video pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl View {
    /// The whole frame.
    pub const fn full((w, h): (f32, f32)) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w,
            h,
        }
    }
}

impl Zoom {
    /// How far zoomed in it is at `t` (0 outside, 1 at full zoom), eased.
    pub fn amount_at(&self, t: u64) -> f32 {
        if t < self.start || t >= self.end {
            return 0.0;
        }
        let ramp = RAMP_MS.min((self.end - self.start) / 2).max(1);
        let edge = (t - self.start).min(self.end - t);
        #[allow(clippy::cast_precision_loss)] // short durations
        let linear = (edge as f32 / ramp as f32).min(1.0);
        linear * linear * (3.0 - 2.0 * linear)
    }
}

/// The view at `t` for a video of `size`.
pub fn view_at(zooms: &[Zoom], t: u64, timeline: &Timeline, size: (f32, f32)) -> View {
    let Some((zoom, amount)) = zooms
        .iter()
        .map(|z| (z, z.amount_at(t)))
        .find(|(_, a)| *a > 0.0)
    else {
        return View::full(size);
    };
    let scale = 1.0 + (zoom.scale.clamp(MIN_SCALE, MAX_SCALE) - 1.0) * amount;
    let (cx, cy) = match zoom.target {
        ZoomTarget::Point { x, y } => (x, y),
        ZoomTarget::Cursor => follow(timeline, t).unwrap_or((size.0 / 2.0, size.1 / 2.0)),
    };
    let (w, h) = (size.0 / scale, size.1 / scale);
    View {
        x: (cx - w / 2.0).clamp(0.0, size.0 - w),
        y: (cy - h / 2.0).clamp(0.0, size.1 - h),
        w,
        h,
    }
}

/// The pointer around `t`, averaged over [`FOLLOW_WINDOW_MS`].
#[allow(clippy::cast_precision_loss)] // pixel positions
fn follow(timeline: &Timeline, t: u64) -> Option<(f32, f32)> {
    const STEPS: u64 = 8;
    let from = t.saturating_sub(FOLLOW_WINDOW_MS / 2);
    let points: Vec<(i32, i32)> = (0..=STEPS)
        .filter_map(|i| timeline.cursor_at(from + FOLLOW_WINDOW_MS * i / STEPS))
        .collect();
    if points.is_empty() {
        return None;
    }
    let n = points.len() as f32;
    let (sx, sy) = points
        .iter()
        .fold((0.0, 0.0), |(x, y), p| (x + p.0 as f32, y + p.1 as f32));
    Some((sx / n, sy / n))
}

/// Zooms suggested from clicks: each burst of clicks gets one, centred on the clicks when
/// they are close together, else following the pointer.
pub fn suggest(timeline: &Timeline, duration: u64) -> Vec<Zoom> {
    let mut zooms: Vec<Zoom> = Vec::new();
    let mut cluster: Vec<&crate::record::timeline::Click> = Vec::new();
    for click in &timeline.clicks {
        if cluster
            .last()
            .is_some_and(|last| click.t > last.t + CLUSTER_GAP_MS)
        {
            push_suggestion(&mut zooms, &cluster, timeline, duration);
            cluster.clear();
        }
        cluster.push(click);
    }
    push_suggestion(&mut zooms, &cluster, timeline, duration);
    zooms
}

#[allow(clippy::cast_precision_loss)] // pixel positions
fn push_suggestion(
    zooms: &mut Vec<Zoom>,
    clicks: &[&crate::record::timeline::Click],
    timeline: &Timeline,
    duration: u64,
) {
    let (Some(first), Some(last)) = (clicks.first(), clicks.last()) else {
        return;
    };
    let start = first.t.saturating_sub(LEAD_MS);
    let end = (last.t + TAIL_MS).min(duration);
    if end <= start + 2 * RAMP_MS {
        return;
    }
    let (min_x, max_x) = span(clicks.iter().map(|c| c.x));
    let (min_y, max_y) = span(clicks.iter().map(|c| c.y));
    let near = (max_x - min_x) as f32 <= timeline.width as f32 / 4.0
        && (max_y - min_y) as f32 <= timeline.height as f32 / 4.0;
    let target = if near {
        ZoomTarget::Point {
            x: (min_x + max_x) as f32 / 2.0,
            y: (min_y + max_y) as f32 / 2.0,
        }
    } else {
        ZoomTarget::Cursor
    };
    match zooms.last_mut() {
        Some(previous) if previous.end >= start => previous.end = end.max(previous.end),
        _ => zooms.push(Zoom {
            start,
            end,
            scale: SUGGESTED_SCALE,
            target,
        }),
    }
}

fn span(values: impl Iterator<Item = i32>) -> (i32, i32) {
    values.fold((i32::MAX, i32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)] // exact values are expected

    use super::*;
    use crate::record::timeline::{Click, CursorSample, MouseButton};

    fn click(t: u64, x: i32, y: i32) -> Click {
        Click {
            t,
            x,
            y,
            button: MouseButton::Left,
        }
    }

    fn timeline() -> Timeline {
        Timeline {
            width: 1920,
            height: 1080,
            ..Timeline::default()
        }
    }

    #[test]
    fn zoom_eases_in_and_out() {
        let zoom = Zoom {
            start: 1_000,
            end: 5_000,
            scale: 2.0,
            target: ZoomTarget::Point { x: 0.0, y: 0.0 },
        };
        assert!(zoom.amount_at(999).abs() < f32::EPSILON);
        assert!((zoom.amount_at(3_000) - 1.0).abs() < f32::EPSILON);
        let half = zoom.amount_at(1_000 + RAMP_MS / 2);
        assert!(half > 0.3 && half < 0.7, "{half}");
        assert!(zoom.amount_at(5_000).abs() < f32::EPSILON);
    }

    #[test]
    fn a_full_zoom_shows_a_part_kept_inside_the_frame() {
        let zoom = Zoom {
            start: 0,
            end: 10_000,
            scale: 2.0,
            target: ZoomTarget::Point { x: 10.0, y: 10.0 },
        };
        let view = view_at(&[zoom], 5_000, &timeline(), (1920.0, 1080.0));
        assert_eq!(
            view,
            View {
                x: 0.0,
                y: 0.0,
                w: 960.0,
                h: 540.0
            }
        );
        let none = view_at(&[zoom], 20_000, &timeline(), (1920.0, 1080.0));
        assert_eq!(none, View::full((1920.0, 1080.0)));
    }

    #[test]
    fn following_zoom_centres_on_the_pointer() {
        let mut tl = timeline();
        tl.cursor = vec![CursorSample {
            t: 0,
            x: 1000,
            y: 500,
        }];
        let zoom = Zoom {
            start: 0,
            end: 10_000,
            scale: 2.0,
            target: ZoomTarget::Cursor,
        };
        let view = view_at(&[zoom], 5_000, &tl, (1920.0, 1080.0));
        assert!((view.x + view.w / 2.0 - 1000.0).abs() < 0.5);
        assert!((view.y + view.h / 2.0 - 500.0).abs() < 0.5);
    }

    #[test]
    fn suggestions_group_bursts_of_clicks() {
        let mut tl = timeline();
        tl.clicks = vec![
            click(5_000, 100, 100),
            click(6_000, 120, 110),
            click(20_000, 100, 100),
            click(21_000, 1800, 1000),
        ];
        let zooms = suggest(&tl, 30_000);
        assert_eq!(zooms.len(), 2);
        assert_eq!(zooms[0].start, 5_000 - LEAD_MS);
        assert_eq!(zooms[0].end, 6_000 + TAIL_MS);
        assert_eq!(zooms[0].target, ZoomTarget::Point { x: 110.0, y: 105.0 });
        assert_eq!(zooms[1].target, ZoomTarget::Cursor);
        assert!(suggest(&timeline(), 30_000).is_empty());
    }
}
