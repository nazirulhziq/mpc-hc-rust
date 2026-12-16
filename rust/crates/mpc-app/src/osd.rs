//! Fullscreen overlay visibility (auto-hide after idle) and video-area click
//! handling: single click toggles play/pause (deferred so that a double click
//! can cancel it and toggle fullscreen), wheel dedupes X11 legacy pairs.

const HIDE_MS: i64 = 2_500;
const DOUBLE_CLICK_MS: i64 = 300;
const DOUBLE_CLICK_RADIUS: f64 = 6.0;
const REDRAW_MS: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClickAction {
    Toggle,
    Fullscreen,
}

struct Click {
    xy: (f64, f64),
    at: i64,
    toggle: bool,
}

#[derive(Default)]
pub(crate) struct Osd {
    until: i64,
    cursor: Option<(f64, f64)>,
    click: Option<Click>,
    last_wheel: Option<(i32, i64)>,
    dragging: bool,
    last_draw: Option<i64>,
    drawn_visible: bool,
}

impl Osd {
    /// Show the overlay until `HIDE_MS` after `now`.
    pub(crate) fn reveal(&mut self, now: i64) {
        self.until = now + HIDE_MS;
    }

    pub(crate) fn wheel_step(&mut self, direction: i32, x11_legacy: bool, now: i64) -> bool {
        if !x11_legacy {
            return true;
        }
        // winit maps both X11 legacy wheel-button edges to identical line events.
        if self
            .last_wheel
            .is_some_and(|(prev, at)| prev == direction && now - at <= 8)
        {
            return false;
        }
        self.last_wheel = Some((direction, now));
        true
    }

    pub(crate) fn visible(&self, now: i64) -> bool {
        self.dragging || now < self.until
    }

    /// Mark a seek-bar scrub as active; the overlay stays visible while it runs.
    pub(crate) fn set_dragging(&mut self, dragging: bool) {
        self.dragging = dragging;
    }

    pub(crate) fn motion_cursor(&mut self, xy: (f64, f64)) {
        self.cursor = Some(xy);
    }

    pub(crate) fn cursor_left(&mut self) {
        self.cursor = None;
    }

    /// Press on the video area. Second press close in time and space becomes
    /// a fullscreen toggle; a lone click toggles playback later from `tick`.
    pub(crate) fn press(&mut self, on_video: bool, now: i64) -> Option<ClickAction> {
        self.reveal(now);
        let xy = self.cursor?;
        let previous = self.click.take();
        if previous.as_ref().is_some_and(|click| {
            now - click.at < DOUBLE_CLICK_MS
                && (xy.0 - click.xy.0).hypot(xy.1 - click.xy.1) <= DOUBLE_CLICK_RADIUS
        }) {
            return Some(ClickAction::Fullscreen);
        }
        // Defer single clicks so entering fullscreen does not also pause playback.
        self.click = Some(Click {
            xy,
            at: now,
            toggle: on_video,
        });
        previous
            .filter(|click| click.toggle)
            .map(|_| ClickAction::Toggle)
    }

    pub(crate) fn tick(&mut self, now: i64) -> Option<ClickAction> {
        if self
            .click
            .as_ref()
            .is_some_and(|click| now - click.at >= DOUBLE_CLICK_MS)
        {
            self.click
                .take()
                .filter(|click| click.toggle)
                .map(|_| ClickAction::Toggle)
        } else {
            None
        }
    }

    pub(crate) fn cancel_pointer(&mut self) {
        self.click = None;
    }

    /// Record what the last presented frame drew so hiding the overlay
    /// triggers exactly one more redraw.
    pub(crate) fn note_drawn(&mut self, now: i64, visible: bool) {
        self.last_draw = Some(now);
        self.drawn_visible = visible;
    }

    pub(crate) fn needs_redraw(&self, now: i64) -> bool {
        if self.visible(now) {
            self.last_draw.is_none_or(|last| now - last >= REDRAW_MS)
        } else {
            self.drawn_visible
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_hides_after_idle_and_reveals_on_input() {
        let mut osd = Osd::default();
        assert!(!osd.visible(0));
        osd.reveal(1_000);
        assert!(osd.visible(1_000));
        assert!(osd.visible(3_499));
        assert!(!osd.visible(3_500));
        osd.reveal(10_000);
        assert!(osd.visible(10_001));
        osd.set_dragging(true);
        assert!(osd.visible(99_999));
        osd.set_dragging(false);
        assert!(!osd.visible(99_999));
    }

    #[test]
    fn needs_redraw_requests_one_clear_frame_after_hiding() {
        let mut osd = Osd::default();
        osd.reveal(0);
        osd.note_drawn(0, true);
        assert!(!osd.needs_redraw(50));
        assert!(osd.needs_redraw(100));
        osd.note_drawn(2_500, false);
        assert!(!osd.needs_redraw(2_500));
        osd.reveal(3_000);
        assert!(osd.needs_redraw(3_000));
    }

    #[test]
    fn x11_legacy_wheel_pair_applies_one_step() {
        let mut osd = Osd::default();
        assert!(osd.wheel_step(-1, true, 20));
        assert!(!osd.wheel_step(-1, true, 21));
        assert!(osd.wheel_step(-1, true, 50));
        assert!(osd.wheel_step(1, true, 51));
        assert!(osd.wheel_step(1, false, 51));
    }

    #[test]
    fn double_click_cancels_pending_play_pause() {
        let mut osd = Osd::default();
        osd.motion_cursor((60.0, 20.0));
        assert!(!osd.visible(2500));
        assert_eq!(osd.press(true, 2500), None);
        assert!(osd.visible(2500));
        assert_eq!(osd.press(true, 2600), Some(ClickAction::Fullscreen));
        assert_eq!(osd.tick(3000), None);
    }

    #[test]
    fn single_video_click_toggles_regardless_of_overlay_visibility() {
        let mut osd = Osd::default();
        osd.motion_cursor((30.0, 20.0));
        assert_eq!(osd.press(true, 20), None);
        assert_eq!(osd.tick(320), Some(ClickAction::Toggle));
        // second click while the overlay is still visible still toggles
        assert_eq!(osd.press(true, 2520), None);
        assert_eq!(osd.tick(2819), None);
        assert_eq!(osd.tick(2820), Some(ClickAction::Toggle));
    }

    #[test]
    fn double_click_still_finishes_when_first_click_revealed_bar() {
        let mut osd = Osd::default();
        osd.motion_cursor((60.0, 80.0));
        assert_eq!(osd.press(true, 2500), None);
        assert_eq!(osd.press(true, 2600), Some(ClickAction::Fullscreen));
        assert_eq!(osd.tick(3000), None);
    }

    #[test]
    fn clicks_without_media_do_not_toggle() {
        let mut osd = Osd::default();
        osd.motion_cursor((10.0, 10.0));
        assert_eq!(osd.press(false, 0), None);
        assert_eq!(osd.tick(400), None);
    }

    #[test]
    fn distant_or_slow_second_click_is_not_a_double_click() {
        let mut osd = Osd::default();
        osd.motion_cursor((10.0, 10.0));
        assert_eq!(osd.press(true, 0), None);
        osd.motion_cursor((200.0, 200.0));
        assert_eq!(osd.press(true, 50), Some(ClickAction::Toggle));
        assert_eq!(osd.tick(349), None);
        assert_eq!(osd.tick(350), Some(ClickAction::Toggle));
    }
}
