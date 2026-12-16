use winit::window::{Icon, Window};

use crate::chrome::Rect;
use crate::font::{Canvas, GLYPH_WIDTH};

const SIZE: usize = 48;
const LOGO: &[u8; SIZE * SIZE * 4] = include_bytes!("../assets/mpc-hc-48.rgba");
const HINT: &str = "Drop a video file here — or press O to open";

pub(crate) fn icon() -> Icon {
    Icon::from_rgba(LOGO.to_vec(), SIZE as u32, SIZE as u32).expect("valid embedded MPC-HC icon")
}

/// Draw the 48x48 MPC-HC logo at `scale`, compositing its alpha over `bg`.
pub(crate) fn draw_logo(canvas: &mut Canvas<'_>, x: usize, y: usize, scale: usize, bg: u32) {
    let bg_r = (bg >> 16) & 0xff;
    let bg_g = (bg >> 8) & 0xff;
    let bg_b = bg & 0xff;
    for (i, rgba) in LOGO.as_chunks::<4>().0.iter().enumerate() {
        let alpha = u32::from(rgba[3]);
        if alpha == 0 {
            continue;
        }
        let blend = |c: u32, back: u32| (c * alpha + back * (255 - alpha)) / 255;
        let r = blend(u32::from(rgba[0]), bg_r).min(255);
        let g = blend(u32::from(rgba[1]), bg_g).min(255);
        let b = blend(u32::from(rgba[2]), bg_b).min(255);
        canvas.fill(
            x + (i % SIZE) * scale,
            y + (i / SIZE) * scale,
            scale,
            scale,
            (r << 16) | (g << 8) | b,
        );
    }
}

/// Idle screen: logo + hint centered inside the video `area`.
pub(crate) fn draw(canvas: &mut Canvas<'_>, window: &Window, area: Rect) {
    let hint = hint(window);
    let text_width = hint.chars().count() * GLYPH_WIDTH;
    let scale = if area.w >= 2 * text_width + 16 { 2 } else { 1 };
    let height = (SIZE + 12 + 7) * scale;
    let x = area.x + area.w.saturating_sub(SIZE * scale) / 2;
    let y = area.y + area.h.saturating_sub(height) / 2;
    draw_logo(canvas, x, y, scale, 0);
    canvas.text(
        area.x + area.w.saturating_sub(text_width * scale) / 2,
        y + (SIZE + 12) * scale,
        hint,
        scale,
        0xd8d8d8,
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
