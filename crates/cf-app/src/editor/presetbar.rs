//! The presets row under the toolbar: one-click looks for the current tool (or the selected
//! shape), each chip showing a live preview, plus "Save" for the current look. Saved
//! presets can be removed with a right-click. Window pixels.

use cf_core::annotate::presets::{self, Preset};
use cf_core::annotate::{Annotation, Shape, Style, Tool, Vec2};
use cf_render::{Canvas, Color, RectF};

use super::icons::ink;
use super::render;
use super::toolbar::{self, muted};

/// Row height at 100 % scaling.
pub const HEIGHT: f32 = 40.0;
const CHIP_W: f32 = 118.0;
const SAVE_W: f32 = 84.0;
const CHIP_H: f32 = 28.0;
const GAP: f32 = 6.0;
const LEFT: f32 = 14.0;
const LABEL_W: f32 = 64.0;

/// A chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chip {
    /// Preset `n` of [`list`].
    Preset(usize),
    /// Save the current look as a preset.
    Save,
}

/// Whether `tool` has presets (and so a row).
pub fn shown(tool: Tool) -> bool {
    !presets::builtin(tool).is_empty()
}

/// Built-in presets of `tool`, then the saved ones.
pub fn list(tool: Tool, saved: &[Preset]) -> Vec<Preset> {
    let mut all = presets::builtin(tool);
    all.extend(saved.iter().filter(|p| p.tool == tool).cloned());
    all
}

/// Chips for `count` presets in a row starting at `top`, cut off at `width`.
pub fn layout(top: f32, count: usize, width: f32, s: f32) -> Vec<(RectF, Chip)> {
    let y = top + (HEIGHT - CHIP_H) / 2.0 * s;
    let mut x = (LEFT + LABEL_W) * s;
    let mut out = Vec::new();
    for index in 0..count {
        if x + CHIP_W * s + (GAP + SAVE_W) * s > width {
            break;
        }
        out.push((
            RectF::new(x, y, CHIP_W * s, CHIP_H * s),
            Chip::Preset(index),
        ));
        x += (CHIP_W + GAP) * s;
    }
    out.push((RectF::new(x, y, SAVE_W * s, CHIP_H * s), Chip::Save));
    out
}

/// The chip under `(x, y)`.
pub fn hit(chips: &[(RectF, Chip)], (x, y): (f32, f32)) -> Option<Chip> {
    chips
        .iter()
        .find(|(r, _)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
        .map(|(_, c)| *c)
}

/// What the row shows.
pub struct RowLook<'a> {
    pub tool: Tool,
    pub presets: &'a [Preset],
    /// The look in use (a matching chip is highlighted).
    pub current: Style,
    pub hover: Option<Chip>,
    /// Top of the row.
    pub top: f32,
}

pub fn paint(canvas: &Canvas<'_>, chips: &[(RectF, Chip)], look: &RowLook<'_>, s: f32) {
    let (width, _) = canvas.size();
    canvas.fill_rect(
        RectF::new(0.0, look.top, width, HEIGHT * s),
        Color::rgba8(0x20, 0x20, 0x26, 0xFF),
    );
    if let Some(block) = canvas.text_sized("Presets", 12.0 * s, false) {
        let y = look.top + (HEIGHT * s - block.height) / 2.0;
        canvas.draw_text(&block, LEFT * s, y, muted());
    }
    for (rect, chip) in chips {
        let hovered = look.hover == Some(*chip);
        match chip {
            Chip::Preset(i) => {
                let Some(preset) = look.presets.get(*i) else {
                    continue;
                };
                let on = preset.style == look.current;
                chip_frame(canvas, *rect, on, hovered, s);
                let sample = RectF::new(
                    rect.x + 6.0 * s,
                    rect.y + 4.0 * s,
                    40.0 * s,
                    rect.h - 8.0 * s,
                );
                preview(canvas, sample, look.tool, preset.style, s);
                if let Some(block) = canvas.text_sized(&preset.name, 12.5 * s, false) {
                    let x = sample.right() + 8.0 * s;
                    canvas.push_clip(RectF::new(x, rect.y, rect.right() - x - 4.0 * s, rect.h));
                    canvas.draw_text(&block, x, rect.y + (rect.h - block.height) / 2.0, ink());
                    canvas.pop_clip();
                }
            }
            Chip::Save => {
                chip_frame(canvas, *rect, false, hovered, s);
                if let Some(block) = canvas.text_sized("+ Save", 12.5 * s, false) {
                    let x = rect.x + (rect.w - block.width) / 2.0;
                    canvas.draw_text(&block, x, rect.y + (rect.h - block.height) / 2.0, muted());
                }
            }
        }
    }
}

/// The row when the current tool has no presets.
pub fn paint_empty(canvas: &Canvas<'_>, top: f32, s: f32) {
    let (width, _) = canvas.size();
    canvas.fill_rect(
        RectF::new(0.0, top, width, HEIGHT * s),
        Color::rgba8(0x20, 0x20, 0x26, 0xFF),
    );
    if let Some(block) = canvas.text_sized(
        "Pick a drawing tool or select a shape for presets",
        12.0 * s,
        false,
    ) {
        let y = top + (HEIGHT * s - block.height) / 2.0;
        canvas.draw_text(&block, LEFT * s, y, muted());
    }
}

fn chip_frame(canvas: &Canvas<'_>, rect: RectF, on: bool, hovered: bool, s: f32) {
    let fill = if hovered {
        toolbar::hovered()
    } else {
        Color::rgba8(0x2C, 0x2C, 0x34, 0xFF)
    };
    canvas.fill_rounded(rect, 7.0 * s, fill);
    if on {
        let ring = cf_render::Stroke {
            width: 1.5 * s,
            color: Color::rgba8(0x4F, 0xA3, 0xFF, 0xFF),
            dash: cf_render::LineDash::Solid,
        };
        canvas.stroke_rounded(rect.inflate(-0.75 * s), 7.0 * s, &ring);
    }
}

/// A small sample of `tool`'s shape drawn in `style` inside `area`.
fn preview(canvas: &Canvas<'_>, area: RectF, tool: Tool, style: Style, s: f32) {
    canvas.fill_rounded(area, 4.0 * s, Color::rgba8(0x3A, 0x3F, 0x4F, 0xFF));
    let Some((shape, style)) = sample(area, tool, style, s) else {
        return;
    };
    canvas.push_clip(area);
    render::annotation(canvas, &Annotation { shape, style }, 1);
    canvas.pop_clip();
}

/// The sample shape for `tool` inside `area`, with `style` scaled down to fit.
fn sample(area: RectF, tool: Tool, style: Style, s: f32) -> Option<(Shape, Style)> {
    let at = |fx: f32, fy: f32| Vec2::new(area.x + area.w * fx, area.y + area.h * fy);
    let thin = Style {
        width: (style.width * 0.5).clamp(1.0, 3.0) * s,
        radius: style.radius.min(5.0) * s,
        ..style
    };
    let points = || vec![at(0.1, 0.7), at(0.35, 0.3), at(0.6, 0.7), at(0.9, 0.3)];
    let (from, to) = (at(0.15, 0.8), at(0.85, 0.2));
    let line = Style {
        width: thin.width.max(1.5 * s),
        ..thin
    };
    Some(match tool {
        Tool::Arrow => (Shape::Arrow { from, to }, line),
        Tool::Line => (Shape::Line { from, to }, line),
        Tool::Rect => (
            Shape::Rect {
                a: at(0.18, 0.22),
                b: at(0.82, 0.78),
            },
            thin,
        ),
        Tool::Ellipse => (
            Shape::Ellipse {
                a: at(0.18, 0.18),
                b: at(0.82, 0.82),
            },
            thin,
        ),
        Tool::Text => {
            let text = Shape::Text {
                at: at(0.2, 0.12),
                text: "Aa".into(),
                size: area.h * 0.62,
            };
            (text, style)
        }
        Tool::Pen => (Shape::Pen(points()), thin),
        Tool::Highlighter => (Shape::Highlight(points()), Style { width: 0.0, ..thin }),
        // The badge radius grows with the width; a negative width keeps it small.
        Tool::Step => (
            Shape::Step { at: at(0.5, 0.5) },
            Style {
                width: -1.5,
                ..style
            },
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_fit_and_save_always_shows() {
        let chips = layout(48.0, 8, 700.0, 1.0);
        assert!(chips.iter().all(|(r, _)| r.right() <= 700.0));
        assert_eq!(chips.last().map(|(_, c)| *c), Some(Chip::Save));
        assert!(chips.len() < 9, "cut off to fit");
        let first = chips[0].0;
        assert_eq!(
            hit(&chips, (first.x + 2.0, first.y + 2.0)),
            Some(Chip::Preset(0))
        );
        assert_eq!(hit(&chips, (1.0, 1.0)), None);
    }

    #[test]
    fn saved_presets_follow_the_builtin_ones() {
        let saved = vec![Preset {
            tool: Tool::Arrow,
            name: "Mine".into(),
            style: Style::default(),
        }];
        let all = list(Tool::Arrow, &saved);
        assert_eq!(all.last().map(|p| p.name.as_str()), Some("Mine"));
        assert_eq!(
            list(Tool::Rect, &saved).len(),
            presets::builtin(Tool::Rect).len()
        );
        assert!(!shown(Tool::Crop));
    }
}
