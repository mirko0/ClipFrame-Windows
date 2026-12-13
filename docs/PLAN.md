# ClipFrame — Architecture & Feature Plan

A fast, low-footprint screenshot tool for Windows 10/11, written in Rust.
Screenshots first (v1); video recording in 2.0, planned in [PLAN-v2.md](PLAN-v2.md).

---

## 1. Guiding principles

1. **Near-zero cost at idle.** When nothing is on screen, ClipFrame is a tray icon and a
   hotkey listener: target **< 10 MB private memory, 0 % CPU**, no GPU device held.
2. **GPU for pixels, CPU for decisions.** Compositing, blur, pixelate, spotlight and
   annotation rendering run on the GPU. The CPU handles input, geometry and encoding.
3. **Event-driven, never polling.** Windows repaint only when state changes. No timers
   ticking while idle.
4. **One renderer.** The on-screen preview and the exported file come from the same GPU
   pipeline, so what you see is exactly what gets saved.
5. **Non-destructive editing.** The original capture is never modified; annotations are a
   vector document flattened only on save/copy.

### Performance budgets (measured in CI benchmarks + manual checks)

| Metric | Target | Measured (M7, release build, 2 × 1080p, RX 580) |
|---|---|---|
| Idle RAM (tray only) | < 10 MB private bytes | **5.9 MB** private (18.6 MB working set incl. shared DLLs) |
| Idle CPU | 0 % (no wakeups) | **0 ms** CPU over 10 s idle |
| Hotkey → frozen overlay visible | < 150 ms | **107 ms** with a running helper; **~400 ms** when the helper starts (GPU init 86–270 ms) ⚠ |
| Editor interaction | 60 fps+, repaint on change only | repaint on change only |
| Copy-to-clipboard after edit | < 100 ms after debounce for a 4K image | ~130 ms encode for 1080p (PNG, fast) |
| RAM with editor open | < 120 MB (4K) | **83 MB** private for a 1080p capture; 57 MB after it closes, 0 once the helper exits |
| Release executable | — | 3.6 MB (before Velopack's HTTP/TLS client) |

The first capture after the helper has exited misses the latency budget: process start,
GPU device creation and the first swap chains dominate. *Keep graphics ready* (default 5 min)
hides it for repeated captures; a pre-started helper at tray start-up is the remaining option.

---

## 2. Tech stack

| Layer | Choice | Notes |
|---|---|---|
| Language | Rust (edition 2024), Cargo workspace | |
| Windowing / event loop | `winit` (used directly) | One event loop for the whole process lifetime; windows created and destroyed on demand. |
| GPU | **Direct3D 11 + Direct2D** via windows-rs (`cf-render`) | Decided in M1 after measuring: ~65–110 ms / ~7 MB to create vs ~230–410 ms / ~150 MB for wgpu on Direct3D 12 (which also never released below ~85 MB). Flip-model swap chain per window. |
| 2D vector rendering | Direct2D | Paths, strokes with dash styles, rounded shapes, gradients, anti-aliasing: everything the annotation tools need. |
| Text | DirectWrite | System fonts, ClearType-quality layout. |
| Effects | Direct2D built-in effects | Gaussian blur, scale (pixelate), blend modes (highlighter = multiply), masks (spotlight), all on the GPU. |
| UI chrome (toolbars, settings, onboarding) | All drawn with Direct2D (decided in M7) | egui was dropped together with wgpu. |
| Screen capture | GDI `BitBlt` in M1 (fast, no start-up cost); Windows.Graphics.Capture / DXGI Duplication later for HDR and video | Same `capture_rect` signature either way. |
| Win32 / WinRT | `windows` crate (windows-rs) | DPI, UI Automation, clipboard, OCR, toasts, registry. |
| Global hotkeys | `global-hotkey` | Integrates with the winit loop. Low-level keyboard hook only as fallback. |
| Tray | `tray-icon` | |
| OCR | `Windows.Media.Ocr` (built into Windows) | No extra model files or RAM; respects installed OS languages. |
| QR / barcodes | `rxing` (Rust port of ZXing) | QR, Data Matrix, Aztec, PDF417, EAN/UPC, Code 128, … |
| Image encoding | `png` (fast preset for clipboard, better preset for files), `image` for JPEG/WebP | Always on a background thread. |
| Config | `serde` + `serde_json`, `%APPDATA%\ClipFrame\config.json` | Portable mode: an empty `portable` file next to the exe keeps everything in `<exe dir>\data`. |
| Logging / profiling | `tracing` + `tracing-appender` (rolling file); `tracy` feature flag for profiling builds | |
| Errors | `thiserror` in library crates, `anyhow` only in the binary | |
| Installer + updates | **Velopack** (Rust SDK) | Single-click branded setup, delta auto-updates, no admin rights needed. Onboarding happens **in-app on first launch** (see §7). |

### GPU lifecycle

- No GPU device until the first capture.
- On hotkey, the screen is captured on a worker thread **in parallel** with device creation.
- After the last window closes, the device is kept for a configurable period (default
  5 min), then dropped. Setting: *"Keep GPU ready"* = never / 5 min / always.
- **Why a helper process:** once a swap chain has been presented, the GPU driver keeps
  ~40–60 MB inside the process even after the device is dropped (AMD RX 580), and recreating
  the device repeatedly creeps upward. So all GPU work runs in a **capture helper process**
  (`clipframe.exe --capture-helper <request>`), never in the tray:
  - The tray finds a running helper through a hidden message-only window
    (`ClipFrame.CaptureHelper`) and posts it the request; if none runs, it starts one. Either
    way it first passes on foreground rights (`AllowSetForegroundWindow`) so the overlay gets
    keyboard focus.
  - The helper re-reads settings on every request, stays alive for the *Keep GPU ready*
    period, then exits (after waiting for unfinished saves). "Repeat last region" survives
    the exit through `%LOCALAPPDATA%\ClipFrame\state.json`.
  - Measured (2 × 1080p, RX 580): tray **5.9 MB** throughout; helper ~59–63 MB while alive;
    hotkey → overlay **~250 ms** with a new helper, **~100–130 ms** with a warm one.

### Crate layout

```
clipframe/
├─ crates/
│  ├─ cf-core/      # pure logic: geometry, document model, config, undo/redo — no Win32, fully unit-testable
│  ├─ cf-platform/  # all unsafe/Win32/WinRT: capture, DPI, UIA, clipboard, OCR, toasts, hotkeys
│  ├─ cf-render/    # D3D11/Direct2D/DirectWrite behind safe types: Gpu, WindowSurface, GpuImage, Canvas
│  ├─ cf-detect/    # QR/barcode (rxing), OCR result parsing, sensitive-data detection (emails, IPs, tokens)
│  └─ cf-app/       # binary: event loop, windows (overlay, editor, settings, onboarding), tray
├─ docs/
└─ installer/       # Velopack config, branding assets
```

Dependency direction: `cf-app → cf-render, cf-platform, cf-detect → cf-core`. `cf-core`
depends on nothing platform-specific.

---

## 3. Capture (v1)

- **Frozen screen.** On hotkey, every monitor is captured first, then the overlay shows
  over the frozen frames. Open menus and tooltips survive.
- **Multi-monitor.** One borderless, topmost, skip-taskbar overlay window per monitor.
  Per-Monitor DPI Awareness v2 in the manifest. Selections can span monitors; the result
  is stitched in physical pixels. Must be tested with mixed scaling (100 % + 150 %).
- **HDR.** HDR monitors are captured as FP16 and tone-mapped to SDR on the GPU.
- **Modes** (default configurable; switch live with keys):
  | Key | Mode |
  |---|---|
  | `F` | Free select (default) |
  | `R` | Rectangle |
  | `W` | Window — z-ordered window rects snapshotted via `EnumWindows` at capture time, so hover is instant |
  | `E` | Element — UI Automation hit-test on hover (background thread; only the newest query is answered). Works in Chromium/Edge/Firefox (DOM elements) and native apps. Scroll wheel walks to the parent element and back. |
  | `C` | Browser content area only (the browser's document element) |
  | `M` | Current monitor |
  | `A` | All monitors |
- **Snapping.** Free select snaps to the window under the pointer on a plain click (no
  drag). The overlay covers the screen, so `ElementFromPoint` would only find the overlay:
  instead the UIA tree of the window under the pointer (from the snapshot) is descended,
  keeping the smallest child containing the point (control view, cached bounding rects,
  1 s UIA timeouts so a hung app can't stall the picker).
- **Selection tools.** Magnifier loupe with pixel coordinates; live size readout;
  color picker (copies hex); resize handles after selecting; arrow keys nudge (Shift = 10 px);
  aspect-ratio lock (Shift while dragging).
- **Repeat last region** (its own hotkey).
- **Delay timer** (3 / 5 / 10 s).
- **Include cursor** toggle.
- **Window capture options.** With/without shadow, keep rounded corners, transparent background.

---

## 4. Editor

### Document model

```
Document
├─ base: captured bitmap (immutable, GPU texture)
├─ crop / canvas padding
├─ spotlight: SpotlightLayer   (one global layer, see below)
└─ items: Vec<Annotation>      (z-ordered, each selectable / movable / restylable)
```

All edits go through command objects → unlimited undo/redo.

### Tools

- Pen / freehand: color, opacity, width, line style (solid, dashed, dotted), smoothing
- Line, arrow (several head styles, curved arrows)
- Rectangle / ellipse: outline, filled, or both; corner radius
- Highlighter (multiply blend, so text stays readable)
- Text with an optional background pill; font, size, color
- **Step counter**: auto-increments; renumbers when a step is deleted or reordered
- **Pixelate / redact**: solid fill or heavy pixelation, flattened on export so it
  can't be reversed. Gaussian blur exists as a style but is labelled "not for sensitive data".
- **Spotlight** (see below)
- Magnify inset (zoomed copy of a region placed elsewhere)
- Crop, add padding/border/background
- Eyedropper, color presets, saved tool styles

### Implementation (M3)

- `cf_core::annotate`: `Document` (annotations + `Edit` undo/redo, step numbers derived from
  order), `EditorState` (tool, style, selection, gestures, text drafts) — all unit-tested.
- The editor window lives in the capture helper and reuses its Direct2D device. The same
  annotation renderer draws on screen (with a view transform) and for export
  (`cf_render::render_to_image`, read back from a CPU-readable bitmap), so the copied/saved
  image matches the screen exactly.
- The toolbar is drawn with Direct2D as well — no UI toolkit in the editor. Its button groups
  wrap onto more rows when the window is narrower than one row (high display scaling); a
  group never splits.
- After an interactive capture the image is delivered (clipboard/save) immediately, then the
  editor opens (`editor.open_after_capture`, default on). Edits re-copy after 300 ms
  (`clipboard.update_on_edit`); Ctrl+C copies, Ctrl+S saves a new file (then overwrites it).
- Keys: V select · P pen · L line · A arrow · R rect · E ellipse · T text · N step ·
  1–8 colour · [ ] thickness · D dash · F fill · O opacity · Ctrl+Z/Y · Delete · Esc
  (M4 tools below).
- Not yet: resize handles on annotations, curved arrows, corner radius, zoom/pan beyond
  fit-to-window, eyedropper, saved styles (later milestones).

### Implementation (M4)

- New items: `Highlight`, `Blur`, `Redact` (pixelate; a solid box when the style is filled),
  `Spotlight` (a hole), `Magnify` (source rect + inset at 2×, placed beside the source and
  kept inside the image; moving it moves only the inset). The crop is a document property
  (`Edit::Crop`, undoable); annotations keep full-image coordinates and the crop only limits
  the view and the export. With the crop tool active the whole image is shown with the
  outside dimmed; Delete removes the crop.
- Rendering layers, bottom to top: image → region effects → the one spotlight dim layer →
  everything else (magnify insets stay bright).
  - Blur: Direct2D Gaussian blur effect over the captured image, clipped to the region.
  - Pixelate: Scale effect down (high-quality cubic) then up (nearest neighbour), so blocks
    align with the image origin. If an effect fails to render, the region is filled solid,
    so a redaction can never show the original pixels.
  - Spotlight: one geometry = image rect *excluding* the winding-mode union of all holes,
    filled once — overlapping holes never double-brighten. Dim strength is
    `editor.spotlight_dim` (percent, default 55).
  - Highlighter: `D2D1_PRIMITIVE_BLEND_MIN` — each channel becomes the darker of ink and
    background, so black text stays black and overlapping strokes don't stack. It keeps its
    own style (yellow by default).
- Keys: H highlighter · X pixelate/redact · B blur · S spotlight · M magnify · C crop.
  Thickness is one cycling toolbar button (`[` `]` still step it); it also sets blur
  strength, pixel size and highlighter width.
- Fixed in M4: a one-point pen/highlighter stroke (the first mouse-down) handed Direct2D an
  empty `AddLines` slice and crashed the helper; single points now draw a dot.
- Not yet: elliptical spotlights and edge feather, padding/border/background, a straight
  highlighter (Shift), a connector line for magnify insets.

### Spotlight: one global dim layer

- A single `SpotlightLayer { dim_opacity, feather, holes: Vec<Shape> }`.
- The dim is one full-canvas quad; spotlights are **holes** in its mask.
- The mask is the **union** of all holes (max-alpha in the shader), so overlapping or
  added spotlights never darken the image further and never double-brighten.
- Dim intensity and edge feather are global settings on the layer; each hole can be a
  rectangle or ellipse and is moved/resized like any other item.
- Removing the last hole removes the dim.

### Clipboard behaviour

- Setting: **auto-copy on capture** (on/off).
- Setting: **update clipboard on edit** (on/off). Re-renders and re-copies after a
  300 ms debounce on a background thread.
- Clipboard formats: PNG + `CF_DIBV5`, so transparency survives in apps that support it.
- Optional "copy file path instead of image".

---

## 5. Smart features (v1)

- **OCR → copy text.** Whole image or a selected region; keeps line breaks.
- **QR / barcode → copy data.** Scanned automatically after capture (background thread).
  When something is found, a chip appears: *Copy* / *Open link* (only for `http(s)` URLs,
  with the URL shown before opening).
- **Auto-redact suggestions.** OCR + regex detect emails, IP addresses, phone numbers and
  token-looking strings; one click adds redact boxes.

### Implementation (M5)

- `cf-detect` (new crate, CPU-only): `codes::scan` (rxing, multi-code, no `image` crate —
  luma is computed from the BGRA capture), `link::web_url` (only plain `http(s)` links
  without whitespace/control characters may be opened), `sensitive::find` (hand-written
  detectors, no regex engine: emails, IPv4/IPv6, 10–19-digit numbers spanning words — 8+
  when they start with `+` — and long letter+digit tokens; tolerant of OCR junk before an
  email).
- `cf_platform::ocr::recognize`: `Windows.Media.Ocr` with the user's profile languages,
  blocking `join()` on a worker thread (COM MTA). Images over the engine's size limit are
  box-shrunk for recognition and positions scaled back. Measured: 6 lines in ~35–100 ms.
- Editor: codes are scanned on a worker thread as soon as it opens; text is read the first
  time it's needed and cached. Workers report through a channel and wake the event loop
  (`HelperEvent::Wake` → `Editors::on_wake`). Found codes appear as chips (bottom-left)
  showing the content, with *Copy* and — for web links only — *Open*.
- Text is read and codes are scanned as soon as the editor opens. With the Select tool,
  dragging across recognised words selects them (highlighted on the image); a popover or
  Ctrl+C copies the selection. Clicking a detected code (dashed outline) opens a popover with
  *Open link* / *Copy link*, or *Copy value* for non-link content. Annotations under the
  pointer still take priority. (This replaced the bottom-left code chips and the *Text*
  toolbar button.)
- Ctrl+Shift+T copies all the text inside the crop. *Hide* (Ctrl+Shift+R) adds solid
  redactions for everything sensitive as **one** undoable step (`Edit::Batch`).
- Ctrl+Shift+C was the first choice for copying text, but other tools commonly register it
  globally (it was taken on the dev machine), so text uses Ctrl+Shift+T.
- Not yet: OCR of a selected region only, QR/barcode chips in the overlay before the
  editor opens, per-kind toggles for auto-redact, non-Latin scripts beyond what the
  installed Windows OCR languages read.

---

## 6. Workflow

- **After-capture action**: open editor / copy only / save silently (configurable).
- **Save location**: folder picker, filename template (`{date}`, `{time}`, `{app}`,
  `{title}`, `{n}`), optional date subfolders, format (PNG/JPEG/WebP) and quality.
- **Toast notification** with *Open* / *Edit* / *Show in folder* actions.
- **Pin to screen**: floating always-on-top image, click-through toggle, opacity.
- **Drag & drop out of the editor** as a file into other apps.
- **Capture history** panel (thumbnails stored on disk, never kept in RAM).
- Tray app, start on login, single instance.
- PrintScreen takeover: detect Windows' "Use Print screen to open screen capture"
  setting (`HKCU\Control Panel\Keyboard\PrintScreenKeyForSnippingEnabled`) and offer to
  disable it when the user binds PrintScreen.

### Implementation (M6)

- **File names** (`cf_core::naming`): `output.file_name` template with `{date}` `{time}`
  `{year}` … `{second}` `{app}` `{title}` `{n}`, `output.date_folders` (`YYYY-MM`). Names are
  sanitised (reserved characters, device names, trailing dots, 120-char stems). `{app}` and
  `{title}` come from the foreground window when the capture is requested
  (`cf_platform::foreground`). Editor "Save" and drag-out use the same template.
- **Toasts** (`cf_platform::toast`, `notifications.toast`): shown only when the editor
  doesn't open. "Capture saved" (with *Open* / *Show in folder*) or "Copied to the
  clipboard", with the capture as an inline image. Buttons use protocol activation with
  `file:` URIs, so they work after the helper exits and need no COM activator. The
  unpackaged app registers `HKCU\Software\Classes\AppUserModelId\ClipFrame.App`
  (DisplayName + IconUri → `%LOCALAPPDATA%\ClipFrame\icon.png`).
- **WinRT and COM**: OCR and toasts must not init/uninit COM per call — windows-rs caches
  activation factories process-wide and crashed on reuse after the apartment was torn down.
  `cf_platform::com::keep_mta` keeps one MTA alive (`CoIncrementMTAUsage`).
- **History** (`history.keep`, default 20; 0 = off): every capture is also written to
  `%LOCALAPPDATA%\ClipFrame\history` (named by time, pruned to `keep`, never held in RAM).
  The tray's *Recent captures* submenu is rebuilt from the folder right before the menu
  opens (tray-icon sends the click event synchronously first) and shows time and size (read
  from the PNG header). Picking one sends `CaptureRequest::OpenRecent(n)` (codes 100+n) to
  the helper, which decodes it into the editor on the monitor under the pointer.
- **Pin to screen** (editor *Pin*, Ctrl+P): the edited image opens in a borderless,
  always-on-top window exactly where it was captured; drag to move, wheel to zoom
  (0.1–4×), Ctrl+C copies, Esc or double-click closes. Pins live in the helper and keep it
  running.
- **Drag out** (editor *Drag*): writes the edited PNG to `%TEMP%\ClipFrame\drag` (cleaned
  after 10 min) and starts an OLE drag with the file's shell data object
  (`SHBindToParent` → `IShellFolder::GetUIObjectOf`, which carries `CF_HDROP`;
  `SHCreateDataObject` did not, so drop targets rejected it).
- Not yet: JPEG/WebP output, pin opacity and click-through (needs a composition swap
  chain), a history panel with thumbnails (tray menu only for now), PrintScreen takeover.

---

## 7. Installer & onboarding

- **Velopack** builds a branded single-click `Setup.exe` (custom splash, no admin
  rights, per-user install) and handles **delta auto-updates**.
- **Onboarding runs in-app on first launch** rather than inside the installer, so the
  same screens can be reopened later from Settings → "Run setup again".
  1. Welcome
  2. Pick capture hotkey (+ PrintScreen takeover offer)
  3. Save folder & filename template
  4. Clipboard toggles (auto-copy, update on edit)
  5. Default capture mode
  6. Start with Windows
  7. Short interactive tutorial: take your first capture
- Later: winget manifest, optional MSI for enterprise.

### Implementation (M7)

- **Settings window and first-run setup** (`cf-app/src/prefs`): Direct2D like the editor (no
  UI toolkit), in the capture helper, opened by tray *Settings…* or on first start
  (`state.json` `onboarded`). One page model (`prefs/model.rs`) binds rows to config fields
  (toggle, ‹ › choice, shortcut recorder, text, folder picker) and serves both the sidebar
  settings and the 7-step setup. Every change is saved at once; the helper then posts
  "reload" to the tray's own message window (`ipc::Channel::Tray`), which re-registers the
  global hotkeys. The shortcut recorder maps winit physical keys through
  `Key::from_code_name` (W3C code names). While it records, the tray releases its global
  hotkeys (codes 3/4 on `ipc::Channel::Tray`), so pressing the current shortcut reaches the
  recorder instead of starting a capture; closing the window resumes them. *Start with Windows* writes the per-user `Run` key
  (`cf_platform::startup`); the folder picker is the standard `IFileOpenDialog`.
- **Installer and updates** (Velopack, `cf-app/src/updates.rs`): `handle_install_hooks()`
  runs first in `main` (uninstall removes the Run entry; the shortcut gets ClipFrame's
  AppUserModelID so toasts are attributed to it). Installed copies check
  `updates.repo` (a GitHub repository URL) once at tray start-up on a worker thread —
  no periodic timer — download in the background and offer *Restart to install* in the tray.
  `installer/package.ps1` builds Setup.exe with `vpk`; `installer/make_icon.py` generates
  the placeholder icon (also embedded in the exe).
- **Pack id `ClipFrameApp`**, not `ClipFrame`: Velopack installs to
  `%LocalAppData%\<packId>` and uninstall deletes that folder, while
  `%LocalAppData%\ClipFrame` holds the user's logs, history and state.
- **Quit before uninstall/update**: Velopack's own check didn't see the running tray and
  helper, so uninstall left the in-use exe behind. The before-uninstall and before-update
  hooks now post *quit* to both (`ipc::Channel::Tray` code 2, `CaptureRequest::Quit`) and
  wait up to 5 s for their message windows to disappear.
- Verified on this machine: one-click install (3 s) → Start-menu and desktop shortcuts,
  app starts with first-run setup; uninstall (6 s) → shortcuts, install folder, registry
  keys and Run entry removed, user data kept. `vpk` must match the `velopack` crate version
  (both `1.3.39-g8d2844f`).
- **Publishing**: pushing a tag `vX.Y.Z` (matching `Cargo.toml`) runs
  `.github/workflows/release.yml` on GitHub Actions: tests, installs the `vpk` version that
  matches the `velopack` crate in `Cargo.lock`, downloads the previous release (so updates
  are deltas), runs `installer/package.ps1` and publishes the GitHub release.
- Releases and updates come from https://github.com/mirko0/ClipFrame-Windows
  (`updates.repo` default, `cf_core::config::RELEASES_REPO`).
- Not yet: code signing (SmartScreen warns about unsigned installers), a published
  release and an end-to-end update test, winget manifest.

---

## 8. Milestones

| # | Milestone | Content |
|---|---|---|
| M0 ✅ | Skeleton | Workspace, lints, CI, tray, hotkey, config, logging |
| M1 ✅ | Capture | Frozen multi-monitor overlay, free/rect/monitor modes, loupe, save + clipboard |
| M2 ✅ | Window & element modes | EnumWindows snapshot, UIA element hit-testing, browser content area |
| M3 ✅ | Editor core | Document model, undo/redo, pen/line/arrow/shapes/text, Direct2D rendering, export |
| M4 ✅ | Effects | Pixelate/redact, blur, highlighter, global spotlight layer, magnify inset, crop |
| M5 ✅ | Smart | OCR copy, QR/barcode chips, auto-redact suggestions |
| M6 ✅ | Workflow | Toasts, pin to screen, history, drag-out, filename templates |
| M7 ✅ | Ship | Velopack installer, onboarding, auto-update, performance pass vs budgets |
| 2.0 | Video | Screen recording and video editor — see [PLAN-v2.md](PLAN-v2.md) (milestones M8–M14) |

---

## 9. Risks / open questions

- **Helper hand-off race:** a request posted in the instant between the helper deciding to
  exit and destroying its message window is lost (the user presses the hotkey again).
  Rare (sub-millisecond window); fix if it ever shows up in practice.
- **Settings/onboarding UI toolkit**: decided in M7 — Direct2D, like the editor.
- **UIA latency** in heavy pages: hit-tests can take tens of ms. They run on a background
  thread and stale queries are dropped; a per-capture element cache is still open.
- **Chromium accessibility** switches on at the first UIA query, so the very first hover
  in a browser may only find the window; the document lookup retries once.
- **HDR monitors**: GDI capture returns the SDR-mapped image; switch to
  Windows.Graphics.Capture with tone-mapping when HDR support is added.
- **Controlled Folder Access** (Windows ransomware protection) can block saving into
  Pictures; ClipFrame falls back to `%LOCALAPPDATA%\ClipFrame\captures` and logs how to
  allow it. Onboarding (M7) should detect this and explain it.
