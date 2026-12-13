//! What the recorded layers show at a moment: click ripples, the keys overlay and the
//! webcam bubble's place. Times are source milliseconds.

use crate::record::timeline::{Click, KeyPress, Webcam};

/// How long a click ripple lasts.
pub const RIPPLE_MS: u64 = 600;
/// How long a key combination stays on screen.
pub const KEY_SHOW_MS: u64 = 1_600;
/// Its fade-out at the end.
const KEY_FADE_MS: u64 = 300;
/// Typed characters closer than this are joined into one word.
const TYPING_GAP_MS: u64 = 1_000;
/// Longest word built from typed characters.
const MAX_WORD: usize = 24;
/// Most key chips shown at once.
pub const MAX_KEY_CHIPS: usize = 3;

/// Clicks rippling at `t`, with how far each ripple has grown (0–1).
pub fn ripples(clicks: &[Click], t: u64) -> impl Iterator<Item = (&Click, f32)> {
    let from = clicks.partition_point(|c| c.t + RIPPLE_MS <= t);
    clicks[from..]
        .iter()
        .take_while(move |c| c.t <= t)
        .map(move |c| {
            #[allow(clippy::cast_precision_loss)] // under a second
            let progress = (t - c.t) as f32 / RIPPLE_MS as f32;
            (c, progress)
        })
}

/// One box of the keys overlay.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyChip {
    /// Text shown.
    pub text: String,
    /// Opacity (fading out at the end).
    pub opacity: f32,
}

/// The key chips showing at `t`, oldest first: combinations each get a chip, typed
/// characters close together form one word.
pub fn key_chips(presses: &[KeyPress], t: u64) -> Vec<KeyChip> {
    let until = presses.partition_point(|p| p.t <= t);
    // (text, time of its newest key, time of its oldest key, made of typed characters)
    let mut chips: Vec<(String, u64, u64, bool)> = Vec::new();
    for press in presses[..until].iter().rev() {
        let typed = is_typed(&press.label);
        if let Some((text, _, oldest, true)) = chips.last_mut()
            && typed
            && *oldest - press.t <= TYPING_GAP_MS
            && text.chars().count() < MAX_WORD
        {
            text.insert_str(0, &press.label);
            *oldest = press.t;
            continue;
        }
        if t - press.t > KEY_SHOW_MS || chips.len() == MAX_KEY_CHIPS {
            break;
        }
        chips.push((press.label.clone(), press.t, press.t, typed));
    }
    let mut out: Vec<KeyChip> = chips
        .into_iter()
        .filter_map(|(text, at, _, _)| {
            let age = t - at;
            (age < KEY_SHOW_MS).then(|| KeyChip {
                text,
                opacity: fade(KEY_SHOW_MS - age),
            })
        })
        .collect();
    out.reverse();
    out
}

#[allow(clippy::cast_precision_loss)] // short durations
fn fade(left: u64) -> f32 {
    (left as f32 / KEY_FADE_MS as f32).min(1.0)
}

/// A single typed character (or the password mask).
fn is_typed(label: &str) -> bool {
    label.chars().count() == 1
}

/// Where the webcam bubble's top-left was at `t`, or `None` while it was hidden.
pub fn webcam_at(webcam: &Webcam, t: u64) -> Option<(i32, i32)> {
    if webcam
        .hidden
        .iter()
        .any(|[from, to]| (*from..*to).contains(&t))
    {
        return None;
    }
    let index = webcam.positions.partition_point(|p| p.t <= t);
    let sample = webcam.positions[..index]
        .last()
        .or_else(|| webcam.positions.first())?;
    Some((sample.x, sample.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::timeline::{CursorSample, MouseButton};

    fn key(t: u64, label: &str) -> KeyPress {
        KeyPress {
            t,
            label: label.into(),
        }
    }

    #[test]
    fn ripples_grow_then_end() {
        let clicks = [
            Click {
                t: 100,
                x: 0,
                y: 0,
                button: MouseButton::Left,
            },
            Click {
                t: 1_000,
                x: 0,
                y: 0,
                button: MouseButton::Left,
            },
        ];
        let at = |t| {
            ripples(&clicks, t)
                .map(|(c, p)| (c.t, p))
                .collect::<Vec<_>>()
        };
        assert_eq!(at(50), vec![]);
        assert_eq!(at(400), vec![(100, 0.5)]);
        assert_eq!(at(800), vec![]);
        assert_eq!(at(1_000), vec![(1_000, 0.0)]);
    }

    #[test]
    fn combinations_show_and_fade() {
        let presses = [key(0, "Ctrl+C"), key(500, "Ctrl+V")];
        let chips = key_chips(&presses, 600);
        assert_eq!(
            chips.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            ["Ctrl+C", "Ctrl+V"]
        );
        assert!((chips[1].opacity - 1.0).abs() < f32::EPSILON);
        let late = key_chips(&presses, 1_500);
        assert!(late[0].opacity < 1.0);
        assert!(key_chips(&presses, 5_000).is_empty());
    }

    #[test]
    fn typing_forms_words() {
        let presses = [
            key(0, "h"),
            key(100, "i"),
            key(200, "Enter"),
            key(3_000, "o"),
            key(3_100, "k"),
        ];
        let chips = key_chips(&presses, 400);
        assert_eq!(
            chips.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            ["hi", "Enter"]
        );
        assert_eq!(key_chips(&presses, 3_200)[0].text, "ok");
        let paused = [key(0, "a"), key(1_500, "b")];
        assert_eq!(key_chips(&paused, 1_500).len(), 2, "a pause splits words");
    }

    #[test]
    fn at_most_three_chips_show() {
        let presses: Vec<KeyPress> = (0..6).map(|i| key(i * 10, "Ctrl+Z")).collect();
        assert_eq!(key_chips(&presses, 60).len(), MAX_KEY_CHIPS);
    }

    #[test]
    fn the_bubble_follows_its_moves_and_hides() {
        let webcam = Webcam {
            file: "webcam.mp4".into(),
            size: 200,
            positions: vec![
                CursorSample { t: 0, x: 10, y: 10 },
                CursorSample {
                    t: 1_000,
                    x: 50,
                    y: 60,
                },
            ],
            hidden: vec![[2_000, 3_000]],
        };
        assert_eq!(webcam_at(&webcam, 500), Some((10, 10)));
        assert_eq!(webcam_at(&webcam, 1_500), Some((50, 60)));
        assert_eq!(webcam_at(&webcam, 2_500), None);
        assert_eq!(webcam_at(&webcam, 3_000), Some((50, 60)));
    }
}
