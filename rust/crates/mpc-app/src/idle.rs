use winit::window::{Icon, Window};

use crate::chrome::Rect;
use crate::text::{self, Canvas};

const LOGO_SIZE: usize = 48;
const LOGO: &[u8; LOGO_SIZE * LOGO_SIZE * 4] = include_bytes!("../assets/mpc-hc-48.rgba");
const ICON_SIZE: usize = 256;
const ICON_PIXELS: &[u8; ICON_SIZE * ICON_SIZE * 4] = include_bytes!("../assets/mpc-hc-256.rgba");
const SPLASH_W: usize = 310;
const SPLASH_H: usize = 150;
const SPLASH: &[u8; SPLASH_W * SPLASH_H * 4] = include_bytes!("../assets/splash.rgba");
const HINT: &str = "Drop a video file here — or press O to open";
const HINT_COLOR: u32 = 0xb9c0cc;
const SPLASH_GAP: usize = 14;

pub(crate) fn icon() -> Icon {
    Icon::from_rgba(ICON_PIXELS.to_vec(), ICON_SIZE as u32, ICON_SIZE as u32)
        .expect("valid embedded MPC-HC icon")
}

/// Draw the 48x48 MPC-HC logo at `scale`, compositing its alpha over `bg`.
pub(crate) fn draw_logo(canvas: &mut Canvas<'_>, x: usize, y: usize, scale: usize, bg: u32) {
    draw_rgba(canvas, LOGO, LOGO_SIZE, LOGO_SIZE, x, y, scale, bg);
}

/// Draw straight-alpha RGBA pixels at `scale`, compositing over `bg`. Clipped
/// to the canvas, so oversized images on tiny windows never panic.
#[allow(clippy::too_many_arguments)]
fn draw_rgba(
    canvas: &mut Canvas<'_>,
    data: &[u8],
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    scale: usize,
    bg: u32,
) {
    let bg_r = (bg >> 16) & 0xff;
    let bg_g = (bg >> 8) & 0xff;
    let bg_b = bg & 0xff;
    for py in 0..h {
        for px in 0..w {
            let i = (py * w + px) * 4;
            let Some(rgba) = data.get(i..i + 4) else {
                return;
            };
            let alpha = u32::from(rgba[3]);
            if alpha == 0 {
                continue;
            }
            let blend = |c: u32, back: u32| (c * alpha + back * (255 - alpha)) / 255;
            let r = blend(u32::from(rgba[0]), bg_r).min(255);
            let g = blend(u32::from(rgba[1]), bg_g).min(255);
            let b = blend(u32::from(rgba[2]), bg_b).min(255);
            canvas.fill(
                x + px * scale,
                y + py * scale,
                scale,
                scale,
                (r << 16) | (g << 8) | b,
            );
        }
    }
}

/// Idle screen: the classic MPC-HC splash (clapperboard mark + "MEDIA PLAYER
/// CLASSIC / HOME CINEMA" wordmark) with the drop/open hint below it, centred
/// inside the video `area`.
pub(crate) fn draw(canvas: &mut Canvas<'_>, window: &Window, area: Rect) {
    let hint = hint(window);
    let size = text::SIZE_HINT;
    let hint_w = text::width(size, hint);
    let hint_h = text::line_height(size);
    let gap = SPLASH_GAP;
    let can_double = area.w >= SPLASH_W * 2 && area.h >= SPLASH_H * 2 + gap * 2 + hint_h;
    let scale = if can_double { 2 } else { 1 };
    let sw = SPLASH_W * scale;
    let sh = SPLASH_H * scale;
    let total = sh + gap + hint_h;
    let x = area.x + area.w.saturating_sub(sw) / 2;
    let y = area.y + area.h.saturating_sub(total) / 2;
    draw_rgba(canvas, SPLASH, SPLASH_W, SPLASH_H, x, y, scale, 0);
    let text_x = area.x + area.w.saturating_sub(hint_w) / 2;
    text::draw_clipped(
        canvas,
        text_x,
        y + sh + gap,
        size,
        HINT_COLOR,
        hint,
        area.w.saturating_sub(text_x.saturating_sub(area.x)),
    );
}

fn hint(_window: &Window) -> &'static str {
    #[cfg(target_os = "linux")]
    {
        use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
        // Winit 0.30 emits DroppedFile on X11, but not native Wayland.
        if _window
            .display_handle()
            .is_ok_and(|handle| matches!(handle.as_raw(), RawDisplayHandle::Wayland(_)))
        {
            return "Press O to open a video file";
        }
    }
    HINT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_assets_match_their_declared_sizes() {
        assert_eq!(SPLASH.len(), SPLASH_W * SPLASH_H * 4);
        assert_eq!(ICON_PIXELS.len(), ICON_SIZE * ICON_SIZE * 4);
        assert_eq!(LOGO.len(), LOGO_SIZE * LOGO_SIZE * 4);
        // The original x64 splash has real content on an opaque black background.
        assert!(SPLASH
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[..3] != [0, 0, 0]));
        assert_eq!(&SPLASH[0..4], [0, 0, 0, 255]);
        // The window icon is fully opaque in its body.
        assert!(ICON_PIXELS.as_chunks::<4>().0.iter().any(|px| px[3] == 255));
    }

    #[test]
    fn splash_and_logo_clip_on_tiny_canvases_without_panicking() {
        for (w, h) in [(64, 40), (1, 1), (480, 260)] {
            let mut pixels = vec![0u32; w * h];
            let mut canvas = Canvas::new(&mut pixels, w, h);
            draw_rgba(&mut canvas, SPLASH, SPLASH_W, SPLASH_H, 0, 0, 1, 0);
            draw_rgba(&mut canvas, LOGO, LOGO_SIZE, LOGO_SIZE, 0, 0, 2, 0);
        }
        let mut pixels = vec![0u32; 480 * 260];
        let mut canvas = Canvas::new(&mut pixels, 480, 260);
        draw_rgba(&mut canvas, SPLASH, SPLASH_W, SPLASH_H, 0, 0, 1, 0);
        assert!(pixels.iter().any(|p| *p != 0), "splash drew nothing");
    }
}
