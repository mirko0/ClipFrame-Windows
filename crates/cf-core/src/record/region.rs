//! Fitting a selection to one monitor and to sizes the video encoder accepts.

use crate::geometry::{Point, Rect};

/// Smallest video edge; encoders reject tiny frames.
const MIN_EDGE: i32 = 32;

/// A selection fitted for recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fitted {
    /// Index of the monitor recorded.
    pub monitor: usize,
    /// The area recorded, in physical desktop pixels (even width and height).
    pub area: Rect,
    /// The area relative to the monitor's top-left corner (where to crop its frames).
    pub crop: Point,
}

/// Fits `selection` to the monitor (in `monitors`) holding most of it: clipped to that
/// monitor, at least [`MIN_EDGE`] pixels per side, with even width and height (shrunk by at
/// most one pixel). `None` when it touches no monitor.
pub fn fit(selection: Rect, monitors: &[Rect]) -> Option<Fitted> {
    let (monitor, bounds) = monitors
        .iter()
        .enumerate()
        .filter_map(|(i, m)| selection.intersect(*m).map(|part| (i, *m, part.area())))
        .max_by_key(|&(_, _, area)| area)
        .map(|(i, m, _)| (i, m))?;
    let clipped = selection.intersect(bounds)?;
    let width = even(clipped.width.max(MIN_EDGE).min(bounds.width));
    let height = even(clipped.height.max(MIN_EDGE).min(bounds.height));
    let area = Rect::new(clipped.x, clipped.y, width, height).clamp_into(bounds);
    Some(Fitted {
        monitor,
        area,
        crop: Point::new(area.x - bounds.x, area.y - bounds.y),
    })
}

const fn even(value: i32) -> i32 {
    value & !1
}

/// Average video bitrate in bits per second for `width`×`height` at `fps`: about 0.08
/// (standard) or 0.16 (high) bits per pixel per frame — generous for screen content —
/// within 2–100 Mbit/s.
pub fn bitrate(width: u32, height: u32, fps: u32, high: bool) -> u32 {
    let pixels = u64::from(width) * u64::from(height) * u64::from(fps);
    let per_pixel_x100 = if high { 16 } else { 8 };
    let bits = pixels * per_pixel_x100 / 100;
    u32::try_from(bits.clamp(2_000_000, 100_000_000)).unwrap_or(100_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Rect = Rect::new(0, 0, 1920, 1080);
    const RIGHT: Rect = Rect::new(1920, 0, 2560, 1440);

    #[test]
    fn picks_the_monitor_holding_most_of_the_selection() {
        let fitted =
            fit(Rect::new(1800, 100, 400, 300), &[LEFT, RIGHT]).unwrap_or_else(|| unreachable!());
        assert_eq!(fitted.monitor, 1);
        assert_eq!(fitted.area, Rect::new(1920, 100, 280, 300));
        assert_eq!(fitted.crop, Point::new(0, 100));
    }

    #[test]
    fn sizes_become_even_and_large_enough() {
        let fitted = fit(Rect::new(10, 20, 301, 7), &[LEFT]).unwrap_or_else(|| unreachable!());
        assert_eq!(fitted.area, Rect::new(10, 20, 300, MIN_EDGE));
    }

    #[test]
    fn grown_selections_stay_on_their_monitor() {
        let fitted = fit(Rect::new(1910, 1075, 5, 5), &[LEFT]).unwrap_or_else(|| unreachable!());
        assert_eq!(fitted.area, Rect::new(1888, 1048, MIN_EDGE, MIN_EDGE));
        assert_eq!(fitted.crop, Point::new(1888, 1048));
    }

    #[test]
    fn off_screen_selections_are_rejected() {
        assert_eq!(fit(Rect::new(5000, 0, 10, 10), &[LEFT, RIGHT]), None);
    }

    #[test]
    fn whole_monitors_keep_their_size() {
        let fitted = fit(RIGHT, &[LEFT, RIGHT]).unwrap_or_else(|| unreachable!());
        assert_eq!(fitted.area, RIGHT);
        assert_eq!(fitted.crop, Point::new(0, 0));
    }

    #[test]
    fn bitrates_scale_and_stay_in_range() {
        assert_eq!(bitrate(1920, 1080, 30, false), 4_976_640);
        assert_eq!(bitrate(1920, 1080, 30, true), 9_953_280);
        assert_eq!(bitrate(64, 64, 30, false), 2_000_000);
        assert_eq!(bitrate(7680, 4320, 120, true), 100_000_000);
    }
}
