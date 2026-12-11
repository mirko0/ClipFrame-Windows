//! Drawing one editor frame: the image with its annotations, then the toolbar and the
//! controls layered over it.

use cf_render::{Canvas, Color};

use super::{Editor, rect_of, render, toolbar};

impl Editor {
    pub(super) fn paint(&self, canvas: &Canvas<'_>) {
        canvas.clear(Color::rgba8(0x1B, 0x1B, 0x20, 0xFF));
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
        let look = toolbar::Look {
            state: &self.state,
            hover: self.input.hover,
            scale: self.scale(),
            status: self.status.as_ref().map(|(text, _)| text.as_str()),
            panel: self.chrome.section(),
        };
        let layout = self.layout();
        toolbar::paint(canvas, &layout, &look);
        self.paint_chrome(canvas);
        self.paint_popover(canvas);
        let hovered = self.input.hover.and_then(|i| layout.buttons.get(i));
        if let Some(button) = hovered.filter(|_| self.chrome.section().is_none()) {
            toolbar::paint_tooltip(canvas, button, self.scale());
        }
    }
}
