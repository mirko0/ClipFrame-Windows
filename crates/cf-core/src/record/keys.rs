//! Which key presses the keys overlay shows, and how they are spelled.
//!
//! Privacy comes first: by default only shortcuts (a key with Ctrl, Alt or Win) and
//! command keys (Enter, Esc, arrows…) are logged, never what is typed; typing is logged
//! only when the user chose *All keys*, and never inside password fields.

use serde::{Deserialize, Serialize};

/// Which key presses are logged for the keys overlay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeysMode {
    /// No key logging at all.
    Off,
    /// Shortcuts and command keys.
    #[default]
    Shortcuts,
    /// Everything, typing included (except in password fields).
    All,
}

/// A key going down, as the keyboard hook saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)] // the modifier keys, as Windows reports them
pub struct KeyDown {
    /// Windows virtual-key code.
    pub vk: u16,
    /// The character the key types without modifiers, if any (from the keyboard layout).
    pub ch: Option<char>,
    /// Ctrl is held.
    pub ctrl: bool,
    /// Alt is held.
    pub alt: bool,
    /// Shift is held.
    pub shift: bool,
    /// A Windows key is held.
    pub win: bool,
}

/// The overlay text for `key`, or `None` when it isn't shown in `mode` (or is a modifier).
pub fn label(key: KeyDown, mode: KeysMode, in_password: bool) -> Option<String> {
    if mode == KeysMode::Off || is_modifier(key.vk) {
        return None;
    }
    let shortcut = key.ctrl || key.alt || key.win;
    let name = command_name(key.vk);
    if shortcut {
        if in_password && name.is_none() && !key.ctrl && !key.win {
            return None; // AltGr characters typed into a password
        }
        let base = name
            .map(str::to_owned)
            .or_else(|| key.ch.map(|c| c.to_uppercase().collect()))?;
        return Some(with_modifiers(key, &base));
    }
    if let Some(name) = name {
        return Some(if key.shift {
            format!("Shift+{name}")
        } else {
            name.to_owned()
        });
    }
    if mode != KeysMode::All {
        return None;
    }
    if in_password {
        return Some("•".to_owned());
    }
    let ch = key.ch?;
    Some(if key.shift {
        ch.to_uppercase().collect()
    } else {
        ch.to_lowercase().collect()
    })
}

fn with_modifiers(key: KeyDown, base: &str) -> String {
    let mut out = String::new();
    for (on, name) in [
        (key.ctrl, "Ctrl"),
        (key.win, "Win"),
        (key.alt, "Alt"),
        (key.shift, "Shift"),
    ] {
        if on {
            out.push_str(name);
            out.push('+');
        }
    }
    out.push_str(base);
    out
}

const fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// Names of keys that are commands rather than text.
fn command_name(vk: u16) -> Option<&'static str> {
    const F_KEYS: [&str; 24] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14",
        "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
    ];
    Some(match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2C => "Print Screen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x70..=0x87 => F_KEYS[usize::from(vk - 0x70)],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(vk: u16, ch: Option<char>) -> KeyDown {
        KeyDown {
            vk,
            ch,
            ..KeyDown::default()
        }
    }

    #[test]
    fn typing_is_hidden_unless_all_keys() {
        let a = key(0x41, Some('a'));
        assert_eq!(label(a, KeysMode::Shortcuts, false), None);
        assert_eq!(label(a, KeysMode::Off, false), None);
        assert_eq!(label(a, KeysMode::All, false).as_deref(), Some("a"));
        assert_eq!(
            label(KeyDown { shift: true, ..a }, KeysMode::All, false).as_deref(),
            Some("A")
        );
        assert_eq!(label(a, KeysMode::All, true).as_deref(), Some("•"));
    }

    #[test]
    fn shortcuts_and_command_keys_are_shown() {
        let s = KeyDown {
            ctrl: true,
            shift: true,
            ..key(0x53, Some('s'))
        };
        assert_eq!(
            label(s, KeysMode::Shortcuts, false).as_deref(),
            Some("Ctrl+Shift+S")
        );
        assert_eq!(
            label(s, KeysMode::Shortcuts, true).as_deref(),
            Some("Ctrl+Shift+S")
        );
        assert_eq!(
            label(key(0x0D, None), KeysMode::Shortcuts, false).as_deref(),
            Some("Enter")
        );
        assert_eq!(
            label(
                KeyDown {
                    shift: true,
                    ..key(0x09, None)
                },
                KeysMode::Shortcuts,
                false
            )
            .as_deref(),
            Some("Shift+Tab")
        );
        let f5 = KeyDown {
            alt: true,
            ..key(0x74, None)
        };
        assert_eq!(
            label(f5, KeysMode::Shortcuts, false).as_deref(),
            Some("Alt+F5")
        );
        let win_left = KeyDown {
            win: true,
            ..key(0x25, None)
        };
        assert_eq!(
            label(win_left, KeysMode::Shortcuts, false).as_deref(),
            Some("Win+←")
        );
    }

    #[test]
    fn modifiers_alone_are_not_shown() {
        for vk in [0x10, 0x11, 0x12, 0x5B, 0xA0, 0xA3] {
            assert_eq!(
                label(
                    KeyDown {
                        ctrl: true,
                        ..key(vk, None)
                    },
                    KeysMode::All,
                    false
                ),
                None
            );
        }
    }

    #[test]
    fn altgr_characters_in_passwords_stay_hidden() {
        let at = KeyDown {
            alt: true,
            ..key(0x51, Some('q'))
        };
        assert_eq!(label(at, KeysMode::All, true), None);
    }
}
