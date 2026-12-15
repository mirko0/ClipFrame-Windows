//! The timeline under the preview, in output time: a ruler, the clips (with the sound's
//! waveform), the zooms and the annotations, and the play position. Click to seek or
//! select, drag the ends of the video to trim, drag zooms and annotations by their ends.

use cf_core::video::audio::peak_between;
use cf_core::video::ruler::{TimeScale, time_label};
use cf_core::video::{Project, Sequence, annotations::MIN_LEN_MS};
use cf_render::{Canvas, Color, LineDash, RectF, Stroke};

use super::waveform::MS_PER_PEAK;
use crate::skin::Palette;

const PAD: f32 = 12.0;
const RULER_H: f32 = 22.0;
const CLIPS_H: f32 = 62.0;
const ROW_H: f32 = 22.0;
const GAP: f32 = 6.0;
/// How close (px) to an end counts as grabbing it.
const GRAB: f32 = 6.0;
/// Shortest zoom (ms).
const MIN_ZOOM_MS: u64 = 300;

/// What a drag is moving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drag {
    Scrub,
    /// The start or end of the whole video; applied on release.
    Trim {
        end: bool,
    },
    ZoomEdge {
        index: usize,
        end: bool,
    },
    ZoomMove {
        index: usize,
        grab: u64,
    },
    NoteEdge {
        index: usize,
        end: bool,
    },
}

/// The rows of a timeline in `rect`.
struct Rows {
    scale: TimeScale,
    ruler: RectF,
    clips: RectF,
    zooms: RectF,
    notes: RectF,
}

impl Rows {
    fn new(rect: RectF, s: f32, duration: u64) -> Self {
        let left = rect.x + PAD * s;
        let width = (rect.w - 2.0 * PAD * s).max(1.0);
        let row = |y: f32, h: f32| RectF::new(left, y, width, h * s);
        let ruler = row(rect.y + 4.0 * s, RULER_H);
        let clips = row(ruler.bottom(), CLIPS_H);
        let zooms = row(clips.bottom() + GAP * s, ROW_H);
        let notes = row(zooms.bottom() + GAP * s, ROW_H);
        Self {
            scale: TimeScale {
                left,
                width,
                duration: duration.max(1),
            },
            ruler,
            clips,
            zooms,
            notes,
        }
    }
}

/// Timeline interaction state.
#[derive(Debug, Default)]
pub struct Timeline {
    drag: Option<Drag>,
    /// Where a trim drag is (output ms), shown until release.
    trim_to: Option<u64>,
    pub selected_zoom: Option<usize>,
}

/// What a press on the timeline did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Missed,
    /// Seek to this output time.
    Seek(u64),
    /// Grabbed something to drag.
    Grabbed,
}

impl Timeline {
    pub const fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// A press at `p` (window pixels).
    pub fn press(&mut self, rect: RectF, s: f32, project: &Project, p: (f32, f32)) -> Press {
        let seq = &project.sequence;
        let rows = Rows::new(rect, s, seq.duration());
        let inside = |r: RectF| super::ui::contains(r.inflate(2.0 * s), p);
        let near = |x: f32| (p.0 - x).abs() <= GRAB * s;
        if inside(rows.clips) {
            if near(rows.scale.x_of(0)) || near(rows.scale.x_of(seq.duration())) {
                let end = near(rows.scale.x_of(seq.duration()));
                self.drag = Some(Drag::Trim { end });
                return Press::Grabbed;
            }
        } else if inside(rows.zooms) {
            return self.press_zoom(&rows, project, p, s);
        } else if inside(rows.notes) {
            return self.press_note(&rows, project, p, s);
        } else if !inside(rows.ruler) {
            return Press::Missed;
        }
        self.drag = Some(Drag::Scrub);
        Press::Seek(rows.scale.t_of(p.0))
    }

    fn press_zoom(&mut self, rows: &Rows, project: &Project, p: (f32, f32), s: f32) -> Press {
        let seq = &project.sequence;
        let found = project.zooms.iter().enumerate().find_map(|(index, z)| {
            let (a, b) = span(seq, z.start, z.end)?;
            let (xa, xb) = (rows.scale.x_of(a), rows.scale.x_of(b));
            (p.0 >= xa - GRAB * s && p.0 <= xb + GRAB * s).then_some((index, xa, xb, z.start))
        });
        let Some((index, xa, xb, start)) = found else {
            self.selected_zoom = None;
            return Press::Missed;
        };
        self.selected_zoom = Some(index);
        self.drag = Some(if (p.0 - xa).abs() <= GRAB * s {
            Drag::ZoomEdge { index, end: false }
        } else if (p.0 - xb).abs() <= GRAB * s {
            Drag::ZoomEdge { index, end: true }
        } else {
            let at = seq.source_at(rows.scale.t_of(p.0));
            Drag::ZoomMove {
                index,
                grab: at.saturating_sub(start),
            }
        });
        Press::Grabbed
    }

    fn press_note(&mut self, rows: &Rows, project: &Project, p: (f32, f32), s: f32) -> Press {
        let seq = &project.sequence;
        let found = project
            .annotations
            .iter()
            .enumerate()
            .find_map(|(index, a)| {
                let (from, to) = span(seq, a.start, a.end)?;
                let (xa, xb) = (rows.scale.x_of(from), rows.scale.x_of(to));
                if (p.0 - xa).abs() <= GRAB * s {
                    Some((index, false))
                } else if (p.0 - xb).abs() <= GRAB * s {
                    Some((index, true))
                } else {
                    None
                }
            });
        if let Some((index, end)) = found {
            self.drag = Some(Drag::NoteEdge { index, end });
            Press::Grabbed
        } else {
            self.drag = Some(Drag::Scrub);
            Press::Seek(rows.scale.t_of(p.0))
        }
    }

    /// The pointer moved to `p` while pressed; returns a time to seek to when scrubbing.
    pub fn drag(
        &mut self,
        rect: RectF,
        s: f32,
        project: &mut Project,
        p: (f32, f32),
    ) -> Option<u64> {
        let rows = Rows::new(rect, s, project.sequence.duration());
        let out = rows.scale.t_of(p.0);
        let source = project.sequence.source_at(out);
        match self.drag? {
            Drag::Scrub => return Some(out),
            Drag::Trim { .. } => self.trim_to = Some(out),
            Drag::ZoomEdge { index, end } => {
                if let Some(z) = project.zooms.get_mut(index) {
                    move_zoom_edge(z, source, end);
                }
            }
            Drag::ZoomMove { index, grab } => {
                if let Some(z) = project.zooms.get_mut(index) {
                    let len = z.end - z.start;
                    z.start = source.saturating_sub(grab);
                    z.end = z.start + len;
                }
            }
            Drag::NoteEdge { index, end } => {
                if let Some(a) = project.annotations.get_mut(index) {
                    move_note_edge(a, source, end);
                }
            }
        }
        None
    }

    /// The press ended; returns whether the project was edited (for undo).
    pub fn release(&mut self, project: &mut Project) -> bool {
        let drag = self.drag.take();
        let trim = self.trim_to.take();
        match (drag, trim) {
            (Some(Drag::Trim { end }), Some(at)) => {
                if end {
                    project.sequence.trim_end(at)
                } else {
                    project.sequence.trim_start(at)
                }
            }
            (Some(Drag::ZoomEdge { .. } | Drag::ZoomMove { .. } | Drag::NoteEdge { .. }), _) => {
                true
            }
            _ => false,
        }
    }
}

fn move_zoom_edge(z: &mut cf_core::video::Zoom, source: u64, end: bool) {
    if end {
        z.end = source.max(z.start + MIN_ZOOM_MS);
    } else {
        z.start = source.min(z.end.saturating_sub(MIN_ZOOM_MS));
    }
}

fn move_note_edge(a: &mut cf_core::video::TimedAnnotation, source: u64, end: bool) {
    if end {
        a.set_end(source.max(a.start + MIN_LEN_MS));
    } else {
        a.set_start(source.min(a.end.saturating_sub(MIN_LEN_MS)));
    }
}

/// The output span of source range `start..end` (`None` when it was cut out).
fn span(seq: &Sequence, start: u64, end: u64) -> Option<(u64, u64)> {
    let a = seq
        .output_of(start)
        .or_else(|| seq.output_of(end.saturating_sub(1)))?;
    let b = seq.output_of(end.saturating_sub(1)).unwrap_or(a);
    Some((a, b.max(a)))
}

/// What the timeline shows.
pub struct View<'a> {
    pub project: &'a Project,
    pub palette: &'a Palette,
    pub peaks: &'a [f32],
    pub position: u64,
    pub state: &'a Timeline,
}

/// Paints the timeline into `rect`.
pub fn paint(canvas: &Canvas<'_>, rect: RectF, s: f32, view: &View<'_>) {
    let p = view.palette;
    let seq = &view.project.sequence;
    let rows = Rows::new(rect, s, seq.duration());
    canvas.fill_rect(rect, p.canvas);
    ruler(canvas, &rows, s, p);
    clips(canvas, &rows, s, view);
    bars(canvas, &rows, s, view);
    if let Some(at) = view.state.trim_to {
        let x = rows.scale.x_of(at);
        let end = matches!(view.state.drag, Some(Drag::Trim { end: true }));
        let (from, to) = if end {
            (x, rows.clips.right())
        } else {
            (rows.clips.x, x)
        };
        canvas.fill_rect(
            RectF::new(from, rows.clips.y, (to - from).max(0.0), rows.clips.h),
            Color::rgba8(0, 0, 0, 0x80),
        );
    }
    let x = rows.scale.x_of(view.position);
    canvas.fill_rect(
        RectF::new(
            x - s,
            rows.ruler.y,
            2.0 * s,
            rows.notes.bottom() - rows.ruler.y,
        ),
        Color::rgba8(0xE5, 0x48, 0x4D, 0xFF),
    );
}

fn ruler(canvas: &Canvas<'_>, rows: &Rows, s: f32, p: &Palette) {
    for (t, labelled) in rows.scale.ticks(s) {
        let x = rows.scale.x_of(t);
        let h = if labelled { 8.0 } else { 4.0 } * s;
        canvas.fill_rect(RectF::new(x, rows.ruler.bottom() - h, 1.0, h), p.muted);
        if labelled && let Some(block) = canvas.text_sized(&time_label(t), 10.0 * s, false) {
            canvas.draw_text(&block, x + 3.0 * s, rows.ruler.y, p.muted);
        }
    }
}

fn clips(canvas: &Canvas<'_>, rows: &Rows, s: f32, view: &View<'_>) {
    let p = view.palette;
    let seq = &view.project.sequence;
    for (index, clip) in seq.clips().iter().enumerate() {
        let start = seq.clip_start(index);
        let (xa, xb) = (
            rows.scale.x_of(start),
            rows.scale.x_of(start + clip.output_len()),
        );
        let r = RectF::new(
            xa + s,
            rows.clips.y,
            (xb - xa - 2.0 * s).max(1.0),
            rows.clips.h,
        );
        // Tinted with the accent so the clip stands out from the panel in both looks.
        canvas.fill_rounded(
            r,
            6.0 * s,
            Color {
                a: 0.14,
                ..p.accent
            },
        );
        let edge = Stroke {
            width: s,
            color: Color {
                a: 0.45,
                ..p.accent
            },
            dash: LineDash::Solid,
        };
        canvas.stroke_rounded(r, 6.0 * s, &edge);
        waveform(canvas, r, rows, view);
        if (clip.speed - 1.0).abs() > f32::EPSILON
            && let Some(block) = canvas.text_sized(&format!("{}×", clip.speed), 11.0 * s, true)
        {
            canvas.draw_text(&block, r.x + 6.0 * s, r.y + 4.0 * s, p.ink);
        }
    }
}

fn waveform(canvas: &Canvas<'_>, clip: RectF, rows: &Rows, view: &View<'_>) {
    if view.peaks.is_empty() {
        return;
    }
    let seq = &view.project.sequence;
    let mid = clip.y + clip.h / 2.0;
    let color = Color {
        a: 0.55,
        ..view.palette.accent
    };
    let mut x = clip.x + 1.0;
    while x < clip.right() - 1.0 {
        let a = seq.source_at(rows.scale.t_of(x)) / u64::from(MS_PER_PEAK);
        let b = seq.source_at(rows.scale.t_of(x + 2.0)) / u64::from(MS_PER_PEAK);
        let (a, b) = (
            usize::try_from(a).unwrap_or(0),
            usize::try_from(b).unwrap_or(0),
        );
        let level = peak_between(view.peaks, a.min(b), a.max(b) + 1);
        let h = (clip.h - 8.0) * level.clamp(0.0, 1.0);
        canvas.fill_rect(RectF::new(x, mid - h / 2.0, 1.5, h.max(1.0)), color);
        x += 2.0;
    }
}

/// Zoom and annotation bars.
fn bars(canvas: &Canvas<'_>, rows: &Rows, s: f32, view: &View<'_>) {
    let p = view.palette;
    let seq = &view.project.sequence;
    for (index, z) in view.project.zooms.iter().enumerate() {
        let Some((from, to)) = span(seq, z.start, z.end) else {
            continue;
        };
        let rect = bar(rows, rows.zooms, from, to);
        let selected = view.state.selected_zoom == Some(index);
        canvas.fill_rounded(rect, 5.0 * s, if selected { p.accent } else { p.soft });
        let ink = if selected { p.accent_ink } else { p.soft_ink };
        if let Some(block) = canvas.text_sized(&format!("Zoom {:.1}×", z.scale), 10.0 * s, true) {
            let y = rect.y + (rect.h - block.height) / 2.0;
            canvas.draw_text(&block, rect.x + 5.0 * s, y, ink);
        }
    }
    for a in &view.project.annotations {
        let Some((from, to)) = span(seq, a.start, a.end) else {
            continue;
        };
        let r = bar(rows, rows.notes, from, to);
        canvas.fill_rounded(r, 5.0 * s, p.raised);
        let edge = Stroke {
            width: 1.0,
            color: p.line,
            dash: LineDash::Solid,
        };
        canvas.stroke_rounded(r, 5.0 * s, &edge);
    }
    for (row, title) in [(rows.zooms, "Zooms"), (rows.notes, "Annotations")] {
        let empty = if title == "Zooms" {
            view.project.zooms.is_empty()
        } else {
            view.project.annotations.is_empty()
        };
        if empty && let Some(block) = canvas.text_sized(title, 10.0 * s, false) {
            canvas.draw_text(
                &block,
                row.x + 4.0,
                row.y + (row.h - block.height) / 2.0,
                p.muted,
            );
        }
    }
}

fn bar(rows: &Rows, row: RectF, from: u64, to: u64) -> RectF {
    let (xa, xb) = (rows.scale.x_of(from), rows.scale.x_of(to));
    RectF::new(xa, row.y, (xb - xa).max(4.0), row.h)
}
