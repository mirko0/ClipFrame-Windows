//! Everything layered over the editor's image besides the toolbar: the presets row, the
//! floating bar on the selected shape, the style panel, shape handles and the eyedropper.

use cf_core::annotate::presets::{self, Preset};
use cf_core::annotate::{Tool, Vec2};
use cf_render::RectF;
use winit::window::CursorIcon;

use super::Editor;
use super::command::Command;
use super::panel::{self, Item, Section};
use super::presetbar::{self, Chip};
use super::toolbar::{self, Button};

/// Side of a handle square, in window pixels at 100 %.
const HANDLE: f32 = 9.0;
/// Floating bar button size at 100 %.
const FLOAT_BUTTON: f32 = 30.0;

/// What a press on the layered controls did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Press {
    /// Handled; nothing more to do.
    Used,
    /// Run this command (a floating-bar button).
    Run(Command),
}

/// State of the layered controls.
#[derive(Default)]
pub struct Chrome {
    /// The open panel section, and whether the floating bar opened it.
    pub(super) panel: Option<(Section, bool)>,
    /// The slider being dragged and its track.
    slider: Option<(panel::Slider, RectF)>,
    /// The next click on the image picks its colour.
    pub picking: bool,
    /// Presets the user saved (all tools).
    pub saved: Vec<Preset>,
}

impl Chrome {
    pub fn new(saved: Vec<Preset>) -> Self {
        Self {
            saved,
            ..Self::default()
        }
    }

    pub const fn section(&self) -> Option<Section> {
        match self.panel {
            Some((section, _)) => Some(section),
            None => None,
        }
    }
}

impl Editor {
    /// Height of the toolbar rows plus the presets row (when shown).
    pub(super) fn chrome_height(&self) -> f32 {
        let s = self.scale();
        toolbar::height(&self.buttons(), s) + presetbar::HEIGHT * s
    }

    pub(super) fn presets_shown(&self) -> bool {
        let tool = self.state.options_tool();
        presetbar::shown(tool)
            && !(self.state.tool() == Tool::Select && self.state.selected().is_none())
    }

    pub(super) fn preset_chips(&self) -> (Vec<Preset>, Vec<(RectF, Chip)>) {
        let tool = self.state.options_tool();
        let list = presetbar::list(tool, &self.chrome.saved);
        let top = toolbar::height(&self.buttons(), self.scale());
        let chips = presetbar::layout(top, list.len(), self.window_size().0, self.scale());
        (list, chips)
    }

    /// The floating bar's buttons over the selected shape (Select tool, not dragging).
    pub(super) fn floating_bar(&self) -> Vec<Button> {
        let Some(item) = self
            .state
            .selected()
            .and_then(|i| self.state.document().items().get(i))
        else {
            return Vec::new();
        };
        if self.state.tool() != Tool::Select || self.input.drawing {
            return Vec::new();
        }
        let s = self.scale();
        let actions = floating_actions(Tool::for_shape(&item.shape));
        let (min, max) = item.bounds();
        let view = self.view();
        let left = min.x * view.zoom + view.offset.0;
        let top = min.y * view.zoom + view.offset.1;
        let bottom = max.y * view.zoom + view.offset.1;
        let size = FLOAT_BUTTON * s;
        #[allow(clippy::cast_precision_loss)] // five buttons
        let width = actions.len() as f32 * size;
        let above = top - size - 14.0 * s;
        let y = if above >= self.chrome_height() + 4.0 * s {
            above
        } else {
            bottom + 14.0 * s
        };
        let x = left.clamp(4.0 * s, (self.window_size().0 - width - 4.0 * s).max(0.0));
        actions
            .into_iter()
            .enumerate()
            .map(|(i, (command, label))| {
                #[allow(clippy::cast_precision_loss)]
                let at = x + i as f32 * size;
                Button {
                    rect: RectF::new(at, y, size, size),
                    command,
                    label,
                }
            })
            .collect()
    }

    pub(super) fn placed_panel(&self) -> Option<panel::Placed> {
        let (section, floating) = self.chrome.panel?;
        let command = if section == Section::Colour {
            Command::ColorMenu
        } else {
            Command::StyleMenu
        };
        let anchor = if floating {
            self.floating_bar()
        } else {
            self.buttons()
        }
        .into_iter()
        .find(|b| b.command == command)?
        .rect;
        let room = panel::Room {
            anchor,
            window: self.window_size(),
            scale: self.scale(),
        };
        Some(panel::place(
            self.state.options_tool(),
            section,
            self.state.recent_colors(),
            &room,
        ))
    }

    /// Opens or closes a panel section (from the toolbar or the floating bar).
    pub(super) fn toggle_panel(&mut self, section: Section, floating: bool) {
        self.chrome.panel = match self.chrome.panel {
            Some((open, _)) if open == section => None,
            _ => Some((section, floating)),
        };
    }

    /// Closes the panel and stops picking; returns whether anything was open.
    pub(super) fn close_chrome(&mut self) -> bool {
        let had = self.chrome.panel.is_some() || self.chrome.picking;
        self.chrome.panel = None;
        self.chrome.picking = false;
        had
    }

    /// A press on the layered controls; `None` when it wasn't on any of them.
    pub(super) fn chrome_press(&mut self, p: (f32, f32)) -> Option<Press> {
        if let Some(press) = self.panel_press(p) {
            return Some(press);
        }
        if let Some(button) = self.floating_bar().into_iter().find(|b| inside(b.rect, p)) {
            return Some(match button.command {
                Command::ColorMenu => {
                    self.toggle_panel(Section::Colour, true);
                    Press::Used
                }
                Command::StyleMenu => {
                    self.toggle_panel(Section::Style, true);
                    Press::Used
                }
                other => Press::Run(other),
            });
        }
        if self.preset_press(p) {
            return Some(Press::Used);
        }
        if p.1 < self.chrome_height() {
            return None;
        }
        if self.chrome.picking {
            self.pick_color(self.to_image(p));
            return Some(Press::Used);
        }
        self.handle_press(p).then_some(Press::Used)
    }

    /// A press on the presets row. Returns whether it hit a chip.
    fn preset_press(&mut self, p: (f32, f32)) -> bool {
        if !self.presets_shown() {
            return false;
        }
        let (list, chips) = self.preset_chips();
        match presetbar::hit(&chips, p) {
            Some(Chip::Preset(i)) => {
                if let Some(preset) = list.get(i) {
                    self.state.set_style(preset.style);
                }
                true
            }
            Some(Chip::Save) => {
                self.save_preset();
                true
            }
            None => false,
        }
    }

    fn panel_press(&mut self, p: (f32, f32)) -> Option<Press> {
        let placed = self.placed_panel()?;
        if let Some((rect, item)) = panel::hit(&placed, p) {
            let style = self.state.style();
            match item {
                Item::Slider(kind) => {
                    self.state.set_style_drag(true);
                    self.chrome.slider = Some((kind, rect));
                    self.state.set_style(panel::slide(kind, style, rect, p.0));
                }
                Item::Custom => self.custom_color(),
                Item::Eyedropper => {
                    self.chrome.panel = None;
                    self.chrome.picking = true;
                }
                _ => self.state.set_style(panel::apply(item, style)),
            }
            return Some(Press::Used);
        }
        if panel::contains(&placed, p) {
            return Some(Press::Used);
        }
        // A click elsewhere closes the panel; its own button just closes it.
        let (section, floating) = self.chrome.panel.take()?;
        let command = if section == Section::Colour {
            Command::ColorMenu
        } else {
            Command::StyleMenu
        };
        let buttons = if floating {
            self.floating_bar()
        } else {
            self.buttons()
        };
        let on_own_button = buttons
            .iter()
            .any(|b| b.command == command && inside(b.rect, p));
        on_own_button.then_some(Press::Used)
    }

    /// Pointer moved with the button held: drags a slider. Returns whether it did.
    pub(super) fn chrome_drag(&mut self, p: (f32, f32)) -> bool {
        let Some((kind, track)) = self.chrome.slider else {
            return false;
        };
        let style = panel::slide(kind, self.state.style(), track, p.0);
        self.state.set_style(style);
        true
    }

    pub(super) const fn chrome_has_slider(&self) -> bool {
        self.chrome.slider.is_some()
    }

    /// Button released: ends a slider drag.
    pub(super) fn chrome_release(&mut self) {
        if self.chrome.slider.take().is_some() {
            self.state.set_style_drag(false);
        }
    }

    /// Right-click: removes a saved preset. Returns whether it did.
    pub(super) fn chrome_right_press(&mut self, p: (f32, f32)) -> bool {
        if !self.presets_shown() {
            return false;
        }
        let (list, chips) = self.preset_chips();
        let Some(Chip::Preset(i)) = presetbar::hit(&chips, p) else {
            return false;
        };
        let Some(preset) = list
            .get(i)
            .filter(|_| i >= presets::builtin(self.state.options_tool()).len())
        else {
            return false;
        };
        let preset = preset.clone();
        self.chrome.saved.retain(|p| *p != preset);
        crate::settings::remember_presets(&self.chrome.saved);
        self.say(format!("Removed preset “{}”", preset.name));
        true
    }

    fn save_preset(&mut self) {
        let tool = self.state.options_tool();
        let name = presets::next_name(&self.chrome.saved, tool);
        let style = self.state.style();
        presets::save(
            &mut self.chrome.saved,
            Preset {
                tool,
                name: name.clone(),
                style,
            },
        );
        crate::settings::remember_presets(&self.chrome.saved);
        self.say(format!("Saved preset “{name}” · right-click it to remove"));
    }

    fn custom_color(&mut self) {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let owner = match self.window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
            _ => 0,
        };
        let style = self.state.style();
        let start = (style.color.r, style.color.g, style.color.b);
        if let Some((r, g, b)) = cf_platform::color_dialog::choose(owner, start) {
            let color = cf_core::annotate::Rgba::new(r, g, b, style.color.a);
            self.state
                .set_style(cf_core::annotate::Style { color, ..style });
        }
    }

    fn pick_color(&mut self, at: Vec2) {
        self.chrome.picking = false;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // inside the image
        let pixel = (at.x >= 0.0 && at.y >= 0.0)
            .then(|| self.smart.pixel(at.x as u32, at.y as u32))
            .flatten();
        if let Some([b, g, r, _]) = pixel {
            let style = self.state.style();
            let color = cf_core::annotate::Rgba::new(r, g, b, style.color.a);
            self.state
                .set_style(cf_core::annotate::Style { color, ..style });
            self.say(format!("Picked #{r:02X}{g:02X}{b:02X}"));
        }
    }

    /// Handle squares of the selected shape, in window pixels.
    pub(super) fn handle_rects(&self) -> Vec<RectF> {
        if self.state.tool() != Tool::Select {
            return Vec::new();
        }
        let view = self.view();
        let side = HANDLE * self.scale();
        self.state
            .handles()
            .into_iter()
            .map(|h| {
                let (x, y) = (
                    h.x * view.zoom + view.offset.0,
                    h.y * view.zoom + view.offset.1,
                );
                RectF::new(x - side / 2.0, y - side / 2.0, side, side)
            })
            .collect()
    }

    fn handle_press(&mut self, p: (f32, f32)) -> bool {
        let grab = 4.0 * self.scale();
        let Some(index) = self
            .handle_rects()
            .iter()
            .position(|r| inside(r.inflate(grab), p))
        else {
            return false;
        };
        if self.state.begin_reshape(index) {
            self.input.drawing = true;
            return true;
        }
        false
    }

    /// The pointer for the layered controls, if they decide it.
    pub(super) fn chrome_cursor(&self, p: (f32, f32)) -> Option<CursorIcon> {
        if self.chrome.picking && p.1 >= self.chrome_height() {
            return Some(CursorIcon::Crosshair);
        }
        if self
            .placed_panel()
            .is_some_and(|placed| panel::contains(&placed, p))
            || self.floating_bar().iter().any(|b| inside(b.rect, p))
        {
            return Some(CursorIcon::Default);
        }
        let grab = 4.0 * self.scale();
        let corner = self
            .handle_rects()
            .iter()
            .position(|r| inside(r.inflate(grab), p))?;
        Some(handle_cursor(self.state.handles().len(), corner))
    }

    /// Whether `p` is on a control layered over the image (no drawing there).
    pub(super) fn over_chrome(&self, p: (f32, f32)) -> bool {
        p.1 < self.chrome_height()
            || self
                .placed_panel()
                .is_some_and(|placed| panel::contains(&placed, p))
            || self.floating_bar().iter().any(|b| inside(b.rect, p))
    }
}

/// The floating bar's actions for a shape drawn by `tool`.
fn floating_actions(tool: Tool) -> Vec<(Command, &'static str)> {
    let mut actions = Vec::new();
    if toolbar::uses(tool, Command::ColorMenu) {
        actions.push((Command::ColorMenu, "Colour"));
    }
    if panel::has_style(tool) {
        actions.push((Command::StyleMenu, "Style"));
    }
    actions.extend([
        (Command::Duplicate, "Duplicate (Ctrl+D)"),
        (Command::BringToFront, "Bring to front"),
        (Command::Delete, "Delete (Del)"),
    ]);
    actions
}

/// The resize pointer for handle `index` of a shape with `count` handles.
const fn handle_cursor(count: usize, index: usize) -> CursorIcon {
    if count == 2 {
        return CursorIcon::Move;
    }
    match index {
        0 | 4 => CursorIcon::NwseResize,
        2 | 6 => CursorIcon::NeswResize,
        1 | 5 => CursorIcon::NsResize,
        _ => CursorIcon::EwResize,
    }
}

pub(super) fn inside(r: RectF, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
}
