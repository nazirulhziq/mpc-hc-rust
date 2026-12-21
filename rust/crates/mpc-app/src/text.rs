//! Scalable anti-aliased text for the window chrome, plus the clipped
//! `Canvas` every UI surface draws into.
//!
//! Text is rasterized from the vendored Inter static TTFs (`Inter-Regular`,
//! `Inter-SemiBold`; SIL OFL 1.1 — see `assets/fonts/OFL.txt`) with `ab_glyph`
//! and blended into the softbuffer frame using each glyph's coverage value.
//! This replaces the old 5x7 bitmap font, which was 6-7 px tall on a 1080p
//! screen and unreadable.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};

const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");

static REGULAR: OnceLock<FontVec> = OnceLock::new();
static SEMIBOLD: OnceLock<FontVec> = OnceLock::new();

/// Type sizes (px) tuned to read comfortably on a 1080p screen; they are
/// multiplied by the system scale factor at draw time (`set_ui_scale`), so the
/// UI text follows the OS display scaling (125 %, 150 %, …).
pub(crate) const SIZE_MENU: f32 = 15.0;
pub(crate) const SIZE_TOOLBAR: f32 = 15.0;
pub(crate) const SIZE_STATUS: f32 = 13.0;
pub(crate) const SIZE_PANEL: f32 = 14.0;
pub(crate) const SIZE_PLAYLIST: f32 = 14.0;
pub(crate) const SIZE_TITLE: f32 = 17.0;
pub(crate) const SIZE_HINT: f32 = 15.0;

/// UI scale (system DPI factor) stored in thousandths: 1000 = 100 %.
static UI_SCALE: AtomicU32 = AtomicU32::new(1000);

/// Follow the OS display scale factor (called when the window is created and
/// whenever the scale changes).
pub(crate) fn set_ui_scale(scale: f32) {
    let milli = (scale.clamp(0.5, 4.0) * 1000.0).round() as u32;
    UI_SCALE.store(milli.max(500), Ordering::Relaxed);
}

fn ui_scale() -> f32 {
    UI_SCALE.load(Ordering::Relaxed) as f32 / 1000.0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Weight {
    Regular,
    SemiBold,
}

fn font(weight: Weight) -> &'static FontVec {
    match weight {
        Weight::Regular => REGULAR.get_or_init(|| {
            FontVec::try_from_vec(INTER_REGULAR.to_vec()).expect("embedded Inter Regular TTF")
        }),
        Weight::SemiBold => SEMIBOLD.get_or_init(|| {
            FontVec::try_from_vec(INTER_SEMIBOLD.to_vec()).expect("embedded Inter SemiBold TTF")
        }),
    }
}

fn px(size_px: f32) -> PxScale {
    PxScale::from((size_px * ui_scale()).max(1.0))
}

/// Distance from the top of the line box to the baseline, in pixels.
pub(crate) fn ascent(size_px: f32) -> f32 {
    font(Weight::Regular).as_scaled(px(size_px)).ascent()
}

/// Tight line-box height: ascent + descender rounded up (13 px → 13 px).
pub(crate) fn line_height(size_px: f32) -> usize {
    let scaled = font(Weight::Regular).as_scaled(px(size_px));
    (scaled.ascent() - scaled.descent()).ceil().max(1.0) as usize
}

/// Cap height of the UI face at `size_px` (measured from the 'H' outline).
fn cap_height(size_px: f32) -> f32 {
    let f = font(Weight::Regular);
    let glyph = f
        .as_scaled(px(size_px))
        .glyph_id('H')
        .with_scale_and_position(px(size_px), point(0.0, 0.0));
    f.outline_glyph(glyph)
        .map_or(size_px * 0.7, |outline| -outline.px_bounds().min.y)
}

/// Line-box top that optically centers a line of text in a `height`-px row:
/// the cap-height band (not the ascender/descender box) sits in the middle.
pub(crate) fn center_y(top: usize, height: usize, size_px: f32) -> usize {
    let offset = height as f32 / 2.0 + cap_height(size_px) / 2.0 - ascent(size_px);
    top + offset.round().max(0.0) as usize
}

/// Measured advance width of `text` in Regular at `size_px`, in whole pixels.
pub(crate) fn width(size_px: f32, text: &str) -> usize {
    width_weighted(size_px, text, Weight::Regular)
}

/// Measured advance width of `text` in SemiBold at `size_px`.
pub(crate) fn width_semibold(size_px: f32, text: &str) -> usize {
    width_weighted(size_px, text, Weight::SemiBold)
}

fn width_weighted(size_px: f32, text: &str, weight: Weight) -> usize {
    if text.is_empty() {
        return 0;
    }
    let scaled = font(weight).as_scaled(px(size_px));
    let mut pen = 0.0f32;
    for ch in text.chars() {
        pen += scaled.h_advance(scaled.glyph_id(ch));
    }
    pen.ceil() as usize
}

/// Shorten `text` (appending "..") until it fits within `max_px` at `size_px`.
pub(crate) fn fit(text: &str, max_px: usize, size_px: f32) -> String {
    if width(size_px, text) <= max_px {
        return text.to_string();
    }
    let ellipsis = "..";
    let ellipsis_w = width(size_px, ellipsis);
    if max_px <= ellipsis_w {
        return String::new();
    }
    let scaled = font(Weight::Regular).as_scaled(px(size_px));
    let mut pen = 0.0f32;
    let mut out = String::new();
    for ch in text.chars() {
        let advance = scaled.h_advance(scaled.glyph_id(ch));
        if (pen + advance).ceil() as usize + ellipsis_w > max_px {
            break;
        }
        out.push(ch);
        pen += advance;
    }
    out.push_str(ellipsis);
    out
}

/// Draw `text` with its line-box top at `y` and left edge at `x`.
pub(crate) fn draw(
    canvas: &mut Canvas<'_>,
    x: usize,
    y: usize,
    size_px: f32,
    color: u32,
    text: &str,
) {
    draw_text(canvas, x, y, size_px, color, text, Weight::Regular, None);
}

/// Draw `text` in SemiBold (menu titles, headings, buttons).
pub(crate) fn draw_semibold(
    canvas: &mut Canvas<'_>,
    x: usize,
    y: usize,
    size_px: f32,
    color: u32,
    text: &str,
) {
    draw_text(canvas, x, y, size_px, color, text, Weight::SemiBold, None);
}

/// Draw `text` clipped to at most `max_w` pixels from `x` (glyphs beyond the
/// edge are cut off, never wrapped).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_clipped(
    canvas: &mut Canvas<'_>,
    x: usize,
    y: usize,
    size_px: f32,
    color: u32,
    text: &str,
    max_w: usize,
) {
    draw_text(
        canvas,
        x,
        y,
        size_px,
        color,
        text,
        Weight::Regular,
        Some(max_w),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    canvas: &mut Canvas<'_>,
    x: usize,
    y: usize,
    size_px: f32,
    color: u32,
    text: &str,
    weight: Weight,
    max_w: Option<usize>,
) {
    if text.is_empty() || size_px <= 0.0 {
        return;
    }
    let canvas_w = canvas.width as i32;
    let canvas_h = canvas.height as i32;
    if canvas_w <= 0 || canvas_h <= 0 {
        return;
    }
    let clip_left = x as i32;
    let clip_right = max_w
        .map_or(canvas_w, |w| (x.saturating_add(w)).min(canvas.width) as i32)
        .min(canvas_w);
    if clip_left >= clip_right || y as i32 >= canvas_h {
        return;
    }
    let f = font(weight);
    let scale = px(size_px);
    let scaled = f.as_scaled(scale);
    let baseline = (y as f32 + ascent(size_px)).round();
    let mut pen = x as f32;
    for ch in text.chars() {
        if pen >= clip_right as f32 {
            break;
        }
        let id = scaled.glyph_id(ch);
        let advance = scaled.h_advance(id);
        if ch != ' ' && ch != '\t' && ch != '\n' && ch != '\r' {
            let glyph = id.with_scale_and_position(scale, point(pen.round(), baseline));
            if let Some(outlined) = f.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                let ox = bounds.min.x as i32;
                let oy = bounds.min.y as i32;
                let glyph_w = bounds.width() as i32;
                let glyph_h = bounds.height() as i32;
                let visible = ox < clip_right
                    && ox + glyph_w > clip_left
                    && oy < canvas_h
                    && oy + glyph_h > 0;
                if visible {
                    outlined.draw(|gx, gy, coverage| {
                        let px = ox + gx as i32;
                        let py = oy + gy as i32;
                        if px >= clip_left && px < clip_right && py >= 0 && py < canvas_h {
                            canvas.blend(px as usize, py as usize, color, coverage);
                        }
                    });
                }
            }
        }
        pen += advance;
    }
}

/// Clipped software canvas over a `0x00RRGGBB` softbuffer frame.
pub(crate) struct Canvas<'a> {
    pixels: &'a mut [u32],
    pub(crate) width: usize,
    pub(crate) height: usize,
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(pixels: &'a mut [u32], width: usize, height: usize) -> Self {
        Self {
            pixels,
            width,
            height,
        }
    }

    fn rows(&mut self, x: usize, y: usize, w: usize, h: usize) -> impl Iterator<Item = &mut [u32]> {
        let left = x.min(self.width);
        let right = x.saturating_add(w).min(self.width);
        self.pixels
            .chunks_exact_mut(self.width.max(1))
            .take(self.height)
            .skip(y)
            .take(h)
            .map(move |row| &mut row[left..right])
    }

    pub(crate) fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        for row in self.rows(x, y, w, h) {
            row.fill(color);
        }
    }

    pub(crate) fn shade(&mut self, x: usize, y: usize, w: usize, h: usize) {
        for pixel in self.rows(x, y, w, h).flatten() {
            *pixel = (*pixel & 0xfefefe) >> 1; // Half black, half existing RGB.
        }
    }

    /// Alpha-blend `color` over the pixel at `(x, y)` with `coverage` (0..=1).
    /// Out-of-bounds pixels are silently dropped, so callers never panic.
    pub(crate) fn blend(&mut self, x: usize, y: usize, color: u32, coverage: f32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let alpha = coverage.clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        let Some(index) = y
            .checked_mul(self.width)
            .and_then(|base| base.checked_add(x))
        else {
            return;
        };
        let Some(pixel) = self.pixels.get_mut(index) else {
            return;
        };
        let cov = (alpha * 255.0).round() as u32;
        if cov >= 255 {
            *pixel = color & 0x00ff_ffff;
            return;
        }
        let inv = 255 - cov;
        let mix = |src: u32, dst: u32| (src * cov + dst * inv + 127) / 255;
        let mix_channel =
            |shift: u32| mix((color >> shift) & 0xff, (*pixel >> shift) & 0xff) << shift;
        *pixel = mix_channel(16) | mix_channel(8) | mix_channel(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_width_grows_with_size_and_is_positive() {
        let small = width(13.0, "MPC-HC Rust");
        let large = width(26.0, "MPC-HC Rust");
        assert!(small > 40, "13 px label unexpectedly narrow: {small}");
        assert!(
            large > small * 3 / 2,
            "{large} should be much wider than {small}"
        );
        assert_eq!(width(13.0, ""), 0);
        assert!(width(13.0, " ") >= 3);
        assert!(width(12.0, "File") <= width_semibold(13.0, "File"));
        assert!(width_semibold(13.0, "Navigate") > width(13.0, "File"));
        // Digits are close to tabular, so a full time label fits a known box.
        let time = width(13.0, "00:00 / 00:00");
        assert!(
            (60..=130).contains(&time),
            "13 px time label measured {time}"
        );
    }

    #[test]
    fn line_height_is_tight_and_grows_with_size() {
        let h13 = line_height(13.0);
        let h26 = line_height(26.0);
        assert!((12..=14).contains(&h13), "13 px line height {h13}");
        assert!(h26 > h13);
        assert!(ascent(13.0) > 10.0 && ascent(13.0) < 14.0);
        // center_y never leaves the row even for tiny rows.
        assert!(center_y(10, 30, 13.0) >= 10);
        assert!(center_y(10, 2, 13.0) == 10);
    }

    #[test]
    fn draw_renders_ascii_and_malay_latin_without_panicking() {
        for text in [
            "File",
            "Play / Pause",
            "00:00 / 01:23",
            "Selamat datang — file video saya (½): café.mp4",
            "日本語 fallback glyphs",
        ] {
            let (w, h) = (200, 40);
            let mut pixels = vec![0u32; w * h];
            let mut canvas = Canvas::new(&mut pixels, w, h);
            let y = center_y(0, h, SIZE_PANEL);
            draw(&mut canvas, 4, y, SIZE_PANEL, 0xffffff, text);
            assert!(pixels.iter().any(|p| *p != 0), "{text:?} drew no pixels");
            // Pixels before the left margin stay untouched.
            assert!(pixels[..4 * h].iter().all(|p| *p == 0));
        }
    }

    #[test]
    fn draw_blends_partial_coverage_antialiased() {
        let (w, h) = (160, 32);
        let mut pixels = vec![0x202020u32; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        draw(&mut canvas, 2, center_y(0, h, 20.0), 20.0, 0xffffff, "A");
        let partial = pixels
            .iter()
            .filter(|p| **p != 0x202020 && **p != 0xffffff)
            .count();
        let full = pixels.iter().filter(|p| **p == 0xffffff).count();
        assert!(full > 3, "expected solid glyph pixels, got {full}");
        assert!(
            partial > 20,
            "expected anti-aliased edge pixels, got {partial}"
        );
    }

    #[test]
    fn draw_clips_long_strings_at_the_canvas_and_max_width() {
        let (w, h) = (120, 24);
        let mut pixels = vec![0u32; w * h];
        let mut canvas = Canvas::new(&mut pixels, w, h);
        draw(
            &mut canvas,
            4,
            2,
            13.0,
            0xffffff,
            "a very long status line that must be clipped at the canvas edge",
        );
        // Drawing beyond the right edge changed nothing on the next row block
        // and never wrapped into it.
        let mut clipped = vec![0u32; w * h];
        let mut canvas2 = Canvas::new(&mut clipped, w, h);
        draw_clipped(
            &mut canvas2,
            4,
            2,
            13.0,
            0xffffff,
            "a very long status line that must be clipped at the canvas edge",
            40,
        );
        assert!(clipped.iter().any(|p| *p != 0));
        for y in 0..h {
            for x in 44..w {
                assert_eq!(clipped[y * w + x], 0, "pixel past clip width at {x},{y}");
            }
        }
        assert!(
            pixels.iter().filter(|p| **p != 0).count()
                > clipped.iter().filter(|p| **p != 0).count()
        );
    }

    #[test]
    fn tiny_and_zero_canvases_do_not_panic() {
        for (w, h) in [(1, 1), (0, 0), (2, 1)] {
            let mut pixels = vec![0u32; w * h];
            let mut canvas = Canvas::new(&mut pixels, w, h);
            draw(&mut canvas, 0, 0, 13.0, 0xffffff, "Hello");
            draw_clipped(&mut canvas, 0, 0, 13.0, 0xffffff, "Hello", 0);
            draw_semibold(&mut canvas, 0, 0, 13.0, 0xffffff, "");
            canvas.blend(0, 0, 0xffffff, 0.5);
            canvas.blend(99, 99, 0xffffff, 1.0);
        }
        // A 1x1 canvas is safe (nothing lands on it); an 8x24 one shows "A".
        {
            let mut pixels = [0u32; 1];
            let mut canvas = Canvas::new(&mut pixels, 1, 1);
            draw(&mut canvas, 0, 0, 13.0, 0xffffff, "A");
        }
        let mut pixels = [0u32; 8 * 24];
        {
            let mut canvas = Canvas::new(&mut pixels, 8, 24);
            draw(&mut canvas, 0, 0, 13.0, 0xffffff, "A");
        }
        assert!(pixels.iter().any(|p| *p != 0));
    }

    #[test]
    fn fit_shortens_to_measured_width() {
        let text = "Playing | 00:00 / 00:02 | vol 100 | 1.00x | 320x180 | clip.mp4";
        assert_eq!(fit(text, 10_000, 12.0), text);
        let fitted = fit(text, 150, 12.0);
        assert!(fitted.ends_with(".."));
        assert!(width(12.0, &fitted) <= 150, "{fitted:?} is too wide");
        assert!(fitted.len() < text.len());
        assert_eq!(fit("Hello", 4, 12.0), "");
    }

    #[test]
    fn translucent_panel_preserves_background() {
        let mut pixels = [0xff8040; 4];
        Canvas::new(&mut pixels, 2, 2).shade(1, 0, 2, 1);
        assert_eq!(pixels, [0xff8040, 0x7f4020, 0xff8040, 0xff8040]);
    }

    #[test]
    fn blend_mixes_channels_by_coverage() {
        let mut half = [0x000000u32];
        {
            let mut canvas = Canvas::new(&mut half, 1, 1);
            canvas.blend(0, 0, 0xffffff, 0.5);
        }
        assert_eq!(half[0], 0x808080);
        let mut solid = [0x000000u32];
        {
            let mut canvas = Canvas::new(&mut solid, 1, 1);
            canvas.blend(0, 0, 0x3d8bfd, 1.0);
        }
        assert_eq!(solid[0], 0x3d8bfd);
    }
}
