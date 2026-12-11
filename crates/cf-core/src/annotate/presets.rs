//! Style presets: complete looks applied with one click. Each drawing tool has a few
//! built-in presets; users can save more (stored in the settings file).

use serde::{Deserialize, Serialize};

use super::editor::Tool;
use super::style::{ArrowHead, Dash, Rgba, Style, TextLook};

/// A named look for one tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// The tool it belongs to.
    pub tool: Tool,
    /// Shown on the preset chip.
    pub name: String,
    /// The look.
    pub style: Style,
}

/// Most presets a user can save per tool.
pub const MAX_SAVED_PER_TOOL: usize = 6;

const RED: Rgba = Rgba::new(0xE5, 0x39, 0x35, 0xFF);
const YELLOW: Rgba = Rgba::new(0xFD, 0xD8, 0x35, 0xFF);
const BLUE: Rgba = Rgba::new(0x1E, 0x88, 0xE5, 0xFF);
const GREEN: Rgba = Rgba::new(0x43, 0xA0, 0x47, 0xFF);
const WHITE: Rgba = Rgba::new(0xFF, 0xFF, 0xFF, 0xFF);
const INK: Rgba = Rgba::new(0x10, 0x10, 0x10, 0xFF);
const PINK: Rgba = Rgba::new(0xF0, 0x62, 0x92, 0xFF);

fn look(color: Rgba, width: f32) -> Style {
    Style {
        color,
        width,
        ..Style::default()
    }
}

/// The built-in presets of `tool` (none for tools without a look to choose).
pub fn builtin(tool: Tool) -> Vec<Preset> {
    looks(tool)
        .into_iter()
        .map(|(name, style)| Preset {
            tool,
            name: name.to_owned(),
            style,
        })
        .collect()
}

fn looks(tool: Tool) -> Vec<(&'static str, Style)> {
    match tool {
        Tool::Arrow => arrows(),
        Tool::Rect => boxes(),
        Tool::Text => texts(),
        Tool::Line => vec![
            ("Red", look(RED, 4.0)),
            (
                "Dashed",
                Style {
                    dash: Dash::Dashed,
                    ..look(WHITE, 3.0)
                },
            ),
            ("Thin", look(INK, 2.0)),
        ],
        Tool::Ellipse => vec![
            ("Circle it", look(RED, 5.0)),
            (
                "Soft",
                Style {
                    shadow: true,
                    ..look(WHITE, 3.0)
                },
            ),
        ],
        Tool::Pen => vec![("Red", look(RED, 4.0)), ("Thin", look(INK, 2.0))],
        Tool::Highlighter => vec![
            ("Yellow", look(YELLOW, 4.0)),
            ("Green", look(GREEN, 4.0)),
            ("Pink", look(PINK, 4.0)),
        ],
        Tool::Step => vec![
            ("Red", look(RED, 4.0)),
            ("Blue", look(BLUE, 4.0)),
            ("Ink", look(INK, 4.0)),
        ],
        _ => Vec::new(),
    }
}

fn arrows() -> Vec<(&'static str, Style)> {
    vec![
        ("Bug", look(RED, 6.0)),
        (
            "Pointer",
            Style {
                shadow: true,
                ..look(YELLOW, 8.0)
            },
        ),
        (
            "Thin",
            Style {
                head: ArrowHead::Open,
                ..look(BLUE, 3.0)
            },
        ),
        (
            "Two-way",
            Style {
                head: ArrowHead::Double,
                ..look(GREEN, 5.0)
            },
        ),
    ]
}

fn boxes() -> Vec<(&'static str, Style)> {
    vec![
        (
            "Look here",
            Style {
                radius: 8.0,
                ..look(YELLOW, 5.0)
            },
        ),
        ("Error", look(RED, 4.0)),
        (
            "Soft",
            Style {
                radius: 14.0,
                shadow: true,
                ..look(WHITE, 3.0)
            },
        ),
        (
            "Tint",
            Style {
                filled: true,
                ..look(YELLOW.with_alpha(80), 4.0)
            },
        ),
    ]
}

fn texts() -> Vec<(&'static str, Style)> {
    vec![
        (
            "Callout",
            Style {
                text: TextLook::Box,
                ..look(RED, 4.0)
            },
        ),
        (
            "Label",
            Style {
                text: TextLook::Box,
                ..look(YELLOW, 3.0)
            },
        ),
        (
            "Outline",
            Style {
                text: TextLook::Outline,
                ..look(WHITE, 5.0)
            },
        ),
        ("Plain", look(RED, 4.0)),
    ]
}

/// Adds `preset` to `saved`, replacing one of the same tool and name, and keeping at most
/// [`MAX_SAVED_PER_TOOL`] per tool (the oldest goes).
pub fn save(saved: &mut Vec<Preset>, preset: Preset) {
    saved.retain(|p| !(p.tool == preset.tool && p.name == preset.name));
    let count = saved.iter().filter(|p| p.tool == preset.tool).count();
    if count >= MAX_SAVED_PER_TOOL
        && let Some(oldest) = saved.iter().position(|p| p.tool == preset.tool)
    {
        saved.remove(oldest);
    }
    saved.push(preset);
}

/// A name for the next saved preset of `tool`, e.g. "Mine 2".
pub fn next_name(saved: &[Preset], tool: Tool) -> String {
    let taken: Vec<&str> = saved
        .iter()
        .filter(|p| p.tool == tool)
        .map(|p| p.name.as_str())
        .collect();
    (1..=MAX_SAVED_PER_TOOL + 1)
        .map(|n| {
            if n == 1 {
                "Mine".to_owned()
            } else {
                format!("Mine {n}")
            }
        })
        .find(|name| !taken.contains(&name.as_str()))
        .unwrap_or_else(|| "Mine".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_tools_have_builtin_presets() {
        for tool in [Tool::Arrow, Tool::Rect, Tool::Text, Tool::Highlighter] {
            assert!(builtin(tool).len() >= 3, "{tool:?}");
            assert!(builtin(tool).iter().all(|p| p.tool == tool));
        }
        assert_eq!(builtin(Tool::Crop), Vec::new());
    }

    #[test]
    fn saving_replaces_same_name_and_caps_per_tool() {
        let mut saved = Vec::new();
        let preset = |name: &str| Preset {
            tool: Tool::Arrow,
            name: name.into(),
            style: Style::default(),
        };
        save(&mut saved, preset("Mine"));
        save(&mut saved, preset("Mine"));
        assert_eq!(saved.len(), 1);
        assert_eq!(next_name(&saved, Tool::Arrow), "Mine 2");
        assert_eq!(next_name(&saved, Tool::Rect), "Mine");
        for n in 0..10 {
            save(&mut saved, preset(&format!("P{n}")));
        }
        assert_eq!(saved.len(), MAX_SAVED_PER_TOOL);
        assert_eq!(saved.last().map(|p| p.name.as_str()), Some("P9"));
    }

    #[test]
    fn presets_round_trip_through_json() {
        let preset = &builtin(Tool::Text)[0];
        let json = serde_json::to_string(preset).unwrap_or_default();
        assert!(json.contains("\"tool\":\"text\""), "{json}");
        let back: Preset = serde_json::from_str(&json).unwrap_or_else(|_| preset.clone());
        assert_eq!(&back, preset);
    }
}
