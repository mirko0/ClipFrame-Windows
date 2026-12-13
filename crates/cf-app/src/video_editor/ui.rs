//! The editor's controls around the preview: the toolbar (annotation tools, crop, undo,
//! export), the side panel (layers, frame, sound, zoom, export settings) and the transport
//! row (play, time, split, delete, speed, zooms). Laid out from the window size; each
//! frame lists its click targets.

use cf_core::annotate::Tool;
use cf_core::icon::Icon;
use cf_core::video::Project;
use cf_core::video::ruler::time_label;
use cf_core::video::settings::{Control, SECTIONS, Setting};
use cf_render::{Canvas, Color, RectF, Stroke};

use super::export::Format;
use super::session::TOOLS;
use crate::skin::Palette;

const TOOLBAR_H: f32 = 52.0;
const PANEL_W: f32 = 300.0;
const TRANSPORT_H: f32 = 48.0;
const TIMELINE_H: f32 = 156.0;
const BUTTON: f32 = 36.0;
const ROW_H: f32 = 30.0;
const SECTION_GAP: f32 = 14.0;
const PAD: f32 = 12.0;

/// Something on screen that can be clicked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    Tool(Tool),
    Crop,
    Undo,
    Redo,
    Export(Format),
    Play,
    Split,
    DeleteClip,
    Speed(i32),
    SuggestZooms,
    AddZoom,
    Setting(Setting, i32),
}

/// Where everything goes in a window of `size` at UI scale `s`.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub s: f32,
    pub toolbar: RectF,
    pub panel: RectF,
    pub preview: RectF,
    pub transport: RectF,
    pub timeline: RectF,
}

impl Layout {
    pub fn new(size: (f32, f32), s: f32) -> Self {
        let (w, h) = size;
        let top = TOOLBAR_H * s;
        let panel_w = PANEL_W * s;
        let bottom = (TRANSPORT_H + TIMELINE_H) * s;
        let main_w = (w - panel_w).max(1.0);
        Self {
            s,
            toolbar: RectF::new(0.0, 0.0, w, top),
            panel: RectF::new(main_w, top, panel_w, (h - top).max(1.0)),
            preview: RectF::new(0.0, top, main_w, (h - top - bottom).max(1.0)),
            transport: RectF::new(0.0, h - bottom, main_w, TRANSPORT_H * s),
            timeline: RectF::new(0.0, h - TIMELINE_H * s, main_w, TIMELINE_H * s),
        }
    }

    /// Every click target.
    pub fn targets(&self) -> Vec<(RectF, Hit)> {
        let mut out = self.toolbar_targets();
        out.extend(self.transport_targets());
        out.extend(self.panel_targets());
        out
    }

    fn toolbar_targets(&self) -> Vec<(RectF, Hit)> {
        let s = self.s;
        let y = self.toolbar.y + (self.toolbar.h - BUTTON * s) / 2.0;
        let square = |x: f32| RectF::new(x, y, BUTTON * s, BUTTON * s);
        let mut out = Vec::new();
        let mut x = PAD * s;
        for tool in TOOLS {
            out.push((square(x), Hit::Tool(tool)));
            x += (BUTTON + 2.0) * s;
        }
        x += 12.0 * s;
        for hit in [Hit::Crop, Hit::Undo, Hit::Redo] {
            out.push((square(x), hit));
            x += (BUTTON + 2.0) * s;
        }
        let wide = 120.0 * s;
        let right = self.toolbar.right() - PAD * s;
        out.push((
            RectF::new(right - wide, y, wide, BUTTON * s),
            Hit::Export(Format::Mp4),
        ));
        out.push((
            RectF::new(right - 2.0 * wide - 8.0 * s, y, wide, BUTTON * s),
            Hit::Export(Format::Gif),
        ));
        out
    }

    fn transport_targets(&self) -> Vec<(RectF, Hit)> {
        let s = self.s;
        let r = self.transport;
        let y = r.y + (r.h - BUTTON * s) / 2.0;
        let mut out = vec![(RectF::new(PAD * s, y, BUTTON * s, BUTTON * s), Hit::Play)];
        // After the time label.
        let mut x = PAD * s + BUTTON * s + 170.0 * s;
        let items: [(f32, Hit); 6] = [
            (64.0, Hit::Split),
            (64.0, Hit::DeleteClip),
            (28.0, Hit::Speed(-1)),
            (28.0, Hit::Speed(1)),
            (120.0, Hit::SuggestZooms),
            (96.0, Hit::AddZoom),
        ];
        for (w, hit) in items {
            if hit == Hit::Speed(1) {
                x += 44.0 * s; // the speed shows between the arrows
            }
            out.push((RectF::new(x, y, w * s, BUTTON * s), hit));
            x += (w + 6.0) * s;
        }
        out
    }

    fn panel_targets(&self) -> Vec<(RectF, Hit)> {
        let s = self.s;
        let mut out = Vec::new();
        for (setting, row) in self.panel_rows() {
            let arrow = 26.0 * s;
            out.push((
                RectF::new(row.right() - arrow, row.y, arrow, row.h),
                Hit::Setting(setting, 1),
            ));
            out.push((
                RectF::new(row.right() - 130.0 * s, row.y, arrow, row.h),
                Hit::Setting(setting, -1),
            ));
        }
        out
    }

    /// Each setting's row in the panel.
    pub fn panel_rows(&self) -> Vec<(Setting, RectF)> {
        let s = self.s;
        let x = self.panel.x + PAD * s;
        let w = self.panel.w - 2.0 * PAD * s;
        let mut y = self.panel.y + PAD * s;
        let mut out = Vec::new();
        for (_, settings) in SECTIONS {
            y += 22.0 * s; // heading
            for setting in settings {
                out.push((*setting, RectF::new(x, y, w, ROW_H * s)));
                y += ROW_H * s;
            }
            y += SECTION_GAP * s;
        }
        out
    }
}

/// What the controls show.
#[allow(clippy::struct_excessive_bools)] // independent states shown at once
pub struct Look<'a> {
    pub project: &'a Project,
    pub palette: &'a Palette,
    pub tool: Tool,
    pub cropping: bool,
    pub playing: bool,
    pub position: u64,
    pub duration: u64,
    /// Speed of the clip under the play position.
    pub speed: f32,
    pub zoom: Option<usize>,
    pub hover: Option<Hit>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Export progress (0–1) while exporting.
    pub exporting: Option<f32>,
    /// A short note in the toolbar ("Saved …").
    pub status: Option<&'a str>,
    /// GIF size estimate, e.g. "≈ 4.2 MB".
    pub gif_estimate: String,
}

/// Paints the toolbar, panel and transport row.
pub fn paint(canvas: &Canvas<'_>, layout: &Layout, look: &Look<'_>) {
    let p = look.palette;
    canvas.fill_rect(layout.toolbar, p.surface);
    canvas.fill_rect(layout.panel, p.surface);
    canvas.fill_rect(layout.transport, p.surface);
    let line = |r: RectF| canvas.fill_rect(r, p.line);
    line(RectF::new(
        0.0,
        layout.toolbar.bottom() - 1.0,
        layout.toolbar.w,
        1.0,
    ));
    line(RectF::new(
        layout.panel.x,
        layout.panel.y,
        1.0,
        layout.panel.h,
    ));
    for (rect, hit) in layout.targets() {
        button(canvas, rect, hit, look, layout.s);
    }
    time(canvas, layout, look);
    panel(canvas, layout, look);
    if let Some(note) = look.status {
        let block = canvas.text(note);
        if let Some(block) = block {
            let x = layout.toolbar.right() - 260.0 * layout.s - block.width - 16.0 * layout.s;
            let y = layout.toolbar.y + (layout.toolbar.h - block.height) / 2.0;
            canvas.draw_text(&block, x, y, p.muted);
        }
    }
}

fn button(canvas: &Canvas<'_>, rect: RectF, hit: Hit, look: &Look<'_>, s: f32) {
    let p = look.palette;
    let active = match hit {
        Hit::Tool(tool) => tool == look.tool && !look.cropping,
        Hit::Crop => look.cropping,
        _ => false,
    };
    let enabled = match hit {
        Hit::Undo => look.can_undo,
        Hit::Redo => look.can_redo,
        Hit::Export(_) => look.exporting.is_none(),
        Hit::Setting(Setting::ZoomScale, _) => look.zoom.is_some(),
        _ => true,
    };
    let ink = if !enabled {
        p.line
    } else if active {
        p.active_ink
    } else {
        p.ink
    };
    if active {
        canvas.fill_rounded(rect, p.radius * s, p.active);
    } else if enabled && look.hover == Some(hit) {
        canvas.fill_rounded(rect, p.radius * s, p.hover);
    }
    let icon_rect = rect.inflate(-9.0 * s);
    match hit {
        Hit::Tool(tool) => canvas.fill_icon(tool_icon(tool), false, icon_rect, ink),
        Hit::Crop => canvas.fill_icon(Icon::Crop, false, icon_rect, ink),
        Hit::Undo => canvas.fill_icon(Icon::Undo, false, icon_rect, ink),
        Hit::Redo => canvas.fill_icon(Icon::Redo, false, icon_rect, ink),
        Hit::Play => play_glyph(canvas, rect, look.playing, ink, s),
        Hit::Export(format) => export_button(canvas, rect, format, look, s),
        Hit::Setting(..) | Hit::Speed(_) => arrow(canvas, rect, hit, ink, s),
        Hit::Split => label(canvas, rect, "Split", ink),
        Hit::DeleteClip => label(canvas, rect, "Delete", ink),
        Hit::SuggestZooms => label(canvas, rect, "Suggest zooms", ink),
        Hit::AddZoom => label(canvas, rect, "Add zoom", ink),
    }
}

/// The toolbar icon of an annotation tool.
pub const fn tool_icon(tool: Tool) -> Icon {
    match tool {
        Tool::Arrow => Icon::Arrow,
        Tool::Rect => Icon::Rectangle,
        Tool::Ellipse => Icon::Circle,
        Tool::Line => Icon::Line,
        Tool::Text => Icon::Text,
        Tool::Step => Icon::Step,
        Tool::Pen => Icon::Pen,
        Tool::Highlighter => Icon::Highlight,
        Tool::Blur => Icon::Blur,
        Tool::Spotlight => Icon::Spotlight,
        _ => Icon::Cursor,
    }
}

fn export_button(canvas: &Canvas<'_>, rect: RectF, format: Format, look: &Look<'_>, s: f32) {
    let p = look.palette;
    let (fill, ink) = match format {
        Format::Mp4 => (p.accent, p.accent_ink),
        Format::Gif => (p.raised, p.ink),
    };
    canvas.fill_rounded(rect, p.radius * s, fill);
    let text = match (format, look.exporting) {
        (Format::Mp4, Some(f)) => format!("Exporting {:.0} %", f * 100.0),
        (Format::Mp4, None) => "Export MP4".into(),
        (Format::Gif, _) => format!("GIF {}", look.gif_estimate),
    };
    label(canvas, rect, &text, ink);
}

fn label(canvas: &Canvas<'_>, rect: RectF, text: &str, ink: Color) {
    if let Some(block) = canvas.text(text) {
        let x = rect.x + (rect.w - block.width) / 2.0;
        let y = rect.y + (rect.h - block.height) / 2.0;
        canvas.draw_text(&block, x, y, ink);
    }
}

fn play_glyph(canvas: &Canvas<'_>, rect: RectF, playing: bool, ink: Color, s: f32) {
    let c = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    if playing {
        for dx in [-5.0, 2.0] {
            canvas.fill_rounded(
                RectF::new(c.0 + dx * s, c.1 - 8.0 * s, 3.5 * s, 16.0 * s),
                s,
                ink,
            );
        }
    } else {
        let r = 8.0 * s;
        canvas.fill_polygon(
            &[
                (c.0 - r * 0.6, c.1 - r),
                (c.0 + r, c.1),
                (c.0 - r * 0.6, c.1 + r),
            ],
            ink,
        );
    }
}

fn arrow(canvas: &Canvas<'_>, rect: RectF, hit: Hit, ink: Color, s: f32) {
    let dir = match hit {
        Hit::Setting(_, d) | Hit::Speed(d) => d,
        _ => 1,
    };
    #[allow(clippy::cast_precision_loss)] // −1 or +1
    let d = dir as f32;
    let c = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let r = 4.5 * s;
    let stroke = Stroke {
        width: 1.6 * s,
        color: ink,
        dash: cf_render::LineDash::Solid,
    };
    canvas.stroke_polyline(
        &[
            (c.0 - r * d * 0.5, c.1 - r),
            (c.0 + r * d * 0.5, c.1),
            (c.0 - r * d * 0.5, c.1 + r),
        ],
        &stroke,
    );
}

/// "0:12.3 / 1:05.0" and the clip speed between its arrows.
fn time(canvas: &Canvas<'_>, layout: &Layout, look: &Look<'_>) {
    let s = layout.s;
    let r = layout.transport;
    let text = format!(
        "{} / {}",
        time_label(look.position),
        time_label(look.duration)
    );
    if let Some(block) = canvas.text(&text) {
        let y = r.y + (r.h - block.height) / 2.0;
        canvas.draw_text(&block, PAD * s + BUTTON * s + 12.0 * s, y, look.palette.ink);
    }
    let speed_arrow = layout
        .transport_targets()
        .into_iter()
        .find(|(_, h)| *h == Hit::Speed(-1));
    if let Some((rect, _)) = speed_arrow {
        let slot = RectF::new(rect.right(), rect.y, 50.0 * s, rect.h);
        label(
            canvas,
            slot,
            &format!("{}×", trim_speed(look.speed)),
            look.palette.ink,
        );
    }
}

fn trim_speed(speed: f32) -> String {
    let text = format!("{speed:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn panel(canvas: &Canvas<'_>, layout: &Layout, look: &Look<'_>) {
    let (s, p) = (layout.s, look.palette);
    let rows = layout.panel_rows();
    let mut index = 0;
    for (title, settings) in SECTIONS {
        if let Some((_, first)) = rows.get(index)
            && let Some(block) = canvas.text_sized(title, 12.0 * s, true)
        {
            canvas.draw_text(&block, first.x, first.y - 20.0 * s, p.muted);
        }
        for _ in settings {
            if let Some((setting, row)) = rows.get(index) {
                panel_row(canvas, *setting, *row, look, s);
            }
            index += 1;
        }
    }
}

fn panel_row(canvas: &Canvas<'_>, setting: Setting, row: RectF, look: &Look<'_>, s: f32) {
    let p = look.palette;
    if let Some(block) = canvas.text(setting.label()) {
        canvas.draw_text(&block, row.x, row.y + (row.h - block.height) / 2.0, p.ink);
    }
    let value = RectF::new(row.right() - 104.0 * s, row.y, 78.0 * s, row.h);
    match setting.control(look.project, look.zoom) {
        Control::Toggle(on) => {
            let text = if on { "On" } else { "Off" };
            label(canvas, value, text, if on { p.ink } else { p.muted });
        }
        Control::Stepper(text) => label(canvas, value, &text, p.ink),
        Control::Swatch(rgb) => {
            let swatch = RectF::new(
                value.x + value.w / 2.0 - 11.0 * s,
                row.y + 4.0 * s,
                22.0 * s,
                row.h - 8.0 * s,
            );
            canvas.fill_rounded(swatch, 4.0 * s, super::compose::rgb(rgb));
            canvas.stroke_rounded(
                swatch,
                4.0 * s,
                &Stroke {
                    width: 1.0,
                    color: p.line,
                    dash: cf_render::LineDash::Solid,
                },
            );
        }
    }
}

/// The target under `p`, if any.
pub fn hit(targets: &[(RectF, Hit)], p: (f32, f32)) -> Option<Hit> {
    targets
        .iter()
        .find(|(r, _)| p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom())
        .map(|(_, hit)| *hit)
}

/// Whether `p` is inside `r`.
pub fn contains(r: RectF, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom()
}
