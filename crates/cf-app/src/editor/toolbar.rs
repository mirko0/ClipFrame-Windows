//! The editor's controls around the image: what they are, hit-testing and painting
//! (window pixels). Where they go depends on the look: [`super::dock`] lays out Floating
//! Islands and [`super::rail`] Studio Dock; both use the buttons and painting here.

use cf_core::annotate::{Dash, EditorState, Style, Tool};
use cf_core::config::Look;
use cf_core::icon::Icon;
use cf_render::{Canvas, Color, RectF, Stroke};

use super::command::Command;
use super::render;
use crate::skin::Palette;

/// A tool: the tool, its short name and its tooltip.
type ToolItem = (Tool, &'static str, &'static str);

/// Tools in groups: freehand, shapes, text, image effects.
pub const TOOLS: [&[ToolItem]; 4] = [
    &[
        (Tool::Select, "Select", "Select · move (V)"),
        (Tool::Pen, "Pen", "Pen (P)"),
        (Tool::Highlighter, "Marker", "Highlighter (H)"),
    ],
    &[
        (Tool::Line, "Line", "Line (L)"),
        (Tool::Arrow, "Arrow", "Arrow (A)"),
        (Tool::Rect, "Rectangle", "Rectangle (R)"),
        (Tool::Ellipse, "Ellipse", "Ellipse (E)"),
    ],
    &[
        (Tool::Text, "Text", "Text (T) · drag the corner to resize"),
        (Tool::Step, "Step", "Step number (N)"),
    ],
    &[
        (Tool::Redact, "Pixelate", "Pixelate · solid when filled (X)"),
        (Tool::Blur, "Blur", "Blur, not for secrets (B)"),
        (Tool::Spotlight, "Spotlight", "Spotlight (S)"),
        (Tool::Magnify, "Magnify", "Magnify (M)"),
        (Tool::Crop, "Crop", "Crop · Delete resets (C)"),
    ],
];

/// A command button: the command, its short name and its tooltip.
pub type Item = (Command, &'static str, &'static str);

/// The current tool's options, when it uses them.
pub const OPTIONS: [Item; 2] = [
    (Command::ColorMenu, "Colour", "Colour and opacity (1–8)"),
    (
        Command::StyleMenu,
        "Style",
        "Style: thickness, line, ends, shadow",
    ),
];
/// Undo and redo.
pub const HISTORY: [Item; 2] = [
    (Command::Undo, "Undo", "Undo (Ctrl+Z)"),
    (Command::Redo, "Redo", "Redo (Ctrl+Y)"),
];
/// Actions on the whole image besides saving.
pub const EXTRAS: [Item; 3] = [
    (
        Command::HideSensitive,
        "Hide",
        "Hide emails, IPs, numbers, keys (Ctrl+Shift+R)",
    ),
    (Command::Drag, "Drag", "Drag into another app"),
    (Command::Pin, "Pin", "Pin on screen (Ctrl+P)"),
];
/// Saving, then the main action.
pub const SAVE: Item = (Command::Save, "Save", "Save as new file (Ctrl+S)");
pub const COPY: Item = (Command::Copy, "Copy", "Copy image (Ctrl+C)");

/// How a button is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// An icon alone.
    Icon,
    /// An icon over its short name (the Islands tool dock).
    Tile,
    /// An icon and its name.
    Labelled,
    /// The main action: icon and name on the accent colour.
    Primary,
}

/// One clickable item.
#[derive(Debug, Clone, Copy)]
pub struct Button {
    pub rect: RectF,
    pub command: Command,
    /// Tooltip.
    pub label: &'static str,
    /// Short name, shown on tiles and labelled buttons.
    pub name: &'static str,
    pub kind: Kind,
}

impl Button {
    pub const fn new(rect: RectF, (command, name, label): Item, kind: Kind) -> Self {
        Self {
            rect,
            command,
            label,
            name,
            kind,
        }
    }
}

/// Where everything goes for one window size.
pub struct Layout {
    pub look: Look,
    pub buttons: Vec<Button>,
    /// Thin divider lines.
    pub dividers: Vec<RectF>,
    /// Bars or islands behind the buttons; the pointer never draws on them.
    pub surfaces: Vec<RectF>,
    /// Where the image is fitted.
    pub image: RectF,
    /// Where preset chips go, when the tool has presets.
    pub presets: Option<RectF>,
    /// Studio: the presets strip (for its label or a hint).
    pub shelf: Option<RectF>,
    /// Studio: the status bar. Islands: a zero-width box whose middle is where notes appear.
    pub status: RectF,
    /// Where the zoom is shown.
    pub zoom: RectF,
    /// Studio: where the tool's name is shown.
    pub title: Option<RectF>,
}

impl Layout {
    pub const fn new(look: Look) -> Self {
        Self {
            look,
            buttons: Vec::new(),
            dividers: Vec::new(),
            surfaces: Vec::new(),
            image: RectF::new(0.0, 0.0, 0.0, 0.0),
            presets: None,
            shelf: None,
            status: RectF::new(0.0, 0.0, 0.0, 0.0),
            zoom: RectF::new(0.0, 0.0, 0.0, 0.0),
            title: None,
        }
    }

    /// Whether `p` is on a bar or island.
    pub fn covers(&self, p: (f32, f32)) -> bool {
        self.surfaces.iter().any(|r| inside(*r, p))
    }
}

/// Lays the controls out for a window of `window` pixels at UI `scale`.
pub fn layout(look: Look, scale: f32, window: (f32, f32), tool: Tool) -> Layout {
    match look {
        Look::Islands => super::dock::layout(scale, window, tool),
        Look::Studio => super::rail::layout(scale, window, tool),
    }
}

/// Room the controls take around the image (left, top, right, bottom) at `scale`.
pub fn insets(look: Look, scale: f32) -> (f32, f32, f32, f32) {
    let window = (4000.0 * scale, 3000.0 * scale);
    let image = layout(look, scale, window, Tool::Rect).image;
    (
        image.x,
        image.y,
        window.0 - image.right(),
        window.1 - image.bottom(),
    )
}

/// The narrowest and shortest window that still shows every control at `scale`.
pub fn smallest(look: Look, scale: f32) -> (f32, f32) {
    match look {
        Look::Islands => super::dock::smallest(scale),
        Look::Studio => super::rail::smallest(scale),
    }
}

/// Width at which nothing is shrunk or wrapped.
pub fn full_width(look: Look, scale: f32) -> f32 {
    match look {
        Look::Islands => super::dock::full_width(scale),
        Look::Studio => super::rail::full_width(scale),
    }
}

/// Whether `tool` uses `option` (a command from [`OPTIONS`]).
pub fn uses(tool: Tool, option: Command) -> bool {
    use Tool::{
        Arrow, Blur, Crop, Ellipse, Highlighter, Line, Magnify, Pen, Rect, Redact, Select,
        Spotlight, Step, Text,
    };
    match option {
        Command::ColorMenu => !matches!(tool, Select | Redact | Blur | Spotlight | Crop),
        Command::StyleMenu => super::panel::has_style(tool),
        Command::CycleWidth => matches!(
            tool,
            Pen | Highlighter | Line | Arrow | Rect | Ellipse | Step | Redact | Blur | Magnify
        ),
        Command::CycleDash => matches!(tool, Pen | Line | Arrow | Rect | Ellipse | Magnify),
        Command::ToggleFill => matches!(tool, Rect | Ellipse | Redact),
        Command::CycleOpacity => matches!(
            tool,
            Pen | Highlighter | Line | Arrow | Rect | Ellipse | Text | Step
        ),
        _ => false,
    }
}

/// The options `tool` uses, in order.
pub fn options(tool: Tool) -> impl Iterator<Item = Item> {
    OPTIONS.into_iter().filter(move |o| uses(tool, o.0))
}

/// The tool items as button items.
pub fn tool_item(&(tool, name, label): &ToolItem) -> Item {
    (Command::Tool(tool), name, label)
}

/// The short name of `tool`.
pub fn tool_name(tool: Tool) -> &'static str {
    TOOLS
        .iter()
        .flat_map(|group| group.iter())
        .find(|(t, ..)| *t == tool)
        .map_or("", |(_, name, _)| name)
}

/// The button under `(x, y)`.
pub fn hit(buttons: &[Button], p: (f32, f32)) -> Option<usize> {
    buttons.iter().position(|b| inside(b.rect, p))
}

pub fn inside(r: RectF, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
}

/// What the controls show as active, besides hover.
pub struct BarState<'a> {
    pub state: &'a EditorState,
    pub hover: Option<usize>,
    pub scale: f32,
    /// The style panel's open section, if any.
    pub panel: Option<super::panel::Section>,
}

/// Draws the bars or islands, dividers and buttons.
pub fn paint(canvas: &Canvas<'_>, layout: &Layout, bar: &BarState<'_>, palette: &Palette) {
    let s = bar.scale;
    for surface in &layout.surfaces {
        paint_surface(canvas, *surface, palette, s);
    }
    for divider in &layout.dividers {
        canvas.fill_rect(*divider, palette.line);
    }
    for (index, button) in layout.buttons.iter().enumerate() {
        let look = ButtonLook {
            active: is_active(button.command, bar),
            hovered: bar.hover == Some(index),
            style: bar.state.style(),
            scale: s,
        };
        paint_button(canvas, button, &look, palette);
    }
}

/// A bar (square, with a border) or an island (rounded, with a soft shadow).
pub fn paint_surface(canvas: &Canvas<'_>, rect: RectF, palette: &Palette, s: f32) {
    if palette.radius <= 0.0 {
        canvas.fill_rect(rect, palette.surface);
        canvas.stroke_rect(rect.inflate(-0.5 * s), &line(palette.line, s));
        return;
    }
    let r = palette.radius * s;
    for spread in [6.0, 3.0] {
        let shadow = RectF::new(rect.x, rect.y + 2.0 * s, rect.w, rect.h).inflate(spread * s);
        canvas.fill_rounded(shadow, r + spread * s, palette.shadow);
    }
    canvas.fill_rounded(rect, r, palette.surface);
    canvas.stroke_rounded(rect, r, &line(palette.line, s));
}

fn line(color: Color, s: f32) -> Stroke {
    Stroke {
        width: s.max(1.0),
        color,
        dash: cf_render::LineDash::Solid,
    }
}

/// How one button looks right now.
pub struct ButtonLook {
    pub active: bool,
    pub hovered: bool,
    pub style: Style,
    pub scale: f32,
}

/// Draws one button: its background for its state, then its icon and name.
pub fn paint_button(canvas: &Canvas<'_>, button: &Button, look: &ButtonLook, palette: &Palette) {
    let s = look.scale;
    let tool = matches!(button.command, Command::Tool(_));
    let (fill, ink) = match (button.kind, look.active, look.hovered) {
        (Kind::Primary, ..) => (Some(palette.accent), palette.accent_ink),
        (_, true, _) if tool => (Some(palette.active), palette.active_ink),
        (_, true, _) => (Some(palette.soft), palette.soft_ink),
        (_, false, true) => (Some(palette.hover), palette.ink),
        _ => (None, palette.ink),
    };
    let radius = if palette.radius > 0.0 { 11.0 } else { 6.0 } * s;
    if let Some(fill) = fill {
        canvas.fill_rounded(button.rect, radius, fill);
    }
    if button.kind == Kind::Labelled && palette.radius <= 0.0 {
        canvas.stroke_rounded(
            button.rect.inflate(-0.5 * s),
            radius,
            &line(palette.line, s),
        );
    }
    if look.hovered && button.kind == Kind::Primary {
        canvas.fill_rounded(
            button.rect,
            radius,
            Color {
                a: 0.12,
                ..palette.surface
            },
        );
    }
    match button.kind {
        Kind::Icon => paint_glyph(canvas, button, look, ink, centre(button.rect)),
        Kind::Tile => paint_tile(canvas, button, look, ink),
        Kind::Labelled | Kind::Primary => paint_labelled(canvas, button, look, ink),
    }
}

fn centre(r: RectF) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn paint_tile(canvas: &Canvas<'_>, button: &Button, look: &ButtonLook, ink: Color) {
    let s = look.scale;
    let r = button.rect;
    paint_glyph(canvas, button, look, ink, (r.x + r.w / 2.0, r.y + 19.0 * s));
    if let Some(block) = canvas.text_sized(button.name, 11.0 * s, false) {
        let x = r.x + (r.w - block.width) / 2.0;
        canvas.draw_text(&block, x, r.bottom() - block.height - 6.0 * s, ink);
    }
}

fn paint_labelled(canvas: &Canvas<'_>, button: &Button, look: &ButtonLook, ink: Color) {
    let s = look.scale;
    let r = button.rect;
    let Some(block) = canvas.text_sized(button.name, 13.0 * s, button.kind == Kind::Primary) else {
        return;
    };
    let icon = 18.0 * s;
    let gap = 6.0 * s;
    let x = r.x + (r.w - icon - gap - block.width) / 2.0;
    let cy = r.y + r.h / 2.0;
    paint_glyph(canvas, button, look, ink, (x + icon / 2.0, cy));
    canvas.draw_text(&block, x + icon + gap, cy - block.height / 2.0, ink);
}

/// The button's icon centred on `at`: a Fluent icon, or the colour dot for the colour menu.
fn paint_glyph(
    canvas: &Canvas<'_>,
    button: &Button,
    look: &ButtonLook,
    ink: Color,
    at: (f32, f32),
) {
    let s = look.scale;
    if button.command == Command::ColorMenu {
        let d = 18.0 * s;
        let dot = RectF::new(at.0 - d / 2.0, at.1 - d / 2.0, d, d);
        canvas.fill_ellipse(dot, render::color(look.style.color.with_alpha(255)));
        let ring = Stroke {
            width: 1.5 * s,
            ..line(Color { a: 0.35, ..ink }, s)
        };
        canvas.stroke_ellipse(dot.inflate(1.5 * s), &ring);
        return;
    }
    let Some(icon) = icon_of(button.command) else {
        return;
    };
    let size = 20.0 * s;
    let rect = RectF::new(at.0 - size / 2.0, at.1 - size / 2.0, size, size);
    canvas.fill_icon(icon, look.active, rect, ink);
}

/// The Fluent icon of `command`, if it has one.
pub const fn icon_of(command: Command) -> Option<Icon> {
    Some(match command {
        Command::Tool(tool) => tool_icon(tool),
        Command::StyleMenu => Icon::Style,
        Command::Undo => Icon::Undo,
        Command::Redo => Icon::Redo,
        Command::Copy => Icon::Copy,
        Command::Save => Icon::Save,
        Command::Pin => Icon::Pin,
        Command::Drag => Icon::Drag,
        Command::HideSensitive => Icon::Hide,
        Command::CopyText => Icon::CopyText,
        Command::Delete => Icon::Delete,
        Command::Duplicate => Icon::Duplicate,
        Command::BringToFront => Icon::ToFront,
        _ => return None,
    })
}

const fn tool_icon(tool: Tool) -> Icon {
    match tool {
        Tool::Select => Icon::Cursor,
        Tool::Pen => Icon::Pen,
        Tool::Highlighter => Icon::Highlight,
        Tool::Line => Icon::Line,
        Tool::Arrow => Icon::Arrow,
        Tool::Rect => Icon::Rectangle,
        Tool::Ellipse => Icon::Circle,
        Tool::Text => Icon::Text,
        Tool::Step => Icon::Step,
        Tool::Redact => Icon::Pixelate,
        Tool::Blur => Icon::Blur,
        Tool::Spotlight => Icon::Spotlight,
        Tool::Magnify => Icon::Magnify,
        Tool::Crop => Icon::Crop,
    }
}

fn is_active(command: Command, bar: &BarState<'_>) -> bool {
    let style = bar.state.style();
    match command {
        Command::Tool(tool) => bar.state.tool() == tool,
        Command::ColorMenu => bar.panel == Some(super::panel::Section::Colour),
        Command::StyleMenu => bar.panel == Some(super::panel::Section::Style),
        Command::ToggleFill => style.filled,
        Command::CycleDash => style.dash != Dash::Solid,
        _ => false,
    }
}

/// The hovered button's tooltip: to the right of a rail button, above a button in the lower
/// part of the window, otherwise below.
pub fn paint_tooltip(canvas: &Canvas<'_>, button: &Button, palette: &Palette, s: f32) {
    let Some(block) = canvas.text(button.label) else {
        return;
    };
    let (pad_x, pad_y) = (8.0 * s, 5.0 * s);
    let size = (block.width + 2.0 * pad_x, block.height + 2.0 * pad_y);
    let (window_w, window_h) = canvas.size();
    let r = button.rect;
    let beside = palette.radius <= 0.0 && matches!(button.command, Command::Tool(_));
    let (x, y) = if beside {
        (r.right() + 8.0 * s, r.y + (r.h - size.1) / 2.0)
    } else {
        let x = r.x + (r.w - size.0) / 2.0;
        let below = r.bottom() + 8.0 * s;
        let y = if r.y > window_h * 0.5 {
            r.y - size.1 - 8.0 * s
        } else {
            below
        };
        (x, y)
    };
    let x = x.clamp(4.0 * s, (window_w - size.0 - 4.0 * s).max(0.0));
    canvas.fill_rounded(RectF::new(x, y, size.0, size.1), 6.0 * s, palette.tip);
    canvas.draw_text(&block, x + pad_x, y + pad_y, palette.tip_ink);
}

/// A short "done" note: a dark pill with a tick (Islands, top centre), or a tick and text in
/// the status bar (Studio).
pub fn paint_note(canvas: &Canvas<'_>, layout: &Layout, text: &str, palette: &Palette, s: f32) {
    let Some(block) = canvas.text_sized(text, 13.0 * s, true) else {
        return;
    };
    let icon = 16.0 * s;
    let gap = 6.0 * s;
    let area = layout.status;
    let (x, cy, ink) = if layout.look == Look::Islands {
        let width = icon + gap + block.width + 28.0 * s;
        let height = 34.0 * s;
        let pill = RectF::new(area.x - width / 2.0, area.y + 8.0 * s, width, height);
        canvas.fill_rounded(pill, height / 2.0, palette.tip);
        (pill.x + 14.0 * s, pill.y + height / 2.0, palette.tip_ink)
    } else {
        let x = layout.zoom.x - icon - gap - block.width - 16.0 * s;
        (x, area.y + area.h / 2.0, palette.ok)
    };
    let tick = RectF::new(x, cy - icon / 2.0, icon, icon);
    canvas.fill_icon(Icon::Done, true, tick, palette.ok);
    canvas.draw_text(&block, x + icon + gap, cy - block.height / 2.0, ink);
}

/// The zoom, as a percentage centred in its box.
pub fn paint_zoom(canvas: &Canvas<'_>, layout: &Layout, zoom: f32, palette: &Palette, s: f32) {
    #[allow(clippy::cast_possible_truncation)] // a percentage
    let text = format!("{}%", (zoom * 100.0).round() as i32);
    if let Some(block) = canvas.text_sized(&text, 12.0 * s, false) {
        let r = layout.zoom;
        let x = r.x + (r.w - block.width) / 2.0;
        canvas.draw_text(&block, x, r.y + (r.h - block.height) / 2.0, palette.muted);
    }
}

/// Text left-aligned and centred vertically in `rect`.
pub fn paint_text(
    canvas: &Canvas<'_>,
    rect: RectF,
    text: &str,
    color: Color,
    px_bold: (f32, bool),
) {
    if let Some(block) = canvas.text_sized(text, px_bold.0, px_bold.1) {
        canvas.draw_text(
            &block,
            rect.x,
            rect.y + (rect.h - block.height) / 2.0,
            color,
        );
    }
}
