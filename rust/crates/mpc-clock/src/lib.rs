//! Playback clock for the MPC-HC Rust rewrite.
//!
//! MPC-HC drives video, audio and subtitles from one media clock. This crate is
//! the deterministic core of that clock: it converts host time (milliseconds,
//! from any monotonic clock) into media position, honouring pause, seek and
//! playback rate.
//!
//! The clock is anchored rather than accumulated: every state change
//! (`play`, `pause`, `seek`, `set_rate`) stores the media position at that
//! instant, and `position_at(now)` adds `(now - anchor_time) * rate`. That keeps
//! rounding error from growing over a long playback and avoids the drift a
//! per-tick accumulator has at speeds like 1.25x.
//!
//! The anchor is kept as an **exact integer millisecond plus an `f64`
//! fraction**, and only the elapsed-time product is computed in `f64`. This
//! matters at large media times: a duration like `2^53 + 3` ms cannot be held
//! exactly in an `f64`, so a pure-`f64` anchor would move a position sitting on
//! the duration when the duration is cleared or the clock is re-anchored.
//!
//! # Semantics the caller must know
//!
//! - **Poll `position_at(now)` with real monotonic time** (e.g. `Instant`, at
//!   60 Hz for the UI). Do not feed synthetic 16 ms steps, and do not read
//!   [`PlaybackClock::anchor_position`] to advance a frame — that is the
//!   position at the last state change, not "now".
//! - **Rounded milliseconds are for the player/UI**, not for an audio sample
//!   clock. Audio must schedule samples from the decoded stream.
//! - [`PlaybackClock::is_ended`] is exact: true once the media time reaches the
//!   known duration, never earlier. It does **not** stop playback; the clock
//!   keeps reporting the duration once clamped. If playback should stop, do it
//!   from the decoder's end-of-stream signal, not from this flag alone.
//!   `position_at` rounds to the nearest millisecond, so the displayed position
//!   can read as the duration up to half a millisecond before `is_ended` flips.
//! - [`PlaybackClock::seek`] never goes below zero and never past a known
//!   duration; with an unknown duration it does not cap.
//! - A negative ([`TimeMs::UNKNOWN`]) or `None` duration means "unknown", never
//!   "zero length".

use mpc_core::TimeMs;

/// Allowed playback speeds, matching MPC-HC's slider range.
pub const MIN_RATE: f64 = 0.25;
pub const MAX_RATE: f64 = 5.0;

/// Why a clock operation was rejected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClockError {
    /// The requested rate is outside [`MIN_RATE`, `MAX_RATE`] or not finite.
    RateOutOfRange { requested: f64 },
}

impl std::fmt::Display for ClockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClockError::RateOutOfRange { requested } => {
                write!(f, "playback rate out of range ({requested})")
            }
        }
    }
}

impl std::error::Error for ClockError {}

/// A media clock with play/pause, seek and a playback rate.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackClock {
    /// Whole milliseconds of the media position at `anchor_host_ms` (exact).
    anchor_media_ms: i64,
    /// Fractional milliseconds of the anchored position, always in `[0, 1)`.
    anchor_frac_ms: f64,
    /// Host time (ms) when the anchor was taken.
    anchor_host_ms: i64,
    rate: f64,
    playing: bool,
    duration_ms: Option<i64>,
}

impl Default for PlaybackClock {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackClock {
    /// A paused clock at position 0 with an unknown duration.
    pub fn new() -> Self {
        PlaybackClock {
            anchor_media_ms: 0,
            anchor_frac_ms: 0.0,
            anchor_host_ms: 0,
            rate: 1.0,
            playing: false,
            duration_ms: None,
        }
    }

    /// A clock that knows its media length from the start.
    ///
    /// A negative ([`TimeMs::UNKNOWN`]) duration is treated as unknown, the same
    /// as [`PlaybackClock::new`].
    pub fn with_duration(duration: TimeMs) -> Self {
        let mut c = Self::new();
        c.set_duration(Some(duration), 0);
        c
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn duration(&self) -> Option<TimeMs> {
        self.duration_ms.map(TimeMs)
    }

    /// Set or clear the media length at host time `now_ms`.
    ///
    /// `None` or a negative [`TimeMs`] means unknown. A known duration clamps
    /// the current position; switching to unknown keeps the position exactly as
    /// it is (including a position sitting on the old duration).
    pub fn set_duration(&mut self, duration: Option<TimeMs>, now_ms: i64) {
        let (whole, frac) = self.compute_parts(now_ms);
        let dur = duration.filter(|d| !d.is_unknown()).map(|d| d.0.max(0));
        self.duration_ms = dur;
        self.set_anchor_parts(whole, frac, now_ms);
    }

    /// Media position at the last anchor (i.e. as of the last state change).
    ///
    /// For a live position call [`PlaybackClock::position_at`] with the current
    /// host time.
    pub fn anchor_position(&self) -> TimeMs {
        let (whole, frac) = self.clamp_parts(self.anchor_media_ms as i128, self.anchor_frac_ms);
        TimeMs(round_parts(whole, frac, self.duration_ms))
    }

    /// Media position at host time `now_ms`, clamped to `[0, duration]`.
    pub fn position_at(&self, now_ms: i64) -> TimeMs {
        let (whole, frac) = self.compute_parts(now_ms);
        TimeMs(round_parts(whole, frac, self.duration_ms))
    }

    /// True once the media time has reached the known duration (exact, never
    /// early). It does not stop the clock — see the type docs.
    pub fn is_ended(&self, now_ms: i64) -> bool {
        match self.duration_ms {
            Some(d) => self.compute_parts(now_ms).0 >= d as i128,
            None => false,
        }
    }

    /// Start (or resume) playback at host time `now_ms`.
    ///
    /// Calling this at or after the end keeps the clock clamped at the duration
    /// while `is_playing()` stays true until `pause`/`seek`.
    pub fn play(&mut self, now_ms: i64) {
        if self.playing {
            return;
        }
        let (whole, frac) = self.compute_parts(now_ms);
        self.set_anchor_parts(whole, frac, now_ms);
        self.playing = true;
    }

    /// Freeze the clock at `now_ms`. Position is kept.
    pub fn pause(&mut self, now_ms: i64) {
        if !self.playing {
            return;
        }
        let (whole, frac) = self.compute_parts(now_ms);
        self.set_anchor_parts(whole, frac, now_ms);
        self.playing = false;
    }

    /// Jump to `target`, clamping to `[0, known duration]`, and keep the current
    /// playing state.
    pub fn seek(&mut self, target: TimeMs, now_ms: i64) {
        let (whole, frac) = self.clamp_parts(target.0.max(0) as i128, 0.0);
        self.set_anchor_parts(whole, frac, now_ms);
    }

    /// Change the playback rate, keeping the current position continuous.
    ///
    /// A rejected rate leaves the clock completely unchanged.
    pub fn set_rate(&mut self, rate: f64, now_ms: i64) -> Result<(), ClockError> {
        if !(MIN_RATE..=MAX_RATE).contains(&rate) || !rate.is_finite() {
            return Err(ClockError::RateOutOfRange { requested: rate });
        }
        let (whole, frac) = self.compute_parts(now_ms);
        self.set_anchor_parts(whole, frac, now_ms);
        self.rate = rate;
        Ok(())
    }

    fn set_anchor_parts(&mut self, whole: i128, frac: f64, now_ms: i64) {
        let (w, f) = self.clamp_parts(whole, frac);
        self.anchor_media_ms = w.clamp(i64::MIN as i128, i64::MAX as i128) as i64;
        self.anchor_frac_ms = f;
        self.anchor_host_ms = now_ms;
    }

    /// Media time at `now_ms` as (whole ms, fraction in `[0,1)`), clamped.
    fn compute_parts(&self, now_ms: i64) -> (i128, f64) {
        let mut whole = self.anchor_media_ms as i128;
        let mut frac = self.anchor_frac_ms;

        if self.playing {
            // i128 subtraction cannot overflow for any pair of i64 host times.
            let elapsed = (now_ms as i128 - self.anchor_host_ms as i128) as f64;
            let delta = elapsed * self.rate;
            let d_int = delta.trunc();
            if d_int >= i128::MAX as f64 {
                return self.clamp_parts(i128::MAX, 0.0);
            }
            if d_int <= i128::MIN as f64 {
                return self.clamp_parts(i128::MIN, 0.0);
            }
            whole += d_int as i128;
            frac += delta.fract();
        }

        // Normalise the fraction to [0, 1) without losing the integer part.
        let f_floor = frac.floor();
        if f_floor != 0.0 {
            whole = whole.saturating_add(f_floor as i128);
            frac -= f_floor;
        }
        if frac >= 1.0 {
            whole = whole.saturating_add(1);
            frac = 0.0;
        } else if frac < 0.0 {
            frac = 0.0;
        }

        self.clamp_parts(whole, frac)
    }

    fn clamp_parts(&self, whole: i128, frac: f64) -> (i128, f64) {
        if whole < 0 {
            return (0, 0.0);
        }
        if let Some(d) = self.duration_ms {
            let dd = d as i128;
            if whole > dd || (whole == dd && frac > 0.0) {
                return (dd, 0.0);
            }
        }
        (whole, frac)
    }
}

/// Round (whole ms, fraction) to an integer millisecond and clamp it to the
/// known duration, saturating at the `i64` range.
fn round_parts(whole: i128, frac: f64, duration_ms: Option<i64>) -> i64 {
    let mut rounded = whole;
    if frac >= 0.5 {
        rounded = rounded.saturating_add(1);
    }
    if let Some(d) = duration_ms {
        rounded = rounded.min(d as i128);
    }
    rounded.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_paused_at_zero() {
        let c = PlaybackClock::new();
        assert!(!c.is_playing());
        assert_eq!(c.position_at(1_000), TimeMs(0));
        assert_eq!(c.anchor_position(), TimeMs(0));
        assert_eq!(c.rate(), 1.0);
        assert_eq!(c.duration(), None);
    }

    #[test]
    fn plays_and_advances_with_host_time() {
        let mut c = PlaybackClock::new();
        c.play(10_000);
        assert_eq!(c.position_at(10_000), TimeMs(0));
        assert_eq!(c.position_at(12_500), TimeMs(2_500));
        assert!(c.is_playing());
        assert_eq!(c.anchor_position(), TimeMs(0));
    }

    #[test]
    fn pause_freezes_position() {
        let mut c = PlaybackClock::new();
        c.play(0);
        c.pause(1_500);
        assert_eq!(c.position_at(1_500), TimeMs(1_500));
        assert_eq!(c.position_at(99_000), TimeMs(1_500));
        assert!(!c.is_playing());
        c.pause(2_000);
        assert_eq!(c.position_at(5_000), TimeMs(1_500));
        c.play(2_000);
        c.play(3_000);
        assert_eq!(c.position_at(4_000), TimeMs(3_500));
    }

    #[test]
    fn seek_keeps_playing_state_and_clamps_to_duration() {
        let mut c = PlaybackClock::with_duration(TimeMs(60_000));
        c.seek(TimeMs(30_000), 0);
        assert!(!c.is_playing());
        c.play(0);
        c.seek(TimeMs(30_000), 1_000);
        assert!(c.is_playing());
        assert_eq!(c.position_at(2_000), TimeMs(31_000));

        c.seek(TimeMs(999_000), 2_000);
        assert_eq!(c.position_at(2_000), TimeMs(60_000));
        assert!(c.is_ended(2_000));

        c.seek(TimeMs(-5), 3_000);
        assert_eq!(c.position_at(3_000), TimeMs(0));
    }

    #[test]
    fn seek_backwards_from_end_while_playing_resumes() {
        let mut c = PlaybackClock::with_duration(TimeMs(10_000));
        c.play(0);
        assert!(c.is_ended(20_000));
        assert!(c.is_playing());
        c.seek(TimeMs(1_000), 20_000);
        assert_eq!(c.position_at(21_000), TimeMs(2_000));
        assert!(!c.is_ended(21_000));
    }

    #[test]
    fn rate_scales_position_and_keeps_continuity() {
        let mut c = PlaybackClock::new();
        c.play(1_000);
        c.set_rate(2.0, 2_000).unwrap();
        assert_eq!(c.position_at(3_000), TimeMs(3_000));
        c.set_rate(0.5, 3_000).unwrap();
        assert_eq!(c.position_at(5_000), TimeMs(4_000));
    }

    #[test]
    fn rejects_rate_out_of_range_and_keeps_state() {
        let mut c = PlaybackClock::new();
        c.play(0);
        let before_pos = c.position_at(1_000);
        let before_rate = c.rate();

        for bad in [
            0.0,
            0.2499,
            5.0001,
            9.9,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            let err = c.set_rate(bad, 1_000).unwrap_err();
            match err {
                ClockError::RateOutOfRange { requested } => {
                    assert_eq!(requested.to_bits(), bad.to_bits());
                }
            }
            assert_eq!(c.rate(), before_rate);
            assert_eq!(c.position_at(1_000), before_pos);
            assert_eq!(c.position_at(2_000), TimeMs(2_000));
        }
        assert!(c.set_rate(MIN_RATE, 1_000).is_ok());
        assert!(c.set_rate(MAX_RATE, 1_000).is_ok());
    }

    #[test]
    fn unknown_duration_is_not_zero_length() {
        let mut c = PlaybackClock::with_duration(TimeMs::UNKNOWN);
        assert_eq!(c.duration(), None);
        c.play(0);
        assert_eq!(c.position_at(10_000), TimeMs(10_000));
        assert!(!c.is_ended(10_000_000));

        let mut d = PlaybackClock::with_duration(TimeMs(60_000));
        d.play(0);
        d.set_duration(Some(TimeMs::UNKNOWN), 5_000);
        assert_eq!(d.duration(), None);
        assert_eq!(d.position_at(5_000), TimeMs(5_000));
        assert_eq!(d.position_at(6_000), TimeMs(6_000));

        let mut z = PlaybackClock::with_duration(TimeMs(0));
        assert_eq!(z.duration(), Some(TimeMs(0)));
        z.play(0);
        assert!(z.is_ended(0));
        assert_eq!(z.position_at(1_000), TimeMs(0));
    }

    #[test]
    fn clearing_the_cap_preserves_an_exact_large_position() {
        // 2^53 + 3: not representable in f64 as a whole number.
        let d = 9_007_199_254_740_995_i64;
        let mut c = PlaybackClock::with_duration(TimeMs(d));
        c.seek(TimeMs(d + 500), 0);
        assert_eq!(c.position_at(0), TimeMs(d));
        c.set_duration(None, 0);
        assert_eq!(c.position_at(0), TimeMs(d));

        let mut p = PlaybackClock::with_duration(TimeMs(d));
        p.seek(TimeMs(d), 0);
        p.play(0);
        assert!(p.is_ended(0));
        p.set_duration(Some(TimeMs::UNKNOWN), 1_000);
        assert_eq!(p.position_at(1_000), TimeMs(d));
    }

    #[test]
    fn ends_exactly_without_early_flip_at_large_durations() {
        // 2^52 + 1: subtracting 0.5 in f64 would round down a whole millisecond.
        let d = 4_503_599_627_370_497_i64;
        let mut c = PlaybackClock::with_duration(TimeMs(d));
        c.play(0);
        assert!(!c.is_ended(d - 1));
        assert!(c.is_ended(d));
    }

    #[test]
    fn short_clip_at_half_speed_ends_on_exact_ms() {
        let mut c = PlaybackClock::with_duration(TimeMs(3));
        c.set_rate(0.5, 0).unwrap();
        c.play(0);
        assert!(!c.is_ended(5)); // 2.5 ms
        assert!(c.is_ended(6)); // 3.0 ms
    }

    #[test]
    fn ends_only_with_known_duration() {
        let mut c = PlaybackClock::new();
        c.play(0);
        assert!(!c.is_ended(10_000_000));

        let mut e = PlaybackClock::with_duration(TimeMs(5_000));
        e.play(0);
        assert!(!e.is_ended(4_999));
        assert!(e.is_ended(5_000));
        assert!(e.is_playing());
    }

    #[test]
    fn shrinking_duration_below_current_position_clamps() {
        let mut c = PlaybackClock::with_duration(TimeMs(60_000));
        c.play(0);
        assert_eq!(c.position_at(30_000), TimeMs(30_000));
        c.set_duration(Some(TimeMs(10_000)), 30_000);
        assert_eq!(c.position_at(30_000), TimeMs(10_000));
        assert!(c.is_ended(30_000));
    }

    #[test]
    fn switching_rate_while_paused_does_not_move_position() {
        let mut c = PlaybackClock::new();
        c.seek(TimeMs(4_000), 0);
        c.set_rate(3.0, 5_000).unwrap();
        assert_eq!(c.position_at(9_000), TimeMs(4_000));
        c.play(9_000);
        assert_eq!(c.position_at(10_000), TimeMs(7_000));
    }

    #[test]
    fn extreme_host_times_do_not_saturate_early() {
        let mut c = PlaybackClock::new();
        c.set_rate(0.25, 0).unwrap();
        c.play(i64::MIN);
        let expected = ((i64::MAX as i128 - i64::MIN as i128) as f64 * 0.25).round() as i64;
        assert_eq!(c.position_at(i64::MAX), TimeMs(expected));
        assert!(expected > 4_600_000_000_000_000_000);
    }

    #[test]
    fn position_never_exceeds_known_duration_after_rounding() {
        let duration = 9_007_199_254_740_995_i64;
        let mut c = PlaybackClock::with_duration(TimeMs(duration));
        c.seek(TimeMs(duration + 1_000), 0);
        assert_eq!(c.position_at(0), TimeMs(duration));
        assert!(c.position_at(i64::MAX).0 <= duration);
    }

    #[test]
    fn host_time_going_backwards_clamps_at_zero() {
        let mut c = PlaybackClock::new();
        c.play(10_000);
        assert_eq!(c.position_at(5_000), TimeMs(0));
        assert_eq!(c.position_at(15_000), TimeMs(5_000));
    }

    #[test]
    fn fractional_positions_round_for_display() {
        let mut c = PlaybackClock::new();
        c.set_rate(0.5, 0).unwrap();
        c.play(0);
        assert_eq!(c.position_at(1), TimeMs(1)); // 0.5 -> 1 (half up)
        assert_eq!(c.position_at(2), TimeMs(1));
        assert_eq!(c.position_at(3), TimeMs(2));
        // A pause keeps the fraction, so the next play continues seamlessly.
        c.pause(1);
        assert_eq!(c.position_at(10_000), TimeMs(1));
        c.play(10_000);
        assert_eq!(c.position_at(10_001), TimeMs(1)); // 0.5 + 0.5 = 1.0
    }

    #[test]
    fn covers_exact_start_boundary() {
        let mut c = PlaybackClock::new();
        c.seek(TimeMs(1_000), 0);
        c.play(1_000);
        assert_eq!(c.position_at(1_999), TimeMs(1_999));
        assert_eq!(c.position_at(2_000), TimeMs(2_000));
    }
}
