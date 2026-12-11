//! Drawing the controls layered over the editor's image: presets row, shape handles,
//! floating bar and style panel (window pixels).

use cf_render::{Canvas, Color, LineDash, RectF, Stroke};

use super::Editor;
use super::chrome::inside;
use super::command::Command;
use super::panel::{self, Section};
use super::presetbar;
use super::toolbar;

impl Editor {
    /// Draws the presets row, handles, floating bar and panel (window pixels).
    pub(super) fn paint_chrome(&self, canvas: &Canvas<'_>) {
        let s = self.scale();
        let pointer = self.input.pointer;
        let top = toolbar::height(&self.buttons(), s);
        if self.presets_shown() {
            let (list, chips) = self.preset_chips();
            let look = presetbar::RowLook {
                tool: self.state.options_tool(),
                presets: &list,
                current: self.state.style(),
                hover: presetbar::hit(&chips, pointer),
                top,
            };
            presetbar::paint(canvas, &chips, &look, s);
        } else {
            presetbar::paint_empty(canvas, top, s);
        }
        let edge = Stroke {
            width: 1.5 * s,
            color: Color::rgba8(0x4F, 0xA3, 0xFF, 0xFF),
            dash: LineDash::Solid,
        };
        for r in self.handle_rects() {
            canvas.fill_rect(r, Color::rgba8(0xFF, 0xFF, 0xFF, 0xFF));
            canvas.stroke_rect(r, &edge);
        }
        self.paint_floating_bar(canvas, s);
        if let Some(placed) = self.placed_panel() {
            let hover = panel::hit(&placed, pointer).map(|(_, i)| i);
            super::panelview::paint(canvas, &placed, &self.state.style(), hover, s);
        }
    }

    fn paint_floating_bar(&self, canvas: &Canvas<'_>, s: f32) {
        let bar = self.floating_bar();
        let (Some(first), Some(last)) = (bar.first(), bar.last()) else {
            return;
        };
        let frame = RectF::new(
            first.rect.x,
            first.rect.y,
            last.rect.right() - first.rect.x,
            first.rect.h,
        )
        .inflate(4.0 * s);
        canvas.fill_rounded(frame, 9.0 * s, Color::rgba8(0x16, 0x16, 0x1B, 0xF5));
        let style = self.state.style();
        let open = self
            .chrome
            .panel
            .filter(|(_, floating)| *floating)
            .map(|(section, _)| section);
        for button in &bar {
            let hovered = inside(button.rect, self.input.pointer);
            let active = match button.command {
                Command::ColorMenu => open == Some(Section::Colour),
                Command::StyleMenu => open == Some(Section::Style),
                _ => false,
            };
            if let Some(fill) = button_fill(active, hovered) {
                canvas.fill_rounded(button.rect, 6.0 * s, fill);
            }
            toolbar::paint_icon(canvas, button, style, s);
        }
        if let Some(button) = bar.iter().find(|b| inside(b.rect, self.input.pointer)) {
            toolbar::paint_tooltip(canvas, button, s);
        }
    }
}

/// Background of a floating-bar button, if it has one.
fn button_fill(active: bool, hovered: bool) -> Option<Color> {
    if active {
        Some(Color::rgba8(0x2F, 0x4F, 0x7A, 0xFF))
    } else if hovered {
        Some(toolbar::hovered())
    } else {
        None
    }
}
