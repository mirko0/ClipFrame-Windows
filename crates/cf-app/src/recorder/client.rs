//! Starting and steering the recorder process from the helper and the tray.

use std::process::Command;

use cf_core::geometry::Rect;
use cf_core::record::{self, RecorderCommand};
use cf_platform::ipc;

/// Starts recording `region` (physical desktop pixels) in a new recorder process.
pub fn start(region: Rect) {
    let spawned = std::env::current_exe().and_then(|exe| {
        Command::new(exe)
            .arg(super::FLAG)
            .arg(record::region_arg(region))
            .spawn()
    });
    match spawned {
        Ok(child) => {
            // The overlay had the foreground; pass it on so the bar can come to the front.
            let _ = ipc::allow_foreground(child.id());
            tracing::info!(?region, pid = child.id(), "recorder started");
        }
        Err(err) => tracing::error!("could not start the recorder: {err}"),
    }
}

/// Sends `command` to the running recorder; `false` when none is running.
pub fn send(command: RecorderCommand) -> bool {
    matches!(
        ipc::post_request(ipc::Channel::Recorder, command.code()),
        ipc::Posted::Sent { .. }
    )
}
