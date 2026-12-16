//! Audio output for the MPC-HC Rust rewrite.
//!
//! Split in two layers so the player logic stays testable on every OS:
//!
//! - Pure data path (all platforms, unit tested): [`SampleRing`], the bounded
//!   interleaved `f32` queue between the decoder and the device callback, and
//!   [`apply_volume`], the 0..=100 volume/mute gain.
//! - Device sink (`#[cfg(any(windows, target_os = "linux"))]`): [`cpal_sink::CpalSink`] opens the
//!   default output (WASAPI on Windows, ALSA on Linux) through `cpal` and drains
//!   the ring in the audio callback; it fills
//!   silence when the decoder has not produced samples yet.
//!
//! The callback never blocks on the decoder: it only takes the ring's mutex for
//! the duration of one `pop_into`, so a slow decoder causes silence, not stalls.

use std::fmt;

/// Loudest volume (MPC-HC's slider is 0..=100).
pub const MAX_VOLUME: i32 = 100;

/// Why an audio device could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    /// No default output device (or the host has none).
    NoDevice(String),
    /// The device rejected the requested stream configuration.
    StreamConfig(String),
    /// Starting the stream failed.
    StreamStart(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::NoDevice(msg) => write!(f, "no audio output device: {msg}"),
            AudioError::StreamConfig(msg) => write!(f, "audio stream config failed: {msg}"),
            AudioError::StreamStart(msg) => write!(f, "audio stream start failed: {msg}"),
        }
    }
}

impl std::error::Error for AudioError {}

/// Apply the player's volume (0..=100) and mute to interleaved samples in place.
///
/// Values outside 0..=100 are clamped; mute always yields silence.
pub fn apply_volume(samples: &mut [f32], volume: i32, muted: bool) {
    let gain = if muted {
        0.0
    } else {
        volume.clamp(0, MAX_VOLUME) as f32 / MAX_VOLUME as f32
    };
    if gain == 1.0 {
        return;
    }
    for s in samples.iter_mut() {
        *s *= gain;
    }
}

/// A bounded FIFO of interleaved `f32` samples.
///
/// `push` copies as much as fits and drops the remainder (the newest samples);
/// `pop_into` copies out as much as is available and returns how many samples
/// were written — the caller zero-fills the rest (silence on underrun).
#[derive(Debug, Clone, PartialEq)]
pub struct SampleRing {
    buf: Vec<f32>,
    read: usize,
    write: usize,
    len: usize,
}

impl SampleRing {
    /// Create a ring holding `capacity` samples (rounded up to at least 1).
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        SampleRing {
            buf: vec![0.0; cap],
            read: 0,
            write: 0,
            len: 0,
        }
    }

    /// Total sample capacity.
    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    /// Samples currently queued.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Samples that would fit right now.
    pub fn space(&self) -> usize {
        self.capacity() - self.len
    }

    /// Queue samples; returns how many were accepted (the rest were dropped).
    pub fn push(&mut self, samples: &[f32]) -> usize {
        let n = samples.len().min(self.space());
        for &s in &samples[..n] {
            self.buf[self.write] = s;
            self.write = (self.write + 1) % self.buf.len();
        }
        self.len += n;
        n
    }

    /// Copy up to `out.len()` queued samples into `out`; returns the count.
    pub fn pop_into(&mut self, out: &mut [f32]) -> usize {
        let n = out.len().min(self.len);
        for slot in out.iter_mut().take(n) {
            *slot = self.buf[self.read];
            self.read = (self.read + 1) % self.buf.len();
        }
        self.len -= n;
        n
    }

    /// Drop everything queued (seek, stop, device reset).
    pub fn clear(&mut self) {
        self.read = 0;
        self.write = 0;
        self.len = 0;
    }
}

/// Something the player can queue decoded audio into.
pub trait AudioSink {
    /// Queue interleaved samples; returns how many were accepted.
    fn queue(&self, samples: &[f32]) -> usize;
    /// Drop everything queued.
    fn clear(&self);
    /// Pause/resume device output (does not clear the queue).
    fn set_paused(&self, paused: bool);
}

/// A sink that only records what was queued — for tests and headless runs.
#[derive(Debug, Default)]
pub struct NullSink {
    queued: std::sync::Mutex<Vec<f32>>,
    paused: std::sync::atomic::AtomicBool,
}

impl NullSink {
    pub fn new() -> Self {
        Self::default()
    }

    /// Everything queued so far (a copy).
    pub fn queued(&self) -> Vec<f32> {
        self.queued
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl AudioSink for NullSink {
    fn queue(&self, samples: &[f32]) -> usize {
        self.queued
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend_from_slice(samples);
        samples.len()
    }

    fn clear(&self) {
        self.queued
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn set_paused(&self, paused: bool) {
        self.paused
            .store(paused, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(any(windows, target_os = "linux"))]
pub mod cpal_sink;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_scales_and_clamps() {
        let mut s = [0.5_f32, -1.0, 0.25];
        apply_volume(&mut s, 50, false);
        assert!((s[0] - 0.25).abs() < 1e-6);
        assert!((s[1] + 0.5).abs() < 1e-6);
        assert!((s[2] - 0.125).abs() < 1e-6);

        let mut t = [0.8_f32];
        apply_volume(&mut t, 500, false); // clamped to 100 -> unity
        assert_eq!(t, [0.8]);

        let mut u = [0.8_f32];
        apply_volume(&mut u, 80, true); // muted wins
        assert_eq!(u, [0.0]);

        let mut z = [0.8_f32];
        apply_volume(&mut z, 0, false);
        assert_eq!(z, [0.0]);
    }

    #[test]
    fn ring_preserves_order_across_wrap() {
        let mut r = SampleRing::new(4);
        assert_eq!(r.push(&[1.0, 2.0, 3.0]), 3);
        let mut out = [0.0; 2];
        assert_eq!(r.pop_into(&mut out), 2);
        assert_eq!(out, [1.0, 2.0]);
        assert_eq!(r.push(&[4.0, 5.0, 6.0]), 3);
        let mut all = [0.0; 4];
        assert_eq!(r.pop_into(&mut all), 4);
        assert_eq!(all, [3.0, 4.0, 5.0, 6.0]);
        assert!(r.is_empty());
    }

    #[test]
    fn ring_drops_newest_when_full_and_reports_underrun() {
        let mut r = SampleRing::new(3);
        assert_eq!(r.push(&[1.0, 2.0, 3.0, 4.0, 5.0]), 3);
        assert_eq!(r.len(), 3);
        assert_eq!(r.space(), 0);
        assert_eq!(r.push(&[9.0]), 0);

        let mut out = [7.0; 5];
        // only 3 available; caller must zero the rest
        assert_eq!(r.pop_into(&mut out), 3);
        assert_eq!(&out[..3], &[1.0, 2.0, 3.0]);
        assert_eq!(r.pop_into(&mut out), 0);
    }

    #[test]
    fn ring_clear_and_capacity_floor() {
        let mut r = SampleRing::new(0);
        assert_eq!(r.capacity(), 1);
        r.push(&[0.1, 0.2]);
        assert_eq!(r.len(), 1);
        r.clear();
        assert!(r.is_empty());
        assert_eq!(r.space(), 1);
    }

    #[test]
    fn null_sink_records_and_clears() {
        let s = NullSink::new();
        assert_eq!(s.queue(&[0.1, 0.2]), 2);
        s.set_paused(true);
        assert_eq!(s.queued(), vec![0.1, 0.2]);
        s.clear();
        assert!(s.queued().is_empty());
    }
}
