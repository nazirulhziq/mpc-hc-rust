//! Playback state machine for the MPC-HC Rust rewrite.
//!
//! `mpc-clock` answers "where are we?"; `mpc-player` decides what the player is
//! doing (empty / playing / paused / stopped / ended) and drives a
//! [`MediaSource`] (in the real app: the FFmpeg decoders from `mpc-media`).
//! Everything here is pure logic over host time (`now_ms`), so it is unit
//! tested without an audio device, a window or a file.
//!
//! Rules:
//! - `open` starts playback immediately (MPC-HC autoplays on open).
//! - `tick(now)` is the only place that detects end-of-media: the clock itself
//!   never stops; when a known duration is reached the player pauses the clock
//!   and moves to [`PlayState::Ended`].
//! - `play` on an ended player seeks to the start and plays again.
//! - `seek` clamps to `[0, duration]`, asks the source to seek first, and only
//!   moves the clock when the source accepted the seek.
//! - Volume is 0..=100 (MPC-HC's slider); mute is independent of the volume.

use mpc_clock::{ClockError, PlaybackClock};
use mpc_core::TimeMs;

pub const MAX_VOLUME: i32 = 100;

/// What the player needs from a decoded media source.
pub trait MediaSource {
    /// Total length, or `None` for live/unknown media.
    fn duration(&self) -> Option<TimeMs>;
    /// Move decoding to `to` (already clamped by the player).
    fn seek(&mut self, to: TimeMs) -> Result<(), PlayerError>;
}

/// Why a player operation failed.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerError {
    /// No media is open.
    NoMedia,
    /// The source refused to seek (decoder / demuxer error).
    Seek(String),
    /// The playback rate was rejected by the clock.
    Rate(ClockError),
}

impl std::fmt::Display for PlayerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlayerError::NoMedia => write!(f, "no media open"),
            PlayerError::Seek(msg) => write!(f, "seek failed: {msg}"),
            PlayerError::Rate(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PlayerError {}

impl From<ClockError> for PlayerError {
    fn from(e: ClockError) -> Self {
        PlayerError::Rate(e)
    }
}

/// What the player is doing right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayState {
    /// Nothing open.
    Empty,
    /// Media open, stopped at the beginning (after [`Player::stop`]).
    Stopped,
    Playing,
    Paused,
    /// Reached a known duration; the clock is paused at the end.
    Ended,
}

/// The player: a [`PlaybackClock`] plus the current state and volume.
#[derive(Debug, Clone, PartialEq)]
pub struct Player<S: MediaSource> {
    clock: PlaybackClock,
    source: Option<S>,
    state: PlayState,
    volume: i32,
    muted: bool,
}

impl<S: MediaSource> Default for Player<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: MediaSource> Player<S> {
    pub fn new() -> Self {
        Player {
            clock: PlaybackClock::new(),
            source: None,
            state: PlayState::Empty,
            volume: 100,
            muted: false,
        }
    }

    pub fn state(&self) -> PlayState {
        self.state
    }

    pub fn has_media(&self) -> bool {
        self.source.is_some()
    }

    /// Length of the open media, if known.
    pub fn duration(&self) -> Option<TimeMs> {
        self.clock.duration()
    }

    /// Open `source` and start playing at `now_ms`.
    pub fn open(&mut self, source: S, now_ms: i64) {
        self.clock = PlaybackClock::new();
        self.clock.set_duration(source.duration(), now_ms);
        self.clock.seek(TimeMs::ZERO, now_ms);
        self.source = Some(source);
        self.clock.play(now_ms);
        self.state = PlayState::Playing;
    }

    /// Start or resume playback. On an ended player this rewinds the source
    /// (via [`MediaSource::seek`]) and restarts from 0.
    ///
    /// A refused rewind leaves the player [`PlayState::Ended`] unchanged.
    pub fn play(&mut self, now_ms: i64) -> Result<(), PlayerError> {
        match self.state {
            PlayState::Empty | PlayState::Playing => Ok(()),
            PlayState::Ended => {
                let src = self.source.as_mut().ok_or(PlayerError::NoMedia)?;
                src.seek(TimeMs::ZERO)?;
                self.clock.seek(TimeMs::ZERO, now_ms);
                self.clock.play(now_ms);
                self.state = PlayState::Playing;
                Ok(())
            }
            PlayState::Stopped | PlayState::Paused => {
                self.clock.play(now_ms);
                self.state = PlayState::Playing;
                Ok(())
            }
        }
    }

    /// Freeze playback at the current position.
    pub fn pause(&mut self, now_ms: i64) {
        if self.state == PlayState::Playing {
            self.clock.pause(now_ms);
            self.state = PlayState::Paused;
        }
    }

    /// `play` when paused/stopped/ended, `pause` when playing. No-op when empty.
    pub fn toggle(&mut self, now_ms: i64) -> Result<(), PlayerError> {
        match self.state {
            PlayState::Playing => {
                self.pause(now_ms);
                Ok(())
            }
            PlayState::Paused | PlayState::Stopped | PlayState::Ended => self.play(now_ms),
            PlayState::Empty => Ok(()),
        }
    }

    /// Stop and rewind to the start (MPC-HC's stop button).
    pub fn stop(&mut self, now_ms: i64) -> Result<(), PlayerError> {
        if self.state == PlayState::Empty {
            return Ok(());
        }
        // Rewind the source first: if it refuses, the clock and state are
        // untouched (the player keeps playing where it was).
        if let Some(src) = self.source.as_mut() {
            src.seek(TimeMs::ZERO)?;
        }
        self.clock.pause(now_ms);
        self.clock.seek(TimeMs::ZERO, now_ms);
        self.state = PlayState::Stopped;
        Ok(())
    }

    /// Seek to `to` (clamped to the media range), keeping the playing state.
    ///
    /// A seek to the exact end from an ended player keeps it ended; a seek
    /// earlier leaves it paused at the target. A nonzero seek while stopped
    /// leaves it paused at the target. The clock only moves if the source
    /// accepted the seek.
    pub fn seek(&mut self, to: TimeMs, now_ms: i64) -> Result<(), PlayerError> {
        let target = match self.clock.duration() {
            Some(d) => TimeMs(to.0.clamp(0, d.0)),
            None => TimeMs(to.0.max(0)),
        };
        let src = self.source.as_mut().ok_or(PlayerError::NoMedia)?;
        src.seek(target)?;
        self.clock.seek(target, now_ms);
        let at_end = matches!(self.clock.duration(), Some(d) if target.0 >= d.0);
        match self.state {
            // Seeking to the exact end stays ended; anything earlier pauses.
            PlayState::Ended if !at_end => self.state = PlayState::Paused,
            // A nonzero seek off the stopped position leaves the player paused
            // at the target; zero keeps the Stopped invariant.
            PlayState::Stopped if target.0 > 0 => self.state = PlayState::Paused,
            _ => {}
        }
        Ok(())
    }

    /// Change the playback speed (0.25x..=5.0x).
    pub fn set_rate(&mut self, rate: f64, now_ms: i64) -> Result<(), PlayerError> {
        self.clock.set_rate(rate, now_ms)?;
        Ok(())
    }

    pub fn rate(&self) -> f64 {
        self.clock.rate()
    }

    /// Call once per UI frame (or audio/video sync tick) with host time.
    ///
    /// Returns the current position and performs the end-of-media transition.
    pub fn tick(&mut self, now_ms: i64) -> TimeMs {
        if self.state == PlayState::Playing && self.clock.is_ended(now_ms) {
            self.clock.pause(now_ms);
            self.state = PlayState::Ended;
        }
        self.clock.position_at(now_ms)
    }

    /// Position at host time `now_ms` without side effects.
    pub fn position_at(&self, now_ms: i64) -> TimeMs {
        self.clock.position_at(now_ms)
    }

    pub fn volume(&self) -> i32 {
        self.volume
    }

    /// Set master volume, clamped to 0..=100.
    pub fn set_volume(&mut self, volume: i32) {
        self.volume = volume.clamp(0, MAX_VOLUME);
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    struct MockSource {
        duration: Option<TimeMs>,
        seeks: Vec<TimeMs>,
        fail_seek: bool,
    }

    impl MockSource {
        fn fixed(ms: i64) -> Self {
            MockSource {
                duration: Some(TimeMs(ms)),
                seeks: Vec::new(),
                fail_seek: false,
            }
        }
    }

    impl MediaSource for MockSource {
        fn duration(&self) -> Option<TimeMs> {
            self.duration
        }
        fn seek(&mut self, to: TimeMs) -> Result<(), PlayerError> {
            if self.fail_seek {
                return Err(PlayerError::Seek("mock".into()));
            }
            self.seeks.push(to);
            Ok(())
        }
    }

    type P = Player<MockSource>;

    #[test]
    fn new_player_is_empty() {
        let mut p = P::new();
        assert_eq!(p.state(), PlayState::Empty);
        assert!(!p.has_media());
        assert_eq!(p.duration(), None);
        assert_eq!(p.tick(1_000), TimeMs(0));
        assert_eq!(p.volume(), 100);
        assert!(!p.is_muted());
    }

    #[test]
    fn open_autoplays_and_tick_advances() {
        let mut p = P::new();
        p.open(MockSource::fixed(10_000), 5_000);
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.duration(), Some(TimeMs(10_000)));
        assert_eq!(p.tick(5_000), TimeMs(0));
        assert_eq!(p.tick(7_000), TimeMs(2_000));
        assert_eq!(p.state(), PlayState::Playing);
    }

    #[test]
    fn reaching_duration_ends_and_stops_clock() {
        let mut p = P::new();
        p.open(MockSource::fixed(5_000), 0);
        assert_eq!(p.tick(4_999), TimeMs(4_999));
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.tick(6_000), TimeMs(5_000));
        assert_eq!(p.state(), PlayState::Ended);
        // further ticks keep it ended and clamped
        assert_eq!(p.tick(60_000), TimeMs(5_000));
        assert_eq!(p.state(), PlayState::Ended);
    }

    #[test]
    fn pause_freezes_and_toggle_resumes() {
        let mut p = P::new();
        p.open(MockSource::fixed(10_000), 0);
        p.pause(1_000);
        assert_eq!(p.state(), PlayState::Paused);
        assert_eq!(p.tick(9_000), TimeMs(1_000));
        p.toggle(9_000).unwrap();
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.tick(10_000), TimeMs(2_000));
        p.toggle(10_000).unwrap();
        assert_eq!(p.state(), PlayState::Paused);
        assert_eq!(p.tick(20_000), TimeMs(2_000));
    }

    #[test]
    fn play_on_ended_restarts_from_zero() {
        let mut p = P::new();
        p.open(MockSource::fixed(3_000), 0);
        assert_eq!(p.tick(5_000), TimeMs(3_000));
        assert_eq!(p.state(), PlayState::Ended);
        p.play(5_000).unwrap();
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.tick(5_000), TimeMs(0));
        assert_eq!(p.tick(6_000), TimeMs(1_000));
    }

    #[test]
    fn seek_clamps_and_keeps_playing() {
        let mut p = P::new();
        p.open(MockSource::fixed(10_000), 0);
        p.seek(TimeMs(4_000), 1_000).unwrap();
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.tick(2_000), TimeMs(5_000));
        // beyond the end clamps to duration and does not end until tick
        p.seek(TimeMs(99_000), 2_000).unwrap();
        assert_eq!(p.tick(2_000), TimeMs(10_000));
        assert_eq!(p.state(), PlayState::Ended);
        // negative clamps to zero
        p.seek(TimeMs(-100), 3_000).unwrap();
        assert_eq!(p.state(), PlayState::Paused);
        assert_eq!(p.tick(3_000), TimeMs(0));
    }

    #[test]
    fn seek_reports_to_the_source_and_failure_keeps_position() {
        let mut p = P::new();
        p.open(MockSource::fixed(10_000), 0);
        p.seek(TimeMs(4_000), 0).unwrap();
        p.pause(1_000);
        assert_eq!(p.tick(2_000), TimeMs(5_000));

        // make the mock refuse and confirm nothing moved
        if let Some(src) = p.source.as_mut() {
            src.fail_seek = true;
        }
        let err = p.seek(TimeMs(1_000), 2_000).unwrap_err();
        assert!(matches!(err, PlayerError::Seek(_)));
        assert_eq!(p.tick(2_000), TimeMs(5_000));
        assert_eq!(p.state(), PlayState::Paused);
    }

    #[test]
    fn seek_without_media_is_an_error() {
        let mut p = P::new();
        assert_eq!(p.seek(TimeMs(1_000), 0), Err(PlayerError::NoMedia));
    }

    #[test]
    fn stop_rewinds_to_zero_and_pauses() {
        let mut p = P::new();
        p.open(MockSource::fixed(10_000), 0);
        assert_eq!(p.tick(3_000), TimeMs(3_000));
        p.stop(3_000).unwrap();
        assert_eq!(p.state(), PlayState::Stopped);
        assert_eq!(p.tick(4_000), TimeMs(0));
        p.play(5_000).unwrap();
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.tick(6_000), TimeMs(1_000));
    }

    #[test]
    fn rate_errors_surface_and_valid_rate_scales() {
        let mut p = P::new();
        p.open(MockSource::fixed(10_000), 0);
        let err = p.set_rate(0.1, 1_000).unwrap_err();
        assert!(matches!(
            err,
            PlayerError::Rate(ClockError::RateOutOfRange { .. })
        ));
        assert_eq!(p.rate(), 1.0);
        p.set_rate(2.0, 1_000).unwrap();
        assert_eq!(p.tick(2_000), TimeMs(3_000));
    }

    #[test]
    fn unknown_duration_never_ends() {
        let mut p = P::new();
        p.open(
            MockSource {
                duration: None,
                seeks: Vec::new(),
                fail_seek: false,
            },
            0,
        );
        assert_eq!(p.tick(10_000_000), TimeMs(10_000_000));
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.duration(), None);
    }

    #[test]
    fn volume_clamps_and_mute_is_independent() {
        let mut p = P::new();
        p.set_volume(150);
        assert_eq!(p.volume(), 100);
        p.set_volume(-5);
        assert_eq!(p.volume(), 0);
        p.set_volume(42);
        assert_eq!(p.volume(), 42);
        assert!(!p.is_muted());
        p.toggle_mute();
        assert!(p.is_muted());
        assert_eq!(p.volume(), 42);
        p.set_muted(false);
        assert!(!p.is_muted());
    }

    #[test]
    fn open_a_second_media_resets_position() {
        let mut p = P::new();
        p.open(MockSource::fixed(10_000), 0);
        assert_eq!(p.tick(4_000), TimeMs(4_000));
        p.open(MockSource::fixed(20_000), 4_000);
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.tick(4_000), TimeMs(0));
        assert_eq!(p.tick(5_000), TimeMs(1_000));
        assert_eq!(p.duration(), Some(TimeMs(20_000)));
    }

    #[test]
    fn play_from_ended_rewinds_the_source() {
        let mut p = P::new();
        p.open(MockSource::fixed(3_000), 0);
        assert_eq!(p.tick(5_000), TimeMs(3_000));
        assert_eq!(p.state(), PlayState::Ended);
        p.play(5_000).unwrap();
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.source.as_ref().unwrap().seeks, vec![TimeMs(0)]);
        assert_eq!(p.tick(6_000), TimeMs(1_000));
    }

    #[test]
    fn play_from_ended_keeps_ended_when_source_refuses_rewind() {
        let mut p = P::new();
        p.open(MockSource::fixed(3_000), 0);
        assert_eq!(p.tick(5_000), TimeMs(3_000));
        p.source.as_mut().unwrap().fail_seek = true;
        let err = p.play(5_000).unwrap_err();
        assert!(matches!(err, PlayerError::Seek(_)));
        assert_eq!(p.state(), PlayState::Ended);
        assert_eq!(p.tick(9_000), TimeMs(3_000));
    }

    #[test]
    fn failed_stop_keeps_playing() {
        let mut p = P::new();
        p.open(MockSource::fixed(10_000), 0);
        assert_eq!(p.tick(2_000), TimeMs(2_000));
        p.source.as_mut().unwrap().fail_seek = true;
        let err = p.stop(2_000).unwrap_err();
        assert!(matches!(err, PlayerError::Seek(_)));
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.tick(3_000), TimeMs(3_000));
        assert_eq!(p.tick(4_000), TimeMs(4_000));
    }

    #[test]
    fn seek_to_exact_end_from_ended_stays_ended() {
        let mut p = P::new();
        p.open(MockSource::fixed(5_000), 0);
        assert_eq!(p.tick(9_000), TimeMs(5_000));
        assert_eq!(p.state(), PlayState::Ended);
        p.seek(TimeMs(5_000), 9_000).unwrap();
        assert_eq!(p.state(), PlayState::Ended);
        assert_eq!(p.tick(9_000), TimeMs(5_000));
    }

    #[test]
    fn nonzero_seek_from_stopped_is_paused() {
        let mut p = P::new();
        p.open(MockSource::fixed(10_000), 0);
        p.stop(1_000).unwrap();
        assert_eq!(p.state(), PlayState::Stopped);
        p.seek(TimeMs(2_000), 1_000).unwrap();
        assert_eq!(p.state(), PlayState::Paused);
        assert_eq!(p.tick(5_000), TimeMs(2_000));
        p.play(5_000).unwrap();
        assert_eq!(p.tick(6_000), TimeMs(3_000));
    }

    #[test]
    fn short_clip_at_half_speed_ends_exactly() {
        let mut p = P::new();
        p.open(MockSource::fixed(3), 0);
        p.set_rate(0.5, 0).unwrap();
        assert_eq!(p.tick(5), TimeMs(3)); // 2.5 ms rounds up for display
        assert_eq!(p.state(), PlayState::Playing);
        assert_eq!(p.tick(6), TimeMs(3));
        assert_eq!(p.state(), PlayState::Ended);
    }
}
