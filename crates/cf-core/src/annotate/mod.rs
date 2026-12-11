//! The editor's document: annotations drawn over a captured image, with undo/redo.
//!
//! Coordinates are image pixels as `f32` (sub-pixel pen strokes). Rendering lives in the
//! app; this module only holds data and decides how input changes it.

mod area;
mod document;
mod editor;
mod handles;
mod hit;
pub mod presets;
mod shape;
mod style;

pub use area::Area;
pub use document::{Document, Edit};
pub use editor::{EditorState, MAX_RECENT_COLORS, Preview, Tool};
pub use handles::{handles, snap_line, square};
pub use shape::{Annotation, MAGNIFY_ZOOM, Shape, Vec2, inset_size};
pub use style::{ArrowHead, Dash, MAX_RADIUS, Rgba, Style, TextLook, WIDTH_RANGE};
