//! Runtime appearance: colour themes and accent choice.
//!
//! One window per process, so the selection lives in process-global atomics
//! and every chrome surface reads the palette through [`current`]. The default
//! (Dark + Blue) reproduces the historical colours exactly.

use std::sync::atomic::{AtomicU8, Ordering};

/// Colour theme for every chrome surface (menu, bars, panels, popups).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub(crate) enum Theme {
    #[default]
    Dark,
    Midnight,
    Light,
    Classic,
}

impl Theme {
    pub(crate) const ALL: [Theme; 4] = [Theme::Dark, Theme::Midnight, Theme::Light, Theme::Classic];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Theme::Dark => "Dark",
            Theme::Midnight => "Midnight",
            Theme::Light => "Light",
            Theme::Classic => "Classic",
        }
    }

    pub(crate) fn next(self) -> Self {
        match self {
            Theme::Dark => Theme::Midnight,
            Theme::Midnight => Theme::Light,
            Theme::Light => Theme::Classic,
            Theme::Classic => Theme::Dark,
        }
    }

    fn from_u8(v: u8) -> Self {
        Self::ALL.get(usize::from(v)).copied().unwrap_or(Self::Dark)
    }

    fn index(self) -> u8 {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as u8
    }
}

/// Highlight / selection colour used for active controls, sliders and focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub(crate) enum Accent {
    #[default]
    Blue,
    Purple,
    Green,
    Amber,
    Rose,
}

impl Accent {
    pub(crate) const ALL: [Accent; 5] = [
        Accent::Blue,
        Accent::Purple,
        Accent::Green,
        Accent::Amber,
        Accent::Rose,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Accent::Blue => "Blue",
            Accent::Purple => "Purple",
            Accent::Green => "Green",
            Accent::Amber => "Amber",
            Accent::Rose => "Rose",
        }
    }

    pub(crate) fn next(self) -> Self {
        let i = Self::ALL.iter().position(|a| *a == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    fn from_u8(v: u8) -> Self {
        Self::ALL.get(usize::from(v)).copied().unwrap_or(Self::Blue)
    }

    fn index(self) -> u8 {
        Self::ALL.iter().position(|a| *a == self).unwrap_or(0) as u8
    }

    /// Accent tuned for a dark background.
    fn dark(self) -> u32 {
        match self {
            Accent::Blue => 0x3d8bfd,
            Accent::Purple => 0x9b6dff,
            Accent::Green => 0x2ecc71,
            Accent::Amber => 0xe8a33d,
            Accent::Rose => 0xe8637a,
        }
    }

    /// Accent tuned for a light background (darker, higher contrast).
    fn light(self) -> u32 {
        match self {
            Accent::Blue => 0x1f6feb,
            Accent::Purple => 0x6f42c1,
            Accent::Green => 0x1a8f4c,
            Accent::Amber => 0xb8690a,
            Accent::Rose => 0xc2255c,
        }
    }

    /// Accent tuned for the Windows-classic grey.
    fn classic(self) -> u32 {
        match self {
            Accent::Blue => 0x0a246a,
            Accent::Purple => 0x4a2b8a,
            Accent::Green => 0x1f5c2e,
            Accent::Amber => 0x8a5a00,
            Accent::Rose => 0x8a1f3d,
        }
    }
}

/// Fully resolved colours for one draw pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Palette {
    pub menu_bg: u32,
    pub toolbar_bg: u32,
    pub status_bg: u32,
    pub dropdown_bg: u32,
    pub panel_bg: u32,
    pub text: u32,
    pub white: u32,
    pub accent: u32,
    pub border: u32,
    pub dropdown_border: u32,
    pub hover: u32,
    pub track_bg: u32,
    pub active_bg: u32,
    pub muted: u32,
    pub disabled: u32,
}

/// Blend `a` towards `b` by `t` (0..=1), per channel.
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |shift: u32| -> u32 {
        let x = ((a >> shift) & 0xff) as f32;
        let y = ((b >> shift) & 0xff) as f32;
        (x + (y - x) * t).round().clamp(0.0, 255.0) as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Resolve a theme + accent pair into concrete colours.
pub(crate) fn palette(theme: Theme, accent: Accent) -> Palette {
    match theme {
        Theme::Dark => {
            let accent = accent.dark();
            Palette {
                menu_bg: 0x1f1f1f,
                toolbar_bg: 0x2b2b2b,
                status_bg: 0x1f1f1f,
                dropdown_bg: 0x2b2b2b,
                panel_bg: 0x2b2b2b,
                text: 0xe6e6e6,
                white: 0xffffff,
                accent,
                border: 0x3c3c3c,
                dropdown_border: 0x4a4a4a,
                hover: 0x3a3a3a,
                track_bg: 0x4a4a4a,
                active_bg: mix(0x2b2b2b, accent, 0.30),
                muted: 0x9a9a9a,
                disabled: 0x737373,
            }
        }
        Theme::Midnight => {
            let accent = accent.dark();
            Palette {
                menu_bg: 0x141a24,
                toolbar_bg: 0x1d2735,
                status_bg: 0x141a24,
                dropdown_bg: 0x1d2735,
                panel_bg: 0x1d2735,
                text: 0xe4ecf7,
                white: 0xffffff,
                accent,
                border: 0x2c3a4d,
                dropdown_border: 0x3a4b62,
                hover: 0x28374a,
                track_bg: 0x3c4c62,
                active_bg: mix(0x1d2735, accent, 0.30),
                muted: 0x9fb0c6,
                disabled: 0x6d7d93,
            }
        }
        Theme::Light => {
            let accent = accent.light();
            Palette {
                menu_bg: 0xf3f3f3,
                toolbar_bg: 0xfafafa,
                status_bg: 0xe9e9e9,
                dropdown_bg: 0xffffff,
                panel_bg: 0xffffff,
                text: 0x1b1b1b,
                white: 0x000000,
                accent,
                border: 0xcfcfcf,
                dropdown_border: 0xbdbdbd,
                hover: 0xe4e4e4,
                track_bg: 0xc9c9c9,
                active_bg: mix(0xffffff, accent, 0.22),
                muted: 0x6a6a6a,
                disabled: 0x9a9a9a,
            }
        }
        Theme::Classic => {
            let accent = accent.classic();
            Palette {
                menu_bg: 0xd4d0c8,
                toolbar_bg: 0xd4d0c8,
                status_bg: 0xd4d0c8,
                dropdown_bg: 0xd4d0c8,
                panel_bg: 0xd4d0c8,
                text: 0x000000,
                white: 0x000000,
                accent,
                border: 0x808080,
                dropdown_border: 0x404040,
                hover: 0xc0bcb4,
                track_bg: 0x808080,
                active_bg: mix(0xd4d0c8, accent, 0.25),
                muted: 0x555555,
                disabled: 0x8a8680,
            }
        }
    }
}

static THEME: AtomicU8 = AtomicU8::new(0);
static ACCENT_ID: AtomicU8 = AtomicU8::new(0);

pub(crate) fn theme() -> Theme {
    Theme::from_u8(THEME.load(Ordering::Relaxed))
}

pub(crate) fn accent() -> Accent {
    Accent::from_u8(ACCENT_ID.load(Ordering::Relaxed))
}

/// Theme at position `index` in [`Theme::ALL`] (menu entries).
pub(crate) fn theme_at(index: u8) -> Theme {
    Theme::from_u8(index)
}

pub(crate) fn set_theme(theme: Theme) {
    THEME.store(theme.index(), Ordering::Relaxed);
}

pub(crate) fn set_accent(accent: Accent) {
    ACCENT_ID.store(accent.index(), Ordering::Relaxed);
}

/// Colours for the currently selected theme + accent.
pub(crate) fn current() -> Palette {
    palette(theme(), accent())
}

/// Relative luminance (0..=255) of a 0xRRGGBB colour.
#[cfg(test)]
pub(crate) fn luma(color: u32) -> u32 {
    let r = (color >> 16) & 0xff;
    let g = (color >> 8) & 0xff;
    let b = color & 0xff;
    (2126 * r + 7152 * g + 722 * b) / 10_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_palette_matches_the_classic_dark_theme() {
        let p = palette(Theme::Dark, Accent::Blue);
        assert_eq!(p.menu_bg, 0x1f1f1f);
        assert_eq!(p.toolbar_bg, 0x2b2b2b);
        assert_eq!(p.text, 0xe6e6e6);
        assert_eq!(p.accent, 0x3d8bfd);
        assert_eq!(p.border, 0x3c3c3c);
        assert_eq!(p.hover, 0x3a3a3a);
        assert_eq!(p.track_bg, 0x4a4a4a);
        assert_eq!(p.disabled, 0x737373);
    }

    #[test]
    fn every_theme_keeps_text_readable_on_its_backgrounds() {
        for theme in Theme::ALL {
            for accent in Accent::ALL {
                let p = palette(theme, accent);
                for bg in [
                    p.menu_bg,
                    p.toolbar_bg,
                    p.status_bg,
                    p.panel_bg,
                    p.dropdown_bg,
                ] {
                    let diff = luma(p.text).max(luma(bg)) - luma(p.text).min(luma(bg));
                    assert!(
                        diff >= 90,
                        "{theme:?}/{accent:?}: text {:06x} on {bg:06x} too low contrast",
                        p.text
                    );
                }
                // Accent must stand out from the hover / active background.
                let diff = luma(p.accent).abs_diff(luma(p.active_bg));
                assert!(diff >= 40, "{theme:?}/{accent:?}: accent lost on active bg");
            }
        }
    }

    #[test]
    fn selection_cycles_and_round_trips_through_the_globals() {
        let mut t = Theme::Dark;
        for _ in 0..Theme::ALL.len() {
            t = t.next();
        }
        assert_eq!(t, Theme::Dark);
        let mut a = Accent::Blue;
        for _ in 0..Accent::ALL.len() {
            a = a.next();
        }
        assert_eq!(a, Accent::Blue);

        set_theme(Theme::Light);
        set_accent(Accent::Green);
        assert_eq!(current().panel_bg, 0xffffff);
        assert_eq!(
            current().accent,
            palette(Theme::Light, Accent::Green).accent
        );
        // Restore the defaults so other tests see the historical palette.
        set_theme(Theme::Dark);
        set_accent(Accent::Blue);
        assert_eq!(current(), palette(Theme::Dark, Accent::Blue));
    }
}
