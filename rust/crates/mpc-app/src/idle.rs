use winit::window::{Icon, Window};

use crate::font::{Canvas, GLYPH_WIDTH};

const SIZE: usize = 48;
const LOGO: &[u8; SIZE * SIZE * 4] = include_bytes!("../assets/mpc-hc-48.rgba");
const HINT: &str = "Drop a video file here — or press O to open";

pub(crate) fn icon() -> Icon {
    Icon::from_rgba(LOGO.to_vec(), SIZE as u32, SIZE as u32).expect("valid embedded MPC-HC icon")
}

pub(crate) fn draw(canvas: &mut Canvas<'_>, window: &Window) {
    let hint = hint(window);
    let text_width = hint.chars().count() * GLYPH_WIDTH;
    let scale = if canvas.width >= 2 * text_width + 16 {
        2
    } else {
        1
    };
    let height = (SIZE + 12 + 7) * scale;
    let x = canvas.width.saturating_sub(SIZE * scale) / 2;
    let y = canvas.height.saturating_sub(height) / 2;
    for (i, rgba) in LOGO.as_chunks::<4>().0.iter().enumerate() {
        let alpha = u32::from(rgba[3]);
        if alpha != 0 {
            // The idle canvas is black: composite source RGB over black.
            let component = |i: usize| u32::from(rgba[i]) * alpha / 255;
            let rgb = (component(0) << 16) | (component(1) << 8) | component(2);
            canvas.fill(
                x + (i % SIZE) * scale,
                y + (i / SIZE) * scale,
                scale,
                scale,
                rgb,
            );
        }
    }
    canvas.text(
        canvas.width.saturating_sub(text_width * scale) / 2,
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
