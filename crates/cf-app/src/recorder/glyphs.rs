//! Small drawn glyphs for the recording bar (microphone, speaker, pen, camera).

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

/// A pen, tip at the bottom left, centred on `c`.
pub fn pen(canvas: &Canvas<'_>, c: (f32, f32), s: f32, ink: Color) {
    use std::f32::consts::FRAC_1_SQRT_2 as D;
    let (dx, dy) = (D, -D); // along the pen, towards its end
    let (nx, ny) = (D, D); // across it
    let half = 2.6 * s;
    let tip = (c.0 - 7.0 * s * dx, c.1 - 7.0 * s * dy);
    let neck = (c.0 - 3.5 * s * dx, c.1 - 3.5 * s * dy);
    let end = (c.0 + 7.5 * s * dx, c.1 + 7.5 * s * dy);
    canvas.fill_polygon(
        &[
            (neck.0 + nx * half, neck.1 + ny * half),
            (end.0 + nx * half, end.1 + ny * half),
            (end.0 - nx * half, end.1 - ny * half),
            (neck.0 - nx * half, neck.1 - ny * half),
        ],
        ink,
    );
    canvas.fill_polygon(
        &[
            tip,
            (neck.0 + nx * half, neck.1 + ny * half),
            (neck.0 - nx * half, neck.1 - ny * half),
        ],
        ink,
    );
}

/// A video camera centred on `c`.
pub fn camera(canvas: &Canvas<'_>, c: (f32, f32), s: f32, ink: Color) {
    canvas.fill_rounded(
        RectF::new(c.0 - 8.0 * s, c.1 - 5.0 * s, 11.0 * s, 10.0 * s),
        2.0 * s,
        ink,
    );
    canvas.fill_polygon(
        &[
            (c.0 + 4.0 * s, c.1 - 1.5 * s),
            (c.0 + 8.5 * s, c.1 - 4.5 * s),
            (c.0 + 8.5 * s, c.1 + 4.5 * s),
            (c.0 + 4.0 * s, c.1 + 1.5 * s),
        ],
        ink,
    );
}
