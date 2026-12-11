//! Drawing the controls layered over the editor's image: preset chips, shape handles,
//! floating bar and style panel (window pixels).

use cf_render::{Canvas, Color, LineDash, RectF, Stroke};

use super::Editor;
use super::chrome::inside;
use super::command::Command;
use super::panel::{self, Section};
use super::panelview::Pen;
use super::presetbar;
use super::toolbar::{self, ButtonLook};
use crate::skin::Palette;

impl Editor {
    /// Draws the preset chips, handles, floating bar and panel (window pixels).
    pub(super) fn paint_chrome(&self, canvas: &Canvas<'_>, palette: &Palette) {
        let s = self.scale();
        self.paint_presets(canvas, palette);
        let edge = Stroke {
            width: 1.5 * s,
            color: palette.accent,
            dash: LineDash::Solid,
        };
        for r in self.handle_rects() {
            canvas.fill_rect(r, Color::rgba8(0xFF, 0xFF, 0xFF, 0xFF));
            canvas.stroke_rect(r, &edge);
        }
        self.paint_floating_bar(canvas, palette);
        if let Some(placed) = self.placed_panel() {
            let hover = panel::hit(&placed, self.input.pointer).map(|(_, i)| i);
            let pen = Pen { canvas, palette, s };
            super::panelview::paint(&pen, &placed, &self.state.style(), hover);
        }
    }

    fn paint_presets(&self, canvas: &Canvas<'_>, palette: &Palette) {
        let s = self.scale();
        let shown = self.presets_shown();
        if let Some(shelf) = self.layout().shelf {
            presetbar::paint_shelf(canvas, shelf, shown, palette, s);
        }
        if !shown {
            return;
        }
        let (list, chips) = self.preset_chips();
        let look = presetbar::RowLook {
            tool: self.state.options_tool(),
            presets: &list,
            current: self.state.style(),
            hover: presetbar::hit(&chips, self.input.pointer),
            palette,
        };
        presetbar::paint(canvas, &chips, &look, s);
    }

    fn paint_floating_bar(&self, canvas: &Canvas<'_>, palette: &Palette) {
        let s = self.scale();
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
        let rounded = Palette {
            radius: 12.0,
            ..*palette
        };
        toolbar::paint_surface(canvas, frame, &rounded, s);
        let open = self
            .chrome
            .panel
            .filter(|(_, floating)| *floating)
            .map(|(section, _)| section);
        for button in &bar {
            let look = ButtonLook {
                active: match button.command {
                    Command::ColorMenu => open == Some(Section::Colour),
                    Command::StyleMenu => open == Some(Section::Style),
                    _ => false,
                },
                hovered: inside(button.rect, self.input.pointer),
                style: self.state.style(),
                scale: s,
            };
            toolbar::paint_button(canvas, button, &look, palette);
        }
        if let Some(button) = bar.iter().find(|b| inside(b.rect, self.input.pointer)) {
            toolbar::paint_tooltip(canvas, button, palette, s);
        }
    }
}
