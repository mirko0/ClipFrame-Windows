//! The UI icons: Fluent UI System Icons path data, in a 20 × 20 box. Renderers parse the data
//! with [`crate::vector::parse`] and fill it.

mod data;

/// Every icon ClipFrame draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    /// Select / move.
    Cursor,
    /// Pen.
    Pen,
    /// Highlighter.
    Highlight,
    /// Line.
    Line,
    /// Arrow.
    Arrow,
    /// Rectangle.
    Rectangle,
    /// Ellipse.
    Circle,
    /// Text.
    Text,
    /// Step number.
    Step,
    /// Pixelate / redact.
    Pixelate,
    /// Blur.
    Blur,
    /// Spotlight.
    Spotlight,
    /// Magnify.
    Magnify,
    /// Crop.
    Crop,
    /// Undo.
    Undo,
    /// Redo.
    Redo,
    /// Copy image.
    Copy,
    /// Save.
    Save,
    /// Pin on screen.
    Pin,
    /// Drag into another app.
    Drag,
    /// Hide sensitive data.
    Hide,
    /// Copy text (OCR).
    CopyText,
    /// Delete.
    Delete,
    /// Duplicate.
    Duplicate,
    /// Bring to front.
    ToFront,
    /// Line style options.
    Style,
    /// Capture: free select.
    Lasso,
    /// Capture: rectangle.
    Screenshot,
    /// Capture: window.
    Window,
    /// Capture: UI element.
    Element,
    /// Capture: web page.
    Page,
    /// Capture: one monitor.
    Monitor,
    /// Capture: all screens.
    AllScreens,
    /// The capture magnifier.
    Loupe,
    /// Success tick.
    Done,
    /// A plus sign.
    Add,
    /// A recording dot.
    Record,
    /// Computer sound on.
    Sound,
    /// Computer sound off.
    SoundOff,
    /// Microphone on.
    Mic,
    /// Microphone off.
    MicOff,
    /// A camera (screenshots).
    Camera,
    /// 30 frames per second.
    Fps30,
    /// 60 frames per second.
    Fps60,
}

/// The size of the box icon data is drawn in.
pub const SIZE: f32 = 20.0;

impl Icon {
    /// Every icon, for tests and caches.
    pub const ALL: [Self; 44] = [
        Self::Cursor,
        Self::Pen,
        Self::Highlight,
        Self::Line,
        Self::Arrow,
        Self::Rectangle,
        Self::Circle,
        Self::Text,
        Self::Step,
        Self::Pixelate,
        Self::Blur,
        Self::Spotlight,
        Self::Magnify,
        Self::Crop,
        Self::Undo,
        Self::Redo,
        Self::Copy,
        Self::Save,
        Self::Pin,
        Self::Drag,
        Self::Hide,
        Self::CopyText,
        Self::Delete,
        Self::Duplicate,
        Self::ToFront,
        Self::Style,
        Self::Lasso,
        Self::Screenshot,
        Self::Window,
        Self::Element,
        Self::Page,
        Self::Monitor,
        Self::AllScreens,
        Self::Loupe,
        Self::Done,
        Self::Add,
        Self::Record,
        Self::Sound,
        Self::SoundOff,
        Self::Mic,
        Self::MicOff,
        Self::Camera,
        Self::Fps30,
        Self::Fps60,
    ];

    /// SVG path data: the regular (outline) style, or the filled one for active states.
    pub const fn path(self, filled: bool) -> &'static str {
        let (regular, solid) = data::paths(self);
        if filled { solid } else { regular }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::vector::{bounds, parse};

    #[test]
    fn every_icon_parses_and_stays_in_its_box() {
        for icon in Icon::ALL {
            for filled in [false, true] {
                let segs = parse(icon.path(filled))
                    .unwrap_or_else(|e| panic!("{icon:?} filled={filled}: {e}"));
                let ((x0, y0), (x1, y1)) = bounds(&segs).unwrap();
                let slack = 0.5; // control points may bulge slightly past the outline
                assert!(
                    x0 >= -slack && y0 >= -slack && x1 <= SIZE + slack && y1 <= SIZE + slack,
                    "{icon:?} filled={filled} spans ({x0},{y0})–({x1},{y1})"
                );
            }
        }
    }

    #[test]
    fn regular_and_filled_differ() {
        for icon in Icon::ALL {
            assert_ne!(icon.path(false), icon.path(true), "{icon:?}");
        }
    }
}
