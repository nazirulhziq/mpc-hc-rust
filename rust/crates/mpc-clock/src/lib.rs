//! Playback clock for the MPC-HC Rust rewrite.
//!
//! MPC-HC drives video, audio and subtitles from one media clock. This crate is
//! the deterministic core of that clock: it converts host time (milliseconds,
//! from any monotonic clock) into media position, honouring pause, seek and
//! playback rate.
//!
//! The clock is anchored rather than accumulated: every state change
//! (`play`, `pause`, `seek`, `set_rate`) stores the media position at that
//! instant, and `position_at(now)` is `anchor + (now - anchor_time) * rate`.
//! That keeps rounding error from growing over a long playback and avoids the
//! drift a per-tick accumulator has at speeds like 1.25x.

use mpc_core::TimeMs;

/// Allowed playback speeds, matching MPC-HC's slider range.
pub const MIN_RATE: f64 = 0.25;
pub const MAX_RATE: f64 = 5.0;

/// Why a clock operation was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockError {
    /// The requested rate is outside [`MIN_RATE`, `MAX_RATE`] or not finite.
    RateOutOfRange { requested_parts: i64 },
}

impl std::fmt::Display for ClockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClockError::RateOutOfRange { requested_parts } => {
                write!(f, "playback rate out of range ({requested_parts}/1000)")
            }
        }
    }
}

impl std::error::Error for ClockError {}

/// A media clock with play/pause, seek and a playback rate.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackClock {
    /// Media position (ms) at `anchor_host_ms`.
    anchor_media_ms: f64,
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
            anchor_media_ms: 0.0,
            anchor_host_ms: 0,
            rate: 1.0,
            playing: false,
            duration_ms: None,
        }
    }

    /// A clock that knows its media length from the start.
    pub fn with_duration(duration: TimeMs) -> Self {
        let mut c = Self::new();
        c.duration_ms = Some(duration.0.max(0));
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

    /// Set or clear the media length. A known duration clamps the position.
    pub fn set_duration(&mut self, duration: Option<TimeMs>, now_ms: i64) {
        self.anchor_media_ms = self.compute_at(now_ms);
        self.anchor_host_ms = now_ms;
        self.duration_ms = duration.map(|d| d.0.max(0));
        self.anchor_media_ms = self.clamp(self.anchor_media_ms);
    }

    /// Media position at the last anchor (i.e. as of the last state change).
    pub fn position(&self) -> TimeMs {
        TimeMs(self.anchor_media_ms.round() as i64)
    }

    /// Media position at host time `now_ms`, clamped to `[0, duration]`.
    pub fn position_at(&self, now_ms: i64) -> TimeMs {
        TimeMs(self.compute_at(now_ms).round() as i64)
    }

    /// True once the clock has reached a known duration.
    pub fn is_ended(&self, now_ms: i64) -> bool {
        match self.duration_ms {
            Some(d) => self.compute_at(now_ms) >= d as f64 - 0.5,
            None => false,
        }
    }

    /// Start (or resume) playback at host time `now_ms`.
    pub fn play(&mut self, now_ms: i64) {
        if self.playing {
            return;
        }
        self.anchor_media_ms = self.compute_at(now_ms);
        self.anchor_host_ms = now_ms;
        self.playing = true;
    }

    /// Freeze the clock at `now_ms`. Position is kept.
    pub fn pause(&mut self, now_ms: i64) {
        if !self.playing {
            return;
        }
        self.anchor_media_ms = self.compute_at(now_ms);
        self.anchor_host_ms = now_ms;
        self.playing = false;
    }

    /// Jump to `target`, clamping to the finished media range when unknown-safe,
    /// and keep the current playing state.
    pub fn seek(&mut self, target: TimeMs, now_ms: i64) {
        self.anchor_media_ms = self.clamp(target.0.max(0) as f64);
        self.anchor_host_ms = now_ms;
    }

    /// Change the playback rate, keeping the current position continuous.
    pub fn set_rate(&mut self, rate: f64, now_ms: i64) -> Result<(), ClockError> {
        if !(MIN_RATE..=MAX_RATE).contains(&rate) || !rate.is_finite() {
            return Err(ClockError::RateOutOfRange {
                requested_parts: (rate * 1000.0).round() as i64,
            });
        }
        self.anchor_media_ms = self.compute_at(now_ms);
        self.anchor_host_ms = now_ms;
        self.rate = rate;
        Ok(())
    }

    fn compute_at(&self, now_ms: i64) -> f64 {
        let raw = if self.playing {
            let elapsed = now_ms.saturating_sub(self.anchor_host_ms) as f64;
            self.anchor_media_ms + elapsed * self.rate
        } else {
            self.anchor_media_ms
        };
        self.clamp(raw)
    }

    fn clamp(&self, ms: f64) -> f64 {
        let mut v = ms.max(0.0);
        if let Some(d) = self.duration_ms {
            v = v.min(d as f64);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_paused_at_zero() {
        let c = PlaybackClock::new();
        assert!(!c.is_playing());
        assert_eq!(c.position_at(1_000), TimeMs(0));
        assert_eq!(c.rate(), 1.0);
    }

    #[test]
    fn plays_and_advances_with_host_time() {
        let mut c = PlaybackClock::new();
        c.play(10_000);
        assert_eq!(c.position_at(10_000), TimeMs(0));
        assert_eq!(c.position_at(12_500), TimeMs(2_500));
        assert!(c.is_playing());
    }

    #[test]
    fn pause_freezes_position() {
        let mut c = PlaybackClock::new();
        c.play(0);
        c.pause(1_500);
        assert_eq!(c.position_at(1_500), TimeMs(1_500));
        assert_eq!(c.position_at(99_000), TimeMs(1_500));
        assert!(!c.is_playing());
    }

    #[test]
    fn seek_keeps_playing_state_and_clamps_to_duration() {
        let mut c = PlaybackClock::with_duration(TimeMs(60_000));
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
    fn rate_scales_position_and_keeps_continuity() {
        let mut c = PlaybackClock::new();
        c.play(1_000);
        c.set_rate(2.0, 2_000).unwrap();
        // 1s at 1x then 1s at 2x
        assert_eq!(c.position_at(3_000), TimeMs(3_000));
        c.set_rate(0.5, 3_000).unwrap();
        assert_eq!(c.position_at(5_000), TimeMs(4_000));
    }

    #[test]
    fn rejects_rate_out_of_range() {
        let mut c = PlaybackClock::new();
        assert!(matches!(
            c.set_rate(0.0, 0),
            Err(ClockError::RateOutOfRange { .. })
        ));
        assert!(c.set_rate(9.9, 0).is_err());
        assert!(c.set_rate(f64::NAN, 0).is_err());
        assert!(c.set_rate(MIN_RATE, 0).is_ok());
        assert!(c.set_rate(MAX_RATE, 0).is_ok());
    }

    #[test]
    fn ends_only_with_known_duration() {
        let mut c = PlaybackClock::new();
        c.play(0);
        assert!(!c.is_ended(10_000_000));

        c.set_duration(Some(TimeMs(5_000)), 1_000);
        assert!(!c.is_ended(1_000));
        assert!(c.is_ended(10_000));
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
}
