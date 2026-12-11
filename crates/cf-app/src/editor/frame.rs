//! Drawing one editor frame: the image with its annotations, then the controls around and
//! over it.

use cf_core::config::Look;
use cf_render::Canvas;

use super::skin::Palette;
use super::toolbar::{self, Layout};
use super::{Editor, rail, rect_of, render};

impl Editor {
    pub(super) fn paint(&self, canvas: &Canvas<'_>) {
        let palette = self.palette();
        canvas.clear(palette.canvas);
        let view = self.view();
        let image = rect_of(self.whole());
        canvas.set_transform(view.zoom, view.offset);
        canvas.push_clip(rect_of(self.shown()));
        canvas.draw_image(&self.base, image, None, view.zoom < 1.0);
        let preview = self.state.preview();
        render::document(
            canvas,
            &self.backdrop(),
            self.state.document(),
            preview.as_ref(),
        );
        if let Some(crop) = self.state.crop_preview().filter(|_| self.cropping()) {
            render::crop_overlay(canvas, image, crop, view.zoom);
        }
        let selected = self
            .state
            .selected()
            .and_then(|i| self.state.document().items().get(i));
        let framed = self.paint_text_frame(canvas, view.zoom);
        if let Some(item) = selected.filter(|_| !framed) {
            render::selection_frame(canvas, item, view.zoom);
        }
        self.paint_pick(canvas, view.zoom);
        canvas.pop_clip();
        canvas.reset_transform();
        self.paint_controls(canvas, &palette);
    }

    fn paint_controls(&self, canvas: &Canvas<'_>, palette: &Palette) {
        let s = self.scale();
        let layout = self.layout();
        let bar = toolbar::BarState {
            state: &self.state,
            hover: self.input.hover,
            scale: s,
            panel: self.chrome.section(),
        };
        toolbar::paint(canvas, &layout, &bar, palette);
        self.paint_labels(canvas, &layout, palette);
        self.paint_chrome(canvas, palette);
        self.paint_popover(canvas);
        let hovered = self.input.hover.and_then(|i| layout.buttons.get(i));
        if let Some(button) = hovered.filter(|_| self.chrome.section().is_none()) {
            toolbar::paint_tooltip(canvas, button, palette, s);
        }
        if let Some((text, _)) = &self.status {
            toolbar::paint_note(canvas, &layout, text, palette, s);
        }
    }

    /// The zoom, and in Studio the tool's name and what to do with it.
    fn paint_labels(&self, canvas: &Canvas<'_>, layout: &Layout, palette: &Palette) {
        let s = self.scale();
        toolbar::paint_zoom(canvas, layout, self.view().zoom, palette, s);
        if layout.look != Look::Studio {
            return;
        }
        let tool = self.state.tool();
        if let Some(title) = layout.title {
            let name = toolbar::tool_name(tool);
            toolbar::paint_text(canvas, title, name, palette.ink, (14.0 * s, true));
        }
        let status = layout.status;
        let at = cf_render::RectF::new(status.x + 14.0 * s, status.y, status.w, status.h);
        toolbar::paint_text(
            canvas,
            at,
            rail::hint(tool),
            palette.muted,
            (12.0 * s, false),
        );
    }
}
