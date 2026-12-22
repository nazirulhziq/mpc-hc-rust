//! In-window Settings and About panels drawn over the video with the scalable
//! text and vector icons (pure geometry + state, unit-tested without a window).

use crate::chrome::{draw_button, Rect, ACCENT, BORDER, HOVER, PANEL_BG, TEXT, WHITE};
use crate::icons::{self, Icon};
use crate::text::{self, Canvas};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const PAD: usize = 16;
const ROW_H: usize = 30;
const TITLE_H: usize = 36;
const BORDER_W: usize = 1;
const MIN_W: usize = 200;
const MIN_H: usize = 130;
const ABOUT_LOGO: usize = 48;
const TITLE_ICON: usize = 18;
const MUTED: u32 = 0x9a9a9a;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelKind {
    Settings,
    About,
    /// Media info for the current file (context menu Properties).
    Properties,
}

/// Per-user player options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Settings {
    pub volume: i32,
    pub fullscreen_on_start: bool,
    pub subtitles_visible: bool,
    /// Check GitHub for a newer release on startup (and pop the About panel
    /// with the version when one exists).
    pub auto_update: bool,
    /// Colour theme (Settings → Appearance).
    pub theme: crate::theme::Theme,
    /// Accent colour (Settings → Appearance).
    pub accent: crate::theme::Accent,
    /// Show the status bar ("stats for nerds" line under the seek bar).
    pub show_status: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 100,
            fullscreen_on_start: false,
            subtitles_visible: true,
            auto_update: true,
            theme: crate::theme::Theme::Dark,
            accent: crate::theme::Accent::Blue,
            show_status: false,
        }
    }
}

impl Settings {
    fn path() -> Option<PathBuf> {
        crate::favourites::default_store_path().map(|p| p.with_file_name("settings.conf"))
    }

    pub(crate) fn load() -> Self {
        Self::path().map_or_else(Self::default, |p| Self::load_from(&p))
    }

    fn load_from(path: &Path) -> Self {
        use crate::theme::{Accent, Theme};
        let mut out = Self::default();
        if let Ok(text) = std::fs::read_to_string(path) {
            for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
                match key {
                    "volume" => {
                        if let Ok(n) = value.parse::<i32>() {
                            out.volume = n.clamp(0, 100);
                        }
                    }
                    "fullscreen_on_start" => {
                        if let Ok(v) = value.parse() {
                            out.fullscreen_on_start = v;
                        }
                    }
                    "subtitles_visible" => {
                        if let Ok(v) = value.parse() {
                            out.subtitles_visible = v;
                        }
                    }
                    "auto_update" => {
                        if let Ok(v) = value.parse() {
                            out.auto_update = v;
                        }
                    }
                    "show_status" => {
                        if let Ok(v) = value.parse() {
                            out.show_status = v;
                        }
                    }
                    "theme" => {
                        if let Some(v) = Theme::ALL.into_iter().find(|v| v.label() == value) {
                            out.theme = v;
                        }
                    }
                    "accent" => {
                        if let Some(v) = Accent::ALL.into_iter().find(|v| v.label() == value) {
                            out.accent = v;
                        }
                    }
                    _ => {}
                }
            }
        }
        out
    }

    fn save_to(&self, path: &Path) -> io::Result<()> {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        writeln!(file, "volume={}\nfullscreen_on_start={}\nsubtitles_visible={}\nauto_update={}\ntheme={}\naccent={}\nshow_status={}", self.volume.clamp(0, 100), self.fullscreen_on_start, self.subtitles_visible, self.auto_update, self.theme.label(), self.accent.label(), self.show_status)?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|err| err.error)?;
        Ok(())
    }

    pub(crate) fn persist(&self) {
        if let Some(path) = Self::path() {
            if let Err(err) = self.save_to(&path) {
                crate::diagnostics::write(format_args!("mpc-app: could not save settings: {err}"));
            }
        }
    }
}

#[cfg(test)]
mod settings_storage_tests {
    use super::Settings;

    #[test]
    fn options_survive_reload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mpc-app/settings.conf");
        let custom = Settings {
            volume: 37,
            fullscreen_on_start: true,
            subtitles_visible: false,
            auto_update: false,
            theme: crate::theme::Theme::Classic,
            accent: crate::theme::Accent::Amber,
            show_status: true,
        };
        custom.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), custom);
        Settings::default().save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
    }

    #[test]
    fn malformed_settings_keep_defaults_for_invalid_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.conf");
        assert_eq!(Settings::load_from(&path), Settings::default());
        std::fs::write(&path, "volume=400\nauto_update=false\ntheme=invalid\n").unwrap();
        assert_eq!(
            Settings::load_from(&path),
            Settings {
                volume: 100,
                auto_update: false,
                ..Settings::default()
            }
        );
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
    /// `[ ] Check for updates automatically` row in Settings.
    ToggleAutoUpdate,
    /// Show / hide the status bar (stats line).
    ToggleStatusBar,
    /// Next colour theme in the Settings → Appearance row.
    CycleTheme,
    /// Next accent colour.
    CycleAccent,
    /// "Check for updates" button in About (or "Download …" when an update
    /// is available — the handler opens the release page then).
    CheckUpdate,
}

fn desired_size(kind: PanelKind) -> (usize, usize) {
    match kind {
        PanelKind::Settings => (400, TITLE_H + ROW_H * 7 + 56),
        PanelKind::About => (420, TITLE_H + 96 + 64),
        PanelKind::Properties => (420, TITLE_H + ROW_H * 13 + 56),
    }
}

/// Bottom-left button in the About panel ("Check for updates" / "Download").
fn about_update_button(p: Rect) -> Rect {
    let close = close_rect(p);
    let w = 168.min(close.x.saturating_sub(p.x + PAD + 8));
    Rect::new(p.x + PAD, close.y, w, close.h)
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
    auto_update: Rect,
    status_bar: Rect,
    theme: Rect,
    accent: Rect,
    close: Rect,
}

fn close_rect(p: Rect) -> Rect {
    let w = 76.min(p.w.saturating_sub(PAD * 2));
    let x = p.right().saturating_sub(PAD + w);
    let y = p.bottom().saturating_sub(PAD + 28);
    Rect::new(x, y, w, 28)
}

fn settings_rows(p: Rect) -> SettingsRows {
    let left = p.x + PAD;
    let right = p.right().saturating_sub(PAD);
    let row_w = p.w.saturating_sub(PAD * 2);
    let mut y = p.y + TITLE_H;
    let step_w = 28usize;
    let step_h = 24usize;
    let step_y = y + (ROW_H - step_h) / 2;

    let plus_x = right.saturating_sub(step_w);
    let minus_x = plus_x.saturating_sub(6 + step_w);
    let volume_down = Rect::new(minus_x, step_y, step_w, step_h);
    let volume_up = Rect::new(plus_x, step_y, step_w, step_h);
    y += ROW_H;
    let fullscreen = Rect::new(left, y, row_w, ROW_H);
    y += ROW_H;
    let subtitles = Rect::new(left, y, row_w, ROW_H);
    y += ROW_H;
    let auto_update = Rect::new(left, y, row_w, ROW_H);
    y += ROW_H;
    let status_bar = Rect::new(left, y, row_w, ROW_H);
    y += ROW_H;
    let theme = Rect::new(left, y, row_w, ROW_H);
    y += ROW_H;
    let accent = Rect::new(left, y, row_w, ROW_H);
    SettingsRows {
        volume_down,
        volume_up,
        fullscreen,
        subtitles,
        auto_update,
        status_bar,
        theme,
        accent,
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
            } else if rows.status_bar.contains(x, y) {
                Some(PanelHit::ToggleStatusBar)
            } else if rows.auto_update.contains(x, y) {
                Some(PanelHit::ToggleAutoUpdate)
            } else if rows.theme.contains(x, y) {
                Some(PanelHit::CycleTheme)
            } else if rows.accent.contains(x, y) {
                Some(PanelHit::CycleAccent)
            } else {
                None
            }
        }
        PanelKind::About => {
            if close_rect(p).contains(x, y) {
                Some(PanelHit::Close)
            } else if about_update_button(p).contains(x, y) {
                Some(PanelHit::CheckUpdate)
            } else {
                None
            }
        }
        PanelKind::Properties => close_rect(p).contains(x, y).then_some(PanelHit::Close),
    }
}

fn frame(canvas: &mut Canvas<'_>, p: Rect) {
    canvas.fill(p.x, p.y, p.w, p.h, PANEL_BG());
    canvas.fill(p.x, p.y, p.w, BORDER_W, ACCENT());
    canvas.fill(p.x, p.bottom() - BORDER_W, p.w, BORDER_W, BORDER());
    canvas.fill(p.x, p.y, BORDER_W, p.h, BORDER());
    canvas.fill(p.right() - BORDER_W, p.y, BORDER_W, p.h, BORDER());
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
    let title_y = text::center_y(p.y, TITLE_H - 4, text::SIZE_TITLE);
    icons::draw(
        canvas,
        Icon::Settings,
        p.x + PAD,
        title_y.saturating_sub(1),
        TITLE_ICON,
        ACCENT(),
    );
    text::draw_semibold(
        canvas,
        p.x + PAD + TITLE_ICON + 8,
        title_y,
        text::SIZE_TITLE,
        TEXT(),
        "Settings",
    );
    canvas.fill(
        p.x + PAD,
        p.y + TITLE_H - 4,
        p.w.saturating_sub(PAD * 2),
        1,
        BORDER(),
    );
    let rows = settings_rows(p);
    let hovered = |r: Rect| cursor.is_some_and(|(x, y)| r.contains(x, y));

    let size = text::SIZE_PANEL;
    let volume_y = text::center_y(p.y + TITLE_H, ROW_H, size);
    let volume_label = format!("Volume: {}", settings.volume.clamp(0, 100));
    text::draw(canvas, p.x + PAD, volume_y, size, TEXT(), &volume_label);
    draw_button(
        canvas,
        rows.volume_down,
        "-",
        hovered(rows.volume_down),
        TEXT(),
    );
    draw_button(canvas, rows.volume_up, "+", hovered(rows.volume_up), TEXT());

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
        (
            rows.auto_update,
            settings.auto_update,
            "Check for updates automatically",
        ),
        (
            rows.status_bar,
            settings.show_status,
            "Show status bar (stats)",
        ),
    ] {
        if hovered(row) {
            canvas.fill(row.x, row.y, row.w, row.h, HOVER());
        }
        let text = checkbox_label(on, label);
        let ty = text::center_y(row.y, ROW_H, size);
        text::draw(canvas, row.x + 4, ty, size, TEXT(), &text);
    }

    for (row, text) in [
        (
            rows.theme,
            format!("Theme: {}   (click to change)", settings.theme.label()),
        ),
        (
            rows.accent,
            format!("Accent: {}   (click to change)", settings.accent.label()),
        ),
    ] {
        if hovered(row) {
            canvas.fill(row.x, row.y, row.w, row.h, HOVER());
        }
        let ty = text::center_y(row.y, ROW_H, size);
        let line = text::fit(&text, row.w.saturating_sub(8), size);
        text::draw(canvas, row.x + 4, ty, size, TEXT(), &line);
        // Swatch of the accent next to the label.
        if row == rows.accent {
            let sw = 12;
            let sx = row.right().saturating_sub(sw + 8);
            let sy = row.y + (row.h.saturating_sub(sw)) / 2;
            icons::fill_rounded(canvas, sx, sy, sw, sw, 3.0, ACCENT());
        }
    }
    // App icon preview in the footer, beside Close.
    let logo_y = p.bottom().saturating_sub(PAD + 40);
    crate::idle::draw_logo(canvas, p.x + PAD, logo_y, 1, PANEL_BG());

    draw_button(canvas, rows.close, "Close", hovered(rows.close), TEXT());
}

fn draw_about(
    canvas: &mut Canvas<'_>,
    p: Rect,
    cursor: Option<(f64, f64)>,
    update: &crate::update::State,
) {
    frame(canvas, p);
    let title_y = text::center_y(p.y, TITLE_H - 4, text::SIZE_TITLE);
    text::draw_semibold(
        canvas,
        p.x + PAD,
        title_y,
        text::SIZE_TITLE,
        TEXT(),
        "About",
    );
    canvas.fill(
        p.x + PAD,
        p.y + TITLE_H - 4,
        p.w.saturating_sub(PAD * 2),
        1,
        BORDER(),
    );
    let scale = about_logo_scale(p);
    let logo_x = p.x + PAD;
    let logo_y = p.y + TITLE_H + 4;
    crate::idle::draw_logo(canvas, logo_x, logo_y, scale, PANEL_BG());

    let text_x = logo_x + ABOUT_LOGO * scale + PAD;
    let text_y = logo_y + 4;
    text::draw_semibold(
        canvas,
        text_x,
        text_y,
        text::SIZE_TITLE,
        WHITE(),
        "MPC-HC Rust",
    );
    let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
    let body = text::SIZE_PANEL;
    let step = text::line_height(body) + 6;
    text::draw(canvas, text_x, text_y + 26, body, TEXT(), &version);
    text::draw(
        canvas,
        text_x,
        text_y + 26 + step,
        body,
        TEXT(),
        "Rust rewrite",
    );
    // Update status line (also shown when something is available).
    let status = crate::update::status_line(update);
    let status_color = match update {
        crate::update::State::Available(tag)
            if crate::update::is_newer(crate::update::CURRENT, tag) =>
        {
            ACCENT()
        }
        crate::update::State::Failed(_) => 0xd98a8a,
        _ => MUTED,
    };
    let status_w = p.right().saturating_sub(PAD + text_x);
    let status_line = text::fit(&status, status_w, body);
    text::draw_clipped(
        canvas,
        text_x,
        text_y + 26 + step * 2,
        body,
        status_color,
        &status_line,
        status_w,
    );

    let close = close_rect(p);
    let hovered = cursor.is_some_and(|(x, y)| close.contains(x, y));
    draw_button(canvas, close, "Close", hovered, TEXT());
    let check = about_update_button(p);
    if check.w > 0 {
        let available = matches!(
            update,
            crate::update::State::Available(tag)
                if crate::update::is_newer(crate::update::CURRENT, tag)
        );
        let label = if available {
            "Download update"
        } else {
            "Check for updates"
        };
        let label = text::fit(label, check.w.saturating_sub(12), text::SIZE_PANEL);
        draw_button(
            canvas,
            check,
            &label,
            cursor.is_some_and(|(x, y)| check.contains(x, y)),
            if available { ACCENT() } else { TEXT() },
        );
    }
}

fn draw_properties(
    canvas: &mut Canvas<'_>,
    p: Rect,
    view: &crate::chrome::ChromeView<'_>,
    cursor: Option<(f64, f64)>,
) {
    frame(canvas, p);
    let title_size = text::SIZE_TITLE;
    let title_y = text::center_y(p.y, TITLE_H - 4, title_size);
    text::draw(canvas, p.x + PAD, title_y, title_size, TEXT(), "Properties");
    canvas.fill(
        p.x + PAD,
        p.y + TITLE_H - 4,
        p.w.saturating_sub(PAD * 2),
        1,
        BORDER(),
    );
    let volume = if view.muted {
        format!("{} (muted)", view.volume.clamp(0, 100))
    } else {
        format!("{}", view.volume.clamp(0, 100))
    };
    let duration = view
        .duration_ms
        .map(crate::chrome::stamp)
        .unwrap_or_else(|| "--:--:--".into());
    let mut rows: Vec<(String, String)> = view
        .media_info
        .iter()
        .map(|(label, value)| (label.clone(), value.clone()))
        .collect();
    if rows.is_empty() {
        rows.push(("File".to_string(), view.name.to_string()));
    } else if let Some((_, name)) = rows.first_mut() {
        *name = view.name.to_string();
    }
    rows.push((
        "State".to_string(),
        crate::chrome::state_label(view.play_state).to_string(),
    ));
    rows.push((
        "Position".to_string(),
        format!("{} / {}", crate::chrome::stamp(view.position_ms), duration),
    ));
    rows.push(("Speed".to_string(), format!("{:.2}x", view.rate)));
    rows.push(("Volume".to_string(), volume));
    let mut y = p.y + TITLE_H + 4;
    let size = text::SIZE_PANEL;
    let inner = p.w.saturating_sub(PAD * 2);
    let limit = close_rect(p).y;
    for (label, value) in rows {
        if y + ROW_H > limit {
            break;
        }
        let line = text::fit(&format!("{label}: {value}"), inner, size);
        let ty = text::center_y(y, ROW_H, size);
        text::draw_clipped(canvas, p.x + PAD, ty, size, TEXT(), &line, inner);
        y += ROW_H;
    }
    let close = close_rect(p);
    let hovered = cursor.is_some_and(|(x, y)| close.contains(x, y));
    draw_button(canvas, close, "Close", hovered, TEXT());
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
        PanelKind::About => draw_about(canvas, p, cursor, &view.state.update),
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
