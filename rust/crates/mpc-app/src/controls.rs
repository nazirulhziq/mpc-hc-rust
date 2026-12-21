//! Player controls: playback transport, volume, rate, file/subtitle pickers
//! and the window chrome input routing (menu, toolbar, panels, video area).

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use mpc_core::TimeMs;
use mpc_player::PlayState;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::{Fullscreen, WindowLevel};

use crate::chrome::{fraction_to_ms, Drag, Layout, ToolbarHit};
use crate::menu::Action;
use crate::osd::ClickAction;
use crate::panel::{self, PanelHit};
use crate::playlist::Direction;
use crate::{diagnostic, now_ms, App, VOLUME_STEP};

const RATE_LADDER: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
/// One frame forward at the classic 25 fps stepping rate.
const FRAME_STEP_MS: i64 = 40;
const MEDIA_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "avi", "mov", "wmv", "mpg", "mpeg", "ts", "m2ts", "flv", "3gp",
    "ogv", "mp3", "m4a", "aac", "flac", "wav", "ogg", "opus", "wma",
];

/// Whether `(x, y)` lies on a visible chrome bar (menu, toolbar, status).
/// In fullscreen the video area covers the whole window, so right-clicks on
/// the overlaid bars must not open the context menu.
fn on_chrome_bars(layout: &Layout, x: f64, y: f64) -> bool {
    [layout.menu, layout.toolbar, layout.status]
        .into_iter()
        .flatten()
        .any(|bar| bar.contains(x, y))
}

/// Next faster playback rate on the ladder, clamped at 4x.
pub(crate) fn next_rate(rate: f64) -> f64 {
    step_rate(rate, 1)
}

/// Next slower playback rate on the ladder, clamped at 0.25x.
pub(crate) fn prev_rate(rate: f64) -> f64 {
    step_rate(rate, -1)
}

fn step_rate(rate: f64, direction: i32) -> f64 {
    let nearest = RATE_LADDER
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - rate).abs().total_cmp(&(*b - rate).abs()))
        .map_or(3, |(index, _)| index) as i32;
    let next = (nearest + direction).clamp(0, RATE_LADDER.len() as i32 - 1) as usize;
    RATE_LADDER[next]
}

pub(crate) fn is_media_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            MEDIA_EXTENSIONS
                .iter()
                .any(|known| known.eq_ignore_ascii_case(ext))
        })
}

/// Media files directly inside `dir`, sorted by path.
pub(crate) fn media_files_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_media_file(path))
        .collect();
    paths.sort();
    paths
}

impl App {
    /// Current chrome layout for the window size and fullscreen state.
    pub(crate) fn layout(&self, width: usize, height: usize) -> Layout {
        let fullscreen = self
            .window
            .as_ref()
            .is_some_and(|window| window.fullscreen().is_some());
        let now = now_ms();
        let chrome_visible = !fullscreen
            || self.osd.visible(now)
            || self.chrome.menu.is_open()
            || self.chrome.panel.is_open()
            || self.chrome.context.is_open();
        Layout::compute(
            width,
            height,
            fullscreen,
            chrome_visible,
            self.chrome.settings.show_status,
        )
    }

    /// Current player state used to build the right-click context menu.
    fn context_state(&self) -> crate::context::ContextState {
        crate::context::ContextState {
            playing: self.player.state() == PlayState::Playing,
            speed: self.player.rate(),
            fill: self.chrome.fill,
            subtitles: self.subtitles.is_enabled(),
            muted: self.player.is_muted(),
            playlist: self.playlist.visible,
            always_on_top: self.chrome.always_on_top,
            fullscreen: self
                .window
                .as_ref()
                .is_some_and(|window| window.fullscreen().is_some()),
        }
    }

    pub(super) fn toggle_playback(&mut self, now: i64) {
        if self.player.state() == PlayState::Empty {
            return;
        }
        let was_ended = self.player.state() == PlayState::Ended;
        match self.player.toggle(now) {
            Ok(()) => {
                if was_ended {
                    let position = self.player.position_at(now).as_ms();
                    self.reset_output(position);
                }
                if let Some(sink) = &self.sink {
                    sink.set_paused(self.player.state() != PlayState::Playing);
                }
            }
            Err(e) => diagnostic(format_args!("mpc-app: play/pause failed: {e}")),
        }
        self.osd.reveal(now);
        self.chrome.flash = Some(crate::chrome::Flash {
            playing: self.player.state() == PlayState::Playing,
            at_ms: now,
        });
        self.request_redraw();
    }

    /// MPC-HC's Stop: rewind to the start and clear the output buffers.
    pub(super) fn stop_playback(&mut self, now: i64) {
        if self.player.state() == PlayState::Empty {
            return;
        }
        match self.player.stop(now) {
            Ok(()) => {
                let position = self.player.position_at(now).as_ms();
                self.reset_output(position);
            }
            Err(e) => diagnostic(format_args!("mpc-app: stop failed: {e}")),
        }
        if let Some(sink) = &self.sink {
            sink.set_paused(true);
        }
        self.osd.reveal(now);
        self.request_redraw();
    }

    /// Toolbar Play: resume (or restart from the beginning when ended).
    pub(super) fn start_playback(&mut self, now: i64) {
        if self.player.state() == PlayState::Empty {
            return;
        }
        let was_ended = self.player.state() == PlayState::Ended;
        match self.player.play(now) {
            Ok(()) => {
                if was_ended {
                    let position = self.player.position_at(now).as_ms();
                    self.reset_output(position);
                }
                if let Some(sink) = &self.sink {
                    sink.set_paused(self.player.state() != PlayState::Playing);
                }
            }
            Err(e) => diagnostic(format_args!("mpc-app: play failed: {e}")),
        }
        self.osd.reveal(now);
        self.request_redraw();
    }

    /// Toolbar Pause: freeze playback without rewinding.
    pub(super) fn pause_playback(&mut self, now: i64) {
        if self.player.state() == PlayState::Empty {
            return;
        }
        self.player.pause(now);
        if let Some(sink) = &self.sink {
            sink.set_paused(true);
        }
        self.osd.reveal(now);
        self.request_redraw();
    }

    /// Toolbar step frame: pause, then advance one frame (40 ms).
    pub(super) fn step_frame(&mut self, now: i64) {
        if self.player.state() == PlayState::Empty {
            return;
        }
        if self.player.state() == PlayState::Playing {
            self.player.pause(now);
            if let Some(sink) = &self.sink {
                sink.set_paused(true);
            }
        }
        self.seek_relative(FRAME_STEP_MS);
        self.osd.reveal(now);
        self.request_redraw();
    }

    fn save_favourites(&self) {
        if let Err(e) = self.favourites.save() {
            diagnostic(format_args!("mpc-app: could not save favourites: {e}"));
        }
    }

    /// Add the currently open file to the favourites list and persist it.
    pub(super) fn add_favourite(&mut self) {
        let Some(path) = self.current_path.clone() else {
            diagnostic(format_args!(
                "mpc-app: no current file to add to favourites"
            ));
            return;
        };
        if self.favourites.add(&path) {
            self.save_favourites();
        }
    }

    /// Open the saved favourite at `index`.
    pub(super) fn open_favourite(&mut self, index: usize) {
        let Some(path) = self
            .favourites
            .items()
            .get(index)
            .map(|fav| fav.path.clone())
        else {
            return;
        };
        if let Err(e) = self.open_files(vec![path]) {
            crate::report_error(format_args!("{e}"));
        }
    }

    /// Remove every saved favourite and persist the empty list.
    pub(super) fn clear_favourites(&mut self) {
        if self.favourites.clear() {
            self.save_favourites();
        }
    }

    /// Close the current media and return to the idle screen.
    pub(super) fn close_track(&mut self) {
        let volume = self.player.volume();
        let muted = self.player.is_muted();
        self.player = mpc_player::Player::new();
        self.player.set_volume(volume);
        self.player.set_muted(muted);
        self.reset_output(0);
        self.video = None;
        self.audio = None;
        if let Some(sink) = &self.sink {
            sink.clear();
            sink.set_paused(true);
        }
        self.name.clear();
        self.media_info.clear();
        self.current_path = None;
        self.video_dims = None;
        self.fit_pending = false;
        self.subtitles = crate::sidecars::Sidecars::default();
        self.playlist = crate::playlist::Playlist::new(Vec::new());
        self.osd.cancel_pointer();
        self.request_redraw();
    }

    pub(super) fn fullscreen(&mut self) {
        let now = now_ms();
        if let Some(window) = &self.window {
            window.set_fullscreen(if window.fullscreen().is_some() {
                None
            } else {
                Some(Fullscreen::Borderless(None))
            });
        }
        self.osd.reveal(now);
        self.request_redraw();
    }

    /// `View → Half/Normal/Double size`: resize the window so the video area
    /// is `percent` of the video's native pixel size (chrome height added on
    /// top), clamped to the monitor's work area and kept centred.
    pub(super) fn zoom_to(&mut self, percent: u16) {
        let Some((vw, vh)) = self.video_dims else {
            return;
        };
        let Some(window) = self.window.clone() else {
            return;
        };
        if window.fullscreen().is_some() {
            return;
        }
        let (avail_w, avail_h) = crate::monitor_work_area(&window);
        let chrome_h = crate::windowed_chrome_height(&window, self.chrome.settings.show_status);
        let scale = f64::from(percent.max(10)) / 100.0;
        let mut w = (f64::from(vw) * scale).round() as u32;
        let mut h = (f64::from(vh) * scale).round() as u32 + chrome_h;
        if h > avail_h {
            let factor = f64::from(avail_h) / f64::from(h.max(1));
            w = (f64::from(w) * factor).round() as u32;
            h = avail_h;
        }
        if w > avail_w {
            let factor = f64::from(avail_w) / f64::from(w.max(1));
            w = avail_w;
            h = ((f64::from(h) * factor).round() as u32).max(crate::MIN_INNER_H);
        }
        let w = w.max(crate::MIN_INNER_W);
        let h = h.max(crate::MIN_INNER_H);
        let _ = window.request_inner_size(winit::dpi::LogicalSize::new(w as f64, h as f64));
        let (mon_w, mon_h) = crate::monitor_logical_size(&window);
        let (x, y) = crate::window_origin(mon_w, mon_h, w, h);
        window.set_outer_position(winit::dpi::LogicalPosition::new(x as f64, y as f64));
        self.request_redraw();
    }

    pub(super) fn toggle_on_top(&mut self) {
        self.chrome.always_on_top = !self.chrome.always_on_top;
        if let Some(window) = &self.window {
            window.set_window_level(if self.chrome.always_on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            });
        }
    }

    pub(super) fn change_volume(&mut self, delta: i32) {
        self.set_volume(self.player.volume() + delta);
    }

    pub(super) fn set_volume(&mut self, volume: i32) {
        self.player.set_volume(volume);
        let v = self.player.volume();
        self.volume.store(v, Ordering::Relaxed);
        self.chrome.settings.volume = v;
        if let Some(g) = &self.sink_gain {
            g.volume.store(v, Ordering::Relaxed);
        }
    }

    pub(super) fn toggle_mute(&mut self) {
        self.player.toggle_mute();
        let m = i32::from(self.player.is_muted());
        self.muted.store(m, Ordering::Relaxed);
        if let Some(g) = &self.sink_gain {
            g.muted.store(m, Ordering::Relaxed);
        }
    }

    pub(super) fn change_rate(&mut self, rate: f64, now: i64) {
        if self.player.state() == PlayState::Empty {
            return;
        }
        match self.player.set_rate(rate, now) {
            Ok(()) => {}
            Err(e) => diagnostic(format_args!("mpc-app: speed change failed: {e}")),
        }
        self.osd.reveal(now);
        self.request_redraw();
    }

    pub(super) fn switch_track(&mut self, direction: Direction) {
        for i in self.playlist.candidates(direction) {
            let path = self.playlist.path(i).to_path_buf();
            match self.open_track(&path) {
                Ok(()) => {
                    self.playlist.select(i);
                    return;
                }
                Err(e) => diagnostic(format_args!("mpc-app: {e}")),
            }
        }
    }

    pub(super) fn pick_files(&mut self) {
        #[cfg(any(windows, target_os = "linux"))]
        {
            let Some(window) = self.window.clone() else {
                return;
            };
            let was_playing = self.player.state() == PlayState::Playing;
            if was_playing {
                self.toggle_playback(now_ms());
            }
            if let Some(paths) = rfd::FileDialog::new()
                .set_title("Open media files")
                .set_parent(window.as_ref())
                .pick_files()
            {
                if let Err(e) = self.open_files(paths) {
                    crate::report_error(format_args!("{e}"));
                }
            }
            if was_playing && self.player.state() == PlayState::Paused {
                self.toggle_playback(now_ms());
            }
        }
    }

    pub(super) fn pick_folder(&mut self) {
        #[cfg(any(windows, target_os = "linux"))]
        {
            let Some(window) = self.window.clone() else {
                return;
            };
            let was_playing = self.player.state() == PlayState::Playing;
            if was_playing {
                self.toggle_playback(now_ms());
            }
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Open folder")
                .set_parent(window.as_ref())
                .pick_folder()
            {
                let paths = media_files_in(&dir);
                if paths.is_empty() {
                    crate::report_error(format_args!("no media files in {}", dir.display()));
                } else if let Err(e) = self.open_files(paths) {
                    crate::report_error(format_args!("{e}"));
                }
            }
            if was_playing && self.player.state() == PlayState::Paused {
                self.toggle_playback(now_ms());
            }
        }
    }

    pub(super) fn pick_subtitle(&mut self) {
        #[cfg(any(windows, target_os = "linux"))]
        {
            let Some(window) = self.window.clone() else {
                return;
            };
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Load subtitle")
                .set_parent(window.as_ref())
                .add_filter("Subtitles", &["srt", "vtt", "ass", "ssa"])
                .pick_file()
            {
                if !self.subtitles.add_file(path.clone()) {
                    diagnostic(format_args!(
                        "mpc-app: could not add subtitle {}",
                        path.display()
                    ));
                }
            }
        }
    }

    pub(super) fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Execute a chrome action (menu item, toolbar button or hotkey).
    pub(super) fn dispatch(&mut self, action: Action, now: i64) {
        match action {
            Action::OpenFile => self.pick_files(),
            Action::OpenFolder => self.pick_folder(),
            Action::CloseFile => self.close_track(),
            Action::Exit => self.exit_requested = true,
            Action::TogglePlaylist => self.playlist.visible = !self.playlist.visible,
            Action::ToggleFullscreen => self.fullscreen(),
            Action::ToggleOnTop => self.toggle_on_top(),
            Action::ToggleAutoFit => self.toggle_auto_fit(),
            Action::TogglePlay => self.toggle_playback(now),
            Action::Play => self.start_playback(now),
            Action::Pause => self.pause_playback(now),
            Action::Stop => self.stop_playback(now),
            Action::StepFrame => self.step_frame(now),
            Action::SpeedUp => {
                let rate = next_rate(self.player.rate());
                self.change_rate(rate, now);
            }
            Action::SpeedDown => {
                let rate = prev_rate(self.player.rate());
                self.change_rate(rate, now);
            }
            Action::SpeedReset => self.change_rate(1.0, now),
            Action::SeekRelative(delta) => self.seek_relative(delta),
            Action::FavouriteAdd => self.add_favourite(),
            Action::OpenFavourite(index) => self.open_favourite(index),
            Action::FavouritesClear => self.clear_favourites(),
            Action::SubtitleToggle => {
                self.subtitles.toggle();
                self.chrome.settings.subtitles_visible = self.subtitles.is_enabled();
            }
            Action::SubtitleCycle => self.subtitles.cycle(),
            Action::SubtitleLoad => self.pick_subtitle(),
            Action::OpenSettings => {
                self.chrome.settings.volume = self.player.volume();
                self.chrome.settings.subtitles_visible = self.subtitles.is_enabled();
                self.chrome.panel.open(panel::PanelKind::Settings);
            }
            Action::OpenAbout => self.chrome.panel.open(panel::PanelKind::About),
            Action::ToggleMute => self.toggle_mute(),
            Action::PreviousTrack => self.switch_track(Direction::Previous),
            Action::NextTrack => self.switch_track(Direction::Next),
            Action::SetRate(cents) => {
                let rate = f64::from(cents) / 100.0;
                self.change_rate(rate, now);
            }
            Action::VolumeUp => self.change_volume(VOLUME_STEP),
            Action::VolumeDown => self.change_volume(-VOLUME_STEP),
            Action::ToggleStatusBar => {
                self.chrome.settings.show_status = !self.chrome.settings.show_status;
                self.request_redraw();
            }
            Action::SetTheme(index) => {
                let theme = crate::theme::theme_at(index);
                self.chrome.settings.theme = theme;
                crate::theme::set_theme(theme);
                self.request_redraw();
            }
            Action::CheckUpdate => self.start_update_check(),
            Action::Zoom(percent) => self.zoom_to(percent),
            Action::VideoAutoFit => self.chrome.fill = false,
            Action::VideoFill => self.chrome.fill = true,
            Action::OpenProperties => self.chrome.panel.open(panel::PanelKind::Properties),
        }
        self.osd.reveal(now);
        self.request_redraw();
    }

    pub(super) fn apply_fraction(&mut self, fraction: f64, now: i64) {
        if let Some(duration) = self.player.duration() {
            self.seek_to(TimeMs(fraction_to_ms(fraction, duration.as_ms())), now);
        }
    }

    fn panel_hit(&mut self, hit: PanelHit) {
        match hit {
            PanelHit::Close => {
                self.chrome.panel.close();
            }
            PanelHit::VolumeDown => self.change_volume(-VOLUME_STEP),
            PanelHit::VolumeUp => self.change_volume(VOLUME_STEP),
            PanelHit::ToggleFullscreenOnStart => {
                self.chrome.settings.fullscreen_on_start =
                    !self.chrome.settings.fullscreen_on_start;
            }
            PanelHit::ToggleSubtitles => {
                let on = !self.subtitles.is_enabled();
                self.subtitles.set_enabled(on);
                self.chrome.settings.subtitles_visible = on;
            }
            PanelHit::ToggleAutoUpdate => {
                self.chrome.settings.auto_update = !self.chrome.settings.auto_update;
            }
            PanelHit::ToggleStatusBar => {
                self.chrome.settings.show_status = !self.chrome.settings.show_status;
                self.request_redraw();
            }
            PanelHit::CycleTheme => {
                let next = self.chrome.settings.theme.next();
                self.chrome.settings.theme = next;
                crate::theme::set_theme(next);
                self.request_redraw();
            }
            PanelHit::CycleAccent => {
                let next = self.chrome.settings.accent.next();
                self.chrome.settings.accent = next;
                crate::theme::set_accent(next);
                self.request_redraw();
            }
            PanelHit::CheckUpdate => {
                let available = match &self.chrome.update {
                    crate::update::State::Available(tag)
                        if crate::update::is_newer(crate::update::CURRENT, tag) =>
                    {
                        Some(tag.clone())
                    }
                    _ => None,
                };
                match available {
                    // Seamless: download the installer and run it, no browser.
                    Some(tag) => self.start_update_install(tag),
                    None => self.start_update_check(),
                }
            }
        }
        self.chrome.settings.persist();
    }

    /// Advance a seek-bar drag (throttled seeks while the button is held).
    pub(super) fn tick_pointer(&mut self, now: i64) {
        if !self.chrome.dragging_seek() {
            return;
        }
        if let Some(fraction) = self.chrome.scrub_step(now) {
            self.apply_fraction(fraction, now);
            self.request_redraw();
        }
    }

    pub(super) fn click_action(&mut self, action: Option<ClickAction>, now: i64) {
        match action {
            Some(ClickAction::Toggle) => self.toggle_playback(now),
            Some(ClickAction::Fullscreen) => self.fullscreen(),
            None => {}
        }
    }

    fn pointer_press(
        &mut self,
        layout: &Layout,
        width: usize,
        height: usize,
        x: f64,
        y: f64,
        now: i64,
    ) {
        // The context menu overlays everything: it is hit-tested first and
        // consumes the press whether an item runs, a submenu opens, or the
        // click lands outside and dismisses it.
        if self.chrome.context.is_open() {
            if let Some(action) = self.chrome.context.press(width, height, x, y) {
                self.dispatch(action, now);
            }
            return;
        }
        // Panels are modal over the whole window.
        if let Some(kind) = self.chrome.panel.kind {
            if let Some(hit) = panel::hit(kind, width, height, x, y) {
                self.panel_hit(hit);
            } else if panel::rect(kind, width, height).is_some_and(|rect| !rect.contains(x, y)) {
                self.chrome.panel.close();
                self.chrome.settings.persist();
            }
            return;
        }
        // Menu bar or its open dropdown.
        if layout.menu.is_some_and(|bar| bar.contains(x, y)) || self.chrome.menu.is_open() {
            let menus = crate::menu::menus(self.favourites.items());
            let action = self.chrome.menu.press(&menus, width, height, x, y);
            if let Some(action) = action {
                self.dispatch(action, now);
            }
            return;
        }
        // Toolbar buttons, bottom seek strip and volume slider.
        if let Some(hit) = layout.toolbar_hit(x, y) {
            match hit {
                ToolbarHit::Seek(fraction) => {
                    self.chrome.begin_seek(fraction, now);
                    self.osd.set_dragging(true);
                    self.apply_fraction(fraction, now);
                }
                ToolbarHit::Volume(volume) => {
                    self.chrome.begin_volume();
                    self.set_volume(volume);
                }
                other => {
                    if let Some(action) = other.action() {
                        self.dispatch(action, now);
                    }
                }
            }
            self.osd.reveal(now);
            return;
        }
        // Status bar consumes clicks.
        if layout.status.is_some_and(|bar| bar.contains(x, y)) {
            return;
        }
        // Video area: single click toggles play/pause, double click fullscreen.
        let on_video = self.player.has_media();
        let action = self.osd.press(on_video, now);
        self.click_action(action, now);
    }

    fn pointer_release(&mut self, now: i64) {
        if self.chrome.context.is_open() {
            return;
        }
        match self.chrome.drag_kind() {
            Drag::Seek => {
                if let Some(fraction) = self.chrome.end_seek() {
                    self.apply_fraction(fraction, now);
                }
                self.osd.set_dragging(false);
            }
            Drag::Volume => {
                self.chrome.end_volume();
                self.chrome.settings.persist();
            }
            Drag::None => {}
        }
    }

    pub(super) fn pointer_event(&mut self, event: WindowEvent) {
        let now = now_ms();
        let Some(window) = self.window.clone() else {
            return;
        };
        let size = window.inner_size();
        let (width, height) = (size.width as usize, size.height as usize);
        let layout = self.layout(width, height);
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = (position.x, position.y);
                self.chrome.cursor = Some((x, y));
                self.osd.motion_cursor((x, y));
                self.osd.reveal(now);
                // Dragging is ignored while the context menu is open.
                if self.chrome.context.is_open() {
                    self.chrome.context.hover(width, height, x, y);
                    self.request_redraw();
                    return;
                }
                match self.chrome.drag_kind() {
                    Drag::Seek => {
                        if let Some(track) = layout.seek {
                            let fraction = track.fraction(x);
                            if let Some(fraction) = self.chrome.drag_seek(fraction, now) {
                                self.apply_fraction(fraction, now);
                            }
                        }
                    }
                    Drag::Volume => {
                        if let Some(track) = layout.volume {
                            let volume = (track.fraction(x) * 100.0).round() as i32;
                            self.set_volume(volume);
                        }
                    }
                    Drag::None => {
                        if self.chrome.menu.is_open() {
                            let menus = crate::menu::menus(self.favourites.items());
                            self.chrome.menu.hover(&menus, width, x, y);
                        }
                    }
                }
                self.request_redraw();
            }
            WindowEvent::CursorEntered { .. } => {}
            WindowEvent::CursorLeft { .. } => {
                self.chrome.cursor = None;
                self.osd.cursor_left();
                self.request_redraw();
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                let (x, y) = self.chrome.cursor.unwrap_or((-1.0, -1.0));
                match state {
                    ElementState::Pressed => {
                        self.pointer_press(&layout, width, height, x, y, now);
                    }
                    ElementState::Released => self.pointer_release(now),
                }
                self.osd.reveal(now);
                self.request_redraw();
            }
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Pressed,
                ..
            } => {
                let (x, y) = self.chrome.cursor.unwrap_or((-1.0, -1.0));
                let pos = (x.max(0.0) as usize, y.max(0.0) as usize);
                let state = self.context_state();
                if self.chrome.context.is_open() {
                    // Right click again dismisses everything.
                    self.chrome.context.right_click(pos, &state);
                } else if !self.chrome.panel.is_open()
                    && layout.video.contains(x, y)
                    && !on_chrome_bars(&layout, x, y)
                {
                    self.chrome.cancel_drag();
                    self.osd.set_dragging(false);
                    self.chrome.menu.close();
                    self.chrome.context.open_at(pos, &state);
                } else {
                    self.chrome.menu.close();
                }
                self.osd.reveal(now);
                self.request_redraw();
            }
            WindowEvent::MouseInput { .. } => {}
            WindowEvent::MouseWheel { delta, .. } => {
                // Wheel is ignored while the context menu is open.
                if self.chrome.context.is_open() {
                    return;
                }
                let x11_legacy = matches!(delta, MouseScrollDelta::LineDelta(_, y) if y.abs() == 1.0)
                    && window.display_handle().is_ok_and(|display| {
                        matches!(
                            display.as_raw(),
                            RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_)
                        )
                    });
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(pos) => pos.y,
                };
                let direction = if y > 0.0 { 1 } else { -1 };
                if y != 0.0 && self.osd.wheel_step(direction, x11_legacy, now) {
                    self.change_volume(direction * VOLUME_STEP);
                }
                self.osd.reveal(now);
                self.request_redraw();
            }
            WindowEvent::Focused(false) => {
                self.chrome.cancel_drag();
                self.chrome.menu.close();
                self.chrome.context.close();
                self.osd.set_dragging(false);
                self.osd.cancel_pointer();
                self.request_redraw();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_ladder_steps_and_clamps() {
        assert_eq!(next_rate(1.0), 1.25);
        assert_eq!(prev_rate(1.0), 0.75);
        assert_eq!(next_rate(4.0), 4.0);
        assert_eq!(prev_rate(0.25), 0.25);
        assert_eq!(next_rate(3.99), 4.0);
        let mut rate = 1.0;
        for _ in 0..10 {
            rate = next_rate(rate);
        }
        assert_eq!(rate, 4.0);
        for _ in 0..10 {
            rate = prev_rate(rate);
        }
        assert_eq!(rate, 0.25);
    }

    #[test]
    fn media_file_detection_and_folder_listing() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.mp4", "a.MKV", "notes.txt", "c.srt", "d.avi"] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        std::fs::create_dir(dir.path().join("sub.mp4")).unwrap();
        let files: Vec<String> = media_files_in(dir.path())
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files, ["a.MKV", "b.mp4", "d.avi"]);
        assert!(is_media_file(Path::new("movie.MP4")));
        assert!(!is_media_file(Path::new("movie.txt")));
        assert!(!is_media_file(Path::new("noext")));
        assert!(media_files_in(Path::new("/definitely/missing")).is_empty());
    }
}
