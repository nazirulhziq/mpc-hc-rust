//! Clock-paced audio decoding, lossless ring→sink transfer and the small
//! value types shared by the app's audio path.
//!
//! The decoder runs on the UI thread but must follow the playback clock:
//! [`AudioPacer`] only lets a frame out when its end is within
//! [`AUDIO_LOOKAHEAD_MS`] of the current clock position, so the decoder never
//! races through the whole stream and overflows the device ring. After a seek
//! it drops stale frames ending before `position - AUDIO_SEEK_SLACK_MS`.
//!
//! [`pump_ring_into_sink`] moves samples from the app ring into the device
//! sink without ever losing a sample: if the sink accepts only part of a
//! chunk, the unsent tail goes back to the front of the ring in order.

use mpc_audio::{apply_volume, AudioSink, SampleRing};
use mpc_media::{AudioFrame, UNKNOWN_PTS_MS};

/// How far ahead of the clock a decoded audio frame may be queued.
pub const AUDIO_LOOKAHEAD_MS: i64 = 300;
/// Frames ending before `position - slack` are stale after a seek.
pub const AUDIO_SEEK_SLACK_MS: i64 = 50;

/// The stream's sample layout as reported by the probe / first decoded frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormat {
    pub sample_rate: u32,
    pub channels: u16,
}

impl StreamFormat {
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        StreamFormat {
            sample_rate: sample_rate.max(1),
            channels: channels.max(1),
        }
    }
}

/// Duration of a decoded frame in milliseconds (`samples / (channels * rate)`).
pub fn frame_duration_ms(channels: u16, sample_rate: u32, samples: usize) -> i64 {
    let samples_per_ms = i64::from(channels.max(1)) * i64::from(sample_rate.max(1));
    let sample_count = samples as i64;
    sample_count.saturating_mul(1000) / samples_per_ms.max(1)
}

/// What the audio pump should do next given the current clock position.
#[derive(Debug)]
pub enum PaceAction {
    /// Queue this frame (within the look-ahead), then ask again.
    Emit(AudioFrame),
    /// Ask the decoder for the next frame and pass it to
    /// [`AudioPacer::push_frame`] (or [`AudioPacer::mark_eof`] if drained).
    Decode,
    /// Nothing can be emitted or decoded yet: pending frame is too far ahead
    /// of the clock, or the ring is full.
    Wait,
    /// Decoder is drained and no frame is pending.
    Eof,
}

#[derive(Debug)]
struct Pending {
    frame: AudioFrame,
    end_ms: i64,
}

/// Pure pacing state machine: decoder frames in, clock-paced decisions out.
#[derive(Debug)]
pub struct AudioPacer {
    lookahead_ms: i64,
    slack_ms: i64,
    pending: Option<Pending>,
    next_pts_ms: i64,
    drop_before_ms: Option<i64>,
    eof: bool,
    dropped_stale: usize,
}

impl AudioPacer {
    pub fn new() -> Self {
        Self::with_window(AUDIO_LOOKAHEAD_MS, AUDIO_SEEK_SLACK_MS)
    }

    pub fn with_window(lookahead_ms: i64, slack_ms: i64) -> Self {
        AudioPacer {
            lookahead_ms: lookahead_ms.max(0),
            slack_ms: slack_ms.max(0),
            pending: None,
            next_pts_ms: 0,
            drop_before_ms: None,
            eof: false,
            dropped_stale: 0,
        }
    }

    /// Reset for a new playback position (seek, track switch, replay).
    ///
    /// Clears the pending frame, forgets EOF and arms the stale-frame filter
    /// at `position - slack` so frames from before the seek are dropped until
    /// the first frame ending at/after that bound.
    pub fn seek(&mut self, position_ms: i64) {
        self.pending = None;
        self.eof = false;
        self.next_pts_ms = position_ms.max(0);
        self.drop_before_ms = Some(position_ms.saturating_sub(self.slack_ms));
    }

    /// Hand a freshly decoded frame to the pacer.
    ///
    /// Frames ending before the post-seek bound are dropped (counted in
    /// [`Self::dropped_stale`]); in the steady state nothing is ever dropped.
    pub fn push_frame(&mut self, mut frame: AudioFrame) {
        if frame.pts_ms == UNKNOWN_PTS_MS {
            frame.pts_ms = self.next_pts_ms;
        }
        let duration = frame_duration_ms(frame.channels, frame.sample_rate, frame.samples.len());
        let end_ms = frame.pts_ms.saturating_add(duration);
        self.next_pts_ms = end_ms;
        if let Some(before) = self.drop_before_ms {
            if end_ms < before {
                self.dropped_stale += 1;
                return;
            }
            self.drop_before_ms = None;
        }
        self.pending = Some(Pending { frame, end_ms });
    }

    /// The decoder returned `None` (end of stream).
    pub fn mark_eof(&mut self) {
        self.eof = true;
    }

    /// Next step for `position_ms`. `has_space` is false when the app ring
    /// cannot take another frame right now.
    pub fn step(&mut self, position_ms: i64, has_space: bool) -> PaceAction {
        if let Some(pending) = &self.pending {
            if pending.end_ms <= position_ms.saturating_add(self.lookahead_ms) && has_space {
                let pending = self.pending.take().expect("pending is set");
                return PaceAction::Emit(pending.frame);
            }
            return PaceAction::Wait;
        }
        if self.eof {
            PaceAction::Eof
        } else {
            PaceAction::Decode
        }
    }
}

impl Default for AudioPacer {
    fn default() -> Self {
        Self::new()
    }
}

/// Move samples from `ring` into `sink`, applying volume/mute, without losing
/// any sample. If the sink accepts only part of the chunk, the unsent raw tail
/// is pushed back to the front of the ring in order (volume is applied once,
/// to the copy that was handed to the sink). `drain` and `scaled` must be the
/// same length.
pub fn pump_ring_into_sink(
    ring: &mut SampleRing,
    sink: &dyn AudioSink,
    drain: &mut [f32],
    scaled: &mut [f32],
    volume: i32,
    muted: bool,
) {
    assert_eq!(drain.len(), scaled.len(), "drain and scaled must match");
    loop {
        let n = ring.pop_into(drain);
        if n == 0 {
            break;
        }
        scaled[..n].copy_from_slice(&drain[..n]);
        apply_volume(&mut scaled[..n], volume, muted);
        let accepted = sink.queue(&scaled[..n]);
        if accepted < n {
            let restored = ring.push_front(&drain[accepted..n]);
            debug_assert_eq!(restored, n - accepted, "popped space must fit the tail");
            break;
        }
        if n < drain.len() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Synthetic frame: 1 channel at 1 kHz, so 1 sample == 1 ms.
    fn frame(pts_ms: i64, duration_ms: usize) -> AudioFrame {
        AudioFrame {
            pts_ms,
            samples: vec![0.0; duration_ms],
            channels: 1,
            sample_rate: 1000,
        }
    }

    fn frame_len_ms(frame: &AudioFrame) -> i64 {
        frame_duration_ms(frame.channels, frame.sample_rate, frame.samples.len())
    }

    #[test]
    fn pacing_never_runs_more_than_lookahead_ahead() {
        let mut pacer = AudioPacer::with_window(300, 50);
        pacer.seek(0);
        let total_frames = 100usize;
        let mut decoded = 0usize;
        let mut emitted: Vec<i64> = Vec::new();
        for tick in 0..200 {
            let position_ms = tick * 10;
            for _ in 0..64 {
                match pacer.step(position_ms, true) {
                    PaceAction::Emit(frame) => {
                        let end_ms = frame.pts_ms + frame_len_ms(&frame);
                        assert!(
                            end_ms <= position_ms + AUDIO_LOOKAHEAD_MS,
                            "frame end {end_ms} more than look-ahead ahead of clock {position_ms}"
                        );
                        assert_eq!(
                            frame.pts_ms,
                            emitted.len() as i64 * 20,
                            "frames must be emitted in order without gaps"
                        );
                        emitted.push(frame.pts_ms);
                    }
                    PaceAction::Decode => {
                        if decoded < total_frames {
                            pacer.push_frame(frame(decoded as i64 * 20, 20));
                            decoded += 1;
                        } else {
                            pacer.mark_eof();
                        }
                    }
                    PaceAction::Wait | PaceAction::Eof => break,
                }
            }
        }
        assert_eq!(emitted.len(), total_frames);
        assert_eq!(pacer.dropped_stale, 0);
    }

    #[test]
    fn pacing_waits_until_frame_is_within_lookahead() {
        let mut pacer = AudioPacer::with_window(300, 50);
        pacer.seek(0);
        pacer.push_frame(frame(1000, 20)); // ends at 1020 ms
        assert!(matches!(pacer.step(0, true), PaceAction::Wait));
        assert!(matches!(pacer.step(719, true), PaceAction::Wait));
        // Ring full is also a wait even inside the look-ahead.
        assert!(matches!(pacer.step(720, false), PaceAction::Wait));
        match pacer.step(720, true) {
            PaceAction::Emit(f) => assert_eq!(f.pts_ms, 1000),
            other => panic!("expected Emit, got {other:?}"),
        }
        assert!(matches!(pacer.step(720, true), PaceAction::Decode));
    }

    #[test]
    fn pacing_recovers_after_seek_without_stale_or_dropped_frames() {
        let mut pacer = AudioPacer::with_window(300, 50);
        pacer.seek(0);
        // Play up to 1000 ms: emit frames 0..=1280 while decoding ahead.
        let mut decoded = 0i64;
        let mut emitted = Vec::new();
        for tick in 0..101 {
            let position_ms = tick * 10;
            for _ in 0..64 {
                match pacer.step(position_ms, true) {
                    PaceAction::Emit(f) => emitted.push(f.pts_ms),
                    PaceAction::Decode => {
                        pacer.push_frame(frame(decoded * 20, 20));
                        decoded += 1;
                    }
                    PaceAction::Wait | PaceAction::Eof => break,
                }
            }
        }
        let pre_seek = emitted.len();
        assert!(pre_seek > 0);
        // Pretend the decoder had drained, then seek to 2000 ms.
        pacer.mark_eof();
        pacer.seek(2000);
        assert!(matches!(pacer.step(2000, true), PaceAction::Decode));
        emitted.clear();

        // Decoder re-seeked: delivers frames from 1900 ms on (wrapping the
        // target). 1900..1920 and 1920..1940 end before 1950 and are stale.
        let mut next_pts = 1900i64;
        for tick in 0..50 {
            let position_ms = 2000 + tick * 10;
            for _ in 0..64 {
                match pacer.step(position_ms, true) {
                    PaceAction::Emit(f) => emitted.push(f.pts_ms),
                    PaceAction::Decode => {
                        if next_pts <= 2380 {
                            pacer.push_frame(frame(next_pts, 20));
                            next_pts += 20;
                        } else {
                            pacer.mark_eof();
                        }
                    }
                    PaceAction::Wait | PaceAction::Eof => break,
                }
            }
        }
        assert_eq!(pacer.dropped_stale, 2);
        // First kept frame is 1940 (ends 1960 >= 2000 - 50), then contiguous.
        assert_eq!(emitted.first().copied(), Some(1940));
        assert_eq!(emitted.last().copied(), Some(2380));
        assert_eq!(emitted.len(), 23);
        for pair in emitted.windows(2) {
            assert_eq!(pair[1] - pair[0], 20, "gap or duplicate after seek");
        }
        assert!(emitted.iter().all(|&pts| pts >= 1940));
    }

    #[test]
    fn pacing_holds_frame_until_clock_reaches_seek_target() {
        let mut pacer = AudioPacer::with_window(300, 50);
        pacer.seek(5000);
        pacer.push_frame(frame(5000, 20)); // end 5020
        assert!(matches!(pacer.step(0, true), PaceAction::Wait));
        assert!(matches!(pacer.step(4719, true), PaceAction::Wait));
        assert!(matches!(pacer.step(4720, true), PaceAction::Emit(_)));
    }

    struct PartialSink {
        accept: usize,
        got: RefCell<Vec<f32>>,
        paused: Cell<bool>,
    }

    impl PartialSink {
        fn new(accept: usize) -> Self {
            PartialSink {
                accept,
                got: RefCell::new(Vec::new()),
                paused: Cell::new(false),
            }
        }
    }

    impl AudioSink for PartialSink {
        fn queue(&self, samples: &[f32]) -> usize {
            let n = samples.len().min(self.accept);
            self.got.borrow_mut().extend_from_slice(&samples[..n]);
            n
        }

        fn clear(&self) {
            self.got.borrow_mut().clear();
        }

        fn set_paused(&self, paused: bool) {
            self.paused.set(paused);
        }
    }

    #[test]
    fn partial_sink_accept_preserves_order_without_dropping() {
        let mut ring = SampleRing::new(16);
        let samples: Vec<f32> = (1..=10).map(|i| i as f32).collect();
        assert_eq!(ring.push(&samples), 10);
        let sink = PartialSink::new(3);
        let mut drain = [0.0; 8];
        let mut scaled = [0.0; 8];
        for _ in 0..6 {
            pump_ring_into_sink(&mut ring, &sink, &mut drain, &mut scaled, 100, false);
        }
        assert!(ring.is_empty());
        let got = sink.got.borrow().clone();
        assert_eq!(got, samples, "every sample delivered once, in order");
    }

    #[test]
    fn partial_sink_accept_applies_volume_exactly_once() {
        let mut ring = SampleRing::new(16);
        ring.push(&[1.0; 8]);
        let sink = PartialSink::new(3);
        let mut drain = [0.0; 4];
        let mut scaled = [0.0; 4];
        for _ in 0..10 {
            pump_ring_into_sink(&mut ring, &sink, &mut drain, &mut scaled, 50, false);
        }
        assert!(ring.is_empty());
        let got = sink.got.borrow().clone();
        assert_eq!(got.len(), 8);
        for s in got {
            assert!((s - 0.5).abs() < 1e-6, "sample scaled more than once: {s}");
        }
    }

    #[test]
    fn sink_accepting_zero_keeps_everything_in_the_ring() {
        let mut ring = SampleRing::new(8);
        ring.push(&[1.0, 2.0, 3.0, 4.0]);
        let sink = PartialSink::new(0);
        let mut drain = [0.0; 4];
        let mut scaled = [0.0; 4];
        pump_ring_into_sink(&mut ring, &sink, &mut drain, &mut scaled, 100, false);
        assert_eq!(ring.len(), 4);
        assert!(sink.got.borrow().is_empty());
        let mut out = [0.0; 4];
        assert_eq!(ring.pop_into(&mut out), 4);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn frame_duration_uses_channels_and_rate() {
        assert_eq!(frame_duration_ms(2, 48_000, 1024 * 2), 21);
        assert_eq!(frame_duration_ms(1, 1000, 20), 20);
        assert_eq!(frame_duration_ms(2, 44_100, 2205 * 2), 50);
    }
}
