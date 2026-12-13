//! Small drawn glyphs for the recording bar (microphone, speaker).

use cf_render::{Canvas, Color, LineDash, RectF, Stroke};

/// A microphone centred on `c`.
pub fn mic(canvas: &Canvas<'_>, c: (f32, f32), s: f32, ink: Color) {
    canvas.fill_rounded(
        RectF::new(c.0 - 3.5 * s, c.1 - 8.0 * s, 7.0 * s, 11.0 * s),
        3.5 * s,
        ink,
    );
    let stroke = Stroke {
        width: 1.6 * s,
        color: ink,
        dash: LineDash::Solid,
    };
    let cup: Vec<(f32, f32)> = (0..=12)
        .map(|i| {
            let a = std::f32::consts::PI * (f32::from(u8::try_from(i).unwrap_or(0)) / 12.0);
            (c.0 - 6.0 * s * a.cos(), c.1 - 1.0 * s + 6.0 * s * a.sin())
        })
        .collect();
    canvas.stroke_polyline(&cup, &stroke);
    canvas.stroke_line((c.0, c.1 + 5.0 * s), (c.0, c.1 + 8.0 * s), &stroke);
}

/// A speaker with sound waves centred on `c`.
pub fn speaker(canvas: &Canvas<'_>, c: (f32, f32), s: f32, ink: Color) {
    let x = c.0 - 6.0 * s;
    canvas.fill_polygon(
        &[
            (x, c.1 - 3.0 * s),
            (x + 3.0 * s, c.1 - 3.0 * s),
            (x + 7.0 * s, c.1 - 7.0 * s),
            (x + 7.0 * s, c.1 + 7.0 * s),
            (x + 3.0 * s, c.1 + 3.0 * s),
            (x, c.1 + 3.0 * s),
        ],
        ink,
    );
    let stroke = Stroke {
        width: 1.6 * s,
        color: ink,
        dash: LineDash::Solid,
    };
    for r in [4.0, 7.5] {
        let arc: Vec<(f32, f32)> = (0..=8)
            .map(|i| {
                let a = (f32::from(u8::try_from(i).unwrap_or(0)) / 8.0 - 0.5) * 1.6;
                (x + 8.5 * s + r * s * a.cos(), c.1 + r * s * a.sin())
            })
            .collect();
        canvas.stroke_polyline(&arc, &stroke);
    }
}
