# ClipFrame 2.0 — Screen Recording Plan

Phase 2 adds screen recording and a video editor to ClipFrame, built on the same principles
as v1 ([PLAN.md](PLAN.md)): nothing running at idle, GPU for pixels, non-destructive
editing, and one renderer for the preview and the exported file.
[CONVENTIONS.md](CONVENTIONS.md) applies unchanged.

**2.0 scope**
- **What to record:** a region, a window or a monitor.
- **Audio:** system sound and microphone, each with its own toggle. That allows no audio,
  system only, microphone only, or both.
- **While recording:** pause and resume, clicks and keystrokes shown on the video, a
  webcam bubble, and drawing on screen.
- **Afterwards:** a full video editor. It exports MP4 and GIF.

---

## 1. Principles for video

1. **Idle stays as it is.** The tray process gains no new code paths at idle, and Media
   Foundation, WASAPI and the camera are loaded only in the recorder process. The target is
   still < 10 MB and 0 % CPU.
2. **Record raw, compose later.** The recording keeps every source separately:
   - the screen, without the cursor;
   - the cursor;
   - system audio;
   - the microphone;
   - the webcam;
   - clicks, keys and drawings.

   The editor composites them. Clicks, keys, the webcam bubble and drawings can therefore
   be moved, restyled or removed after recording, the same way screenshot annotations
   work.
3. **Hardware first.** Video is encoded with the GPU's H.264 encoder (HEVC where
   available), through Media Foundation. It falls back to Microsoft's software H.264
   encoder on machines without one (for example VMs).
4. **Crash-safe.** Recordings are written as fragmented MP4, so a crash or power loss
   loses at most the last second.
5. **What you see is what you get.** The editor preview and the export use the same GPU
   compositor (Direct2D on D3D11), as the screenshot editor does.

### Performance budgets

| Metric | Target |
|---|---|
| Idle (tray) | unchanged: < 10 MB private, 0 % CPU |
| Region chosen → recording starts | < 300 ms (after the optional 3-2-1 countdown) |
| Recording 1080p60, hardware encoder | < 5 % CPU, recorder < 200 MB RAM, < 0.5 % dropped frames |
| Recording 4K60 | hardware HEVC/H.264 where the GPU supports it; otherwise 30 fps |
| Audio/video drift | < 1 frame over 60 minutes |
| Editor seek (1080p) | < 100 ms to a new frame on screen |
| Export, hardware encoder | faster than real time for 1080p |

---

## 2. Processes

Recording runs in its own **recorder process**, `clipframe.exe --recorder <request>`. This
follows the screenshot helper's pattern from PLAN.md §2:
- A crash while recording never takes down the tray or an open screenshot editor.
- The recorder's memory is returned to the system as soon as recording ends.

**Recording flow**
1. **Choose.** The record hotkey (default `Shift+PrintScreen`, which can be changed) starts
   the capture helper's overlay in **Record mode**.
   - Picking works as for screenshots: region, window or monitor.
   - The screen is **live, not frozen**, so the user can see what will move.
   - A start bar appears beside the selection: mic, system audio, webcam and
     clicks/keys toggles, plus **Record**.
2. **Hand-off.** The helper starts the recorder with the chosen target. It passes
   foreground rights so the recording bar can take focus.
3. **Record.** The recorder shows:
   - a small **recording bar**: timer, pause, stop, cancel, the audio toggles, draw and
     webcam;
   - a thin frame around the region.

   Both are excluded from the recording with `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`.
4. **Stop.** The recorder finishes the files. The **video editor** then opens on the
   recording, in the capture helper, which already owns the GPU and the editor windows.
   The recorder exits.

**Hotkeys while recording:** stop, pause/resume and draw on/off. They are registered only
while a recording runs.

---

## 3. Recording

### Screen

- **Windows.Graphics.Capture (WGC).**
  - A `GraphicsCaptureItem` is created with `CreateForMonitor` or `CreateForWindow`.
  - Frames come from a free-threaded `Direct3D11CaptureFramePool` on the recorder's own
    D3D11 device.
  - Settings: `IsCursorCaptureEnabled = false`, because the cursor is a separate track,
    and `IsBorderRequired = false` where the OS allows it.
- **Region** recording captures the region's monitor and crops on the GPU
  (`CopySubresourceRegion`).
  - In 2.0 a region stays on one monitor. Spanning monitors is in §8.
  - Odd sizes are rounded up to even numbers for the encoder.
- **Window** recording follows the window as it moves.
  - If the window is resized, the size is fixed at the start and later frames are fitted
    into it (letterboxed). Changing the video size mid-file is not supported.
- **Frame timing.** WGC sends frames only when something changes, so the file has a
  variable frame rate. Each frame keeps its QueryPerformanceCounter (QPC) timestamp, and
  frames come at most at the chosen rate (30 or 60 fps). When the screen is still, no
  frames are encoded, which keeps CPU use and file size small.
- **Colour conversion.** BGRA frames become NV12 on the GPU (`ID3D11VideoProcessor`), so
  the encoder never reads pixels on the CPU.

### Cursor
- Each frame samples `GetCursorInfo` (position, shape handle, visibility).
- The cursor's position is converted to video coordinates.
- Each new shape is saved once, as a PNG with its hotspot.

Recording the cursor separately lets the editor hide it, enlarge it, smooth its movement
or zoom to follow it.

### Audio (WASAPI)
- **System:** shared-mode loopback on the default render device (`AUDCLNT_STREAMFLAGS_LOOPBACK`).
- **Microphone:** shared-mode capture on the chosen input device.
- Each source has its own toggle and its own track, so the editor can change their
  volumes separately.
- **Muting on the bar** writes silence instead of closing the stream, which keeps
  timestamps continuous.
- Loopback delivers no packets while nothing plays. The gaps are filled with silence from
  the QPC clock.
- Both tracks are encoded as AAC.

### Webcam
- **Capture:** the chosen camera is read through Media Foundation (`IMFSourceReader`,
  720p) and saved as its own H.264 track.
- **On-screen preview:** a round, draggable bubble that is excluded from the recording.
  Where it sits on screen becomes its starting position in the editor.

### Clicks and keys
- **Hooks:** low-level mouse and keyboard hooks (`WH_MOUSE_LL`, `WH_KEYBOARD_LL`) run on
  their own thread, as the Win+Shift+S takeover does. Each event is logged with its QPC
  time.
- **Privacy, by default:**
  - Keystrokes typed into password fields (UI Automation `IsPassword`) are logged as `•`.
  - The keys overlay defaults to *shortcuts only*: combinations with Ctrl, Alt or Win, and
    keys like Enter and Esc. *All keys* is opt-in.
  - The key log stays inside the recording folder.

### Drawing while recording
- Draw mode (from the bar or its hotkey) puts a transparent, click-catching layer over the
  region. Pen and arrow marks fade after a chosen delay.
- The layer is **excluded from capture**. Strokes are stored as timed vector events and
  drawn by the editor, so they can be edited afterwards.

### Pause and resume
- Pausing stops sending frames and audio to the writers and records the pause interval.
- Timestamps written after a pause have all paused time subtracted, so the files play
  without gaps.
- The pause list is kept so the editor can mark the joins.

### Clock and sync
Every source is timestamped with QPC, relative to the moment recording started.
- **Audio:** device positions are mapped to QPC using `IAudioCaptureClient`'s QPC
  position.
- **Video:** WGC's `SystemRelativeTime` is already QPC-based.

---

## 4. The recording on disk

Each recording is a folder, `<captures>\Recordings\<template>.cfrec\`:

| File | Contents |
|---|---|
| `screen.mp4` | Fragmented MP4: H.264/HEVC with a variable frame rate and no cursor, at high bitrate (an editing master) |
| `system.m4a`, `mic.m4a` | AAC, one file per enabled source |
| `webcam.mp4` | H.264, when the webcam was on |
| `cursor/` | Cursor shapes (PNG and hotspot) |
| `timeline.json` | Cursor samples, clicks, keys, strokes, pauses, the start QPC, devices and the app version |
| `project.json` | The editor's document; absent until the first edit |
| `thumb.png` | For the main window's history |

The `.cfrec` folder is the **editable original**. Exports are written beside it as `.mp4`
or `.gif` files named with the existing filename template.

Retention (*Delete old captures*) treats a `.cfrec` folder as one capture. Exports it
created are deleted with it.

---

## 5. Video editor

The video editor opens in the capture helper, next to the screenshot editor, and shares
its look (Floating Islands or Studio Dock), toolbar, style panel, presets and undo model.

**Playback**
- Decoding uses Media Foundation with DXVA (`IMFSourceReader` on the helper's D3D11
  device), so frames arrive as GPU textures.
- The compositor draws, in order: screen, cursor, webcam bubble, annotations, clicks,
  keys and drawings.
- Audio plays through WASAPI, with the video following the audio clock.
- Scrubbing seeks to the nearest keyframe, then decodes forward. Thumbnails along the
  timeline are made in the background.

**Document model** (in `cf-core`, pure and unit-tested)
- A `VideoDocument` is a list of **clips** (source ranges with a speed) and of **tracks**
  of timed items, each with a start and end time.
- Undo and redo reuse the `Document` merge and seal logic.

**Tools**

| Area | Tools |
|---|---|
| Timeline | Trim start/end, split, cut a section, delete; speed per clip (0.25×–4×); snapping to clicks and pauses |
| Frame | Crop, canvas padding and background (for social formats), output size presets |
| Annotations | Every screenshot tool (arrows, shapes, text, steps, highlight, blur, pixelate, spotlight, magnify), each with a time range and fade in/out |
| Zoom | Zoom-and-pan segments that follow the cursor or a fixed rectangle; "auto-zoom on clicks" suggestions |
| Cursor | Show/hide, size, smoothing, click ripples (style, colour) |
| Keys | Position, size and style of the keystroke overlay, and which keys it shows |
| Webcam | Position, size, shape (circle or rounded rectangle), border; on/off per section |
| Audio | Volume and mute per track (system, mic), fade in/out, waveform display; mixed at export |
| Drawings | Recorded strokes as an editable track: restyle, retime, delete |

**Export** (on a background thread, with progress and cancel)
- **MP4:** H.264 (or HEVC) with AAC.
  - The compositor renders each output frame to a texture, which is converted to NV12 and
    encoded in hardware.
  - Presets: *Original*, *1080p*, *720p*, *Small file*.
- **GIF:**
  - Frame rate (10/15/20 fps) and width can be set.
  - Colours are reduced to a palette with the `color_quant` crate (NeuQuant, MIT) and
    written with the `gif` crate. GPL tools such as imagequant and gifski are excluded by
    their licences.
  - The settings panel estimates the file size.
- **Copy:** the exported file goes on the clipboard (as a file drop) and opens in the
  existing toast with *Open*, *Show in folder* and *Edit*.

---

## 6. Crates

| Crate | Adds |
|---|---|
| `cf-core` | `record` (request, toggles, timeline events, pause maths, clock mapping), `video` (VideoDocument, clips, tracks, timing, edit operations, export settings); all pure and unit-tested |
| `cf-platform` | `wgc` (capture items, frame pool), `audio` (WASAPI loopback, mic, devices), `camera` (MF source reader), `hooks` (mouse and keyboard event log), `display_affinity` |
| `cf-render` | `video` (MF sink writer, hardware encoder through the DXGI device manager, NV12 video processor, MF decoder to textures), `gif` encoding |
| `cf-app` | `recorder` (process, bar, frame, draw layer, webcam bubble), `video_editor` (windows, timeline view, tools, export), Settings → Recording page, history rows for recordings |

New `windows` crate features: `Graphics_Capture`, `Win32_Media_MediaFoundation`,
`Win32_Media_Audio`, `Win32_System_WinRT_Graphics_Capture`. Following the existing rules,
all of their `unsafe` code stays in `cf-platform` and `cf-render`.

**Settings → Recording**
- Frame rate: 30 or 60.
- Quality: *Standard*, *High* or *Lossless-ish*.
- Encoder: Auto, H.264 or HEVC.
- Microphone and camera devices.
- Default toggles.
- Countdown: off or 3 s.
- Keys overlay: *shortcuts only* or *all keys*.
- Hotkeys: record, stop, pause, draw.
- After stop: *open editor* or *save MP4 straight away*.
- A disk-space warning when less than 2 GB is free.

---

## 7. Milestones

Each milestone ships as a **preview** on a separate Velopack `beta` channel, with Recording
switched on under *Settings → Recording (preview)*. The stable channel stays on 0.1.x until
2.0.

| # | Milestone | Content |
|---|---|---|
| M8 | Recording core | Recorder process, Record mode in the overlay (live screen), WGC monitor/window/region capture, GPU crop and NV12, hardware H.264 fragmented MP4, recording bar and frame excluded from capture, start/stop hotkey, saves a plain MP4 (no editor yet) |
| M9 | Audio and pause | WASAPI system loopback and mic as separate AAC tracks with toggles, device choice, sync on QPC, pause/resume, countdown, disk-space check |
| M10 | Live layers | Cursor track, click and key logging (privacy rules), webcam capture and bubble, draw-while-recording layer, `.cfrec` folder and `timeline.json` |
| M11 | Video editor core | MF decode to textures, player with audio, timeline (trim, split, cut, speed), compositor for the cursor, clicks, keys, webcam and drawings, MP4 export |
| M12 | Editor tools | Timed annotations (all screenshot tools), zoom-and-pan and auto-zoom suggestions, crop and canvas, audio volumes and fades, waveform |
| M13 | GIF and workflow | GIF export with size estimate, clipboard, toast, history rows and thumbnails, retention, Settings → Recording, onboarding page for recording |
| M14 | Ship 2.0 | Performance pass against §1, long-run tests (60 min, sleep/resume, device unplugged, monitor changes), docs, then **2.0.0** on the stable channel |

### Progress and deviations

- **M8: done.** Differences from the plan above:
  - Region picking uses the frozen overlay (as for screenshots), not a live screen.
  - The pointer is drawn into the frames by WGC (`IsCursorCaptureEnabled`); a cursor
    track for the editor comes with M10.
  - WGC capture and the encoder live in `cf-render::video` (they need the D3D11 device),
    not `cf-platform`.
  - Frames go to the encoder as RGB32 D3D11 surfaces (the encoder converts to NV12 on
    the GPU); a system-memory copy is the fallback.
  - Window recording records the window's area when recording starts; following a moving
    window is not done yet.
- **M9: done.**
  - System sound and microphone are both written to the video's audio track (mixed) and
    as `system.m4a` / `mic.m4a` in the project folder, for the editor.
  - Toggling a source on the bar mutes it (silence is recorded), so tracks stay in sync.
  - The microphone is chosen in *Settings → Video & sound*; the Recording settings are
    on by default (no separate preview channel or switch).
  - HEVC falls back to H.264 when the PC has no HEVC encoder that accepts the frames.
  - Recording refuses to start with less than 500 MB free.
- **M10: coded, not yet tested on Windows.**
  - The pointer stays baked into the screen video by WGC; its positions are logged (about
    60 Hz) for zooms instead of a separate cursor track. No `cursor/` shapes folder, and
    the editor's *Cursor* tools (size, smoothing, hide) are not in 2.0.
  - Projects live in `<captures>\.clipframe\<name>.cfrec\` (a hidden folder beside the
    captures); the MP4 the user sees is a hard link (or copy) of `screen.mp4`, or the
    composited export when the recording has layers and *Just save* is chosen.
  - Input hooks come from `cf-platform::input_log`; UI Automation's password check runs
    on the collecting thread, never the hook thread. An unknown answer counts as a
    password.
  - Drawing: one pen (red, 5 px); no arrows while recording. Strokes fade after the
    *Drawings fade* setting (0 keeps them) and are stored in `timeline.json`.
  - The webcam is encoded by the recorder from CPU frames (`Mp4Writer::write_pixels`)
    into `webcam.mp4`; the bubble's moves and hidden spans are logged.
  - Settings: a new *Overlays* page (clicks, keys mode, draw shortcut, drawing fade,
    webcam, camera). The draw shortcut is registered by the tray only while recording.
  - On stop: `timeline.json`, `thumb.png`, a history entry (the thumbnail PNG plus a
    `.cfrec` text link to the project), then the editor or the saved MP4 with toast and a
    file drop on the clipboard.
- **M11 + M12: coded, not yet tested on Windows.**
  - Decoding is CPU-side (`IMFSourceReader` to BGRA on a worker, newest request wins) and
    uploaded to a texture; DXVA-to-texture decoding was not needed for editing sizes and
    is left for later if profiling asks for it. Timeline thumbnails are not drawn; the
    clip row shows the waveform instead.
  - The picture follows a wall clock and the sound plays from the same moment (WASAPI
    shared mode); they are not locked to each other.
  - The document is `cf_core::video::Project` (sequence of clips, timed annotations,
    zooms, frame, overlays, audio mix, export settings) in `project.json`; undo is a
    snapshot history of the whole project, not the screenshot `Document`'s edit log.
  - Annotations: the screenshot editor's tools minus crop/OCR (select, arrow, rectangle,
    ellipse, line, text, step, pen, highlighter, blur, spotlight). Each new annotation
    shows for 3 s from the play position; its ends are dragged on the timeline.
  - Not in 2.0: snapping to clicks and pauses, cutting a section in one gesture (split
    twice and delete), per-section webcam on/off, restyling or retiming recorded strokes,
    choosing which keys the overlay shows after recording, cursor smoothing, timeline
    zoom/scroll for long recordings.
  - Speed changes play sound at the changed pitch (nearest-sample resampling).
  - Export renders each frame with Direct2D offscreen, reads it back and encodes it from
    CPU memory (H.264 + AAC); HEVC export is not offered.
- **M13: coded, not yet tested on Windows.**
  - GIF: `gif` + `color_quant` (NeuQuant); unchanged frames are merged, changed areas only
    are written. The estimate is shown on the GIF button.
  - Exports are copied to the clipboard as a file and noted in the project's
    `exports.txt`; the editor shows "Saved …" instead of a toast.
  - Retention: a `.cfrec` folder expires as one capture with the exports it lists; saved
    MP4/GIF files count as captures.
  - Onboarding: a *Screen recording* step (shortcut, microphone, after stopping).
- **M14: in progress.** Version set to 2.0.0; live testing per
  [2.0-TESTING.md](2.0-TESTING.md) before release.

---

## 8. Risks and open questions

- **Minimum Windows version.**
  - Hiding the yellow capture border (`IsBorderRequired = false`) needs Windows 11, or the
    access request in Windows 10 20348+.
  - `WDA_EXCLUDEFROMCAPTURE` needs Windows 10 2004.
  - Proposal: recording requires **Windows 10 2004+**; on Windows 10 the border stays.
- **Regions spanning monitors.** This needs one frame pool per monitor and a GPU composite
  with mixed DPI. Planned for 2.x.
- **HDR monitors.** WGC can deliver FP16 frames. 2.0 tone-maps them to SDR on the GPU;
  HDR video output is out of scope.
- **Protected content.** DRM video and some apps record as black. This is expected, and
  documented.
- **No hardware encoder.** VMs, old GPUs and the Remote Desktop session fall back to the
  software encoder at 30 fps. The recording bar shows a hint when the encoder cannot keep
  up.
- **Audio device changes.** If the default device changes or a microphone is unplugged
  mid-recording, the stream reopens on the new default and the gap is filled with silence.
- **Keystroke privacy.** Logging keys is sensitive:
  - opt-in for *all keys*;
  - password fields masked;
  - nothing leaves the recording folder.
- **Antivirus heuristics.** Low-level hooks combined with screen capture can draw
  attention. The hooks are installed only while recording and removed straight after.
- **Editor scope.** The full editor is the largest part of 2.0. M11 alone must already
  give a useful trim-and-export flow, so a preview build is valuable even if M12 runs long.
