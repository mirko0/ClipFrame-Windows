//! What the video editor does with input: clicks on the controls, drawing in the preview,
//! dragging on the timeline, keys; every edit goes through the project's undo history and
//! is saved to `project.json`.

use cf_core::video::{CropRect, Zoom, ZoomTarget, zoom};
use cf_render::{Canvas, GpuImage};
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, NamedKey};

use super::export::{self, Export, ExportJob, Format};
use super::session::Session;
use super::timeline::Press;
use super::ui::{self, Hit};
use super::{Outcome, VideoEditor};
use crate::editor::render;

/// Length of a zoom added at the play position (ms).
const ADDED_ZOOM_MS: u64 = 3_000;
/// Arrow keys move this far (Shift: a second).
const FRAME_STEP_MS: u64 = 33;

/// Draws the annotations being edited (in screen-video pixels, under the preview's
/// transform), with the one being drawn and the selection.
pub fn paint_session(canvas: &Canvas<'_>, session: &Session, screen: &GpuImage, k: f32) {
    let backdrop = render::Backdrop {
        base: screen,
        dim: 0.55,
    };
    let preview = session.state.preview();
    render::document(
        canvas,
        &backdrop,
        session.state.document(),
        preview.as_ref(),
    );
    let selected = session.state.selected();
    if let Some(item) = selected.and_then(|i| session.state.document().items().get(i)) {
        render::selection_frame(canvas, item, k);
    }
}

impl VideoEditor {
    pub(super) fn pointer_moved(&mut self, p: (f32, f32)) {
        self.pointer.at = p;
        let hover = ui::hit(&self.layout().targets(), p);
        if hover != self.pointer.hover {
            self.pointer.hover = hover;
            self.window.request_redraw();
        }
        let layout = self.layout();
        if self.timeline.is_dragging() {
            if let Some(out) = self
                .timeline
                .drag(layout.timeline, layout.s, &mut self.project, p)
            {
                self.seek(out);
            }
            self.window.request_redraw();
        } else if self.pointer.drawing {
            let at = self.to_video(p);
            self.session.state.pointer_move(at);
            self.window.request_redraw();
        } else if let Some(from) = self.pointer.crop_from {
            let at = self.to_video(p);
            self.project.frame.crop = crop_between(from, (at.x, at.y), self.media.video);
            self.window.request_redraw();
        }
    }

    pub(super) fn pressed(&mut self) -> Outcome {
        self.sync_pointer();
        let p = self.pointer.at;
        let layout = self.layout();
        self.pointer.before = Some(self.project.clone());
        if let Some(hit) = ui::hit(&layout.targets(), p) {
            self.run(hit);
            return Outcome::Continue;
        }
        if ui::contains(layout.timeline, p) {
            match self
                .timeline
                .press(layout.timeline, layout.s, &self.project, p)
            {
                Press::Seek(out) => self.seek(out),
                Press::Grabbed | Press::Missed => {}
            }
        } else if ui::contains(layout.preview, p) && !self.player.is_playing() {
            let at = self.to_video(p);
            if self.ui.cropping {
                self.pointer.crop_from = Some((at.x, at.y));
            } else {
                self.pointer.drawing = true;
                self.session.state.pointer_down(at, 1.0);
            }
        }
        self.window.request_redraw();
        Outcome::Continue
    }

    /// Takes the pointer position from Windows: a click on a window that wasn't active
    /// (just opened, or behind another) can arrive before any move event, which would
    /// leave the press at a stale position.
    fn sync_pointer(&mut self) {
        let (Some(screen), Ok(origin)) = (
            cf_platform::cursor::position(),
            self.window.inner_position(),
        ) else {
            return;
        };
        #[allow(clippy::cast_precision_loss)] // window pixels
        let at = ((screen.x - origin.x) as f32, (screen.y - origin.y) as f32);
        self.pointer.at = at;
    }

    pub(super) fn released(&mut self) {
        let mut edited = self.timeline.release(&mut self.project);
        if self.pointer.drawing {
            self.pointer.drawing = false;
            let at = self.to_video(self.pointer.at);
            self.session.state.pointer_up(at);
            edited |= self.store_session();
        }
        if self.pointer.crop_from.take().is_some() {
            edited = true;
        }
        if edited {
            let cut = (self.pointer.before.as_ref())
                .is_some_and(|before| before.sequence != self.project.sequence);
            self.player.set_duration(self.project.sequence.duration());
            self.commit();
            // A trim maps the play position to another moment (or past the end).
            if cut {
                self.seek(self.ui.position.min(self.project.sequence.duration()));
            }
        }
        self.pointer.before = None;
        self.window.request_redraw();
    }

    pub(super) fn key(&mut self, event: &KeyEvent) -> Outcome {
        if event.state != ElementState::Pressed {
            return Outcome::Continue;
        }
        let held = crate::modifiers::held();
        let typing = self.session.state.is_typing();
        if !self.timeline.is_dragging() && !self.pointer.drawing {
            // Mid-drag, `before` already holds the state from before the drag.
            self.pointer.before = Some(self.project.clone());
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => return self.escape(),
            Key::Named(NamedKey::Enter) if typing && held.shift_key() => {
                self.session.state.new_line();
            }
            Key::Named(NamedKey::Enter) if typing => self.session.state.commit_text(),
            Key::Named(NamedKey::Backspace) if typing => self.session.state.backspace(),
            _ if typing => {
                if let Some(text) = event.text.as_ref().filter(|_| !held.control_key()) {
                    self.session.state.type_text(text);
                }
            }
            Key::Named(NamedKey::Space) => self.toggle_play(),
            Key::Named(NamedKey::Delete | NamedKey::Backspace) => self.delete(),
            Key::Named(NamedKey::ArrowLeft) => self.step(false, held.shift_key()),
            Key::Named(NamedKey::ArrowRight) => self.step(true, held.shift_key()),
            Key::Character(c) if held.control_key() => match c.as_str() {
                "z" | "Z" if held.shift_key() => self.redo(),
                "z" | "Z" => self.undo(),
                "y" | "Y" => self.redo(),
                "s" | "S" => self.save_now(),
                _ => {}
            },
            Key::Character(c) if c.as_str().eq_ignore_ascii_case("s") => self.run(Hit::Split),
            _ => {}
        }
        // Text is stored once typing ends, so a word is one undo step.
        if !self.session.state.is_typing() && self.store_session() {
            self.commit();
        }
        self.window.request_redraw();
        Outcome::Continue
    }

    /// Moves a frame (a second with `big`) forward or back.
    fn step(&mut self, forward: bool, big: bool) {
        let step = if big { 1_000 } else { FRAME_STEP_MS };
        let now = self.ui.position;
        self.seek(if forward {
            now + step
        } else {
            now.saturating_sub(step)
        });
    }

    fn escape(&mut self) -> Outcome {
        if let Some(export) = self.ui.export.as_ref().filter(|e| e.is_running()) {
            export.progress.cancel();
            return Outcome::Continue;
        }
        if self.ui.cropping {
            self.ui.cropping = false;
        } else if !self.session.state.escape() {
            return Outcome::Close;
        }
        self.window.request_redraw();
        Outcome::Continue
    }

    /// Runs a control.
    pub(super) fn run(&mut self, hit: Hit) {
        match hit {
            Hit::Tool(tool) => {
                self.ui.cropping = false;
                self.session.state.set_tool(tool);
            }
            Hit::Crop => {
                self.stop_playing();
                self.ui.cropping = !self.ui.cropping;
            }
            Hit::Undo => self.undo(),
            Hit::Redo => self.redo(),
            Hit::Export(format) => self.export(format),
            Hit::Play => self.toggle_play(),
            Hit::Split => self.edit(|e| {
                let at = e.ui.position;
                e.project.sequence.split(at)
            }),
            Hit::DeleteClip => self.edit(|e| {
                let (clip, _) = e.project.sequence.locate(e.ui.position);
                e.project.sequence.delete(clip)
            }),
            Hit::Speed(dir) => self.edit(|e| change_speed(e, dir)),
            Hit::SuggestZooms => self.edit(|e| {
                let suggested = zoom::suggest(&e.media.timeline, e.media.duration());
                let found = !suggested.is_empty();
                e.project.zooms = suggested;
                e.timeline.selected_zoom = None;
                if !found {
                    e.say("No clicks to zoom on");
                }
                found
            }),
            Hit::AddZoom => self.edit(add_zoom),
            Hit::Setting(setting, dir) => {
                let zoom = self.timeline.selected_zoom;
                self.edit(|e| {
                    setting.apply(&mut e.project, zoom, dir);
                    true
                });
            }
        }
        self.window.request_redraw();
    }

    /// Applies `change` as one undoable edit when it reports a change.
    fn edit(&mut self, change: impl FnOnce(&mut Self) -> bool) {
        self.flush_session();
        let before = self.project.clone();
        if change(self) {
            self.pointer.before = Some(before);
            self.player.set_duration(self.project.sequence.duration());
            self.commit();
            let at = self.ui.position.min(self.project.sequence.duration());
            self.seek(at);
        }
    }

    /// Records the change since `pointer.before` for undo and saves.
    fn commit(&mut self) {
        if let Some(before) = self.pointer.before.take()
            && before != self.project
        {
            self.history.record(before, &self.project);
            self.save();
        }
    }

    fn undo(&mut self) {
        self.flush_session();
        if self.history.undo(&mut self.project) {
            self.after_history();
        }
    }

    fn redo(&mut self) {
        self.flush_session();
        if self.history.redo(&mut self.project) {
            self.after_history();
        }
    }

    fn after_history(&mut self) {
        // Reload first: the session's items belong to the project before undo.
        self.session.load(&self.project, self.session.at());
        self.player.set_duration(self.project.sequence.duration());
        self.timeline.selected_zoom = None;
        let at = self.ui.position.min(self.project.sequence.duration());
        self.seek(at);
        self.save();
    }

    fn delete(&mut self) {
        if self.session.state.selected().is_some() {
            self.session.state.delete_selected();
        } else if let Some(index) = self.timeline.selected_zoom.take() {
            self.edit(|e| remove_zoom(e, index));
        }
    }

    fn toggle_play(&mut self) {
        if self.player.is_playing() {
            self.player.pause();
            self.paused();
        } else {
            self.flush_session();
            self.player
                .play(&self.project.sequence, &self.project.audio);
        }
        self.window.request_redraw();
    }

    /// Playback stopped: show and edit the annotations at the new position.
    pub(super) fn paused(&mut self) {
        let at = self.player.position();
        self.ui.position = at;
        self.session.load(&self.project, self.source_time(at));
    }

    /// Moves to output time `out`.
    pub(super) fn seek(&mut self, out: u64) {
        self.flush_session();
        let out = out.min(self.project.sequence.duration());
        self.player
            .seek(out, &self.project.sequence, &self.project.audio);
        self.ui.position = out;
        let source = self.source_time(out);
        self.frames.want(source);
        if !self.player.is_playing() {
            self.session.load(&self.project, source);
        }
        self.window.request_redraw();
    }

    /// Stores edited annotations as their own undo step (text typed so far, say).
    pub(super) fn flush_session(&mut self) {
        if !self.session.changed(&self.project) {
            return;
        }
        let before = self.project.clone();
        if self.store_session() {
            self.history.record(before, &self.project);
            self.save();
        }
    }

    /// Pauses playback, if playing, and shows the annotations where it stopped.
    fn stop_playing(&mut self) {
        if self.player.is_playing() {
            self.player.pause();
            self.paused();
        }
    }

    /// Moves edited annotations into the project; returns whether they changed.
    pub(super) fn store_session(&mut self) -> bool {
        let duration = self.media.duration();
        self.session.store(&mut self.project, duration)
    }

    pub(super) fn save(&self) {
        if let Err(err) = self.media.save(&self.project) {
            tracing::warn!("could not save the video project: {err:#}");
        }
    }

    fn save_now(&mut self) {
        self.flush_session();
        self.save();
        self.say("Saved");
    }

    fn export(&mut self, format: Format) {
        if self.is_exporting() {
            return;
        }
        self.stop_playing();
        self.flush_session();
        self.save();
        let job = ExportJob {
            out: export::default_output(&self.media, format),
            media: self.media.clone(),
            project: self.project.clone(),
            format,
        };
        match Export::start(job, self.ui.waker.clone()) {
            Ok(export) => self.ui.export = Some(export),
            Err(err) => self.say(format!("Export failed: {err}")),
        }
    }

    /// Reports a finished export.
    pub(super) fn check_export(&mut self) {
        let Some(result) = self.ui.export.as_mut().and_then(Export::take_result) else {
            return;
        };
        self.ui.export = None;
        match result {
            Ok(path) => {
                crate::capture::cleanup::record_saved(&path);
                record_export(&self.media.dir, &path);
                if let Err(err) = cf_platform::clipboard::set_files(std::slice::from_ref(&path)) {
                    tracing::debug!("could not copy the export: {err}");
                }
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                self.say(format!("Saved {} (copied)", name.unwrap_or_default()));
            }
            Err(err) => {
                tracing::warn!("export failed: {err:#}");
                self.say("Export stopped");
            }
        }
    }
}

fn remove_zoom(editor: &mut VideoEditor, index: usize) -> bool {
    let zooms = &mut editor.project.zooms;
    let found = index < zooms.len();
    if found {
        zooms.remove(index);
    }
    found
}

fn change_speed(editor: &mut VideoEditor, dir: i32) -> bool {
    const SPEEDS: [f32; 7] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];
    let (clip, _) = editor.project.sequence.locate(editor.ui.position);
    let Some(now) = editor.project.sequence.clips().get(clip).map(|c| c.speed) else {
        return false;
    };
    let next = if dir < 0 {
        SPEEDS.iter().rev().find(|s| **s < now - 0.01)
    } else {
        SPEEDS.iter().find(|s| **s > now + 0.01)
    };
    let Some(&speed) = next else {
        return false;
    };
    editor.project.sequence.set_speed(clip, speed);
    true
}

fn add_zoom(editor: &mut VideoEditor) -> bool {
    let at = editor.source_time(editor.ui.position);
    let end = (at + ADDED_ZOOM_MS).min(editor.media.duration());
    if end <= at {
        return false;
    }
    // Follow the pointer when it was logged, else zoom on the middle.
    let target = if editor.media.timeline.cursor.is_empty() {
        let (w, h) = editor.media.video;
        #[allow(clippy::cast_precision_loss)] // video sizes
        ZoomTarget::Point {
            x: w as f32 / 2.0,
            y: h as f32 / 2.0,
        }
    } else {
        ZoomTarget::Cursor
    };
    editor.project.zooms.push(Zoom {
        start: at,
        end,
        scale: zoom::SUGGESTED_SCALE,
        target,
    });
    editor.project.zooms.sort_by_key(|z| z.start);
    editor.timeline.selected_zoom = editor.project.zooms.iter().position(|z| z.start == at);
    true
}

/// The crop between two corners (video pixels), or none when it is too small.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped pixels
fn crop_between(a: (f32, f32), b: (f32, f32), video: (u32, u32)) -> Option<CropRect> {
    #[allow(clippy::cast_precision_loss)] // video sizes
    let clamp = |v: f32, max: u32| v.clamp(0.0, max as f32) as u32;
    let (x0, x1) = (clamp(a.0.min(b.0), video.0), clamp(a.0.max(b.0), video.0));
    let (y0, y1) = (clamp(a.1.min(b.1), video.1), clamp(a.1.max(b.1), video.1));
    (x1 - x0 >= 32 && y1 - y0 >= 32).then(|| CropRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

/// Remembers an export next to the project, so retention deletes it with the project.
fn record_export(dir: &std::path::Path, path: &std::path::Path) {
    use std::io::Write as _;
    let file = dir.join(cf_core::retention::EXPORTS_FILE);
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .and_then(|mut f| writeln!(f, "{}", path.display()));
    if let Err(err) = written {
        tracing::debug!("could not note the export in {}: {err}", file.display());
    }
}
