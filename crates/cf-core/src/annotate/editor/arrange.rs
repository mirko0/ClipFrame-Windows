//! Working with the selected shape: its handles, reshaping, duplicating, bringing it to the
//! front; plus Shift constraints and the colours used lately.

use super::{EditorState, Gesture, Tool};
use crate::annotate::document::Edit;
use crate::annotate::handles::handles as shape_handles;
use crate::annotate::shape::{Annotation, Rgba, Style, Vec2};

/// Recent colours remembered.
pub const MAX_RECENT_COLORS: usize = 6;
/// How far a duplicate is offset from its original, in image pixels.
const DUPLICATE_OFFSET: f32 = 16.0;

impl EditorState {
    /// Shift held or released: lines snap to 45° and boxes stay square while drawing or
    /// reshaping.
    pub const fn set_constrain(&mut self, held: bool) {
        self.constrain = held;
    }

    /// Handles of the selected shape as it looks right now (also mid-gesture).
    pub fn handles(&self) -> Vec<Vec2> {
        let Some(index) = self.selected else {
            return Vec::new();
        };
        let current = match &self.gesture {
            Some(Gesture::Reshaping { current, .. } | Gesture::Moving { current, .. }) => {
                Some(&current.shape)
            }
            _ => None,
        };
        current
            .or_else(|| self.doc.items().get(index).map(|item| &item.shape))
            .map(shape_handles)
            .unwrap_or_default()
    }

    /// Starts dragging handle `handle` of the selected shape. Returns `false` when nothing
    /// is selected or the shape has no such handle.
    pub fn begin_reshape(&mut self, handle: usize) -> bool {
        let Some(index) = self.selected else {
            return false;
        };
        let Some(item) = self.doc.items().get(index).cloned() else {
            return false;
        };
        if handle >= shape_handles(&item.shape).len() {
            return false;
        }
        self.gesture = Some(Gesture::Reshaping {
            index,
            handle,
            before: item.clone(),
            current: item,
        });
        true
    }

    /// Adds a copy of the selected shape, slightly offset, and selects it.
    pub fn duplicate_selected(&mut self) {
        let Some(mut item) = self.selected_item().cloned() else {
            return;
        };
        item.shape
            .translate(Vec2::new(DUPLICATE_OFFSET, DUPLICATE_OFFSET));
        let index = self.doc.items().len();
        self.doc.apply(Edit::Insert { index, item });
        self.selected = Some(index);
    }

    /// Moves the selected shape above all others (one undoable step).
    pub fn bring_to_front(&mut self) {
        let Some(index) = self.selected else { return };
        let last = self.doc.items().len().saturating_sub(1);
        let Some(item) = self
            .doc
            .items()
            .get(index)
            .cloned()
            .filter(|_| index < last)
        else {
            return;
        };
        self.doc.apply(Edit::Batch(vec![
            Edit::Remove {
                index,
                item: item.clone(),
            },
            Edit::Insert { index: last, item },
        ]));
        self.selected = Some(last);
    }

    /// A slider or similar control started (`true`) or stopped being dragged: changes to
    /// the selection in between become a single undo step.
    pub fn set_style_drag(&mut self, dragging: bool) {
        if dragging && !self.style_drag {
            // A fresh drag must not merge into an earlier, unrelated restyle.
            self.doc.seal();
        }
        self.style_drag = dragging;
    }

    /// Colours used lately, newest first.
    pub fn recent_colors(&self) -> &[Rgba] {
        &self.recent
    }

    /// Restores the recent colours (e.g. from settings).
    pub fn set_recent_colors(&mut self, colors: &[Rgba]) {
        self.recent = colors.iter().take(MAX_RECENT_COLORS).copied().collect();
    }

    pub(super) fn restyle_selection(&mut self, style: Style) {
        let Some(index) = self.selected else { return };
        let Some(before) = self.doc.items().get(index).cloned() else {
            return;
        };
        self.styles[Tool::for_shape(&before.shape).index()] = style;
        if before.style != style {
            let after = Annotation {
                style,
                ..before.clone()
            };
            let edit = Edit::Replace {
                index,
                before,
                after,
            };
            if self.style_drag {
                self.doc.apply_merged(edit);
            } else {
                self.doc.apply(edit);
            }
        }
    }

    pub(super) fn remember_color(&mut self, color: Rgba) {
        let opaque = color.with_alpha(0xFF);
        self.recent.retain(|c| !c.same_rgb(opaque));
        self.recent.insert(0, opaque);
        self.recent.truncate(MAX_RECENT_COLORS);
    }
}
