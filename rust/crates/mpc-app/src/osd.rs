use crate::font::Canvas;

const HIDE_MS: i64 = 2_500;
const SCRUB_MS: i64 = 150;
const DOUBLE_CLICK_MS: i64 = 300;
const DOUBLE_CLICK_RADIUS: f64 = 6.0;
const STRIP: usize = 42;
const PAD: usize = 10;
const KNOB_RADIUS: usize = 4;

pub(crate) fn fraction_to_ms(fraction: f64, duration: i64) -> i64 {
    (fraction.clamp(0.0, 1.0) * duration.max(0) as f64).round() as i64
}

fn ms_to_fraction(position: i64, duration: i64) -> f64 {
    if duration <= 0 {
        0.0
    } else {
        position.clamp(0, duration) as f64 / duration as f64
    }
}

fn time_label(position: i64, duration: Option<i64>) -> String {
    fn stamp(ms: i64) -> String {
        let secs = ms.max(0) / 1_000;
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
    format!(
        "{} / {}",
        stamp(position),
        duration.map_or_else(|| "--:--".into(), stamp)
    )
}

#[derive(Clone, Copy)]
pub(crate) struct SeekBar {
    top: usize,
    bottom: usize,
    right: usize,
}

impl SeekBar {
    pub(crate) fn new(width: usize, height: usize) -> Option<Self> {
        (width > PAD * 2 && height >= STRIP).then(|| Self {
            top: height - STRIP,
            bottom: height,
            right: width - PAD,
        })
    }

    fn fraction(self, x: f64) -> f64 {
        ((x - PAD as f64) / (self.right - PAD) as f64).clamp(0.0, 1.0)
    }

    fn hit(self, x: f64, y: f64) -> Option<f64> {
        (((PAD - KNOB_RADIUS) as f64..=(self.right + KNOB_RADIUS) as f64).contains(&x)
            && (self.top as f64..self.bottom as f64).contains(&y))
        .then(|| self.fraction(x))
    }

    fn draw(self, canvas: &mut Canvas<'_>, fraction: f64, label: &str) {
        let width = self.right - PAD;
        let progress = (width as f64 * fraction).round() as usize;
        canvas.shade(0, self.top, canvas.width, STRIP);
        canvas.text(PAD, self.top + 5, label, 2, 0xffffff);
        canvas.fill(PAD, self.top + 29, width + 1, 4, 0x737373);
        canvas.fill(PAD, self.top + 29, progress, 4, 0x4cb7ff);
        canvas.fill(
            PAD + progress - KNOB_RADIUS,
            self.top + 26,
            KNOB_RADIUS * 2 + 1,
            10,
            0xffffff,
        );
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum MouseAction {
    Seek(f64),
    Toggle,
    Fullscreen,
}

struct Click {
    xy: (f64, f64),
    at: i64,
    toggle: bool,
}

struct Scrub {
    target: f64,
    sent: f64,
    at: i64,
}

#[derive(Default)]
pub(crate) struct Osd {
    until: i64,
    cursor: Option<(f64, f64)>,
    click: Option<Click>,
    scrub: Option<Scrub>,
    last_wheel: Option<(i32, i64)>,
    last_draw: Option<i64>,
}

impl Osd {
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

    fn visible(&self, now: i64) -> bool {
        self.dragging() || now < self.until
    }

    pub(crate) fn dragging(&self) -> bool {
        self.scrub.is_some()
    }

    pub(crate) fn motion(
        &mut self,
        xy: (f64, f64),
        bar: Option<SeekBar>,
        now: i64,
    ) -> Option<MouseAction> {
        self.cursor = Some(xy);
        self.reveal(now);
        let scrub = self.scrub.as_mut()?;
        scrub.target = bar?.fraction(xy.0);
        self.scrub_step(now)
    }

    fn scrub_step(&mut self, now: i64) -> Option<MouseAction> {
        let scrub = self.scrub.as_mut()?;
        if now - scrub.at >= SCRUB_MS && scrub.sent != scrub.target {
            scrub.at = now;
            scrub.sent = scrub.target;
            Some(MouseAction::Seek(scrub.sent))
        } else {
            None
        }
    }

    pub(crate) fn press(
        &mut self,
        bar: Option<SeekBar>,
        video: bool,
        now: i64,
    ) -> Option<MouseAction> {
        let was_visible = self.visible(now);
        self.reveal(now);
        let xy = self.cursor?;
        let previous = self.click.take();
        if previous.as_ref().is_some_and(|click| {
            now - click.at < DOUBLE_CLICK_MS
                && (xy.0 - click.xy.0).hypot(xy.1 - click.xy.1) <= DOUBLE_CLICK_RADIUS
        }) {
            return Some(MouseAction::Fullscreen);
        }
        if let Some(fraction) = bar
            .filter(|_| was_visible)
            .and_then(|bar| bar.hit(xy.0, xy.1))
        {
            self.scrub = Some(Scrub {
                target: fraction,
                sent: fraction,
                at: now,
            });
            return Some(MouseAction::Seek(fraction));
        }
        // Defer single clicks so entering fullscreen does not also pause playback.
        self.click = Some(Click {
            xy,
            at: now,
            toggle: video,
        });
        previous
            .filter(|click| click.toggle)
            .map(|_| MouseAction::Toggle)
    }

    pub(crate) fn release(&mut self) -> Option<MouseAction> {
        let scrub = self.scrub.take()?;
        (scrub.sent != scrub.target).then_some(MouseAction::Seek(scrub.target))
    }

    pub(crate) fn cursor_left(&mut self) {
        self.cursor = None;
    }

    pub(crate) fn cancel_pointer(&mut self) {
        self.click = None;
        self.scrub = None;
    }

    pub(crate) fn tick(&mut self, now: i64) -> Option<MouseAction> {
        if self.dragging() {
            return self.scrub_step(now);
        }
        if self
            .click
            .as_ref()
            .is_some_and(|click| now - click.at >= DOUBLE_CLICK_MS)
        {
            self.click
                .take()
                .filter(|click| click.toggle)
                .map(|_| MouseAction::Toggle)
        } else {
            None
        }
    }

    pub(crate) fn needs_redraw(&self, now: i64) -> bool {
        match self.last_draw {
            Some(last) => !self.visible(now) || now - last >= 100,
            None => self.visible(now),
        }
    }

    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        now: i64,
        position: i64,
        duration: Option<i64>,
    ) {
        self.last_draw = None;
        if !self.visible(now) {
            return;
        }
        self.last_draw = Some(now);
        if let Some(bar) = SeekBar::new(canvas.width, canvas.height) {
            let fraction = self.scrub.as_ref().map_or_else(
                || ms_to_fraction(position, duration.unwrap_or(0)),
                |scrub| scrub.target,
            );
            let label_position = self.scrub.as_ref().map_or(position, |_| {
                fraction_to_ms(fraction, duration.unwrap_or(0))
            });
            bar.draw(canvas, fraction, &time_label(label_position, duration));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_position_round_trips() {
        assert_eq!(fraction_to_ms(0.25, 80_000), 20_000);
        for ms in [0, 1, 123_456, 900_000] {
            assert_eq!(fraction_to_ms(ms_to_fraction(ms, 900_000), 900_000), ms);
        }
        assert_eq!(ms_to_fraction(10, 0), 0.0);
        assert_eq!(fraction_to_ms(-1.0, 80_000), 0);
        assert_eq!(fraction_to_ms(1.5, 80_000), 80_000);
    }

    #[test]
    fn clicks_outside_bar_are_ignored() {
        let bar = SeekBar::new(120, 100).unwrap();
        assert_eq!(bar.hit(10.0, 80.0), Some(0.0));
        assert_eq!(bar.hit(60.0, 80.0), Some(0.5));
        assert_eq!(bar.hit(110.0, 80.0), Some(1.0));
        for (x, y) in [(5.0, 80.0), (115.0, 80.0), (60.0, 40.0), (60.0, 100.0)] {
            assert_eq!(bar.hit(x, y), None);
        }
        assert!(SeekBar::new(20, 100).is_none());
    }

    #[test]
    fn visible_knob_edges_are_seekable() {
        let bar = SeekBar::new(120, 100).unwrap();
        assert_eq!(bar.hit(6.0, 88.0), Some(0.0));
        assert_eq!(bar.hit(114.0, 88.0), Some(1.0));
    }

    #[test]
    fn deferred_scrub_seeks_when_drag_pauses() {
        let mut osd = Osd::default();
        let bar = SeekBar::new(120, 100);
        osd.motion((35.0, 80.0), bar, 0);
        assert_eq!(osd.press(bar, true, 1), Some(MouseAction::Seek(0.25)));
        assert_eq!(osd.motion((60.0, 80.0), bar, 100), None);
        assert_eq!(osd.tick(150), None);
        assert_eq!(osd.tick(151), Some(MouseAction::Seek(0.5)));
        assert_eq!(osd.release(), None);
    }

    #[test]
    fn time_label_handles_missing_duration_and_long_media() {
        assert_eq!(time_label(65_999, Some(3_605_000)), "01:05 / 60:05");
        assert_eq!(time_label(-1, None), "00:00 / --:--");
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
    fn scrub_throttles_moves_and_commits_final_position() {
        let mut osd = Osd::default();
        let bar = SeekBar::new(120, 100);
        osd.motion((35.0, 80.0), bar, 0);
        assert_eq!(osd.press(bar, true, 1), Some(MouseAction::Seek(0.25)));
        assert_eq!(osd.motion((60.0, 21.0), bar, 150), None);
        assert_eq!(
            osd.motion((60.0, 21.0), bar, 151),
            Some(MouseAction::Seek(0.5))
        );
        assert_eq!(osd.motion((130.0, 21.0), bar, 160), None);
        assert_eq!(osd.release(), Some(MouseAction::Seek(1.0)));
        assert!(!osd.dragging());
    }

    #[test]
    fn double_click_cancels_pending_play_pause() {
        let mut osd = Osd::default();
        osd.motion((60.0, 20.0), None, 0);
        assert!(!osd.visible(2500));
        assert_eq!(osd.press(None, true, 2500), None);
        assert!(osd.visible(2500));
        assert_eq!(osd.press(None, true, 2600), Some(MouseAction::Fullscreen));
        assert_eq!(osd.tick(3000), None);
    }

    #[test]
    fn single_video_click_toggles_regardless_of_osd_visibility() {
        let mut osd = Osd::default();
        osd.motion((30.0, 20.0), None, 0);
        assert_eq!(osd.press(None, true, 20), None);
        assert_eq!(osd.tick(320), Some(MouseAction::Toggle));
        // second click while the OSD is still visible still toggles
        assert_eq!(osd.press(None, true, 2520), None);
        assert_eq!(osd.tick(2819), None);
        assert_eq!(osd.tick(2820), Some(MouseAction::Toggle));
    }

    #[test]
    fn double_click_still_finishes_when_first_click_revealed_bar() {
        let mut osd = Osd::default();
        let bar = SeekBar::new(120, 100);
        osd.motion((60.0, 80.0), bar, 0);
        assert_eq!(osd.press(bar, true, 2500), None);
        assert_eq!(osd.press(bar, true, 2600), Some(MouseAction::Fullscreen));
        assert_eq!(osd.tick(3000), None);
    }
}
