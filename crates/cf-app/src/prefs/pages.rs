//! The pages of the main window and of the first-run setup, and the rows on them.

use super::model::{Field, Page, RecordField, Row};

const fn row(field: Field, label: &'static str, hint: &'static str) -> Row {
    Row { field, label, hint }
}

/// The main window's pages (shown with a sidebar): home, then the settings.
pub const SETTINGS: [Page; 9] = [
    Page {
        title: "Home",
        intro: "Press {hotkey} anywhere to capture.",
        rows: &[],
    },
    Page {
        title: "Capture",
        intro: "",
        rows: &[
            row(
                Field::CaptureHotkey,
                "Capture shortcut",
                "Opens the capture overlay from anywhere.",
            ),
            row(
                Field::ReplaceSnipping,
                "Use Win+Shift+S",
                "Opens ClipFrame instead of the Snipping Tool, which then never starts.",
            ),
            row(
                Field::RepeatHotkey,
                "Repeat last region",
                "Captures the previous region again. Backspace clears.",
            ),
            row(
                Field::StartMode,
                "Start in",
                "How the overlay picks what to capture.",
            ),
            row(
                Field::ShowMagnifier,
                "Show the magnifier",
                "Zoomed pixels and colour while selecting. Z switches it.",
            ),
            row(Field::IncludeCursor, "Include the mouse pointer", ""),
            row(Field::Delay, "Delay", "Wait before the screen is frozen."),
        ],
    },
    Page {
        title: "Saving",
        intro: "",
        rows: &[
            row(Field::AutoSave, "Save every capture", ""),
            row(Field::SaveDir, "Folder", ""),
            row(
                Field::FileName,
                "File name",
                "{date} {time} {app} {title} {n}",
            ),
            row(
                Field::DateFolders,
                "Monthly folders",
                "Save into a YYYY-MM subfolder.",
            ),
            row(
                Field::DeleteAfter,
                "Delete old captures",
                "Only captures ClipFrame saved.",
            ),
            row(
                Field::KeepRecent,
                "Recent captures",
                "Kept for the tray's Recent menu.",
            ),
        ],
    },
    Page {
        title: "After capture",
        intro: "",
        rows: &[
            row(Field::CopyOnCapture, "Copy to the clipboard", ""),
            row(Field::OpenEditor, "Open the editor", ""),
            row(
                Field::UpdateOnEdit,
                "Update the clipboard while editing",
                "",
            ),
            row(
                Field::Toast,
                "Show a notification",
                "When the editor doesn't open.",
            ),
            row(Field::SpotlightDim, "Spotlight dimming", ""),
        ],
    },
    Page {
        title: "Recording",
        intro: "",
        rows: &[
            row(
                Field::Recording(RecordField::Hotkey),
                "Record shortcut",
                "Pick an area to record; press again to stop.",
            ),
            row(
                Field::Recording(RecordField::PauseHotkey),
                "Pause shortcut",
                "Pauses or resumes while recording.",
            ),
            row(
                Field::Recording(RecordField::Cursor),
                "Show the mouse pointer",
                "",
            ),
            row(
                Field::Recording(RecordField::Countdown),
                "Count down 3-2-1",
                "",
            ),
            row(
                Field::Recording(RecordField::AfterStop),
                "When recording stops",
                "",
            ),
        ],
    },
    Page {
        title: "Video & sound",
        intro: "",
        rows: &[
            row(
                Field::Recording(RecordField::SystemAudio),
                "Record computer sound",
                "Can be switched on the recording bar too.",
            ),
            row(
                Field::Recording(RecordField::Microphone),
                "Record the microphone",
                "",
            ),
            row(Field::Recording(RecordField::MicDevice), "Microphone", ""),
            row(Field::Recording(RecordField::FrameRate), "Frame rate", ""),
            row(
                Field::Recording(RecordField::Quality),
                "Quality",
                "High doubles the bitrate for fast-moving content.",
            ),
            row(
                Field::Recording(RecordField::Hevc),
                "Smaller files (HEVC)",
                "Not every player accepts it. H.264 is used if this PC can't encode it.",
            ),
        ],
    },
    Page {
        title: "Overlays",
        intro: "Recorded beside the video; each can be changed or hidden in the editor.",
        rows: &[
            row(
                Field::Recording(RecordField::ShowClicks),
                "Show clicks",
                "A ripple where the mouse was clicked.",
            ),
            row(
                Field::Recording(RecordField::Keys),
                "Show keys",
                "Password fields are never logged.",
            ),
            row(
                Field::Recording(RecordField::DrawHotkey),
                "Draw shortcut",
                "Draw on the screen while recording. Esc stops drawing.",
            ),
            row(
                Field::Recording(RecordField::DrawingFade),
                "Drawings fade",
                "",
            ),
            row(
                Field::Recording(RecordField::Webcam),
                "Record the webcam",
                "Shown as a bubble you can drag; kept as its own video.",
            ),
            row(Field::Recording(RecordField::Camera), "Camera", ""),
        ],
    },
    Page {
        title: "Appearance",
        intro: "",
        rows: &[row(
            Field::Look,
            "Look",
            "The editor, capture bar and this window. The editor uses it from the next capture.",
        )],
    },
    Page {
        title: "System",
        intro: "",
        rows: &[
            row(Field::StartWithWindows, "Start with Windows", ""),
            row(
                Field::KeepGpu,
                "Keep graphics ready",
                "Faster next capture, or less memory.",
            ),
        ],
    },
];

/// The home page in [`SETTINGS`].
pub const HOME: usize = 0;
/// The first real settings page in [`SETTINGS`].
pub const FIRST_SETTINGS: usize = 1;

/// The first-run setup, one page per step.
pub const SETUP: [Page; 8] = [
    Page {
        title: "Welcome to ClipFrame",
        intro: "A fast screenshot tool that waits in the tray. These few steps set it up — \
                everything can be changed later in Settings.",
        rows: &[],
    },
    Page {
        title: "Your capture shortcut",
        intro: "Press it anywhere to start a capture. To change it, click the box and press \
                a new shortcut.",
        rows: &[row(Field::CaptureHotkey, "Capture shortcut", "")],
    },
    Page {
        title: "Where captures go",
        intro: "Captures are copied to the clipboard; saving a file as well is up to you.",
        rows: &[
            row(Field::AutoSave, "Save every capture", ""),
            row(Field::SaveDir, "Folder", ""),
            row(
                Field::FileName,
                "File name",
                "{date} {time} {app} {title} {n}",
            ),
        ],
    },
    Page {
        title: "Clipboard and editor",
        intro: "The editor opens after each capture for arrows, text, redaction and more.",
        rows: &[
            row(Field::CopyOnCapture, "Copy to the clipboard", ""),
            row(Field::OpenEditor, "Open the editor", ""),
            row(
                Field::UpdateOnEdit,
                "Update the clipboard while editing",
                "",
            ),
        ],
    },
    Page {
        title: "How a capture starts",
        intro: "Free select lets you drag any area, or click a window to take all of it. \
                You can switch modes with keys while capturing.",
        rows: &[row(Field::StartMode, "Start in", "")],
    },
    Page {
        title: "Screen recording",
        intro: "Record an area of the screen with sound, clicks and keys. Press the record \
                shortcut, pick the area, and press it again to stop.",
        rows: &[
            row(Field::Recording(RecordField::Hotkey), "Record shortcut", ""),
            row(
                Field::Recording(RecordField::Microphone),
                "Record the microphone",
                "",
            ),
            row(
                Field::Recording(RecordField::AfterStop),
                "When recording stops",
                "The editor trims, zooms and exports MP4 or GIF.",
            ),
        ],
    },
    Page {
        title: "Start with Windows",
        intro: "So the shortcut works right after you sign in.",
        rows: &[row(Field::StartWithWindows, "Start with Windows", "")],
    },
    Page {
        title: "All set",
        intro: "Press {hotkey} to capture. ClipFrame waits in the tray — right-click its icon \
                for recent captures and settings.",
        rows: &[],
    },
];
