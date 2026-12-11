//! The style panel: a popover with the options of one tool or of the selected shape, as
//! direct controls (swatches, sliders, segmented choices, switches) instead of buttons that
//! cycle. Opened from the toolbar (for the next shape) or the floating bar (for the
//! selection). Layout uses fixed sizes, so hit-testing needs no canvas (window pixels).

use cf_core::annotate::{ArrowHead, Dash, MAX_RADIUS, Rgba, Style, TextLook, Tool, WIDTH_RANGE};
use cf_render::RectF;

use super::command::{COLORS, Command};
use super::toolbar;

const WIDTH: f32 = 264.0;
const PAD: f32 = 14.0;
const LABEL: f32 = 18.0;
const CONTROL: f32 = 28.0;
const ROW_GAP: f32 = 12.0;
const SWATCH: f32 = 24.0;
const SWATCH_GAP: f32 = 5.0;

/// Which half of the panel is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Colour,
    Style,
}

/// A slider's setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slider {
    Width,
    Opacity,
    Radius,
}

/// A segmented choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Dash,
    Head,
    Text,
}

/// An on/off switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Fill,
    Shadow,
}

/// Something on the panel that reacts to the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Item {
    Swatch(Rgba),
    /// Opens the Windows colour picker.
    Custom,
    /// Picks the next click's colour from the image.
    Eyedropper,
    Slider(Slider),
    /// A choice and the option index.
    Choice(Choice, usize),
    Toggle(Flag),
}

/// Where the panel and its parts are.
pub struct Placed {
    pub panel: RectF,
    pub items: Vec<(RectF, Item)>,
    /// Row labels: top-left and text (slider labels get their value appended when drawn).
    pub labels: Vec<((f32, f32), Label)>,
}

/// A row label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    Text(&'static str),
    Value(Slider),
}

/// A row of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Swatches,
    Recent,
    ColourButtons,
    Slider(Slider),
    Choice(Choice),
    Toggles,
}

fn shadow_allowed(tool: Tool) -> bool {
    matches!(
        tool,
        Tool::Pen | Tool::Line | Tool::Arrow | Tool::Rect | Tool::Ellipse | Tool::Text | Tool::Step
    )
}

/// Whether `tool` has anything to show in the style section.
pub fn has_style(tool: Tool) -> bool {
    !rows(tool, Section::Style, 0).is_empty()
}

fn rows(tool: Tool, section: Section, recent: usize) -> Vec<Row> {
    let mut out = Vec::new();
    match section {
        Section::Colour => {
            out.push(Row::Swatches);
            if recent > 0 {
                out.push(Row::Recent);
            }
            out.push(Row::ColourButtons);
            if toolbar::uses(tool, Command::CycleOpacity) {
                out.push(Row::Slider(Slider::Opacity));
            }
        }
        Section::Style => {
            if toolbar::uses(tool, Command::CycleWidth) {
                out.push(Row::Slider(Slider::Width));
            }
            if toolbar::uses(tool, Command::CycleDash) {
                out.push(Row::Choice(Choice::Dash));
            }
            if tool == Tool::Arrow {
                out.push(Row::Choice(Choice::Head));
            }
            if tool == Tool::Rect {
                out.push(Row::Slider(Slider::Radius));
            }
            if tool == Tool::Text {
                out.push(Row::Choice(Choice::Text));
            }
            if toolbar::uses(tool, Command::ToggleFill) || shadow_allowed(tool) {
                out.push(Row::Toggles);
            }
        }
    }
    out
}

pub(super) const fn choice_options(choice: Choice) -> &'static [&'static str] {
    match choice {
        Choice::Dash => &["Solid", "Dashed", "Dotted"],
        Choice::Head => &["Filled", "Open", "Both", "None"],
        Choice::Text => &["Plain", "Outline", "Box"],
    }
}

/// Where the panel opens: under (or above) `anchor`, inside a `window`-sized window at UI
/// `scale`.
pub struct Room {
    pub anchor: RectF,
    pub window: (f32, f32),
    pub scale: f32,
}

/// Lays the panel out for `tool`'s `section`.
pub fn place(tool: Tool, section: Section, recent: &[Rgba], room: &Room) -> Placed {
    let s = room.scale;
    let mut b = Builder {
        s,
        x0: PAD * s,
        y: PAD * s,
        inner: (WIDTH - 2.0 * PAD) * s,
        items: Vec::new(),
        labels: Vec::new(),
    };
    for row in rows(tool, section, recent.len()) {
        match row {
            Row::Swatches => b.swatches("Colour", &COLORS),
            Row::Recent => b.swatches("Recent", recent),
            Row::ColourButtons => b.pair(Some(Item::Custom), Some(Item::Eyedropper)),
            Row::Slider(kind) => b.slider(kind),
            Row::Choice(choice) => b.choice(choice),
            Row::Toggles => b.pair(
                toolbar::uses(tool, Command::ToggleFill).then_some(Item::Toggle(Flag::Fill)),
                shadow_allowed(tool).then_some(Item::Toggle(Flag::Shadow)),
            ),
        }
        b.y += ROW_GAP * s;
    }
    let size = (WIDTH * s, b.y - ROW_GAP * s + PAD * s);
    let below = room.anchor.bottom() + 6.0 * s;
    let top = if below + size.1 <= room.window.1 {
        below
    } else {
        (room.anchor.y - 6.0 * s - size.1).max(0.0)
    };
    let left = room.anchor.x.clamp(0.0, (room.window.0 - size.0).max(0.0));
    let shift = |r: RectF| RectF::new(r.x + left, r.y + top, r.w, r.h);
    Placed {
        panel: RectF::new(left, top, size.0, size.1),
        items: b.items.into_iter().map(|(r, i)| (shift(r), i)).collect(),
        labels: b
            .labels
            .into_iter()
            .map(|((x, y), l)| ((x + left, y + top), l))
            .collect(),
    }
}

/// Lays rows out top to bottom, in panel-local pixels.
struct Builder {
    s: f32,
    x0: f32,
    y: f32,
    inner: f32,
    items: Vec<(RectF, Item)>,
    labels: Vec<((f32, f32), Label)>,
}

impl Builder {
    fn label(&mut self, label: Label) {
        self.labels.push(((self.x0, self.y), label));
        self.y += LABEL * self.s;
    }

    fn swatches(&mut self, title: &'static str, colors: &[Rgba]) {
        self.label(Label::Text(title));
        for (i, color) in colors.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)] // a few swatches
            let x = self.x0 + i as f32 * (SWATCH + SWATCH_GAP) * self.s;
            let rect = RectF::new(x, self.y, SWATCH * self.s, SWATCH * self.s);
            self.items.push((rect, Item::Swatch(*color)));
        }
        self.y += SWATCH * self.s;
    }

    /// Two half-width controls side by side (either may be missing).
    fn pair(&mut self, first: Option<Item>, second: Option<Item>) {
        let half = (self.inner - 8.0 * self.s) / 2.0;
        let mut x = self.x0;
        for item in [first, second].into_iter().flatten() {
            self.items
                .push((RectF::new(x, self.y, half, CONTROL * self.s), item));
            x += half + 8.0 * self.s;
        }
        self.y += CONTROL * self.s;
    }

    fn slider(&mut self, kind: Slider) {
        self.label(Label::Value(kind));
        let rect = RectF::new(self.x0, self.y, self.inner, CONTROL * self.s);
        self.items.push((rect, Item::Slider(kind)));
        self.y += CONTROL * self.s;
    }

    fn choice(&mut self, choice: Choice) {
        self.label(Label::Text(match choice {
            Choice::Dash => "Line",
            Choice::Head => "Arrowhead",
            Choice::Text => "Text",
        }));
        let options = choice_options(choice);
        #[allow(clippy::cast_precision_loss)] // up to four options
        let w = self.inner / options.len() as f32;
        for i in 0..options.len() {
            #[allow(clippy::cast_precision_loss)]
            let x = self.x0 + i as f32 * w;
            let rect = RectF::new(x, self.y, w, CONTROL * self.s);
            self.items.push((rect, Item::Choice(choice, i)));
        }
        self.y += CONTROL * self.s;
    }
}

fn inside(r: RectF, (x, y): (f32, f32)) -> bool {
    x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
}

/// The item under `p`.
pub fn hit(placed: &Placed, p: (f32, f32)) -> Option<(RectF, Item)> {
    placed.items.iter().copied().find(|(r, _)| inside(*r, p))
}

/// Whether `p` is on the panel at all.
pub fn contains(placed: &Placed, p: (f32, f32)) -> bool {
    inside(placed.panel, p)
}

/// A slider's range and its value in `style`.
pub(super) fn slider_range(kind: Slider, style: &Style) -> (f32, f32, f32) {
    match kind {
        Slider::Width => (WIDTH_RANGE.0, WIDTH_RANGE.1, style.width),
        Slider::Opacity => (10.0, 100.0, f32::from(style.color.a) / 255.0 * 100.0),
        Slider::Radius => (0.0, MAX_RADIUS, style.radius),
    }
}

/// `style` with slider `kind` set from the pointer's x within the slider `track`.
pub fn slide(kind: Slider, style: Style, track: RectF, x: f32) -> Style {
    let (min, max, _) = slider_range(kind, &style);
    let t = ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0);
    let value = (min + t * (max - min)).round();
    match kind {
        Slider::Width => Style {
            width: value,
            ..style
        },
        Slider::Radius => Style {
            radius: value,
            ..style
        },
        Slider::Opacity => {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 25..=255
            let a = (value / 100.0 * 255.0).round() as u8;
            Style {
                color: style.color.with_alpha(a),
                ..style
            }
        }
    }
}

/// `style` after clicking `item` (sliders, the colour picker and the eyedropper are handled
/// by the caller).
pub fn apply(item: Item, style: Style) -> Style {
    match item {
        Item::Swatch(color) => Style {
            color: color.with_alpha(style.color.a),
            ..style
        },
        Item::Choice(Choice::Dash, i) => Style {
            dash: [Dash::Solid, Dash::Dashed, Dash::Dotted][i.min(2)],
            ..style
        },
        Item::Choice(Choice::Head, i) => Style {
            head: [
                ArrowHead::Filled,
                ArrowHead::Open,
                ArrowHead::Double,
                ArrowHead::None,
            ][i.min(3)],
            ..style
        },
        Item::Choice(Choice::Text, i) => Style {
            text: [TextLook::Plain, TextLook::Outline, TextLook::Box][i.min(2)],
            ..style
        },
        Item::Toggle(Flag::Fill) => Style {
            filled: !style.filled,
            ..style
        },
        Item::Toggle(Flag::Shadow) => Style {
            shadow: !style.shadow,
            ..style
        },
        Item::Custom | Item::Eyedropper | Item::Slider(_) => style,
    }
}

pub(super) fn selected(item: Item, style: &Style) -> bool {
    match item {
        Item::Swatch(c) => c.same_rgb(style.color),
        Item::Choice(Choice::Dash, i) => i == style.dash as usize,
        Item::Choice(Choice::Head, i) => i == style.head as usize,
        Item::Choice(Choice::Text, i) => i == style.text as usize,
        Item::Toggle(Flag::Fill) => style.filled,
        Item::Toggle(Flag::Shadow) => style.shadow,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window() -> (f32, f32) {
        (1200.0, 800.0)
    }

    #[test]
    fn each_tool_gets_only_its_controls() {
        let anchor = RectF::new(100.0, 10.0, 32.0, 32.0);
        let items = |tool, section| -> Vec<Item> {
            place(
                tool,
                section,
                &[],
                &Room {
                    anchor,
                    window: window(),
                    scale: 1.0,
                },
            )
            .items
            .iter()
            .map(|(_, i)| *i)
            .collect()
        };
        let arrow = items(Tool::Arrow, Section::Style);
        assert!(arrow.contains(&Item::Choice(Choice::Head, 2)));
        assert!(!arrow.contains(&Item::Toggle(Flag::Fill)));
        let rect = items(Tool::Rect, Section::Style);
        assert!(rect.contains(&Item::Slider(Slider::Radius)));
        assert!(rect.contains(&Item::Toggle(Flag::Fill)));
        assert!(items(Tool::Text, Section::Style).contains(&Item::Choice(Choice::Text, 2)));
        assert!(items(Tool::Pen, Section::Colour).contains(&Item::Slider(Slider::Opacity)));
        assert!(!has_style(Tool::Spotlight));
    }

    #[test]
    fn panel_fits_the_window_and_items_do_not_overlap() {
        let anchor = RectF::new(1180.0, 760.0, 32.0, 32.0);
        let recent = [Rgba::new(1, 2, 3, 255); 6];
        let placed = place(
            Tool::Rect,
            Section::Colour,
            &recent,
            &Room {
                anchor,
                window: window(),
                scale: 1.5,
            },
        );
        assert!(placed.panel.right() <= 1200.0 && placed.panel.bottom() <= 800.0);
        for (i, (a, _)) in placed.items.iter().enumerate() {
            assert!(inside(placed.panel, (a.x + 1.0, a.y + 1.0)));
            for (b, _) in &placed.items[i + 1..] {
                let apart =
                    a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn sliders_and_choices_change_the_style() {
        let track = RectF::new(0.0, 0.0, 100.0, 20.0);
        let wide = slide(Slider::Width, Style::default(), track, 100.0);
        assert!((wide.width - WIDTH_RANGE.1).abs() < f32::EPSILON);
        let faint = slide(Slider::Opacity, Style::default(), track, 0.0);
        assert_eq!(faint.color.a, 26);
        let open = apply(Item::Choice(Choice::Head, 1), Style::default());
        assert_eq!(open.head, ArrowHead::Open);
        let boxed = apply(Item::Choice(Choice::Text, 2), Style::default());
        assert_eq!(boxed.text, TextLook::Box);
        let red = apply(
            Item::Swatch(COLORS[4]),
            Style {
                color: COLORS[0].with_alpha(80),
                ..Style::default()
            },
        );
        assert_eq!(red.color, COLORS[4].with_alpha(80), "keeps opacity");
    }
}
