//! Screen recording logic that needs no platform: the pause-aware recording clock, fitting
//! a selection to what the encoder accepts, bitrates and the recorder's command line.

pub mod audio;
mod clock;
pub mod collect;
pub mod ink;
pub mod keys;
mod pacer;
mod region;
pub mod timeline;

pub use clock::RecordClock;
pub use pacer::FramePacer;
pub use region::{Fitted, bitrate, fit};

use crate::geometry::Rect;

/// Command-line spelling of a recording request: `x,y,width,height` in physical
/// virtual-desktop pixels.
pub fn region_arg(region: Rect) -> String {
    format!(
        "{},{},{},{}",
        region.x, region.y, region.width, region.height
    )
}

/// The region in a [`region_arg`] string.
pub fn parse_region(arg: &str) -> Option<Rect> {
    let parts: Vec<i32> = arg
        .split(',')
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    match parts.as_slice() {
        &[x, y, width, height] if width > 0 && height > 0 => Some(Rect::new(x, y, width, height)),
        _ => None,
    }
}

/// Messages to a running recorder (codes posted to its message window).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecorderCommand {
    /// Finish and save.
    Stop,
    /// Pause, or resume when paused.
    TogglePause,
    /// Stop and throw the recording away.
    Cancel,
    /// Start or end drawing on screen.
    ToggleDraw,
}

impl RecorderCommand {
    /// Message code (never 0).
    pub const fn code(self) -> u32 {
        match self {
            Self::Stop => 1,
            Self::TogglePause => 2,
            Self::Cancel => 3,
            Self::ToggleDraw => 4,
        }
    }

    /// The command for a message code.
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            1 => Some(Self::Stop),
            2 => Some(Self::TogglePause),
            3 => Some(Self::Cancel),
            4 => Some(Self::ToggleDraw),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_args_round_trip() {
        let region = Rect::new(-1920, 10, 640, 480);
        assert_eq!(parse_region(&region_arg(region)), Some(region));
        assert_eq!(parse_region("1,2,0,4"), None);
        assert_eq!(parse_region("1,2,3"), None);
        assert_eq!(parse_region("a,b,c,d"), None);
    }

    #[test]
    fn commands_round_trip() {
        for command in [
            RecorderCommand::Stop,
            RecorderCommand::TogglePause,
            RecorderCommand::Cancel,
            RecorderCommand::ToggleDraw,
        ] {
            assert_eq!(RecorderCommand::from_code(command.code()), Some(command));
        }
        assert_eq!(RecorderCommand::from_code(0), None);
    }
}
