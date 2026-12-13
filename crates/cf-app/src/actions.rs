//! Everything the user can trigger, from a hotkey, the tray menu or (later) the UI.

/// A user-triggered command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Open the capture overlay.
    Capture,
    /// Capture the previously selected region again.
    RepeatLast,
    /// Choose an area and record it, or stop the running recording.
    Record,
    /// Pause or resume the running recording.
    PauseRecording,
    /// Turn drawing on the running recording on or off.
    DrawOnRecording,
    /// Open the captures folder in Explorer.
    OpenCapturesFolder,
    /// Open the main window (home page).
    OpenHome,
    /// Open the main window on its settings.
    OpenSettings,
    /// Open the settings file in a text editor.
    OpenConfig,
    /// Re-read the settings file and re-register hotkeys.
    ReloadConfig,
    /// Open the logs folder in Explorer.
    OpenLogs,
    /// Open the n-th most recent capture (0 = newest) in the editor.
    OpenRecent(u8),
    /// Look for an update now and say what was found.
    CheckForUpdates,
    /// Install a downloaded update and restart.
    InstallUpdate,
    /// Exit ClipFrame.
    Quit,
}
