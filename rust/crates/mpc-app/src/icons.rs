//! Crisp vector icons for the toolbar, seek/volume controls and panels.
//!
//! Every icon is a handful of primitives on a 24x24 design grid (filled
//! polygons, round-capped polylines, arcs and discs). `rasterize` draws the
//! shapes at 4x resolution into a coverage scratch buffer and box-downsamples
//! it to the requested pixel size, which gives smooth anti-aliased edges for
//! the 2 px strokes without any image assets.

use crate::chrome::Rect;
use crate::text::Canvas;

/// Design grid of the icon primitives.
const VIEW: f32 = 24.0;
/// Supersampling factor: rasterize at 4x, then box-downsample.
const SS: usize = 4;

/// Default icon box in pixels (18-20 px reads well next to 13 px text).
pub(crate) const ICON_PX: usize = 20;
/// Colour for disabled toolbar controls (theme-aware muted grey).
pub(crate) fn disabled() -> u32 {
    crate::theme::current().disabled
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Icon {
    Play,
    Pause,
    Stop,
    Prev,
    Next,
    Rewind,
    FastForward,
    StepFrame,
    #[allow(dead_code)]
    OpenFolder,
    /// Speaker with three arcs (full volume).
    Volume,
    /// Speaker with two arcs.
    VolumeMed,
    /// Speaker with a single arc (low volume).
    VolumeLow,
    Mute,
    Fullscreen,
    Playlist,
    Settings,
}

/// All icons in declaration order (used by tests).
#[cfg(test)]
pub(crate) const ALL: [Icon; 16] = [
    Icon::Play,
    Icon::Pause,
    Icon::Stop,
    Icon::Prev,
    Icon::Next,
    Icon::Rewind,
    Icon::FastForward,
    Icon::StepFrame,
    Icon::OpenFolder,
    Icon::Volume,
    Icon::VolumeMed,
    Icon::VolumeLow,
    Icon::Mute,
    Icon::Fullscreen,
    Icon::Playlist,
    Icon::Settings,
];

enum Shape {
    /// Filled polygon in 24-grid units (even-odd rule).
    Fill(&'static [(f32, f32)]),
    /// Round-capped, round-joined polyline of the given width.
    Line(&'static [(f32, f32)], f32),
    /// Circular arc stroked with the given width. Angles in degrees, 0 = +x,
    /// increasing clockwise (y grows downwards).
    Arc {
        c: (f32, f32),
        r: f32,
        from: f32,
        to: f32,
        w: f32,
    },
    Disc {
        c: (f32, f32),
        r: f32,
    },
    /// Filled rounded rectangle in 24-grid units.
    Round {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
    },
}

const SPEAKER: &[(f32, f32)] = &[
    (3.4, 9.4),
    (7.0, 9.4),
    (11.6, 5.2),
    (11.6, 18.8),
    (7.0, 14.6),
    (3.4, 14.6),
];

static PLAY: &[Shape] = &[Shape::Fill(&[(8.0, 4.8), (19.2, 12.0), (8.0, 19.2)])];

static PAUSE: &[Shape] = &[
    Shape::Round {
        x: 6.4,
        y: 4.8,
        w: 3.9,
        h: 14.4,
        r: 1.2,
    },
    Shape::Round {
        x: 13.7,
        y: 4.8,
        w: 3.9,
        h: 14.4,
        r: 1.2,
    },
];

static STOP: &[Shape] = &[Shape::Round {
    x: 5.8,
    y: 5.8,
    w: 12.4,
    h: 12.4,
    r: 2.0,
}];

static PREV: &[Shape] = &[
    Shape::Fill(&[(5.0, 5.5), (7.4, 5.5), (7.4, 18.5), (5.0, 18.5)]),
    Shape::Fill(&[(18.8, 5.5), (10.2, 12.0), (18.8, 18.5)]),
];

static NEXT: &[Shape] = &[
    Shape::Fill(&[(5.2, 5.5), (13.8, 12.0), (5.2, 18.5)]),
    Shape::Fill(&[(16.6, 5.5), (19.0, 5.5), (19.0, 18.5), (16.6, 18.5)]),
];

static REWIND: &[Shape] = &[
    Shape::Line(&[(11.2, 5.6), (4.8, 12.0), (11.2, 18.4)], 2.4),
    Shape::Line(&[(18.6, 5.6), (12.2, 12.0), (18.6, 18.4)], 2.4),
];

static FAST_FORWARD: &[Shape] = &[
    Shape::Line(&[(5.4, 5.6), (11.8, 12.0), (5.4, 18.4)], 2.4),
    Shape::Line(&[(12.8, 5.6), (19.2, 12.0), (12.8, 18.4)], 2.4),
];

static STEP_FRAME: &[Shape] = &[
    Shape::Line(&[(6.8, 6.2), (13.6, 12.0), (6.8, 17.8), (6.8, 6.2)], 2.2),
    Shape::Fill(&[(16.0, 5.2), (18.2, 5.2), (18.2, 18.8), (16.0, 18.8)]),
];

static OPEN_FOLDER: &[Shape] = &[Shape::Line(
    &[
        (3.8, 8.0),
        (9.2, 8.0),
        (11.4, 10.4),
        (20.2, 10.4),
        (20.2, 18.6),
        (3.8, 18.6),
        (3.8, 8.0),
    ],
    2.2,
)];

static VOLUME: &[Shape] = &[
    Shape::Fill(SPEAKER),
    Shape::Arc {
        c: (11.2, 12.0),
        r: 4.2,
        from: -42.0,
        to: 42.0,
        w: 2.0,
    },
    Shape::Arc {
        c: (11.2, 12.0),
        r: 7.0,
        from: -42.0,
        to: 42.0,
        w: 2.0,
    },
];

static VOLUME_MED: &[Shape] = &[
    Shape::Fill(SPEAKER),
    Shape::Arc {
        c: (11.2, 12.0),
        r: 4.2,
        from: -42.0,
        to: 42.0,
        w: 2.0,
    },
    Shape::Arc {
        c: (11.2, 12.0),
        r: 7.0,
        from: -42.0,
        to: 42.0,
        w: 2.0,
    },
];

static VOLUME_LOW: &[Shape] = &[
    Shape::Fill(SPEAKER),
    Shape::Arc {
        c: (11.2, 12.0),
        r: 4.2,
        from: -42.0,
        to: 42.0,
        w: 2.0,
    },
];

static MUTE: &[Shape] = &[
    Shape::Fill(SPEAKER),
    Shape::Line(&[(14.6, 9.2), (20.0, 14.8)], 2.2),
    Shape::Line(&[(20.0, 9.2), (14.6, 14.8)], 2.2),
];

static FULLSCREEN: &[Shape] = &[
    Shape::Line(&[(4.4, 9.2), (4.4, 4.4), (9.2, 4.4)], 2.2),
    Shape::Line(&[(14.8, 4.4), (19.6, 4.4), (19.6, 9.2)], 2.2),
    Shape::Line(&[(19.6, 14.8), (19.6, 19.6), (14.8, 19.6)], 2.2),
    Shape::Line(&[(9.2, 19.6), (4.4, 19.6), (4.4, 14.8)], 2.2),
];

static PLAYLIST: &[Shape] = &[
    Shape::Disc {
        c: (5.6, 6.8),
        r: 1.7,
    },
    Shape::Disc {
        c: (5.6, 12.0),
        r: 1.7,
    },
    Shape::Disc {
        c: (5.6, 17.2),
        r: 1.7,
    },
    Shape::Line(&[(10.0, 6.8), (19.8, 6.8)], 2.2),
    Shape::Line(&[(10.0, 12.0), (19.8, 12.0)], 2.2),
    Shape::Line(&[(10.0, 17.2), (19.8, 17.2)], 2.2),
];

static SETTINGS: &[Shape] = &[
    Shape::Arc {
        c: (12.0, 12.0),
        r: 6.4,
        from: 0.0,
        to: 360.0,
        w: 2.2,
    },
    Shape::Disc {
        c: (12.0, 12.0),
        r: 2.0,
    },
    // Eight teeth around the ring.
    Shape::Line(&[(19.6, 12.0), (21.6, 12.0)], 2.6),
    Shape::Line(&[(4.4, 12.0), (2.4, 12.0)], 2.6),
    Shape::Line(&[(12.0, 19.6), (12.0, 21.6)], 2.6),
    Shape::Line(&[(12.0, 4.4), (12.0, 2.4)], 2.6),
    Shape::Line(&[(17.4, 17.4), (18.8, 18.8)], 2.6),
    Shape::Line(&[(6.6, 6.6), (5.2, 5.2)], 2.6),
    Shape::Line(&[(6.6, 17.4), (5.2, 18.8)], 2.6),
    Shape::Line(&[(17.4, 6.6), (18.8, 5.2)], 2.6),
];

fn shapes(icon: Icon) -> &'static [Shape] {
    match icon {
        Icon::Play => PLAY,
        Icon::Pause => PAUSE,
        Icon::Stop => STOP,
        Icon::Prev => PREV,
        Icon::Next => NEXT,
        Icon::Rewind => REWIND,
        Icon::FastForward => FAST_FORWARD,
        Icon::StepFrame => STEP_FRAME,
        Icon::OpenFolder => OPEN_FOLDER,
        Icon::Volume => VOLUME,
        Icon::VolumeMed => VOLUME_MED,
        Icon::VolumeLow => VOLUME_LOW,
        Icon::Mute => MUTE,
        Icon::Fullscreen => FULLSCREEN,
        Icon::Playlist => PLAYLIST,
        Icon::Settings => SETTINGS,
    }
}

/// Rasterized anti-aliased coverage: `w * h` bytes in `0..=255`, row-major.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Mask {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Mask {
    #[cfg(test)]
    pub(crate) fn coverage(&self, x: usize, y: usize) -> u8 {
        if x < self.w && y < self.h {
            self.data[y * self.w + x]
        } else {
            0
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    #[cfg(test)]
    pub(crate) fn peak(&self) -> u8 {
        self.data.iter().copied().max().unwrap_or(0)
    }

    #[cfg(test)]
    pub(crate) fn filled(&self) -> usize {
        self.data.iter().filter(|c| **c > 0).count()
    }
}

/// Rasterize `icon` into a `size` x `size` coverage mask at 4x supersampling.
pub(crate) fn rasterize(icon: Icon, size: usize) -> Mask {
    if size == 0 {
        return Mask::default();
    }
    let shapes = shapes(icon);
    let scale = VIEW / size as f32;
    supersample(size, size, |px, py| {
        let (u, v) = (px * scale, py * scale);
        shapes.iter().any(|shape| covers(shape, u, v))
    })
}

/// Blend a rasterized mask into `canvas` at `(x, y)` with `color`.
pub(crate) fn blit(canvas: &mut Canvas<'_>, mask: &Mask, x: usize, y: usize, color: u32) {
    if mask.is_empty() {
        return;
    }
    for my in 0..mask.h {
        for mx in 0..mask.w {
            let cov = mask.data[my * mask.w + mx];
            if cov == 0 {
                continue;
            }
            canvas.blend(x + mx, y + my, color, f32::from(cov) / 255.0);
        }
    }
}

/// Draw `icon` with its top-left corner at `(x, y)`.
pub(crate) fn draw(
    canvas: &mut Canvas<'_>,
    icon: Icon,
    x: usize,
    y: usize,
    size: usize,
    color: u32,
) {
    if size == 0 || x >= canvas.width || y >= canvas.height {
        return;
    }
    let mask = rasterize(icon, size);
    blit(canvas, &mask, x, y, color);
}

/// Draw `icon` at `(x, y)` with a global alpha multiplier (ghost overlays).
pub(crate) fn draw_alpha(
    canvas: &mut Canvas<'_>,
    icon: Icon,
    x: usize,
    y: usize,
    size: usize,
    color: u32,
    alpha: f32,
) {
    if size == 0 || alpha <= 0.0 || x >= canvas.width || y >= canvas.height {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let mask = rasterize(icon, size);
    for my in 0..mask.h {
        for mx in 0..mask.w {
            let cov = mask.data[my * mask.w + mx];
            if cov == 0 {
                continue;
            }
            canvas.blend(x + mx, y + my, color, f32::from(cov) / 255.0 * a);
        }
    }
}

/// Draw `icon` centered inside `rect`; empty rects are a no-op.
pub(crate) fn draw_centered(
    canvas: &mut Canvas<'_>,
    icon: Icon,
    rect: Rect,
    size: usize,
    color: u32,
) {
    if rect.w == 0 || rect.h == 0 || size == 0 {
        return;
    }
    let x = rect.x + rect.w.saturating_sub(size) / 2;
    let y = rect.y + rect.h.saturating_sub(size) / 2;
    draw(canvas, icon, x, y, size, color);
}

/// Filled rounded rectangle — the sliders use this for the track and fill.
pub(crate) fn fill_rounded(
    canvas: &mut Canvas<'_>,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    radius: f32,
    color: u32,
) {
    if w == 0 || h == 0 {
        return;
    }
    let r = radius.max(0.0).min(w as f32 / 2.0).min(h as f32 / 2.0);
    let (wf, hf) = (w as f32, h as f32);
    let mask = supersample(w, h, |px, py| rounded_inside(px, py, wf, hf, r));
    blit(canvas, &mask, x, y, color);
}

/// Filled anti-aliased disc centered on pixel coordinates `(cx, cy)`.
pub(crate) fn fill_disc(canvas: &mut Canvas<'_>, cx: usize, cy: usize, radius: usize, color: u32) {
    if radius == 0 {
        return;
    }
    let d = radius * 2;
    let r = radius as f32;
    let mask = supersample(d, d, |px, py| {
        let (dx, dy) = (px - r, py - r);
        dx * dx + dy * dy <= r * r
    });
    blit(
        canvas,
        &mask,
        cx.saturating_sub(radius),
        cy.saturating_sub(radius),
        color,
    );
}

/// Translucent disc for the ghost play/pause overlay.
pub(crate) fn fill_disc_alpha(
    canvas: &mut Canvas<'_>,
    cx: usize,
    cy: usize,
    radius: usize,
    color: u32,
    alpha: f32,
) {
    if radius == 0 || alpha <= 0.0 {
        return;
    }
    let d = radius * 2;
    let r = radius as f32;
    let mask = supersample(d, d, |px, py| {
        let (dx, dy) = (px - r, py - r);
        dx * dx + dy * dy <= r * r
    });
    let a = alpha.clamp(0.0, 1.0);
    let (ox, oy) = (cx.saturating_sub(radius), cy.saturating_sub(radius));
    for my in 0..mask.h {
        for mx in 0..mask.w {
            let cov = mask.data[my * mask.w + mx];
            if cov == 0 {
                continue;
            }
            canvas.blend(ox + mx, oy + my, color, f32::from(cov) / 255.0 * a);
        }
    }
}

fn rounded_inside(px: f32, py: f32, w: f32, h: f32, r: f32) -> bool {
    let (dx, dy) = (px - w / 2.0, py - h / 2.0);
    let hx = (w / 2.0 - r).max(0.0);
    let hy = (h / 2.0 - r).max(0.0);
    let qx = dx.abs() - hx;
    let qy = dy.abs() - hy;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) <= r
}

/// Sample `inside` at `SS` x `SS` subpixel positions per pixel and average the
/// hits into 8-bit coverage.
fn supersample(w: usize, h: usize, inside: impl Fn(f32, f32) -> bool) -> Mask {
    if w == 0 || h == 0 {
        return Mask::default();
    }
    let (sw, sh) = (w * SS, h * SS);
    let mut scratch = vec![0u8; sw * sh];
    for sy in 0..sh {
        for sx in 0..sw {
            if inside((sx as f32 + 0.5) / SS as f32, (sy as f32 + 0.5) / SS as f32) {
                scratch[sy * sw + sx] = 1;
            }
        }
    }
    let total = (SS * SS) as u32;
    let mut data = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0u32;
            for dy in 0..SS {
                let row = (y * SS + dy) * sw + x * SS;
                for dx in 0..SS {
                    sum += u32::from(scratch[row + dx]);
                }
            }
            data[y * w + x] = ((sum * 255 + total / 2) / total) as u8;
        }
    }
    Mask { w, h, data }
}

fn covers(shape: &Shape, x: f32, y: f32) -> bool {
    match shape {
        Shape::Fill(points) => point_in_poly(points, x, y),
        Shape::Line(points, width) => polyline_dist(points, x, y) <= width * 0.5,
        Shape::Arc { c, r, from, to, w } => arc_dist(*c, *r, *from, *to, x, y) <= w * 0.5,
        Shape::Disc { c, r } => (x - c.0).powi(2) + (y - c.1).powi(2) <= r * r,
        Shape::Round {
            x: rx,
            y: ry,
            w,
            h,
            r,
        } => rounded_inside(x - rx, y - ry, *w, *h, (*r).min(*w / 2.0).min(*h / 2.0)),
    }
}

fn point_in_poly(points: &[(f32, f32)], x: f32, y: f32) -> bool {
    if points.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (xi, yi) = points[i];
        let (xj, yj) = points[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn seg_dist(a: (f32, f32), b: (f32, f32), x: f32, y: f32) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= f32::EPSILON {
        0.0
    } else {
        (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    let (px, py) = (a.0 + t * dx, a.1 + t * dy);
    ((x - px).powi(2) + (y - py).powi(2)).sqrt()
}

fn polyline_dist(points: &[(f32, f32)], x: f32, y: f32) -> f32 {
    match points {
        [] => f32::MAX,
        [only] => ((x - only.0).powi(2) + (y - only.1).powi(2)).sqrt(),
        _ => points
            .windows(2)
            .map(|pair| seg_dist(pair[0], pair[1], x, y))
            .fold(f32::MAX, f32::min),
    }
}

fn arc_dist(c: (f32, f32), r: f32, from: f32, to: f32, x: f32, y: f32) -> f32 {
    let (vx, vy) = (x - c.0, y - c.1);
    let d = (vx * vx + vy * vy).sqrt();
    let angle = vy.atan2(vx).to_degrees();
    if angle_in(angle, from, to) {
        return (d - r).abs();
    }
    let p0 = arc_point(c, r, from);
    let p1 = arc_point(c, r, to);
    let d0 = ((x - p0.0).powi(2) + (y - p0.1).powi(2)).sqrt();
    let d1 = ((x - p1.0).powi(2) + (y - p1.1).powi(2)).sqrt();
    d0.min(d1)
}

fn arc_point(c: (f32, f32), r: f32, deg: f32) -> (f32, f32) {
    let (sin, cos) = deg.to_radians().sin_cos();
    (c.0 + r * cos, c.1 + r * sin)
}

fn angle_in(angle: f32, from: f32, to: f32) -> bool {
    let span = (to - from).max(0.0);
    if span >= 360.0 {
        return true;
    }
    (angle - from).rem_euclid(360.0) <= span
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_rasterizes_non_empty_inside_its_box() {
        for icon in ALL {
            for size in [16, 20, 24] {
                let mask = rasterize(icon, size);
                assert_eq!((mask.w, mask.h), (size, size), "{icon:?} @ {size}");
                assert!(mask.filled() > 20, "{icon:?} @ {size} is blank");
                assert!(mask.peak() >= 200, "{icon:?} @ {size} has no solid pixels");
                // Every pixel of the mask is addressable inside the box and
                // sampling outside the box is safe and empty.
                assert_eq!(mask.data.len(), size * size);
                assert_eq!(mask.coverage(size, size), 0);
            }
        }
    }

    #[test]
    fn icons_are_anti_aliased_with_partial_coverage() {
        for icon in ALL {
            let mask = rasterize(icon, 20);
            let partial = mask.data.iter().filter(|c| **c > 0 && **c < 250).count();
            assert!(partial > 0, "{icon:?} has no anti-aliased edge pixels");
        }
    }

    #[test]
    fn rasterizer_handles_zero_and_tiny_sizes_without_panicking() {
        for icon in ALL {
            let zero = rasterize(icon, 0);
            assert!(zero.is_empty());
            let one = rasterize(icon, 1);
            assert_eq!((one.w, one.h), (1, 1));
            let mut pixels = [0u32; 16];
            let mut canvas = Canvas::new(&mut pixels, 4, 4);
            draw(&mut canvas, icon, 0, 0, 1, 0xffffff);
            draw(&mut canvas, icon, 9, 9, 20, 0xffffff);
            draw_centered(&mut canvas, icon, Rect::default(), 20, 0xffffff);
            draw_centered(&mut canvas, icon, Rect::new(0, 0, 0, 4), 20, 0xffffff);
            draw_centered(&mut canvas, icon, Rect::new(0, 0, 2, 2), 0, 0xffffff);
            blit(&mut canvas, &zero, 0, 0, 0xffffff);
        }
        // A single-pixel canvas still gets drawing without an index panic.
        let mut pixels = [0u32; 1];
        let mut canvas = Canvas::new(&mut pixels, 1, 1);
        draw_centered(&mut canvas, Icon::Play, Rect::new(0, 0, 1, 1), 20, 0xffffff);
    }

    #[test]
    fn distinct_icons_have_distinct_masks() {
        let play = rasterize(Icon::Play, 20);
        let pause = rasterize(Icon::Pause, 20);
        let stop = rasterize(Icon::Stop, 20);
        assert_ne!(play, pause);
        assert_ne!(pause, stop);
        assert_ne!(play, rasterize(Icon::Volume, 20));
    }

    #[test]
    fn slider_primitives_round_track_and_disc_never_panic() {
        let (w, h) = (40, 20);
        let mut pixels = vec![0u32; w * h];
        {
            let mut canvas = Canvas::new(&mut pixels, w, h);
            fill_rounded(&mut canvas, 2, 8, 36, 5, 2.5, 0x3d8bfd);
            fill_disc(&mut canvas, 20, 10, 7, 0xffffff);
        }
        assert!(pixels.iter().any(|p| *p != 0), "rounded track drew nothing");
        // The rounded cap is anti-aliased: its corner pixel is not solid while
        // the middle of the track is.
        assert_ne!(pixels[8 * w + 2], 0x3d8bfd);
        assert_eq!(pixels[10 * w + 30], 0x3d8bfd);
        assert_eq!(pixels[10 * w + 20], 0xffffff);
        // Degenerate calls are no-ops.
        let mut scratch = vec![0u32; w * h];
        {
            let mut canvas = Canvas::new(&mut scratch, w, h);
            fill_rounded(&mut canvas, 0, 0, 0, 0, 2.5, 0xffffff);
            fill_rounded(&mut canvas, 0, 0, 3, 4, 99.0, 0xffffff);
            fill_disc(&mut canvas, 0, 0, 0, 0xffffff);
            fill_disc(&mut canvas, 0, 0, 40, 0xffffff);
        }
    }

    #[test]
    fn primitives_cover_expected_points() {
        // Play triangle: centre is filled, corner is empty.
        assert!(covers(
            &Shape::Fill(&[(8.0, 4.8), (19.2, 12.0), (8.0, 19.2)]),
            11.0,
            12.0
        ));
        assert!(!covers(
            &Shape::Fill(&[(8.0, 4.8), (19.2, 12.0), (8.0, 19.2)]),
            18.0,
            5.0
        ));
        // Horizontal segment of width 2 covers its midpoint ±1.
        let line = Shape::Line(&[(4.0, 12.0), (20.0, 12.0)], 2.0);
        assert!(covers(&line, 12.0, 12.9));
        assert!(!covers(&line, 12.0, 14.0));
        // Arc: band at radius r, capped ends.
        let arc = Shape::Arc {
            c: (12.0, 12.0),
            r: 6.0,
            from: 0.0,
            to: 360.0,
            w: 2.0,
        };
        assert!(covers(&arc, 18.0, 12.0));
        assert!(!covers(&arc, 12.0, 12.0));
        assert!(angle_in(180.5, 0.0, 360.0));
        assert!(angle_in(-45.0, -45.0, 45.0));
        assert!(!angle_in(90.0, -45.0, 45.0));
    }
}
