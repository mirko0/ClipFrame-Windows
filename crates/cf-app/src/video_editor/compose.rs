//! Draws one output frame of a recording: the screen (cropped, zoomed, framed) and every
//! layer over it. Shared by the editor's preview and by export, so both show the same.

use cf_core::annotate::{Annotation, EditorState, Shape};
use cf_core::record::timeline::Timeline;
use cf_core::video::{Project, WebcamShape, layout, overlay, zoom};
use cf_render::{Canvas, Color, GpuImage, ImageMask, LineDash, RectF, Stroke};

use crate::editor::render;

/// What a frame is drawn from.
pub struct Scene<'a> {
    pub project: &'a Project,
    pub timeline: &'a Timeline,
    /// Screen video size.
    pub video: (u32, u32),
    /// Draw the timed annotations (off while the editor shows them for editing).
    pub annotations: bool,
}

/// Decoded pictures for one moment.
pub struct Frames<'a> {
    pub screen: &'a GpuImage,
    /// The webcam picture and its size, when there is one.
    pub webcam: Option<(&'a GpuImage, (u32, u32))>,
}

/// How the video maps into the output: `out = (p - src.xy) * k + dest.xy`.
#[derive(Debug, Clone, Copy)]
struct Mapping {
    src: RectF,
    dest: RectF,
}

impl Mapping {
    fn k(self) -> f32 {
        self.dest.w / self.src.w.max(1.0)
    }

    fn apply(self, canvas: &Canvas<'_>) {
        let k = self.k();
        canvas.set_transform(
            k,
            (self.dest.x - self.src.x * k, self.dest.y - self.src.y * k),
        );
    }

    fn point(self, p: (f32, f32)) -> (f32, f32) {
        let k = self.k();
        (
            self.dest.x + (p.0 - self.src.x) * k,
            self.dest.y + (p.1 - self.src.y) * k,
        )
    }
}

/// Where the video shows inside `into` (the whole output), and the crop it shows.
#[allow(clippy::cast_precision_loss)] // pixel sizes
fn frame_mapping(scene: &Scene<'_>, into: RectF) -> Mapping {
    let crop = layout::crop_of(scene.video, scene.project.frame.crop);
    let canvas = layout::canvas_size(scene.video, &scene.project.frame);
    let s = into.w / (canvas.0.max(1) as f32);
    let pad = scene.project.frame.padding as f32 * s;
    Mapping {
        src: RectF::new(crop.x as f32, crop.y as f32, crop.w as f32, crop.h as f32),
        dest: RectF::new(
            into.x + pad,
            into.y + pad,
            crop.w as f32 * s,
            crop.h as f32 * s,
        ),
    }
}

/// The frame mapping narrowed to the zoom at source time `t`.
#[allow(clippy::cast_precision_loss)] // pixel sizes
fn zoom_mapping(scene: &Scene<'_>, frame: Mapping, t: u64) -> Mapping {
    let size = (scene.video.0 as f32, scene.video.1 as f32);
    let view = zoom::view_at(&scene.project.zooms, t, scene.timeline, size);
    if view.w >= size.0 - 0.5 && view.h >= size.1 - 0.5 {
        return frame;
    }
    // Zoom inside the crop: same aspect as the crop, at most as large, kept inside it.
    let crop = frame.src;
    let scale = (size.0 / view.w.max(1.0)).max(1.0);
    let (width, height) = (crop.w / scale, crop.h / scale);
    let centre = (view.x + view.w / 2.0, view.y + view.h / 2.0);
    let left = (centre.0 - width / 2.0).clamp(crop.x, crop.right() - width);
    let top = (centre.1 - height / 2.0).clamp(crop.y, crop.bottom() - height);
    Mapping {
        src: RectF::new(left, top, width, height),
        dest: frame.dest,
    }
}

/// How screen-video pixels map into the window at source time `t` when the output fills
/// `into`: `window = video × scale + offset`, and the rectangle the video shows in.
pub fn video_transform(scene: &Scene<'_>, into: RectF, t: u64) -> (f32, (f32, f32), RectF) {
    let view = zoom_mapping(scene, frame_mapping(scene, into), t);
    let k = view.k();
    (
        k,
        (view.dest.x - view.src.x * k, view.dest.y - view.src.y * k),
        view.dest,
    )
}

/// Draws the frame at source time `t` into `into` (the output's rectangle on `canvas`;
/// the canvas transform must be the identity).
#[allow(clippy::cast_precision_loss)] // pixel sizes
pub fn paint(canvas: &Canvas<'_>, scene: &Scene<'_>, frames: &Frames<'_>, t: u64, into: RectF) {
    let frame = &scene.project.frame;
    canvas.fill_rect(into, rgb(frame.background));
    let outer = frame_mapping(scene, into);
    let view = zoom_mapping(scene, outer, t);
    let radius = if frame.padding > 0 {
        frame.radius as f32 * outer.k()
    } else {
        0.0
    };
    let mask = if radius > 0.0 {
        ImageMask::Rounded(radius)
    } else {
        ImageMask::None
    };
    canvas.draw_image_masked(frames.screen, view.dest, Some(view.src), mask, 1.0);
    canvas.push_clip(view.dest);
    view.apply(canvas);
    layers_in_video(canvas, scene, frames.screen, t, view.k());
    canvas.reset_transform();
    canvas.pop_clip();
    if let Some(webcam) = frames.webcam {
        webcam_bubble(canvas, scene, webcam, t, outer);
    }
    if scene.project.overlays.keys {
        keys(canvas, scene, t, outer);
    }
}

/// The layers that move with the screen (zoomed with it): drawings, clicks, annotations.
fn layers_in_video(canvas: &Canvas<'_>, scene: &Scene<'_>, screen: &GpuImage, t: u64, k: f32) {
    let overlays = &scene.project.overlays;
    if overlays.strokes {
        for stroke in &scene.timeline.strokes {
            let opacity = stroke.opacity_at(t, overlays.stroke_fade_ms);
            if opacity <= 0.0 {
                continue;
            }
            let points: Vec<(f32, f32)> = stroke
                .points
                .iter()
                .filter(|p| p.t <= t)
                .map(|p| (p.x, p.y))
                .collect();
            let pen = Stroke {
                width: stroke.width,
                color: with_alpha(rgb(stroke.color), opacity),
                dash: LineDash::Solid,
            };
            canvas.stroke_polyline(&points, &pen);
        }
    }
    if overlays.clicks {
        for (click, progress) in overlay::ripples(&scene.timeline.clicks, t) {
            ripple(
                canvas,
                (click.x, click.y),
                progress,
                overlays.click_color,
                k,
            );
        }
    }
    if scene.annotations {
        annotations(canvas, scene, screen, t);
    }
}

/// A click ripple: a ring growing and fading out over `progress` 0–1.
#[allow(clippy::cast_precision_loss)] // pixel coordinates
fn ripple(canvas: &Canvas<'_>, at: (i32, i32), progress: f32, color: u32, k: f32) {
    // Sized on screen, not in video pixels, so it reads the same when zoomed.
    let r = (10.0 + 26.0 * progress) / k.max(0.1);
    let centre = (at.0 as f32, at.1 as f32);
    let fade = 1.0 - progress;
    let rect = RectF::new(centre.0 - r, centre.1 - r, r * 2.0, r * 2.0);
    canvas.fill_ellipse(rect, with_alpha(rgb(color), 0.25 * fade));
    let ring = Stroke {
        width: 3.0 / k.max(0.1),
        color: with_alpha(rgb(color), 0.9 * fade),
        dash: LineDash::Solid,
    };
    canvas.stroke_ellipse(rect, &ring);
}

/// The timed annotations showing at `t`.
fn annotations(canvas: &Canvas<'_>, scene: &Scene<'_>, screen: &GpuImage, t: u64) {
    let mut step = 0;
    for timed in &scene.project.annotations {
        if matches!(timed.item.shape, Shape::Step { .. }) {
            step += 1;
        }
        let opacity = timed.opacity_at(t);
        if opacity <= 0.0 {
            continue;
        }
        canvas.with_opacity(opacity, || {
            if needs_backdrop(&timed.item) {
                backdrop_item(canvas, screen, &timed.item);
            } else {
                render::annotation(canvas, &timed.item, step);
            }
        });
    }
}

/// Effects that read the picture under them (blur, redact, spotlight, magnify).
pub fn needs_backdrop(item: &Annotation) -> bool {
    matches!(
        item.shape,
        Shape::Blur { .. } | Shape::Redact { .. } | Shape::Spotlight { .. } | Shape::Magnify { .. }
    )
}

fn backdrop_item(canvas: &Canvas<'_>, screen: &GpuImage, item: &Annotation) {
    let mut doc = EditorState::new();
    doc.add_items(vec![item.clone()]);
    let backdrop = render::Backdrop {
        base: screen,
        dim: 0.55,
    };
    render::document(canvas, &backdrop, doc.document(), None);
}

/// The webcam bubble, placed in the (unzoomed) video.
#[allow(clippy::cast_precision_loss)] // pixel sizes
fn webcam_bubble(
    canvas: &Canvas<'_>,
    scene: &Scene<'_>,
    (image, size): (&GpuImage, (u32, u32)),
    t: u64,
    frame: Mapping,
) {
    let overlays = &scene.project.overlays;
    let Some(log) = scene.timeline.webcam.as_ref().filter(|_| overlays.webcam) else {
        return;
    };
    let Some(at) = overlays.webcam_at.or_else(|| overlay::webcam_at(log, t)) else {
        return;
    };
    let diameter = if overlays.webcam_size > 0 {
        overlays.webcam_size
    } else {
        log.size
    };
    let round = overlays.webcam_shape == WebcamShape::Circle;
    let [left, top, width, height] = layout::webcam_box(at, diameter, round, scene.video);
    let origin = frame.point((left, top));
    let scale = frame.k();
    let dest = RectF::new(origin.0, origin.1, width * scale, height * scale);
    // The middle of the camera picture at the bubble's aspect.
    let (cw, ch) = (size.0 as f32, size.1 as f32);
    let aspect = width / height.max(1.0);
    let (sw, sh) = if cw / ch.max(1.0) > aspect {
        (ch * aspect, ch)
    } else {
        (cw, cw / aspect)
    };
    let src = RectF::new((cw - sw) / 2.0, (ch - sh) / 2.0, sw, sh);
    let mask = if round {
        ImageMask::Ellipse
    } else {
        ImageMask::Rounded(dest.h * 0.12)
    };
    canvas.draw_image_masked(image, dest, Some(src), mask, 1.0);
    if overlays.webcam_border {
        let ring = Stroke {
            width: (3.0 * scale).max(1.0),
            color: Color::rgba8(0xFF, 0xFF, 0xFF, 0xE6),
            dash: LineDash::Solid,
        };
        if round {
            canvas.stroke_ellipse(dest, &ring);
        } else {
            canvas.stroke_rounded(dest, dest.h * 0.12, &ring);
        }
    }
}

/// Key chips, newest on the right, in the (unzoomed) video.
#[allow(clippy::cast_precision_loss)] // pixel sizes
fn keys(canvas: &Canvas<'_>, scene: &Scene<'_>, t: u64, frame: Mapping) {
    let chips = overlay::key_chips(&scene.timeline.keys_pressed, t);
    if chips.is_empty() {
        return;
    }
    let overlays = &scene.project.overlays;
    let px = overlays.keys_size as f32 * frame.k();
    let (pad, gap) = (px * 0.45, px * 0.3);
    let blocks: Vec<_> = chips
        .iter()
        .filter_map(|chip| Some((canvas.text_sized(&chip.text, px, true)?, chip.opacity)))
        .collect();
    let height = blocks.iter().map(|(b, _)| b.height).fold(0.0, f32::max) + pad * 1.2;
    let width: f32 = blocks.iter().map(|(b, _)| b.width + pad * 2.0).sum::<f32>()
        + gap * blocks.len().saturating_sub(1) as f32;
    let (fw, fh) = (frame.dest.w, frame.dest.h);
    let origin = layout::keys_origin(overlays.keys_anchor, (width, height), (fw, fh));
    let mut left = frame.dest.x + origin.0;
    let top = frame.dest.y + origin.1;
    for (block, opacity) in &blocks {
        let chip = RectF::new(left, top, block.width + pad * 2.0, height);
        canvas.with_opacity(*opacity, || {
            canvas.fill_rounded(chip, height * 0.22, Color::rgba8(0x12, 0x14, 0x18, 0xD9));
            let text_y = top + (height - block.height) / 2.0;
            canvas.draw_text(
                block,
                left + pad,
                text_y,
                Color::rgba8(0xFF, 0xFF, 0xFF, 0xFF),
            );
        });
        left += chip.w + gap;
    }
}

/// `0xRRGGBB` as an opaque colour.
pub fn rgb(value: u32) -> Color {
    let [_, r, g, b] = value.to_be_bytes();
    Color::rgba8(r, g, b, 0xFF)
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    Color {
        a: color.a * alpha.clamp(0.0, 1.0),
        ..color
    }
}
