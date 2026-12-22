//! Old MPC-HC window chrome: layout, hit boxes and drawing for the menu bar,
//! toolbar (transport buttons, seek bar, volume, fullscreen) and status bar.
//!
//! Everything here is pure geometry/state so it can be unit-tested without a
//! window; `main.rs` maps the resolved hits onto player actions.

use mpc_player::PlayState;

use crate::favourites::Favourite;
use crate::icons::{self, Icon};
use crate::menu::Action;
use crate::panel::{PanelState, Settings};
use crate::text::{self, Canvas};

// Theme colours. These read the active palette (`Theme` + `Accent` chosen in
// Settings → Appearance) so switching the theme repaints every surface. The
// uppercase names are kept from the const days to avoid churn at call sites.
macro_rules! palette_color {
    ($($name:ident => $field:ident),* $(,)?) => {
        $(
            #[allow(non_snake_case)]
            pub(crate) fn $name() -> u32 {
                crate::theme::current().$field
            }
        )*
    };
}

palette_color!(
    MENU_BG => menu_bg,
    TOOLBAR_BG => toolbar_bg,
    STATUS_BG => status_bg,
    DROPDOWN_BG => dropdown_bg,
    PANEL_BG => panel_bg,
    TEXT => text,
    WHITE => white,
    ACCENT => accent,
    BORDER => border,
    DROPDOWN_BORDER => dropdown_border,
    HOVER => hover,
    ACTIVE_BG => active_bg,
    TRACK_BG => track_bg,
);

// ---------------------------------------------------------------------------
// Chrome metrics. Bar heights and widget boxes live in this one block so the
// typography (13 px toolbar, 12 px status) and layout changes stay in sync.
// ---------------------------------------------------------------------------
pub(crate) const MENU_H: usize = 30;
pub(crate) const TOOLBAR_H: usize = 44;
/// Thin seek strip above the transport row (classic MPC-HC layout).
pub(crate) const SEEK_STRIP_H: usize = 28;
pub(crate) const STATUS_H: usize = 28;

const BTN_W: usize = 28;
const BTN_H: usize = 30;
const ICON_PX: usize = icons::ICON_PX;
const BTN_GAP: usize = 4;
const EDGE: usize = 4;
const GAP: usize = 6;
const THUMB_H: usize = 18;
const SEEK_MIN: usize = 40;
const VOL_ICON_W: usize = ICON_PX;
const VOL_ICON_GAP: usize = 4;
const VOL_TRACK_W: usize = 52;
const VOL_W: usize = VOL_ICON_W + VOL_ICON_GAP + VOL_TRACK_W;
const TIME_LABEL: &str = "00:00 / 00:00";
const TIME_LABEL_LONG: &str = "00:00:00 / 00:00:00";

/// Width reserved for the elapsed / total time label, measured from the font
/// so the seek bar and volume slider never overlap it.
fn time_width() -> usize {
    text::width(text::SIZE_TOOLBAR, TIME_LABEL)
        .max(text::width(text::SIZE_TOOLBAR, TIME_LABEL_LONG))
}

/// Axis-aligned pixel rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub(crate) const fn new(x: usize, y: usize, w: usize, h: usize) -> Self {
        Self { x, y, w, h }
    }

    pub(crate) const fn right(&self) -> usize {
        self.x + self.w
    }

    pub(crate) const fn bottom(&self) -> usize {
        self.y + self.h
    }

    pub(crate) fn contains(&self, x: f64, y: f64) -> bool {
        self.w > 0
            && self.h > 0
            && x >= self.x as f64
            && x < self.right() as f64
            && y >= self.y as f64
            && y < self.bottom() as f64
    }
}

/// Horizontal slider geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Track {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Track {
    pub(crate) const fn new(x: usize, y: usize, w: usize, h: usize) -> Self {
        Self { x, y, w, h }
    }

    pub(crate) fn fraction(&self, px: f64) -> f64 {
        if self.w == 0 {
            return 0.0;
        }
        ((px - self.x as f64) / self.w as f64).clamp(0.0, 1.0)
    }

    pub(crate) fn x_at(&self, fraction: f64) -> usize {
        self.x + (self.w as f64 * fraction.clamp(0.0, 1.0)).round() as usize
    }

    /// Fraction under the pointer when it is in `row` and within the thumb
    /// slop of the track ends.
    pub(crate) fn hit(&self, x: f64, y: f64, row: Rect) -> Option<f64> {
        if !row.contains(x, y) {
            return None;
        }
        let left = self.x as f64 - 6.0;
        let right = (self.x + self.w) as f64 + 6.0;
        (left..=right).contains(&x).then(|| self.fraction(x))
    }
}

/// Toolbar button rectangles; empty (`w == 0`) when there is no room.
///
/// Transport order follows the classic toolbar: Open, then Play, Pause, Stop,
/// |< (previous), << (rewind 10 s), >> (fast-forward 10 s), >| (next),
/// step frame forward, then the seek bar, volume and mute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Buttons {
    pub play: Rect,
    pub pause: Rect,
    pub stop: Rect,
    pub prev: Rect,
    pub rewind: Rect,
    pub fast_forward: Rect,
    pub next: Rect,
    pub step_frame: Rect,
    pub fullscreen: Rect,
}

/// Window chrome layout for a given window size and mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Layout {
    pub menu: Option<Rect>,
    pub toolbar: Option<Rect>,
    /// Seek bar row drawn above the transport row.
    pub seek_strip: Option<Rect>,
    pub status: Option<Rect>,
    /// Area left for the video (windowed) or the whole window (fullscreen).
    pub video: Rect,
    pub buttons: Buttons,
    pub seek: Option<Track>,
    pub seek_row: Option<Rect>,
    pub time: Option<Rect>,
    pub volume: Option<Track>,
    pub volume_row: Option<Rect>,
    /// Speaker / mute icon at the start of the volume slider.
    pub volume_icon: Option<Rect>,
}

#[derive(Default)]
struct ToolbarParts {
    buttons: Buttons,
    volume: Option<Track>,
    volume_row: Option<Rect>,
    volume_icon: Option<Rect>,
}

/// Seek strip geometry: full-width track plus the right-aligned time readout.
#[derive(Default)]
struct StripParts {
    seek: Option<Track>,
    seek_row: Option<Rect>,
    time: Option<Rect>,
}

fn track_y(bar: Rect) -> usize {
    bar.y + bar.h.saturating_sub(THUMB_H) / 2
}

fn take_right(right: &mut usize, min_left: usize, by: usize) -> Option<Rect> {
    let start = right.checked_sub(BTN_W)?;
    if start < min_left {
        return None;
    }
    *right = start.saturating_sub(BTN_GAP);
    Some(Rect::new(start, by, BTN_W, BTN_H))
}

fn layout_toolbar(bar: Rect) -> ToolbarParts {
    let mut out = ToolbarParts::default();
    if bar.w < 100 || bar.h < 24 {
        return out;
    }
    let by = bar.y + (bar.h - BTN_H) / 2;
    let mut x = bar.x + EDGE;
    let next_button = |x: &mut usize| -> Rect {
        let rect = if *x + BTN_W <= bar.right() {
            Rect::new(*x, by, BTN_W, BTN_H)
        } else {
            Rect::default()
        };
        *x = (*x + BTN_W + BTN_GAP).min(bar.right());
        rect
    };
    out.buttons.play = next_button(&mut x);
    out.buttons.pause = next_button(&mut x);
    out.buttons.stop = next_button(&mut x);
    out.buttons.prev = next_button(&mut x);
    out.buttons.rewind = next_button(&mut x);
    out.buttons.fast_forward = next_button(&mut x);
    out.buttons.next = next_button(&mut x);
    out.buttons.step_frame = next_button(&mut x);

    let mut right = bar.right().saturating_sub(EDGE);
    if let Some(rect) = take_right(&mut right, x, by) {
        out.buttons.fullscreen = rect;
    }
    if right.saturating_sub(x) >= GAP + VOL_W {
        let vol_x = right - VOL_W;
        let icon_y = bar.y + bar.h.saturating_sub(ICON_PX) / 2;
        out.volume_icon = Some(Rect::new(vol_x, icon_y, VOL_ICON_W, ICON_PX));
        out.volume = Some(Track::new(
            vol_x + VOL_ICON_W + VOL_ICON_GAP,
            track_y(bar),
            VOL_TRACK_W,
            THUMB_H,
        ));
        out.volume_row = Some(Rect::new(
            vol_x.saturating_sub(GAP),
            bar.y,
            VOL_W + GAP * 2,
            bar.h,
        ));
    }
    out
}

/// Seek strip: track from the left inset to just before the time readout.
fn layout_strip(bar: Rect) -> StripParts {
    let mut out = StripParts::default();
    if bar.w < 80 || bar.h < 12 {
        return out;
    }
    const INSET: usize = 10;
    let track_x = bar.x + INSET;
    let mut track_end = bar.right().saturating_sub(INSET);
    let time_w = time_width();
    if bar.w >= INSET * 2 + SEEK_MIN + GAP + time_w {
        out.time = Some(Rect::new(track_end - time_w, bar.y, time_w, bar.h));
        track_end = track_end.saturating_sub(time_w + GAP);
    }
    if track_end > track_x && track_end - track_x >= SEEK_MIN {
        out.seek = Some(Track::new(
            track_x,
            track_y(bar),
            track_end - track_x,
            THUMB_H,
        ));
        out.seek_row = Some(bar);
    } else {
        out.time = None;
    }
    out
}

impl Layout {
    /// Compute chrome rectangles. In windowed mode the bars are always shown
    /// and `video` is the remaining area; in fullscreen `video` is the whole
    /// window and the bars overlay it only while `chrome_visible`.
    pub(crate) fn compute(
        width: usize,
        height: usize,
        fullscreen: bool,
        chrome_visible: bool,
        show_status: bool,
    ) -> Self {
        if width == 0 || height == 0 {
            return Self::default();
        }
        let bar_stack = |top: usize,
                         fullscreen_chrome: bool|
         -> (Option<Rect>, Option<Rect>, Option<Rect>, Option<Rect>) {
            // Bottom-up: [status] -> transport row -> seek strip -> video.
            let mut needed = top + TOOLBAR_H + SEEK_STRIP_H + 48;
            if show_status {
                needed += STATUS_H;
            }
            if height < needed {
                return (None, None, None, None);
            }
            let mut bottom = height;
            let mut status = None;
            if show_status {
                status = Some(Rect::new(0, height - STATUS_H, width, STATUS_H));
                bottom = height - STATUS_H;
            }
            let toolbar = Some(Rect::new(0, bottom - TOOLBAR_H, width, TOOLBAR_H));
            bottom -= TOOLBAR_H;
            let strip = Some(Rect::new(0, bottom - SEEK_STRIP_H, width, SEEK_STRIP_H));
            bottom -= SEEK_STRIP_H;
            let _ = fullscreen_chrome;
            (
                toolbar,
                strip,
                status,
                Some(Rect::new(0, top, width, bottom - top)),
            )
        };

        let (menu, toolbar, seek_strip, status, video) = if fullscreen {
            if !chrome_visible {
                return Self {
                    video: Rect::new(0, 0, width, height),
                    ..Self::default()
                };
            }
            let menu = (height >= 110).then(|| Rect::new(0, 0, width, MENU_H));
            let top = menu.map_or(0, |r| r.bottom());
            let (toolbar, strip, status, _) = bar_stack(top, true);
            (menu, toolbar, strip, status, Rect::new(0, 0, width, height))
        } else {
            let menu = (height >= 110).then(|| Rect::new(0, 0, width, MENU_H));
            let top = menu.map_or(0, |r| r.bottom());
            let (toolbar, strip, status, area) = bar_stack(top, false);
            let area = area.unwrap_or(Rect::new(0, top, width, height.saturating_sub(top)));
            (menu, toolbar, strip, status, area)
        };

        let mut layout = Self {
            menu,
            toolbar,
            seek_strip,
            status,
            video,
            ..Self::default()
        };
        if let Some(bar) = toolbar {
            let parts = layout_toolbar(bar);
            layout.buttons = parts.buttons;
            layout.volume = parts.volume;
            layout.volume_row = parts.volume_row;
            layout.volume_icon = parts.volume_icon;
        }
        if let Some(bar) = seek_strip {
            let parts = layout_strip(bar);
            layout.seek = parts.seek;
            layout.seek_row = parts.seek_row;
            layout.time = parts.time;
        }
        layout
    }

    pub(crate) fn toolbar_hit(&self, x: f64, y: f64) -> Option<ToolbarHit> {
        if let Some(bar) = self.toolbar {
            if bar.contains(x, y) {
                let b = &self.buttons;
                let buttons = [
                    (b.play, ToolbarHit::Play),
                    (b.pause, ToolbarHit::Pause),
                    (b.stop, ToolbarHit::Stop),
                    (b.prev, ToolbarHit::Prev),
                    (b.rewind, ToolbarHit::Rewind),
                    (b.fast_forward, ToolbarHit::FastForward),
                    (b.next, ToolbarHit::Next),
                    (b.step_frame, ToolbarHit::StepFrame),
                    (b.fullscreen, ToolbarHit::Fullscreen),
                ];
                if let Some((_, hit)) = buttons.iter().find(|(rect, _)| rect.contains(x, y)) {
                    return Some(*hit);
                }
                if self.volume_icon.is_some_and(|rect| rect.contains(x, y)) {
                    return Some(ToolbarHit::Mute);
                }
                if let (Some(track), Some(row)) = (self.volume, self.volume_row) {
                    if let Some(fraction) = track.hit(x, y, row) {
                        return Some(ToolbarHit::Volume((fraction * 100.0).round() as i32));
                    }
                }
            }
        }
        // Bottom seek strip: drag anywhere on its row scrubs.
        if let (Some(track), Some(row)) = (self.seek, self.seek_row) {
            if let Some(fraction) = track.hit(x, y, row) {
                return Some(ToolbarHit::Seek(fraction));
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ToolbarHit {
    Play,
    Pause,
    Stop,
    Prev,
    Rewind,
    FastForward,
    Next,
    StepFrame,
    Mute,
    Fullscreen,
    Seek(f64),
    Volume(i32),
}

impl ToolbarHit {
    pub(crate) fn action(self) -> Option<Action> {
        match self {
            ToolbarHit::Play => Some(Action::Play),
            ToolbarHit::Pause => Some(Action::Pause),
            ToolbarHit::Stop => Some(Action::Stop),
            ToolbarHit::Prev => Some(Action::PreviousTrack),
            ToolbarHit::Rewind => Some(Action::SpeedDown),
            ToolbarHit::FastForward => Some(Action::SpeedUp),
            ToolbarHit::Next => Some(Action::NextTrack),
            ToolbarHit::StepFrame => Some(Action::StepFrame),
            ToolbarHit::Mute => Some(Action::ToggleMute),
            ToolbarHit::Fullscreen => Some(Action::ToggleFullscreen),
            ToolbarHit::Seek(_) | ToolbarHit::Volume(_) => None,
        }
    }
}

pub(crate) fn fraction_to_ms(fraction: f64, duration: i64) -> i64 {
    (fraction.clamp(0.0, 1.0) * duration.max(0) as f64).round() as i64
}

pub(crate) fn ms_to_fraction(position: i64, duration: i64) -> f64 {
    if duration <= 0 {
        0.0
    } else {
        position.clamp(0, duration) as f64 / duration as f64
    }
}

/// `mm:ss`, or `hh:mm:ss` for an hour or more.
pub(crate) fn stamp(ms: i64) -> String {
    let secs = ms.max(0) / 1_000;
    let (h, m, s) = (secs / 3_600, (secs / 60) % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub(crate) fn time_label(position: i64, duration: Option<i64>) -> String {
    let total = duration.map_or_else(|| "--:--".to_string(), stamp);
    let current = stamp(if duration == Some(0) { 0 } else { position });
    format!("{current} / {total}")
}

pub(crate) fn state_label(state: PlayState) -> &'static str {
    match state {
        PlayState::Playing => "Playing",
        PlayState::Paused => "Paused",
        PlayState::Stopped | PlayState::Empty => "Stopped",
        PlayState::Ended => "Ended",
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn status_text(
    state: PlayState,
    position_ms: i64,
    duration_ms: Option<i64>,
    volume: i32,
    muted: bool,
    rate: f64,
    video: Option<(u32, u32)>,
    name: &str,
) -> String {
    let size = video.map_or_else(|| "--".to_string(), |(w, h)| format!("{w}x{h}"));
    let mute = if muted { " (muted)" } else { "" };
    let file = if name.is_empty() { "" } else { " | " };
    format!(
        "{} | {} | vol {}{} | {:.2}x | {}{}{}",
        state_label(state),
        time_label(position_ms, duration_ms),
        volume,
        mute,
        rate,
        size,
        file,
        name
    )
}

const SCRUB_MS: i64 = 150;

/// Throttled seek scrub state (emits at most one seek per `SCRUB_MS`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scrub {
    target: f64,
    sent: f64,
    at: i64,
}

impl Scrub {
    fn new(target: f64, now: i64) -> Self {
        Self {
            target,
            sent: target,
            at: now,
        }
    }

    pub(crate) fn target(&self) -> f64 {
        self.target
    }

    fn update_target(&mut self, target: f64) {
        self.target = target;
    }

    fn step(&mut self, now: i64) -> Option<f64> {
        if now - self.at >= SCRUB_MS && self.sent != self.target {
            self.at = now;
            self.sent = self.target;
            Some(self.sent)
        } else {
            None
        }
    }

    fn finish(&mut self) -> Option<f64> {
        (self.sent != self.target).then(|| {
            self.sent = self.target;
            self.target
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Drag {
    #[default]
    None,
    Seek,
    Volume,
}

/// Interactive chrome state shared between the event handlers and drawing.
#[derive(Default)]
pub(crate) struct Chrome {
    pub menu: crate::menu::MenuState,
    pub context: crate::context::ContextMenu,
    pub panel: PanelState,
    pub settings: Settings,
    /// Last result of the GitHub update check.
    pub update: crate::update::State,
    /// Video Size / Aspect > Fill: stretch the picture to the video area
    /// instead of auto-fitting with the source aspect ratio.
    pub fill: bool,
    pub always_on_top: bool,
    pub cursor: Option<(f64, f64)>,
    /// Big translucent play/pause glyph shown for a moment after a toggle.
    pub flash: Option<Flash>,
    drag: Drag,
    scrub: Option<Scrub>,
}

/// Duration of the ghost play/pause overlay after a click-toggle.
pub(crate) const FLASH_MS: i64 = 550;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Flash {
    /// True when playback just started (play glyph), false when paused.
    pub playing: bool,
    pub at_ms: i64,
}

impl Chrome {
    pub(crate) fn with_settings(settings: Settings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    pub(crate) fn drag_kind(&self) -> Drag {
        self.drag
    }

    pub(crate) fn dragging_seek(&self) -> bool {
        self.drag == Drag::Seek
    }

    pub(crate) fn seek_target(&self) -> Option<f64> {
        self.scrub.as_ref().map(Scrub::target)
    }

    pub(crate) fn begin_seek(&mut self, fraction: f64, now: i64) {
        self.drag = Drag::Seek;
        self.scrub = Some(Scrub::new(fraction, now));
    }

    pub(crate) fn drag_seek(&mut self, fraction: f64, now: i64) -> Option<f64> {
        let scrub = self.scrub.as_mut()?;
        scrub.update_target(fraction);
        scrub.step(now)
    }

    pub(crate) fn scrub_step(&mut self, now: i64) -> Option<f64> {
        self.scrub.as_mut()?.step(now)
    }

    pub(crate) fn end_seek(&mut self) -> Option<f64> {
        let out = self.scrub.as_mut().and_then(Scrub::finish);
        self.scrub = None;
        if self.drag == Drag::Seek {
            self.drag = Drag::None;
        }
        out
    }

    pub(crate) fn begin_volume(&mut self) {
        self.drag = Drag::Volume;
    }

    pub(crate) fn end_volume(&mut self) {
        if self.drag == Drag::Volume {
            self.drag = Drag::None;
        }
    }

    pub(crate) fn cancel_drag(&mut self) {
        self.drag = Drag::None;
        self.scrub = None;
    }
}

/// Everything the chrome needs to draw one frame.
pub(crate) struct ChromeView<'a> {
    pub layout: &'a Layout,
    pub state: &'a Chrome,
    pub favourites: &'a [Favourite],
    /// Media summary rows (`mediainfo::describe`) shown in Properties.
    pub media_info: &'a [(String, String)],
    pub play_state: PlayState,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
    pub volume: i32,
    pub muted: bool,
    pub rate: f64,
    pub video_size: Option<(u32, u32)>,
    pub name: &'a str,
    /// Playback clock (`now_ms()`), used to fade the ghost overlay.
    pub now_ms: i64,
}

/// Draw a padded text button (panels); highlights on hover.
pub(crate) fn draw_button(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    label: &str,
    hovered: bool,
    color: u32,
) {
    if rect.w == 0 || rect.h == 0 {
        return;
    }
    if hovered {
        icons::fill_rounded(canvas, rect.x, rect.y, rect.w, rect.h, 4.0, HOVER());
        canvas.fill(rect.x, rect.y, rect.w, 1, ACCENT());
    }
    let size = text::SIZE_PANEL;
    let tw = text::width_semibold(size, label);
    let tx = rect.x + rect.w.saturating_sub(tw) / 2;
    let ty = text::center_y(rect.y, rect.h, size);
    text::draw_semibold(canvas, tx, ty, size, color, label);
}

/// Icon colour for a toolbar button: brighter on hover, 45 % grey when the
/// action is unavailable (e.g. transport controls with no media loaded).
fn button_color(hovered: bool, enabled: bool) -> u32 {
    if !enabled {
        icons::disabled()
    } else if hovered {
        WHITE()
    } else {
        TEXT()
    }
}

fn draw_slider(
    canvas: &mut Canvas<'_>,
    track: Track,
    fraction: f64,
    color: u32,
    active: bool,
    enabled: bool,
) {
    if track.w == 0 {
        return;
    }
    const BAR_H: usize = 5;
    const THUMB_R: usize = 6;
    let mid = track.y + track.h / 2;
    let bar_y = mid.saturating_sub(BAR_H / 2);
    let radius = BAR_H as f32 / 2.0;
    icons::fill_rounded(canvas, track.x, bar_y, track.w, BAR_H, radius, TRACK_BG());
    let cx = track.x_at(fraction);
    let filled = cx.saturating_sub(track.x);
    if enabled && filled > 0 {
        icons::fill_rounded(
            canvas,
            track.x,
            bar_y,
            filled.min(track.w),
            BAR_H,
            radius,
            color,
        );
    }
    let radius = if active { THUMB_R + 1 } else { THUMB_R };
    let thumb = if !enabled {
        icons::disabled()
    } else if active {
        WHITE()
    } else {
        color
    };
    icons::fill_disc(canvas, cx, mid, radius, thumb);
}

/// Speaker icon matching the current level: three / two / one arc, or the
/// muted speaker-with-x when muted or at zero.
pub(crate) fn volume_icon(volume: i32, muted: bool) -> Icon {
    if muted || volume <= 0 {
        Icon::Mute
    } else if volume < 34 {
        Icon::VolumeLow
    } else if volume < 67 {
        Icon::VolumeMed
    } else {
        Icon::Volume
    }
}

fn draw_seek_strip(canvas: &mut Canvas<'_>, view: &ChromeView<'_>, bar: Rect) {
    canvas.fill(bar.x, bar.y, bar.w, bar.h, STATUS_BG());
    canvas.fill(bar.x, bar.y, bar.w, 1, BORDER());
    let transport = view.play_state != PlayState::Empty;
    if let Some(track) = view.layout.seek {
        let dragging = view.state.dragging_seek();
        let fraction = view.state.seek_target().unwrap_or_else(|| {
            view.duration_ms
                .map_or(0.0, |d| ms_to_fraction(view.position_ms, d))
        });
        draw_slider(canvas, track, fraction, ACCENT(), dragging, transport);
    }
    if let Some(time) = view.layout.time {
        let size = text::SIZE_TOOLBAR;
        let label = time_label(view.position_ms, view.duration_ms);
        let label = text::fit(&label, time.w, size);
        let tw = text::width(size, &label);
        let tx = time.right().saturating_sub(tw).max(time.x);
        let ty = text::center_y(time.y, time.h, size);
        text::draw_clipped(
            canvas,
            tx,
            ty,
            size,
            if transport { TEXT() } else { icons::disabled() },
            &label,
            time.right().saturating_sub(tx),
        );
    }
}

fn draw_toolbar(canvas: &mut Canvas<'_>, view: &ChromeView<'_>, bar: Rect) {
    canvas.fill(bar.x, bar.y, bar.w, bar.h, TOOLBAR_BG());
    canvas.fill(bar.x, bar.y, bar.w, 1, BORDER());
    if bar.h > 1 {
        canvas.fill(bar.x, bar.bottom() - 1, bar.w, 1, BORDER());
    }
    let b = view.layout.buttons;
    let cursor = view.state.cursor;
    let hovered = |r: Rect| cursor.is_some_and(|(x, y)| r.contains(x, y));
    // Transport buttons need media; open / volume / fullscreen always work.
    let transport = view.play_state != PlayState::Empty;
    let draw = |canvas: &mut Canvas<'_>, icon: Icon, rect: Rect, enabled: bool, color: u32| {
        if rect.w == 0 || rect.h == 0 {
            return;
        }
        if hovered(rect) && enabled {
            icons::fill_rounded(canvas, rect.x, rect.y, rect.w, rect.h, 5.0, HOVER());
            canvas.fill(rect.x + 4, rect.y, rect.w.saturating_sub(8), 1, ACCENT());
        }
        icons::draw_centered(canvas, icon, rect, ICON_PX, color);
    };
    // Play / pause reflect the current state: the active mode is drawn in the
    // accent colour with a lit background + underline so it is obvious whether
    // the player is playing or paused (also visible while the mouse is away).
    let playing = view.play_state == PlayState::Playing;
    let paused = view.play_state == PlayState::Paused;
    for (icon, rect, active) in [
        (
            Icon::Play,
            b.play,
            paused || view.play_state == PlayState::Ended,
        ),
        (Icon::Pause, b.pause, playing),
        (Icon::Stop, b.stop, false),
        (Icon::Prev, b.prev, false),
        (Icon::Rewind, b.rewind, false),
        (Icon::FastForward, b.fast_forward, false),
        (Icon::Next, b.next, false),
        (Icon::StepFrame, b.step_frame, false),
    ] {
        if rect.w == 0 || rect.h == 0 {
            continue;
        }
        if active && transport {
            icons::fill_rounded(canvas, rect.x, rect.y, rect.w, rect.h, 5.0, ACTIVE_BG());
            canvas.fill(rect.x + 4, rect.y, rect.w.saturating_sub(8), 1, ACCENT());
            canvas.fill(
                rect.x + 4,
                rect.bottom().saturating_sub(2),
                rect.w.saturating_sub(8),
                2,
                ACCENT(),
            );
            icons::draw_centered(canvas, icon, rect, ICON_PX, ACCENT());
        } else {
            draw(
                canvas,
                icon,
                rect,
                transport,
                button_color(hovered(rect), transport),
            );
        }
    }
    draw(
        canvas,
        Icon::Fullscreen,
        b.fullscreen,
        true,
        button_color(hovered(b.fullscreen), true),
    );

    if let Some(track) = view.layout.volume {
        let fraction = if view.muted {
            0.0
        } else {
            f64::from(view.volume.clamp(0, 100)) / 100.0
        };
        draw_slider(canvas, track, fraction, ACCENT(), false, true);
    }
    if let Some(icon) = view.layout.volume_icon {
        let icon_kind = volume_icon(view.volume, view.muted);
        let color = if view.muted { ACCENT() } else { TEXT() };
        let size = ICON_PX.min(icon.w).min(icon.h);
        icons::draw_centered(canvas, icon_kind, icon, size, color);
    }
}

fn draw_status(canvas: &mut Canvas<'_>, view: &ChromeView<'_>, bar: Rect) {
    canvas.fill(bar.x, bar.y, bar.w, bar.h, STATUS_BG());
    canvas.fill(bar.x, bar.y, bar.w, 1, BORDER());
    let text = status_text(
        view.play_state,
        view.position_ms,
        view.duration_ms,
        view.volume,
        view.muted,
        view.rate,
        view.video_size,
        view.name,
    );
    let size = text::SIZE_STATUS;
    let inner = bar.w.saturating_sub(16);
    let label = text::fit(&text, inner, size);
    let ty = text::center_y(bar.y, bar.h, size);
    text::draw_clipped(canvas, bar.x + 8, ty, size, TEXT(), &label, inner);
}

/// Big translucent play / pause glyph centred on the video for a moment after
/// a click-toggle, so the state change is visible even without the cursor on
/// the control bar.
fn draw_flash(canvas: &mut Canvas<'_>, view: &ChromeView<'_>) {
    let Some(flash) = view.state.flash else {
        return;
    };
    let elapsed = view.now_ms - flash.at_ms;
    if !(0..FLASH_MS).contains(&elapsed) {
        return;
    }
    let v = view.layout.video;
    if v.w < 96 || v.h < 96 {
        return;
    }
    let progress = elapsed as f32 / FLASH_MS as f32;
    // Hold near-opaque for the first third, then fade out.
    let fade = if progress < 0.35 {
        1.0
    } else {
        1.0 - (progress - 0.35) / 0.65
    };
    let radius = 44.min(v.w / 4).min(v.h / 4);
    let cx = v.x + v.w / 2;
    let cy = v.y + v.h / 2;
    icons::fill_disc_alpha(canvas, cx, cy, radius, 0x101010, 0.62 * fade);
    let icon = if flash.playing {
        Icon::Play
    } else {
        Icon::Pause
    };
    let size = (radius * 3 / 2).clamp(24, 72);
    icons::draw_alpha(
        canvas,
        icon,
        cx.saturating_sub(size / 2),
        cy.saturating_sub(size / 2),
        size,
        0xffffff,
        0.92 * fade,
    );
}

/// Hover / drag readout above the seek bar: a marker at the cursor plus the
/// exact target timestamp, so scrubbing is precise in windowed mode too.
fn draw_seek_preview(canvas: &mut Canvas<'_>, view: &ChromeView<'_>) {
    let (Some(track), Some(row), Some(cursor), Some(duration)) = (
        view.layout.seek,
        view.layout.seek_row,
        view.state.cursor,
        view.duration_ms,
    ) else {
        return;
    };
    let dragging = view.state.dragging_seek();
    let cx = cursor.0.round() as usize;
    // Hover only counts over the seek bar itself (not over the volume slider
    // or the time readout sitting in the same row).
    let over_track = cursor.0 >= track.x as f64 - 6.0
        && cursor.0 <= (track.x + track.w) as f64 + 6.0
        && row.contains(cursor.0, cursor.1);
    let hovered = dragging || over_track;
    if !hovered {
        return;
    }
    let fraction = if let Some(target) = view.state.seek_target() {
        target
    } else if track.w == 0 {
        0.0
    } else {
        ((cursor.0 - track.x as f64) / track.w as f64).clamp(0.0, 1.0)
    };
    let target_ms = fraction_to_ms(fraction, duration);
    let label = stamp(target_ms);
    let size = text::SIZE_STATUS;
    let tw = text::width(size, &label);
    let box_w = tw + 14;
    let box_h = 22;
    let bx = (cx.saturating_sub(box_w / 2))
        .min(canvas.width.saturating_sub(box_w))
        .max(track.x.min(canvas.width.saturating_sub(box_w)));
    let above = row.y >= box_h + 6;
    let by = if above {
        row.y - box_h - 4
    } else {
        row.bottom() + 4
    };
    if by + box_h <= canvas.height {
        canvas.fill(bx, by, box_w, box_h, 0x0d0d0d);
        canvas.fill(bx, by, box_w, 1, DROPDOWN_BORDER());
        canvas.fill(bx, by + box_h - 1, box_w, 1, DROPDOWN_BORDER());
        let ty = text::center_y(by, box_h, size);
        text::draw(canvas, bx + 7, ty, size, TEXT(), &label);
    }
    // Hover marker on the track itself.
    if !dragging && track.w > 0 {
        let mx = cx.clamp(track.x, (track.x + track.w).saturating_sub(1));
        canvas.fill(
            mx.saturating_sub(1),
            row.y + 3,
            2,
            row.h.saturating_sub(1),
            ACCENT(),
        );
    }
}

/// Draw the whole chrome (menu bar, bottom control bar, status bar, open
/// dropdown and panel) into `canvas` when `layout` has any chrome rects.
pub(crate) fn draw(canvas: &mut Canvas<'_>, view: &ChromeView<'_>) {
    let layout = view.layout;
    let cursor = view.state.cursor;
    let menus = crate::menu::menus(view.favourites);
    draw_flash(canvas, view);
    if layout.menu.is_some() {
        crate::menu::draw_bar(canvas, &menus, &view.state.menu, cursor);
    }
    if let Some(bar) = layout.seek_strip {
        draw_seek_strip(canvas, view, bar);
    }
    if let Some(bar) = layout.toolbar {
        draw_toolbar(canvas, view, bar);
    }
    draw_seek_preview(canvas, view);
    draw_speed_badge(canvas, view);
    if let Some(bar) = layout.status {
        draw_status(canvas, view, bar);
    }
    crate::menu::draw_dropdown(canvas, &menus, &view.state.menu, cursor);
    crate::panel::draw(
        canvas,
        &view.state.panel,
        &view.state.settings,
        cursor,
        view,
    );
    crate::context::draw(canvas, &view.state.context, cursor);
}

/// "Speed 1.50x" badge in the top-left corner of the video whenever playback
/// runs at a rate other than 1x (the toolbar ◀◀ / ▶▶ buttons step the ladder).
fn draw_speed_badge(canvas: &mut Canvas<'_>, view: &ChromeView<'_>) {
    if (view.rate - 1.0).abs() < 0.005 || view.play_state == PlayState::Empty {
        return;
    }
    let video = view.layout.video;
    let label = format!("Speed {:.2}x", view.rate);
    let size = text::SIZE_STATUS;
    let tw = text::width(size, &label);
    let w = tw + 16;
    let h = 24;
    if video.w < w + 16 || video.h < h + 16 {
        return;
    }
    let x = video.x + 12;
    let y = video.y + 12;
    icons::fill_rounded(canvas, x, y, w, h, 5.0, MENU_BG());
    canvas.fill(x, y + h - 1, w, 1, ACCENT());
    let ty = text::center_y(y, h, size);
    text::draw(canvas, x + 8, ty, size, TEXT(), &label);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mpc_player::PlayState;

    fn assert_layout_sane(width: usize, height: usize, layout: &Layout) {
        for rect in [
            layout.menu,
            layout.toolbar,
            layout.status,
            Some(layout.video),
            layout.buttons.play.into(),
            layout.buttons.pause.into(),
            layout.buttons.stop.into(),
            layout.buttons.prev.into(),
            layout.buttons.rewind.into(),
            layout.buttons.fast_forward.into(),
            layout.buttons.next.into(),
            layout.buttons.step_frame.into(),
            layout.buttons.fullscreen.into(),
            layout.seek_row,
            layout.time,
            layout.volume_row,
            layout.volume_icon,
        ]
        .into_iter()
        .flatten()
        {
            assert!(
                rect.right() <= width && rect.bottom() <= height,
                "{width}x{height}: {rect:?} overflows"
            );
        }
        if let Some(menu) = layout.menu {
            assert_eq!(menu.y, 0);
            assert_eq!(menu.h, MENU_H);
        }
        if let Some(status) = layout.status {
            assert_eq!(status.bottom(), height);
        }
        if let Some(toolbar) = layout.toolbar {
            let status = layout.status.expect("status with control bar");
            assert_eq!(toolbar.bottom(), status.y, "control bar sits above status");
            // Fullscreen overlays the chrome over the whole window; windowed
            // mode shrinks the video area above the bar.
            if layout.video != Rect::new(0, 0, width, height) {
                assert!(
                    layout.video.bottom() <= toolbar.y,
                    "video overlaps control bar"
                );
            }
        }
    }

    #[test]
    fn windowed_layout_at_common_sizes() {
        let l = Layout::compute(1280, 720, false, true, true);
        assert_eq!(l.menu, Some(Rect::new(0, 0, 1280, 30)));
        assert_eq!(l.seek_strip, Some(Rect::new(0, 620, 1280, 28)));
        assert_eq!(l.toolbar, Some(Rect::new(0, 648, 1280, 44)));
        assert_eq!(l.status, Some(Rect::new(0, 692, 1280, 28)));
        assert_eq!(l.video, Rect::new(0, 30, 1280, 590));
        assert!(l.seek.is_some() && l.time.is_some() && l.volume.is_some());
        assert_layout_sane(1280, 720, &l);

        let l = Layout::compute(640, 360, false, true, true);
        assert_eq!(l.video, Rect::new(0, 30, 640, 230));
        assert_eq!(l.seek_strip, Some(Rect::new(0, 260, 640, 28)));
        assert_eq!(l.toolbar, Some(Rect::new(0, 288, 640, 44)));
        assert_eq!(l.status, Some(Rect::new(0, 332, 640, 28)));
        assert!(l.seek.is_some() && l.time.is_some() && l.volume.is_some());
        assert_layout_sane(640, 360, &l);

        let l = Layout::compute(320, 200, false, true, true);
        assert_eq!(l.menu, Some(Rect::new(0, 0, 320, 30)));
        assert_eq!(l.seek_strip, Some(Rect::new(0, 100, 320, 28)));
        assert_eq!(l.toolbar, Some(Rect::new(0, 128, 320, 44)));
        assert_eq!(l.status, Some(Rect::new(0, 172, 320, 28)));
        assert_eq!(l.video, Rect::new(0, 30, 320, 70));
        // At 320 px the transport buttons fill the toolbar; the volume slider
        // drops out there, while the seek strip keeps its own full-width row.
        assert!(l.volume.is_none());
        assert!(l.seek.is_some());
        assert!(l.time.is_some());
        assert!(l.buttons.step_frame.w > 0 && l.buttons.step_frame.right() <= 320);
        assert_layout_sane(320, 200, &l);

        // Once the window is a little wider the seek bar comes back.
        let l = Layout::compute(480, 270, false, true, true);
        assert!(l.seek.is_some());
        assert_layout_sane(480, 270, &l);
    }

    #[test]
    fn video_area_never_overlaps_chrome_in_windowed_mode() {
        for (w, h) in [
            (1280, 720),
            (640, 360),
            (320, 200),
            (280, 120),
            (200, 90),
            (100, 60),
        ] {
            let l = Layout::compute(w, h, false, true, true);
            assert!(l.video.right() <= w);
            assert!(l.video.bottom() <= h);
            if let Some(menu) = l.menu {
                assert!(l.video.y >= menu.bottom(), "{w}x{h} video under menu");
            }
            if let Some(toolbar) = l.toolbar {
                assert!(
                    l.video.bottom() <= toolbar.y,
                    "{w}x{h} video under control bar"
                );
            }
            if let Some(status) = l.status {
                assert!(l.video.bottom() <= status.y, "{w}x{h} video under status");
            }
            assert_layout_sane(w, h, &l);
        }
        assert_eq!(Layout::compute(0, 0, false, true, true), Layout::default());
        assert_eq!(Layout::compute(10, 10, false, true, true).video.h, 10);
    }

    #[test]
    fn fullscreen_overlay_is_hidden_until_revealed() {
        let hidden = Layout::compute(1920, 1080, true, false, true);
        assert_eq!(hidden.video, Rect::new(0, 0, 1920, 1080));
        assert!(hidden.menu.is_none() && hidden.toolbar.is_none() && hidden.status.is_none());
        assert!(hidden.seek.is_none() && hidden.toolbar_hit(100.0, 30.0).is_none());

        let shown = Layout::compute(1920, 1080, true, true, true);
        assert_eq!(shown.video, Rect::new(0, 0, 1920, 1080));
        assert_eq!(shown.menu, Some(Rect::new(0, 0, 1920, 30)));
        assert_eq!(shown.toolbar, Some(Rect::new(0, 1008, 1920, 44)));
        assert_eq!(shown.status, Some(Rect::new(0, 1052, 1920, 28)));
        assert_layout_sane(1920, 1080, &shown);
    }

    #[test]
    fn buttons_are_disjoint_and_hittable() {
        let l = Layout::compute(1280, 720, false, true, true);
        let b = l.buttons;
        let all = [
            (b.play, ToolbarHit::Play),
            (b.pause, ToolbarHit::Pause),
            (b.stop, ToolbarHit::Stop),
            (b.prev, ToolbarHit::Prev),
            (b.rewind, ToolbarHit::Rewind),
            (b.fast_forward, ToolbarHit::FastForward),
            (b.next, ToolbarHit::Next),
            (b.step_frame, ToolbarHit::StepFrame),
            (b.fullscreen, ToolbarHit::Fullscreen),
        ];
        for (index, (rect, hit)) in all.iter().enumerate() {
            assert!(rect.w > 0 && rect.h > 0, "{hit:?} missing");
            let cx = rect.x as f64 + rect.w as f64 / 2.0;
            let cy = rect.y as f64 + rect.h as f64 / 2.0;
            assert_eq!(l.toolbar_hit(cx, cy), Some(*hit));
            assert!(hit.action().is_some());
            for (other, _) in all.iter().skip(index + 1) {
                assert!(
                    rect.right() <= other.x || other.right() <= rect.x,
                    "{rect:?} overlaps {other:?}"
                );
            }
        }
        // Transport row order matches the classic toolbar left to right.
        let order = [
            b.play.x,
            b.pause.x,
            b.stop.x,
            b.prev.x,
            b.rewind.x,
            b.fast_forward.x,
            b.next.x,
            b.step_frame.x,
            b.fullscreen.x,
        ];
        for pair in order.windows(2) {
            assert!(pair[0] < pair[1], "toolbar order wrong: {pair:?}");
        }
    }

    #[test]
    fn transport_actions_map_to_classic_behaviour() {
        assert_eq!(ToolbarHit::Play.action(), Some(Action::Play));
        assert_eq!(ToolbarHit::Pause.action(), Some(Action::Pause));
        assert_eq!(ToolbarHit::Stop.action(), Some(Action::Stop));
        assert_eq!(ToolbarHit::Prev.action(), Some(Action::PreviousTrack));
        assert_eq!(ToolbarHit::Rewind.action(), Some(Action::SpeedDown));
        assert_eq!(ToolbarHit::FastForward.action(), Some(Action::SpeedUp));
        assert_eq!(ToolbarHit::Next.action(), Some(Action::NextTrack));
        assert_eq!(ToolbarHit::StepFrame.action(), Some(Action::StepFrame));
        assert_eq!(ToolbarHit::Mute.action(), Some(Action::ToggleMute));
        assert_eq!(
            ToolbarHit::Fullscreen.action(),
            Some(Action::ToggleFullscreen)
        );
    }

    #[test]
    fn new_transport_buttons_are_hit_at_every_size_with_room() {
        for (w, h) in [(1280, 720), (896, 504), (640, 360), (480, 270), (320, 200)] {
            let l = Layout::compute(w, h, false, true, true);
            for (rect, hit) in [
                (l.buttons.play, ToolbarHit::Play),
                (l.buttons.pause, ToolbarHit::Pause),
                (l.buttons.rewind, ToolbarHit::Rewind),
                (l.buttons.fast_forward, ToolbarHit::FastForward),
                (l.buttons.step_frame, ToolbarHit::StepFrame),
            ] {
                assert!(rect.w > 0, "{w}x{h}: {hit:?} dropped");
                let cx = rect.x as f64 + rect.w as f64 / 2.0;
                let cy = rect.y as f64 + rect.h as f64 / 2.0;
                assert_eq!(l.toolbar_hit(cx, cy), Some(hit), "{w}x{h} {hit:?}");
            }
        }
    }

    #[test]
    fn toolbar_hits_seek_and_volume_fractions() {
        let l = Layout::compute(1280, 720, false, true, true);
        let track = l.seek.unwrap();
        let strip = l.seek_strip.expect("seek strip");
        let row_y = strip.y as f64 + strip.h as f64 / 2.0;
        let mid = track.x as f64 + track.w as f64 / 2.0;
        match l.toolbar_hit(mid, row_y) {
            Some(ToolbarHit::Seek(f)) => assert!((f - 0.5).abs() < 0.01, "mid seek gave {f}"),
            other => panic!("expected seek hit, got {other:?}"),
        }
        match l.toolbar_hit(track.x as f64, row_y) {
            Some(ToolbarHit::Seek(f)) => assert_eq!(f, 0.0),
            other => panic!("expected seek 0, got {other:?}"),
        }
        match l.toolbar_hit((track.x + track.w - 1) as f64, row_y) {
            Some(ToolbarHit::Seek(f)) => assert!(f > 0.99, "end seek gave {f}"),
            other => panic!("expected seek ~1, got {other:?}"),
        }
        let volume = l.volume.unwrap();
        let vx = volume.x as f64 + volume.w as f64 * 0.75;
        let vol_y = l.toolbar.unwrap().y as f64 + l.toolbar.unwrap().h as f64 / 2.0;
        match l.toolbar_hit(vx, vol_y) {
            Some(ToolbarHit::Volume(v)) => assert!((v - 75).abs() <= 1, "volume gave {v}"),
            other => panic!("expected volume hit, got {other:?}"),
        }
        // Clicks between widgets hit nothing.
        assert_eq!(l.toolbar_hit(1.0, row_y), None);
        assert_eq!(l.toolbar_hit(640.0, 120.0), None);
        assert_eq!(l.toolbar_hit(640.0, 3.0), None);
    }

    #[test]
    fn seek_fraction_round_trips_through_track_and_ms() {
        let track = Track::new(100, 10, 400, 18);
        for step in 0..=20 {
            let fraction = step as f64 / 20.0;
            let x = track.x_at(fraction);
            let back = track.fraction(x as f64);
            assert!(
                (back - fraction).abs() <= 1.0 / track.w as f64 + 1e-9,
                "{fraction} -> {x} -> {back}"
            );
        }
        assert_eq!(track.x_at(-1.0), 100);
        assert_eq!(track.x_at(2.0), 500);
        assert_eq!(track.fraction(0.0), 0.0);
        assert_eq!(track.fraction(1e9), 1.0);
        let row = Rect::new(90, 0, 420, 36);
        assert_eq!(track.hit(100.0, 5.0, row), Some(0.0));
        assert_eq!(track.hit(95.0, 5.0, row), Some(0.0)); // thumb slop
        assert_eq!(track.hit(86.0, 5.0, row), None);
        assert_eq!(track.hit(200.0, 50.0, row), None);

        for ms in [0, 1, 123_456, 900_000] {
            assert_eq!(fraction_to_ms(ms_to_fraction(ms, 900_000), 900_000), ms);
        }
        assert_eq!(ms_to_fraction(10, 0), 0.0);
        assert_eq!(fraction_to_ms(-1.0, 80_000), 0);
        assert_eq!(fraction_to_ms(1.5, 80_000), 80_000);
    }

    #[test]
    fn scrub_waits_for_double_click_and_commits_on_release() {
        let mut chrome = Chrome::default();
        chrome.begin_seek(0.25, 1);
        assert!(chrome.dragging_seek());
        assert_eq!(chrome.drag_seek(0.5, 100), None);
        assert_eq!(chrome.scrub_step(150), None);
        assert_eq!(chrome.scrub_step(151), Some(0.5));
        assert_eq!(chrome.end_seek(), None);
        assert!(!chrome.dragging_seek());
        assert_eq!(chrome.seek_target(), None);
    }

    #[test]
    fn scrub_throttles_moves_and_commits_final_position() {
        let mut chrome = Chrome::default();
        chrome.begin_seek(0.25, 1);
        assert_eq!(chrome.seek_target(), Some(0.25));
        assert_eq!(chrome.drag_seek(0.5, 150), None);
        assert_eq!(chrome.drag_seek(0.5, 151), Some(0.5));
        assert_eq!(chrome.drag_seek(1.0, 160), None);
        assert_eq!(chrome.end_seek(), Some(1.0));
        assert!(!chrome.dragging_seek());
    }

    #[test]
    fn volume_drag_starts_and_ends() {
        let mut chrome = Chrome::default();
        assert_eq!(chrome.drag_kind(), Drag::None);
        chrome.begin_volume();
        assert_eq!(chrome.drag_kind(), Drag::Volume);
        chrome.end_volume();
        assert_eq!(chrome.drag_kind(), Drag::None);
        chrome.begin_seek(0.5, 0);
        chrome.cancel_drag();
        assert_eq!(chrome.drag_kind(), Drag::None);
        assert!(chrome.seek_target().is_none());
    }

    #[test]
    fn time_labels_short_and_long() {
        assert_eq!(stamp(0), "00:00");
        assert_eq!(stamp(65_999), "01:05");
        assert_eq!(stamp(3_605_000), "1:00:05");
        assert_eq!(stamp(-1), "00:00");
        assert_eq!(time_label(65_999, Some(3_605_000)), "01:05 / 1:00:05");
        assert_eq!(time_label(-1, None), "00:00 / --:--");
        assert_eq!(time_label(0, Some(0)), "00:00 / 00:00");
    }

    #[test]
    fn status_text_matches_old_mpc_hc_format() {
        assert_eq!(
            status_text(
                PlayState::Playing,
                0,
                Some(2_000),
                100,
                false,
                1.0,
                Some((320, 180)),
                "clip.mp4"
            ),
            "Playing | 00:00 / 00:02 | vol 100 | 1.00x | 320x180 | clip.mp4"
        );
        assert_eq!(
            status_text(
                PlayState::Paused,
                65_000,
                Some(3_605_000),
                80,
                true,
                1.5,
                Some((1920, 1080)),
                "movie.mkv"
            ),
            "Paused | 01:05 / 1:00:05 | vol 80 (muted) | 1.50x | 1920x1080 | movie.mkv"
        );
        assert_eq!(
            status_text(PlayState::Empty, 0, None, 100, false, 1.0, None, ""),
            "Stopped | 00:00 / --:-- | vol 100 | 1.00x | --"
        );
        assert_eq!(state_label(PlayState::Ended), "Ended");
    }

    #[test]
    fn draw_into_a_small_canvas_never_panics() {
        for (w, h) in [(320, 200), (128, 96)] {
            let mut pixels = vec![0u32; w * h];
            let layout = Layout::compute(w, h, false, true, true);
            let chrome = Chrome::default();
            let view = ChromeView {
                layout: &layout,
                state: &chrome,
                favourites: &[],
                media_info: &[],
                play_state: PlayState::Playing,
                position_ms: 1_000,
                duration_ms: Some(2_000),
                volume: 100,
                muted: false,
                rate: 1.0,
                video_size: Some((320, 180)),
                name: "clip.mp4",
                now_ms: 0,
            };
            let mut canvas = Canvas::new(&mut pixels, w, h);
            draw(&mut canvas, &view);
            if layout.menu.is_some() {
                assert!(pixels.iter().any(|p| *p != 0), "{w}x{h} drew nothing");
            }
        }
        // Too small for any bar: draws nothing, still no panic.
        let mut pixels = vec![0u32; 64 * 40];
        let layout = Layout::compute(64, 40, false, true, true);
        let chrome = Chrome::default();
        let view = ChromeView {
            layout: &layout,
            state: &chrome,
            favourites: &[],
            media_info: &[],
            play_state: PlayState::Empty,
            position_ms: 0,
            duration_ms: None,
            volume: 100,
            muted: false,
            rate: 1.0,
            video_size: None,
            name: "",
            now_ms: 0,
        };
        let mut canvas = Canvas::new(&mut pixels, 64, 40);
        draw(&mut canvas, &view);
        assert!(pixels.iter().all(|p| *p == 0));
    }

    #[test]
    fn volume_speaker_icon_click_toggles_mute() {
        let l = Layout::compute(1280, 720, false, true, true);
        let icon = l.volume_icon.expect("volume icon in wide toolbar");
        assert_eq!(icon.w, VOL_ICON_W);
        assert!(
            icon.right() <= l.volume.unwrap().x,
            "speaker icon must sit before the slider"
        );
        assert_eq!(
            l.toolbar_hit(icon.x as f64 + 8.0, icon.y as f64 + 8.0),
            Some(ToolbarHit::Mute)
        );
        assert_eq!(ToolbarHit::Mute.action(), Some(Action::ToggleMute));
    }

    fn render_chrome(
        state: PlayState,
        position_ms: i64,
        cursor: Option<(f64, f64)>,
    ) -> (Vec<u32>, Layout) {
        let (w, h) = (896, 504);
        let mut pixels = vec![0u32; w * h];
        let layout = Layout::compute(w, h, false, true, true);
        let chrome = Chrome {
            cursor,
            ..Chrome::default()
        };
        let view = ChromeView {
            layout: &layout,
            state: &chrome,
            favourites: &[],
            media_info: &[],
            play_state: state,
            position_ms,
            duration_ms: Some(2_000),
            volume: 100,
            muted: false,
            rate: 1.0,
            video_size: Some((320, 180)),
            name: "clip.mp4",
            now_ms: 0,
        };
        let mut canvas = Canvas::new(&mut pixels, w, h);
        draw(&mut canvas, &view);
        (pixels, layout)
    }

    fn max_luma(pixels: &[u32], width: usize, rect: Rect) -> u32 {
        let mut best = 0u32;
        for y in rect.y..rect.bottom().min(pixels.len() / width) {
            for x in rect.x..rect.right().min(width) {
                let p = pixels[y * width + x];
                best = best.max(((p >> 16) & 0xff).max((p >> 8) & 0xff).max(p & 0xff));
            }
        }
        best
    }

    fn has_color(pixels: &[u32], width: usize, rect: Rect, color: u32) -> bool {
        (rect.y..rect.bottom().min(pixels.len() / width))
            .any(|y| (rect.x..rect.right().min(width)).any(|x| pixels[y * width + x] == color))
    }

    #[test]
    fn vector_icons_hover_state_and_disabled_grey() {
        let width = 896;
        let (playing, layout) = render_chrome(PlayState::Playing, 1_000, None);
        let (empty, _) = render_chrome(PlayState::Empty, 0, None);
        let hovered_cursor = (
            layout.buttons.play.x as f64 + 14.0,
            layout.buttons.play.y as f64 + 14.0,
        );
        let (hovered, _) = render_chrome(PlayState::Playing, 1_000, Some(hovered_cursor));

        // Enabled transport icon draws bright pixels; hover makes it white.
        assert!(max_luma(&playing, width, layout.buttons.play) >= 0xd0);
        assert_eq!(max_luma(&hovered, width, layout.buttons.play), 0xff);
        // With no media the transport icons are 45 % grey, hover does not
        // brighten them, and fullscreen stays bright.
        assert!(max_luma(&empty, width, layout.buttons.play) <= 0x80);
        assert!(max_luma(&empty, width, layout.buttons.stop) <= 0x80);
        assert!(max_luma(&empty, width, layout.buttons.fullscreen) >= 0xd0);
    }

    #[test]
    fn sliders_time_and_status_paint_with_the_new_font() {
        let width = 896;
        let (playing, layout) = render_chrome(PlayState::Playing, 1_000, None);
        let seek = layout.seek.unwrap();
        let seek_band = Rect::new(seek.x, seek.y, seek.w, seek.h);
        assert!(
            has_color(&playing, width, seek_band, ACCENT()),
            "seek bar must show the accent fill at 50 %"
        );
        let volume = layout.volume.unwrap();
        let volume_band = Rect::new(volume.x, volume.y, volume.w, volume.h);
        assert!(
            has_color(&playing, width, volume_band, ACCENT()),
            "volume slider must show the accent fill at 100 %"
        );
        // Time label and status text render legible pixels inside their bars.
        let time = layout.time.unwrap();
        assert!(
            max_luma(&playing, width, time) >= 0xd0,
            "time label missing"
        );
        assert!(max_luma(&playing, width, layout.status.unwrap()) >= 0xd0);
        assert!(max_luma(&playing, width, layout.menu.unwrap()) >= 0xd0);

        // Empty state: seek bar is dimmed (no accent), volume stays usable.
        let (empty, _) = render_chrome(PlayState::Empty, 0, None);
        assert!(!has_color(&empty, width, seek_band, ACCENT()));
        assert!(has_color(&empty, width, volume_band, ACCENT()));
    }

    #[test]
    fn drawing_the_favourites_dropdown_never_panics() {
        let favourites = vec![
            Favourite {
                path: "/media/one.mp4".into(),
                name: "one.mp4".into(),
            },
            Favourite {
                path: "/media/a much longer file name for the menu row.mkv".into(),
                name: "a much longer file name for the menu row.mkv".into(),
            },
        ];
        for (w, h) in [(896, 504), (320, 200), (128, 96), (64, 40)] {
            let mut pixels = vec![0u32; w * h];
            let layout = Layout::compute(w, h, false, true, true);
            let mut chrome = Chrome::default();
            let menus = crate::menu::menus(&favourites);
            chrome.menu.click_title(&menus, 4);
            let view = ChromeView {
                layout: &layout,
                state: &chrome,
                favourites: &favourites,
                media_info: &[],
                play_state: PlayState::Paused,
                position_ms: 5_000,
                duration_ms: Some(60_000),
                volume: 80,
                muted: false,
                rate: 1.0,
                video_size: Some((640, 360)),
                name: "one.mp4",
                now_ms: 0,
            };
            let mut canvas = Canvas::new(&mut pixels, w, h);
            draw(&mut canvas, &view);
        }
    }
}

#[cfg(test)]
mod feedback_tests {
    use super::*;
    use mpc_player::PlayState;

    #[test]
    fn volume_icon_tracks_the_level() {
        assert_eq!(volume_icon(0, false), Icon::Mute);
        assert_eq!(volume_icon(10, false), Icon::VolumeLow);
        assert_eq!(volume_icon(33, false), Icon::VolumeLow);
        assert_eq!(volume_icon(50, false), Icon::VolumeMed);
        assert_eq!(volume_icon(66, false), Icon::VolumeMed);
        assert_eq!(volume_icon(90, false), Icon::Volume);
        assert_eq!(volume_icon(100, false), Icon::Volume);
        assert_eq!(volume_icon(80, true), Icon::Mute);
    }

    fn render(width: usize, height: usize, mutate: impl FnOnce(&mut Chrome)) -> Vec<u32> {
        let layout = Layout::compute(width, height, false, true, true);
        let mut chrome = Chrome::default();
        mutate(&mut chrome);
        let mut pixels = vec![0u32; width * height];
        let view = ChromeView {
            layout: &layout,
            state: &chrome,
            favourites: &[],
            media_info: &[],
            play_state: PlayState::Playing,
            position_ms: 1_000,
            duration_ms: Some(60_000),
            volume: 80,
            muted: false,
            rate: 1.0,
            video_size: Some((1280, 720)),
            name: "clip.mp4",
            now_ms: 10_000,
        };
        let mut canvas = Canvas::new(&mut pixels, width, height);
        draw(&mut canvas, &view);
        pixels
    }

    #[test]
    fn ghost_play_pause_overlay_shows_only_while_flash_is_fresh() {
        let v = Layout::compute(1280, 720, false, true, true).video;
        let cx = v.x + v.w / 2;
        let cy = v.y + v.h / 2;
        let fresh = render(1280, 720, |c| {
            c.flash = Some(Flash {
                playing: true,
                at_ms: 10_000,
            })
        });
        let stale = render(1280, 720, |c| {
            c.flash = Some(Flash {
                playing: true,
                at_ms: 0,
            })
        });
        assert_ne!(fresh[cy * 1280 + cx], stale[cy * 1280 + cx]);
        assert_eq!(stale[cy * 1280 + cx], 0, "no glyph once the flash expired");
    }

    #[test]
    fn seek_hover_shows_a_preview_box_above_the_bar() {
        let layout = Layout::compute(1280, 720, false, true, true);
        let bar = layout.seek_strip.expect("seek strip");
        let track = layout.seek.expect("seek track");
        let x = track.x as f64 + track.w as f64 / 2.0;
        let y = bar.y as f64 + bar.h as f64 / 2.0;
        let plain = render(1280, 720, |_| {});
        let hovered = render(1280, 720, |c| c.cursor = Some((x, y)));
        let box_y = bar.y - 26;
        let changed = (box_y..box_y + 22).any(|oy| {
            (track.x..track.x + track.w).any(|ox| hovered[oy * 1280 + ox] != plain[oy * 1280 + ox])
        });
        assert!(changed, "time preview box must paint above the seek bar");
    }

    #[test]
    fn active_play_or_pause_button_is_accented() {
        let layout = Layout::compute(1280, 720, false, true, true);
        let b = layout.buttons;
        // Paused → play button shows the accent underline.
        let paused = Chrome::default();
        let mut pixels = vec![0u32; 1280 * 720];
        let view = ChromeView {
            layout: &layout,
            state: &paused,
            favourites: &[],
            media_info: &[],
            play_state: PlayState::Paused,
            position_ms: 0,
            duration_ms: Some(60_000),
            volume: 80,
            muted: false,
            rate: 1.0,
            video_size: Some((1280, 720)),
            name: "clip.mp4",
            now_ms: 0,
        };
        let mut canvas = Canvas::new(&mut pixels, 1280, 720);
        draw(&mut canvas, &view);
        let row = b.play.bottom().saturating_sub(1);
        let x = b.play.x + b.play.w / 2;
        assert_eq!(pixels[row * 1280 + x], ACCENT());
        // Playing → pause button is accented, play is not.
        let mut pixels = vec![0u32; 1280 * 720];
        let view = ChromeView {
            play_state: PlayState::Playing,
            ..view
        };
        let mut canvas = Canvas::new(&mut pixels, 1280, 720);
        draw(&mut canvas, &view);
        assert_eq!(pixels[row * 1280 + x], TOOLBAR_BG());
        let row = b.pause.bottom().saturating_sub(1);
        let x = b.pause.x + b.pause.w / 2;
        assert_eq!(pixels[row * 1280 + x], ACCENT());
    }
}
