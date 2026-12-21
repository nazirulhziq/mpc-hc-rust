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

pub(crate) const MENU_BG: u32 = 0x1f1f1f;
pub(crate) const TOOLBAR_BG: u32 = 0x2b2b2b;
pub(crate) const STATUS_BG: u32 = 0x1f1f1f;
pub(crate) const DROPDOWN_BG: u32 = 0x2b2b2b;
pub(crate) const PANEL_BG: u32 = 0x2b2b2b;
pub(crate) const TEXT: u32 = 0xe6e6e6;
pub(crate) const WHITE: u32 = 0xffffff;
pub(crate) const ACCENT: u32 = 0x3d8bfd;
pub(crate) const BORDER: u32 = 0x3c3c3c;
pub(crate) const DROPDOWN_BORDER: u32 = 0x4a4a4a;
pub(crate) const HOVER: u32 = 0x3a3a3a;
pub(crate) const TRACK_BG: u32 = 0x4a4a4a;

// ---------------------------------------------------------------------------
// Chrome metrics. Bar heights and widget boxes live in this one block so the
// typography (13 px toolbar, 12 px status) and layout changes stay in sync.
// ---------------------------------------------------------------------------
pub(crate) const MENU_H: usize = 30;
pub(crate) const TOOLBAR_H: usize = 44;
pub(crate) const SEEK_STRIP_H: usize = 30;
pub(crate) const STATUS_H: usize = 28;

const BTN_W: usize = 28;
const BTN_H: usize = 30;
const ICON_PX: usize = icons::ICON_PX;
const BTN_GAP: usize = 4;
const EDGE: usize = 4;
const STRIP_INSET: usize = 12;
const GAP: usize = 6;
const THUMB_H: usize = 18;
const SEEK_MIN: usize = 40;
const VOL_ICON_W: usize = 16;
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
    pub open: Rect,
    pub play: Rect,
    pub pause: Rect,
    pub stop: Rect,
    pub prev: Rect,
    pub rewind: Rect,
    pub fast_forward: Rect,
    pub next: Rect,
    pub step_frame: Rect,
    pub mute: Rect,
    pub fullscreen: Rect,
}

/// Window chrome layout for a given window size and mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Layout {
    pub menu: Option<Rect>,
    pub toolbar: Option<Rect>,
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

/// Bottom seek strip: progress track, drag row and the time readout.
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
    out.buttons.open = next_button(&mut x);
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
    if let Some(rect) = take_right(&mut right, x, by) {
        out.buttons.mute = rect;
    }
    let area_end = right.max(x);
    let remaining = area_end.saturating_sub(x);
    if remaining >= VOL_W + GAP {
        let vol_x = area_end - VOL_W;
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

/// Progress strip geometry: track inset `STRIP_INSET` on the left, right-aligned
/// time readout; the whole strip is the hover/drag row.
fn layout_strip(bar: Rect) -> StripParts {
    let mut out = StripParts::default();
    if bar.w == 0 || bar.h < 12 {
        return out;
    }
    let time_w = time_width();
    let track_x = bar.x + STRIP_INSET;
    let with_time = bar.w >= STRIP_INSET + SEEK_MIN + GAP + time_w + STRIP_INSET;
    let track_end = if with_time {
        let time_x = bar.right() - STRIP_INSET - time_w;
        out.time = Some(Rect::new(time_x, bar.y, time_w, bar.h));
        time_x.saturating_sub(GAP)
    } else {
        bar.right().saturating_sub(STRIP_INSET)
    };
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

/// Height needed below the top bars before the bottom chrome (seek strip +
/// status) is worth showing: both bars plus a usable video strip.
fn bottom_chrome_fits(height: usize, used: usize) -> bool {
    height >= used + SEEK_STRIP_H + STATUS_H + 64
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
    ) -> Self {
        if width == 0 || height == 0 {
            return Self::default();
        }
        let menu;
        let toolbar;
        let seek_strip;
        let status;
        let video;
        if fullscreen {
            video = Rect::new(0, 0, width, height);
            if !chrome_visible {
                return Self {
                    video,
                    ..Self::default()
                };
            }
            menu = (height >= 110).then(|| Rect::new(0, 0, width, MENU_H));
            let top = menu.map_or(0, |r| r.bottom());
            toolbar = (height >= top + 72).then(|| Rect::new(0, top, width, TOOLBAR_H));
            let used = top + toolbar.map_or(0, |r| r.h);
            status = bottom_chrome_fits(height, used)
                .then(|| Rect::new(0, height - STATUS_H, width, STATUS_H));
            seek_strip = status.map(|s| Rect::new(0, s.y - SEEK_STRIP_H, width, SEEK_STRIP_H));
        } else {
            menu = (height >= 110).then(|| Rect::new(0, 0, width, MENU_H));
            let top = menu.map_or(0, |r| r.bottom());
            toolbar = (height >= top + 48).then(|| Rect::new(0, top, width, TOOLBAR_H));
            let used = top + toolbar.map_or(0, |r| r.h);
            status = bottom_chrome_fits(height, used)
                .then(|| Rect::new(0, height - STATUS_H, width, STATUS_H));
            seek_strip = status.map(|s| Rect::new(0, s.y - SEEK_STRIP_H, width, SEEK_STRIP_H));
            let bottom = seek_strip.or(status).map_or(height, |r| r.y);
            video = Rect::new(0, used, width, bottom.saturating_sub(used));
        }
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
                    (b.open, ToolbarHit::Open),
                    (b.play, ToolbarHit::Play),
                    (b.pause, ToolbarHit::Pause),
                    (b.stop, ToolbarHit::Stop),
                    (b.prev, ToolbarHit::Prev),
                    (b.rewind, ToolbarHit::Rewind),
                    (b.fast_forward, ToolbarHit::FastForward),
                    (b.next, ToolbarHit::Next),
                    (b.step_frame, ToolbarHit::StepFrame),
                    (b.mute, ToolbarHit::Mute),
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
    Open,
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

/// One click of `<<` / `>>` seeks ten seconds, like the classic toolbar.
pub(crate) const TOOLBAR_SEEK_STEP_MS: i64 = 10_000;

impl ToolbarHit {
    pub(crate) fn action(self) -> Option<Action> {
        match self {
            ToolbarHit::Open => Some(Action::OpenFile),
            ToolbarHit::Play => Some(Action::Play),
            ToolbarHit::Pause => Some(Action::Pause),
            ToolbarHit::Stop => Some(Action::Stop),
            ToolbarHit::Prev => Some(Action::PreviousTrack),
            ToolbarHit::Rewind => Some(Action::SeekRelative(-TOOLBAR_SEEK_STEP_MS)),
            ToolbarHit::FastForward => Some(Action::SeekRelative(TOOLBAR_SEEK_STEP_MS)),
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
    /// Video Size / Aspect > Fill: stretch the picture to the video area
    /// instead of auto-fitting with the source aspect ratio.
    pub fill: bool,
    pub always_on_top: bool,
    pub cursor: Option<(f64, f64)>,
    drag: Drag,
    scrub: Option<Scrub>,
}

impl Chrome {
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
    pub play_state: PlayState,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
    pub volume: i32,
    pub muted: bool,
    pub rate: f64,
    pub video_size: Option<(u32, u32)>,
    pub name: &'a str,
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
        icons::fill_rounded(canvas, rect.x, rect.y, rect.w, rect.h, 4.0, HOVER);
        canvas.fill(rect.x, rect.y, rect.w, 1, ACCENT);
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
        icons::DISABLED
    } else if hovered {
        WHITE
    } else {
        TEXT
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
    icons::fill_rounded(canvas, track.x, bar_y, track.w, BAR_H, radius, TRACK_BG);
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
        icons::DISABLED
    } else if active {
        WHITE
    } else {
        color
    };
    icons::fill_disc(canvas, cx, mid, radius, thumb);
}

fn draw_toolbar(canvas: &mut Canvas<'_>, view: &ChromeView<'_>, bar: Rect) {
    canvas.fill(bar.x, bar.y, bar.w, bar.h, TOOLBAR_BG);
    canvas.fill(bar.x, bar.y, bar.w, 1, BORDER);
    if bar.h > 1 {
        canvas.fill(bar.x, bar.bottom() - 1, bar.w, 1, BORDER);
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
            icons::fill_rounded(canvas, rect.x, rect.y, rect.w, rect.h, 5.0, HOVER);
            canvas.fill(rect.x + 4, rect.y, rect.w.saturating_sub(8), 1, ACCENT);
        }
        icons::draw_centered(canvas, icon, rect, ICON_PX, color);
    };
    draw(
        canvas,
        Icon::OpenFolder,
        b.open,
        true,
        button_color(hovered(b.open), true),
    );
    for (icon, rect) in [
        (Icon::Play, b.play),
        (Icon::Pause, b.pause),
        (Icon::Stop, b.stop),
        (Icon::Prev, b.prev),
        (Icon::Rewind, b.rewind),
        (Icon::FastForward, b.fast_forward),
        (Icon::Next, b.next),
        (Icon::StepFrame, b.step_frame),
    ] {
        draw(
            canvas,
            icon,
            rect,
            transport,
            button_color(hovered(rect), transport),
        );
    }
    let mute_icon = if view.muted { Icon::Mute } else { Icon::Volume };
    let mute_color = if view.muted {
        ACCENT
    } else {
        button_color(hovered(b.mute), true)
    };
    draw(canvas, mute_icon, b.mute, true, mute_color);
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
        draw_slider(canvas, track, fraction, ACCENT, false, true);
    }
    if let Some(icon) = view.layout.volume_icon {
        let icon_kind = if view.muted { Icon::Mute } else { Icon::Volume };
        let color = if view.muted { ACCENT } else { TEXT };
        icons::draw_centered(canvas, icon_kind, icon, ICON_PX.min(icon.h), color);
    }
}

/// Draw the bottom seek strip: progress track, thumb and the right-aligned
/// `mm:ss / hh:mm:ss` readout.
fn draw_seek_strip(canvas: &mut Canvas<'_>, view: &ChromeView<'_>, strip: Rect) {
    canvas.fill(strip.x, strip.y, strip.w, strip.h, TOOLBAR_BG);
    canvas.fill(strip.x, strip.y, strip.w, 1, BORDER);
    if strip.h > 1 {
        canvas.fill(strip.x, strip.bottom() - 1, strip.w, 1, BORDER);
    }
    let transport = view.play_state != PlayState::Empty;
    let dragging = view.state.dragging_seek();
    if let Some(track) = view.layout.seek {
        let fraction = view.state.seek_target().unwrap_or_else(|| {
            view.duration_ms
                .map_or(0.0, |d| ms_to_fraction(view.position_ms, d))
        });
        draw_slider(canvas, track, fraction, ACCENT, dragging, transport);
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
            if transport { TEXT } else { icons::DISABLED },
            &label,
            time.right().saturating_sub(tx),
        );
    }
}

fn draw_status(canvas: &mut Canvas<'_>, view: &ChromeView<'_>, bar: Rect) {
    canvas.fill(bar.x, bar.y, bar.w, bar.h, STATUS_BG);
    canvas.fill(bar.x, bar.y, bar.w, 1, BORDER);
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
    text::draw_clipped(canvas, bar.x + 8, ty, size, TEXT, &label, inner);
}

/// Draw the whole chrome (menu bar, toolbar, status bar, open dropdown and
/// panel) into `canvas` when `layout` has any chrome rects.
pub(crate) fn draw(canvas: &mut Canvas<'_>, view: &ChromeView<'_>) {
    let layout = view.layout;
    let cursor = view.state.cursor;
    let menus = crate::menu::menus(view.favourites);
    if layout.menu.is_some() {
        crate::menu::draw_bar(canvas, &menus, &view.state.menu, cursor);
    }
    if let Some(bar) = layout.toolbar {
        draw_toolbar(canvas, view, bar);
    }
    if let Some(bar) = layout.seek_strip {
        draw_seek_strip(canvas, view, bar);
    }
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
            layout.buttons.open.into(),
            layout.buttons.play.into(),
            layout.buttons.pause.into(),
            layout.buttons.stop.into(),
            layout.buttons.prev.into(),
            layout.buttons.rewind.into(),
            layout.buttons.fast_forward.into(),
            layout.buttons.next.into(),
            layout.buttons.step_frame.into(),
            layout.buttons.mute.into(),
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
        if let Some(toolbar) = layout.toolbar {
            if let Some(menu) = layout.menu {
                assert_eq!(toolbar.y, menu.bottom());
            }
        }
        if let Some(status) = layout.status {
            assert_eq!(status.bottom(), height);
        }
        if let Some(strip) = layout.seek_strip {
            let status = layout.status.expect("status with seek strip");
            assert_eq!(strip.bottom(), status.y, "seek strip sits above status");
            // Fullscreen overlays the chrome over the whole window; windowed
            // mode shrinks the video area above the strip.
            if layout.video != Rect::new(0, 0, width, height) {
                assert!(
                    layout.video.bottom() <= strip.y,
                    "video overlaps seek strip"
                );
            }
        }
    }

    #[test]
    fn windowed_layout_at_common_sizes() {
        let l = Layout::compute(1280, 720, false, true);
        assert_eq!(l.menu, Some(Rect::new(0, 0, 1280, 30)));
        assert_eq!(l.toolbar, Some(Rect::new(0, 30, 1280, 44)));
        assert_eq!(l.status, Some(Rect::new(0, 692, 1280, 28)));
        assert_eq!(l.seek_strip, Some(Rect::new(0, 662, 1280, SEEK_STRIP_H)));
        assert_eq!(l.video, Rect::new(0, 74, 1280, 588));
        assert!(l.seek.is_some() && l.time.is_some() && l.volume.is_some());
        assert_layout_sane(1280, 720, &l);

        let l = Layout::compute(640, 360, false, true);
        assert_eq!(l.video, Rect::new(0, 74, 640, 228));
        assert_eq!(l.status, Some(Rect::new(0, 332, 640, 28)));
        assert_eq!(l.seek_strip, Some(Rect::new(0, 302, 640, SEEK_STRIP_H)));
        assert_eq!(l.seek_strip.unwrap().bottom(), l.status.unwrap().y);
        assert!(l.seek.is_some() && l.time.is_some() && l.volume.is_some());
        assert_layout_sane(640, 360, &l);

        let l = Layout::compute(320, 200, false, true);
        assert_eq!(l.menu, Some(Rect::new(0, 0, 320, 30)));
        assert_eq!(l.toolbar, Some(Rect::new(0, 30, 320, 44)));
        assert_eq!(l.status, Some(Rect::new(0, 172, 320, 28)));
        assert_eq!(l.seek_strip, Some(Rect::new(0, 142, 320, SEEK_STRIP_H)));
        assert_eq!(l.video, Rect::new(0, 74, 320, 68));
        // At 320 px the ten transport buttons fill the toolbar; the volume
        // slider drops out there, while the bottom strip still carries the
        // seek bar and the time readout.
        assert!(l.volume.is_none());
        assert!(l.seek.is_some());
        assert!(l.time.is_some());
        assert!(l.buttons.step_frame.w > 0 && l.buttons.step_frame.right() <= 320);
        assert_layout_sane(320, 200, &l);

        // Once the window is a little wider the seek bar comes back.
        let l = Layout::compute(480, 270, false, true);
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
            let l = Layout::compute(w, h, false, true);
            assert!(l.video.right() <= w);
            assert!(l.video.bottom() <= h);
            if let Some(menu) = l.menu {
                assert!(l.video.y >= menu.bottom(), "{w}x{h} video under menu");
            }
            if let Some(toolbar) = l.toolbar {
                assert!(l.video.y >= toolbar.bottom(), "{w}x{h} video under toolbar");
            }
            if let Some(status) = l.status {
                assert!(l.video.bottom() <= status.y, "{w}x{h} video under status");
            }
            assert_layout_sane(w, h, &l);
        }
        assert_eq!(Layout::compute(0, 0, false, true), Layout::default());
        assert_eq!(Layout::compute(10, 10, false, true).video.h, 10);
    }

    #[test]
    fn fullscreen_overlay_is_hidden_until_revealed() {
        let hidden = Layout::compute(1920, 1080, true, false);
        assert_eq!(hidden.video, Rect::new(0, 0, 1920, 1080));
        assert!(hidden.menu.is_none() && hidden.toolbar.is_none() && hidden.status.is_none());
        assert!(hidden.seek.is_none() && hidden.toolbar_hit(100.0, 30.0).is_none());

        let shown = Layout::compute(1920, 1080, true, true);
        assert_eq!(shown.video, Rect::new(0, 0, 1920, 1080));
        assert_eq!(shown.menu, Some(Rect::new(0, 0, 1920, 30)));
        assert_eq!(shown.toolbar, Some(Rect::new(0, 30, 1920, 44)));
        assert_eq!(shown.status, Some(Rect::new(0, 1052, 1920, 28)));
        assert_layout_sane(1920, 1080, &shown);
    }

    #[test]
    fn buttons_are_disjoint_and_hittable() {
        let l = Layout::compute(1280, 720, false, true);
        let b = l.buttons;
        let all = [
            (b.open, ToolbarHit::Open),
            (b.play, ToolbarHit::Play),
            (b.pause, ToolbarHit::Pause),
            (b.stop, ToolbarHit::Stop),
            (b.prev, ToolbarHit::Prev),
            (b.rewind, ToolbarHit::Rewind),
            (b.fast_forward, ToolbarHit::FastForward),
            (b.next, ToolbarHit::Next),
            (b.step_frame, ToolbarHit::StepFrame),
            (b.mute, ToolbarHit::Mute),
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
            b.open.x,
            b.play.x,
            b.pause.x,
            b.stop.x,
            b.prev.x,
            b.rewind.x,
            b.fast_forward.x,
            b.next.x,
            b.step_frame.x,
            b.mute.x,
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
        assert_eq!(
            ToolbarHit::Rewind.action(),
            Some(Action::SeekRelative(-10_000))
        );
        assert_eq!(
            ToolbarHit::FastForward.action(),
            Some(Action::SeekRelative(10_000))
        );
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
            let l = Layout::compute(w, h, false, true);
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
        let l = Layout::compute(1280, 720, false, true);
        let track = l.seek.unwrap();
        let strip = l.seek_strip.expect("bottom seek strip");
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
            let layout = Layout::compute(w, h, false, true);
            let chrome = Chrome::default();
            let view = ChromeView {
                layout: &layout,
                state: &chrome,
                favourites: &[],
                play_state: PlayState::Playing,
                position_ms: 1_000,
                duration_ms: Some(2_000),
                volume: 100,
                muted: false,
                rate: 1.0,
                video_size: Some((320, 180)),
                name: "clip.mp4",
            };
            let mut canvas = Canvas::new(&mut pixels, w, h);
            draw(&mut canvas, &view);
            assert!(pixels.iter().any(|p| *p != 0), "{w}x{h} drew nothing");
        }
        // Too small for any bar: draws nothing, still no panic.
        let mut pixels = vec![0u32; 64 * 40];
        let layout = Layout::compute(64, 40, false, true);
        let chrome = Chrome::default();
        let view = ChromeView {
            layout: &layout,
            state: &chrome,
            favourites: &[],
            play_state: PlayState::Empty,
            position_ms: 0,
            duration_ms: None,
            volume: 100,
            muted: false,
            rate: 1.0,
            video_size: None,
            name: "",
        };
        let mut canvas = Canvas::new(&mut pixels, 64, 40);
        draw(&mut canvas, &view);
        assert!(pixels.iter().all(|p| *p == 0));
    }

    #[test]
    fn volume_speaker_icon_click_toggles_mute() {
        let l = Layout::compute(1280, 720, false, true);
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
        let layout = Layout::compute(w, h, false, true);
        let chrome = Chrome {
            cursor,
            ..Chrome::default()
        };
        let view = ChromeView {
            layout: &layout,
            state: &chrome,
            favourites: &[],
            play_state: state,
            position_ms,
            duration_ms: Some(2_000),
            volume: 100,
            muted: false,
            rate: 1.0,
            video_size: Some((320, 180)),
            name: "clip.mp4",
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
        // brighten them, and open-folder stays bright.
        assert!(max_luma(&empty, width, layout.buttons.play) <= 0x80);
        assert!(max_luma(&empty, width, layout.buttons.stop) <= 0x80);
        assert!(max_luma(&empty, width, layout.buttons.open) >= 0xd0);
        assert!(max_luma(&empty, width, layout.buttons.fullscreen) >= 0xd0);
    }

    #[test]
    fn sliders_time_and_status_paint_with_the_new_font() {
        let width = 896;
        let (playing, layout) = render_chrome(PlayState::Playing, 1_000, None);
        let seek = layout.seek.unwrap();
        let seek_band = Rect::new(seek.x, seek.y, seek.w, seek.h);
        assert!(
            has_color(&playing, width, seek_band, ACCENT),
            "seek bar must show the accent fill at 50 %"
        );
        let volume = layout.volume.unwrap();
        let volume_band = Rect::new(volume.x, volume.y, volume.w, volume.h);
        assert!(
            has_color(&playing, width, volume_band, ACCENT),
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
        assert!(!has_color(&empty, width, seek_band, ACCENT));
        assert!(has_color(&empty, width, volume_band, ACCENT));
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
            let layout = Layout::compute(w, h, false, true);
            let mut chrome = Chrome::default();
            let menus = crate::menu::menus(&favourites);
            chrome.menu.click_title(&menus, 4);
            let view = ChromeView {
                layout: &layout,
                state: &chrome,
                favourites: &favourites,
                play_state: PlayState::Paused,
                position_ms: 5_000,
                duration_ms: Some(60_000),
                volume: 80,
                muted: false,
                rate: 1.0,
                video_size: Some((640, 360)),
                name: "one.mp4",
            };
            let mut canvas = Canvas::new(&mut pixels, w, h);
            draw(&mut canvas, &view);
        }
    }
}
