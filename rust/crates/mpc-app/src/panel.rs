//! In-window Settings and About panels drawn over the video with the
//! bitmap font (pure geometry + state, unit-tested without a window).

use crate::chrome::{draw_button, Rect, ACCENT, BORDER, HOVER, PANEL_BG, TEXT, WHITE};
use crate::font::{fit_text, Canvas};

const PAD: usize = 16;
const ROW_H: usize = 26;
const TITLE_H: usize = 30;
const BORDER_W: usize = 1;
const MIN_W: usize = 200;
const MIN_H: usize = 130;
const ABOUT_LOGO: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelKind {
    Settings,
    About,
    /// Media info for the current file (context menu Properties).
    Properties,
}

/// Dummy-persisted settings (real settings storage lives in another task).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Settings {
    pub volume: i32,
    pub fullscreen_on_start: bool,
    pub subtitles_visible: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 100,
            fullscreen_on_start: false,
            subtitles_visible: true,
        }
    }
}

impl Settings {
    /// Dummy persist: logs the values that a real settings store would keep.
    pub(crate) fn persist(&self) {
        crate::diagnostics::write(format_args!(
            "mpc-app: settings saved volume={} fullscreen_on_start={} subtitles_visible={}",
            self.volume.clamp(0, 100),
            self.fullscreen_on_start,
            self.subtitles_visible
        ));
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PanelState {
    pub kind: Option<PanelKind>,
}

impl PanelState {
    pub(crate) fn is_open(&self) -> bool {
        self.kind.is_some()
    }

    pub(crate) fn open(&mut self, kind: PanelKind) {
        self.kind = Some(kind);
    }

    pub(crate) fn close(&mut self) {
        self.kind = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelHit {
    Close,
    VolumeDown,
    VolumeUp,
    ToggleFullscreenOnStart,
    ToggleSubtitles,
}

fn desired_size(kind: PanelKind) -> (usize, usize) {
    match kind {
        PanelKind::Settings => (380, TITLE_H + ROW_H * 3 + 44),
        PanelKind::About => (400, TITLE_H + 96 + 56),
        PanelKind::Properties => (400, TITLE_H + ROW_H * 5 + 44),
    }
}

/// Centered panel rectangle, clamped to the window.
pub(crate) fn rect(kind: PanelKind, width: usize, height: usize) -> Option<Rect> {
    let (want_w, want_h) = desired_size(kind);
    let w = want_w.min(width.saturating_sub(8));
    let h = want_h.min(height.saturating_sub(8));
    if width < MIN_W || height < MIN_H || w < MIN_W || h < MIN_H {
        return None;
    }
    Some(Rect::new((width - w) / 2, (height - h) / 2, w, h))
}

struct SettingsRows {
    volume_down: Rect,
    volume_up: Rect,
    fullscreen: Rect,
    subtitles: Rect,
    close: Rect,
}

fn close_rect(p: Rect) -> Rect {
    let w = 64.min(p.w.saturating_sub(PAD * 2));
    let x = p.right().saturating_sub(PAD + w);
    let y = p.bottom().saturating_sub(PAD + 26);
    Rect::new(x, y, w, 22)
}

fn settings_rows(p: Rect) -> SettingsRows {
    let left = p.x + PAD;
    let right = p.right().saturating_sub(PAD);
    let row_w = p.w.saturating_sub(PAD * 2);
    let mut y = p.y + TITLE_H;
    let step_w = 24usize;

    let plus_x = right.saturating_sub(step_w);
    let minus_x = plus_x.saturating_sub(6 + step_w);
    let volume_down = Rect::new(minus_x, y + 2, step_w, 20);
    let volume_up = Rect::new(plus_x, y + 2, step_w, 20);
    y += ROW_H;
    let fullscreen = Rect::new(left, y, row_w, ROW_H);
    y += ROW_H;
    let subtitles = Rect::new(left, y, row_w, ROW_H);
    SettingsRows {
        volume_down,
        volume_up,
        fullscreen,
        subtitles,
        close: close_rect(p),
    }
}

fn about_logo_scale(p: Rect) -> usize {
    let avail = p.h.saturating_sub(TITLE_H + 8 + 34);
    if avail >= ABOUT_LOGO * 2 {
        2
    } else {
        1
    }
}

pub(crate) fn hit(
    kind: PanelKind,
    width: usize,
    height: usize,
    x: f64,
    y: f64,
) -> Option<PanelHit> {
    let p = rect(kind, width, height)?;
    match kind {
        PanelKind::Settings => {
            let rows = settings_rows(p);
            if rows.close.contains(x, y) {
                Some(PanelHit::Close)
            } else if rows.volume_down.contains(x, y) {
                Some(PanelHit::VolumeDown)
            } else if rows.volume_up.contains(x, y) {
                Some(PanelHit::VolumeUp)
            } else if rows.fullscreen.contains(x, y) {
                Some(PanelHit::ToggleFullscreenOnStart)
            } else if rows.subtitles.contains(x, y) {
                Some(PanelHit::ToggleSubtitles)
            } else {
                None
            }
        }
        PanelKind::About | PanelKind::Properties => {
            close_rect(p).contains(x, y).then_some(PanelHit::Close)
        }
    }
}

fn frame(canvas: &mut Canvas<'_>, p: Rect) {
    canvas.fill(p.x, p.y, p.w, p.h, PANEL_BG);
    canvas.fill(p.x, p.y, p.w, BORDER_W, ACCENT);
    canvas.fill(p.x, p.bottom() - BORDER_W, p.w, BORDER_W, BORDER);
    canvas.fill(p.x, p.y, BORDER_W, p.h, BORDER);
    canvas.fill(p.right() - BORDER_W, p.y, BORDER_W, p.h, BORDER);
}

fn checkbox_label(on: bool, label: &str) -> String {
    format!("[{}] {label}", if on { "X" } else { " " })
}

fn draw_settings(
    canvas: &mut Canvas<'_>,
    p: Rect,
    settings: &Settings,
    cursor: Option<(f64, f64)>,
) {
    frame(canvas, p);
    canvas.text(p.x + PAD, p.y + (TITLE_H - 14) / 2, "Settings", 2, TEXT);
    canvas.fill(
        p.x + PAD,
        p.y + TITLE_H - 4,
        p.w.saturating_sub(PAD * 2),
        1,
        BORDER,
    );
    let rows = settings_rows(p);
    let hovered = |r: Rect| cursor.is_some_and(|(x, y)| r.contains(x, y));

    let volume_y = p.y + TITLE_H + (ROW_H - 7) / 2;
    let volume_label = format!("Volume: {}", settings.volume.clamp(0, 100));
    canvas.text(p.x + PAD, volume_y, &volume_label, 1, TEXT);
    draw_button(
        canvas,
        rows.volume_down,
        "-",
        hovered(rows.volume_down),
        TEXT,
    );
    draw_button(canvas, rows.volume_up, "+", hovered(rows.volume_up), TEXT);

    for (row, on, label) in [
        (
            rows.fullscreen,
            settings.fullscreen_on_start,
            "Fullscreen on start",
        ),
        (
            rows.subtitles,
            settings.subtitles_visible,
            "Subtitles visible",
        ),
    ] {
        if hovered(row) {
            canvas.fill(row.x, row.y, row.w, row.h, HOVER);
        }
        let text = checkbox_label(on, label);
        canvas.text(row.x + 2, row.y + (ROW_H - 7) / 2, &text, 1, TEXT);
    }

    draw_button(canvas, rows.close, "Close", hovered(rows.close), TEXT);
}

fn draw_about(canvas: &mut Canvas<'_>, p: Rect, cursor: Option<(f64, f64)>) {
    frame(canvas, p);
    canvas.text(p.x + PAD, p.y + (TITLE_H - 14) / 2, "About", 2, TEXT);
    canvas.fill(
        p.x + PAD,
        p.y + TITLE_H - 4,
        p.w.saturating_sub(PAD * 2),
        1,
        BORDER,
    );
    let scale = about_logo_scale(p);
    let logo_x = p.x + PAD;
    let logo_y = p.y + TITLE_H + 4;
    crate::idle::draw_logo(canvas, logo_x, logo_y, scale, PANEL_BG);

    let text_x = logo_x + ABOUT_LOGO * scale + PAD;
    let text_y = logo_y + 4;
    canvas.text(text_x, text_y, "MPC-HC Rust", 2, WHITE);
    let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
    canvas.text(text_x, text_y + 26, &version, 1, TEXT);
    canvas.text(text_x, text_y + 40, "Rust rewrite", 1, TEXT);

    let close = close_rect(p);
    let hovered = cursor.is_some_and(|(x, y)| close.contains(x, y));
    draw_button(canvas, close, "Close", hovered, TEXT);
}

fn draw_properties(
    canvas: &mut Canvas<'_>,
    p: Rect,
    view: &crate::chrome::ChromeView<'_>,
    cursor: Option<(f64, f64)>,
) {
    frame(canvas, p);
    canvas.text(p.x + PAD, p.y + (TITLE_H - 14) / 2, "Properties", 2, TEXT);
    canvas.fill(
        p.x + PAD,
        p.y + TITLE_H - 4,
        p.w.saturating_sub(PAD * 2),
        1,
        BORDER,
    );
    let video = view
        .video_size
        .map(|(w, h)| format!("{w} x {h}"))
        .unwrap_or_else(|| "none".into());
    let volume = if view.muted {
        format!("{} (muted)", view.volume.clamp(0, 100))
    } else {
        format!("{}", view.volume.clamp(0, 100))
    };
    let duration = view
        .duration_ms
        .map(crate::chrome::stamp)
        .unwrap_or_else(|| "--:--:--".into());
    let rows = [
        ("File", view.name.to_string()),
        ("Video", video),
        (
            "State",
            crate::chrome::state_label(view.play_state).to_string(),
        ),
        (
            "Position",
            format!("{} / {}", crate::chrome::stamp(view.position_ms), duration),
        ),
        ("Volume", volume),
    ];
    let mut y = p.y + TITLE_H + 4;
    for (label, value) in rows {
        let line = fit_text(&format!("{label}: {value}"), p.w.saturating_sub(PAD * 2), 1);
        canvas.text(p.x + PAD, y, &line, 1, TEXT);
        y += ROW_H;
    }
    let close = close_rect(p);
    let hovered = cursor.is_some_and(|(x, y)| close.contains(x, y));
    draw_button(canvas, close, "Close", hovered, TEXT);
}

/// Draw the open panel over a dimmed frame; returns true when something was
/// drawn.
pub(crate) fn draw(
    canvas: &mut Canvas<'_>,
    state: &PanelState,
    settings: &Settings,
    cursor: Option<(f64, f64)>,
    view: &crate::chrome::ChromeView<'_>,
) -> bool {
    let Some(kind) = state.kind else {
        return false;
    };
    let Some(p) = rect(kind, canvas.width, canvas.height) else {
        return false;
    };
    canvas.shade(0, 0, canvas.width, canvas.height);
    match kind {
        PanelKind::Settings => draw_settings(canvas, p, settings, cursor),
        PanelKind::About => draw_about(canvas, p, cursor),
        PanelKind::Properties => draw_properties(canvas, p, view, cursor),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_and_about_panels_fit_common_windows() {
        for (w, h) in [(1280, 720), (640, 360), (320, 200), (240, 140)] {
            for kind in [PanelKind::Settings, PanelKind::About] {
                if let Some(p) = rect(kind, w, h) {
                    assert!(p.x + p.w <= w);
                    assert!(p.y + p.h <= h);
                    assert!(p.w >= MIN_W);
                    assert!(p.h >= MIN_H);
                }
            }
        }
        assert!(rect(PanelKind::Settings, 1280, 720).is_some());
        assert!(rect(PanelKind::Settings, 120, 80).is_none());
        assert!(rect(PanelKind::Settings, 0, 0).is_none());
    }

    #[test]
    fn settings_hit_testing_matches_layout() {
        let (w, h) = (1280, 720);
        let p = rect(PanelKind::Settings, w, h).unwrap();
        let rows = settings_rows(p);
        let center = |r: Rect| (r.x as f64 + r.w as f64 / 2.0, r.y as f64 + r.h as f64 / 2.0);
        let (x, y) = center(rows.volume_up);
        assert_eq!(
            hit(PanelKind::Settings, w, h, x, y),
            Some(PanelHit::VolumeUp)
        );
        let (x, y) = center(rows.volume_down);
        assert_eq!(
            hit(PanelKind::Settings, w, h, x, y),
            Some(PanelHit::VolumeDown)
        );
        let (x, y) = center(rows.fullscreen);
        assert_eq!(
            hit(PanelKind::Settings, w, h, x, y),
            Some(PanelHit::ToggleFullscreenOnStart)
        );
        let (x, y) = center(rows.subtitles);
        assert_eq!(
            hit(PanelKind::Settings, w, h, x, y),
            Some(PanelHit::ToggleSubtitles)
        );
        let (x, y) = center(rows.close);
        assert_eq!(hit(PanelKind::Settings, w, h, x, y), Some(PanelHit::Close));
        assert_eq!(hit(PanelKind::Settings, w, h, 1.0, 1.0), None);
        // All interactive rects stay inside the panel.
        for r in [
            rows.volume_down,
            rows.volume_up,
            rows.fullscreen,
            rows.subtitles,
            rows.close,
        ] {
            assert!(r.x >= p.x && r.right() <= p.right(), "{r:?} outside {p:?}");
            assert!(
                r.y >= p.y && r.bottom() <= p.bottom(),
                "{r:?} outside {p:?}"
            );
        }
    }

    #[test]
    fn about_close_button_is_hit_and_outside_clicks_miss() {
        let (w, h) = (640, 360);
        let p = rect(PanelKind::About, w, h).unwrap();
        let c = close_rect(p);
        assert_eq!(
            hit(PanelKind::About, w, h, c.x as f64 + 2.0, c.y as f64 + 2.0),
            Some(PanelHit::Close)
        );
        assert_eq!(hit(PanelKind::About, w, h, 2.0, 2.0), None);
    }

    #[test]
    fn settings_toggles_render_checkbox_state() {
        assert_eq!(
            checkbox_label(true, "Subtitles visible"),
            "[X] Subtitles visible"
        );
        assert_eq!(
            checkbox_label(false, "Fullscreen on start"),
            "[ ] Fullscreen on start"
        );
    }

    #[test]
    fn panel_state_opens_and_closes() {
        let mut state = PanelState::default();
        assert!(!state.is_open());
        state.open(PanelKind::Settings);
        assert!(state.is_open());
        state.close();
        assert!(!state.is_open());
    }
}
