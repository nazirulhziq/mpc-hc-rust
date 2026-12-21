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

/// Sample format the output device wants. The app always works in `f32`; the
/// device callback converts for `I16` / `U16`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    F32,
    I16,
    U16,
}

impl OutputFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            OutputFormat::F32 => "f32",
            OutputFormat::I16 => "i16",
            OutputFormat::U16 => "u16",
        }
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Device stream configuration chosen for the sink. The app converts stream
/// samples to this rate/channel layout before queueing them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkConfig {
    pub sample_rate: u32,
    pub channels: u16,
    pub format: OutputFormat,
}

impl fmt::Display for SinkConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} Hz, {} ch, {}",
            self.sample_rate, self.channels, self.format
        )
    }
}

/// One supported configuration range reported by a device (a plain copy of
/// `cpal::SupportedStreamConfigRange`, testable without an audio device).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceRange {
    pub channels: u16,
    pub min_rate: u32,
    pub max_rate: u32,
    pub format: OutputFormat,
}

/// Pick the device configuration closest to the stream format.
///
/// Ranking is lexicographic: smallest distance from the wanted rate (clamped
/// into the range), then smallest channel-count distance, then format
/// preference `f32` > `i16` > `u16`. Unknown/zero inputs fall back to
/// 48 kHz and one channel; invalid ranges are ignored.
pub fn choose_output_config(
    ranges: &[DeviceRange],
    want_rate: u32,
    want_channels: u16,
) -> Option<SinkConfig> {
    let want_channels = want_channels.max(1);
    let want_rate = if want_rate == 0 { 48_000 } else { want_rate };
    let mut best: Option<((u64, u64, u8), SinkConfig)> = None;
    for range in ranges {
        if range.channels == 0 || range.min_rate == 0 || range.max_rate < range.min_rate {
            continue;
        }
        let rate = want_rate.clamp(range.min_rate, range.max_rate);
        let key = (
            u64::from(rate.abs_diff(want_rate)),
            u64::from(range.channels.abs_diff(want_channels)),
            match range.format {
                OutputFormat::F32 => 0,
                OutputFormat::I16 => 1,
                OutputFormat::U16 => 2,
            },
        );
        let candidate = SinkConfig {
            sample_rate: rate,
            channels: range.channels,
            format: range.format,
        };
        if best.as_ref().is_none_or(|(best_key, _)| key < *best_key) {
            best = Some((key, candidate));
        }
    }
    best.map(|(_, config)| config)
}

/// Remap interleaved samples between channel counts.
///
/// Same counts copy; mono replicates to every channel; anything → mono
/// averages the source channels; otherwise output channel `c` reads source
/// channel `c % src_channels`.
pub fn remap_channels(input: &[f32], src_channels: u16, dst_channels: u16) -> Vec<f32> {
    let src = usize::from(src_channels.max(1));
    let dst = usize::from(dst_channels.max(1));
    let frames = input.len() / src;
    if src == dst {
        return input[..frames * src].to_vec();
    }
    let mut out = Vec::with_capacity(frames * dst);
    for frame in input[..frames * src].chunks_exact(src) {
        if src == 1 {
            let s = frame[0];
            out.extend(std::iter::repeat_n(s, dst));
        } else if dst == 1 {
            let sum: f32 = frame.iter().sum();
            out.push(sum / src as f32);
        } else {
            for c in 0..dst {
                out.push(frame[c % src]);
            }
        }
    }
    out
}

/// Streaming linear-interpolation resampler + channel remapper.
///
/// The interpolation keeps the last input frame between calls so chunk
/// boundaries do not click. `reset` drops that state (seek / new stream).
#[derive(Debug, Clone, PartialEq)]
pub struct Converter {
    src_channels: u16,
    dst_channels: u16,
    identity: bool,
    step: f64,
    pos: f64,
    prev: Vec<f32>,
    has_prev: bool,
}

impl Converter {
    pub fn new(src_rate: u32, src_channels: u16, dst_rate: u32, dst_channels: u16) -> Self {
        let src_rate = src_rate.max(1);
        let dst_rate = dst_rate.max(1);
        let src_channels = src_channels.max(1);
        let dst_channels = dst_channels.max(1);
        Converter {
            src_channels,
            dst_channels,
            identity: src_rate == dst_rate && src_channels == dst_channels,
            step: f64::from(src_rate) / f64::from(dst_rate),
            pos: 0.0,
            prev: vec![0.0; usize::from(dst_channels)],
            has_prev: false,
        }
    }

    pub fn is_identity(&self) -> bool {
        self.identity
    }

    /// Forget interpolation state (after a seek or output reset).
    pub fn reset(&mut self) {
        self.pos = 0.0;
        self.has_prev = false;
        self.prev.fill(0.0);
    }

    /// Convert one chunk of interleaved samples into the destination format.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        if self.identity {
            return input.to_vec();
        }
        let dst_ch = usize::from(self.dst_channels);
        let remapped = remap_channels(input, self.src_channels, self.dst_channels);
        let frames = remapped.len() / dst_ch;
        if frames == 0 {
            return Vec::new();
        }
        let offset = usize::from(self.has_prev);
        let total_frames = frames + offset;
        let mut buf = Vec::with_capacity(total_frames * dst_ch);
        if self.has_prev {
            buf.extend_from_slice(&self.prev);
        }
        buf.extend_from_slice(&remapped);

        let last_index = (total_frames - 1) as f64;
        let mut out = Vec::new();
        while self.pos <= last_index + 1e-9 {
            let j = (self.pos.floor() as usize).min(total_frames - 1);
            let frac = (self.pos - j as f64) as f32;
            let a = j * dst_ch;
            let b = if j + 1 < total_frames {
                (j + 1) * dst_ch
            } else {
                a
            };
            for c in 0..dst_ch {
                let s0 = buf[a + c];
                let s1 = buf[b + c];
                out.push(s0 + (s1 - s0) * frac);
            }
            self.pos += self.step;
        }

        let last = (total_frames - 1) * dst_ch;
        self.prev.clear();
        self.prev.extend_from_slice(&buf[last..last + dst_ch]);
        self.has_prev = true;
        self.pos -= last_index;
        out
    }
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

    /// Put samples back at the front of the queue, preserving their order
    /// (`samples[0]` becomes the next popped sample). Returns how many fit.
    pub fn push_front(&mut self, samples: &[f32]) -> usize {
        let n = samples.len().min(self.space());
        for &s in samples[..n].iter().rev() {
            self.read = (self.read + self.buf.len() - 1) % self.buf.len();
            self.buf[self.read] = s;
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
/// Live output gain shared with the device callback. Volume/mute changes are
/// read on every callback, so muting is immediate instead of waiting for the
/// queued samples to drain.
#[derive(Debug)]
pub struct Gain {
    /// Volume in percent (0..=100).
    pub volume: std::sync::atomic::AtomicI32,
    /// Non-zero when muted.
    pub muted: std::sync::atomic::AtomicI32,
}

impl Default for Gain {
    fn default() -> Self {
        Self {
            volume: std::sync::atomic::AtomicI32::new(100),
            muted: std::sync::atomic::AtomicI32::new(0),
        }
    }
}

impl Gain {
    /// Linear gain (0.0..=1.0) for the current volume / mute state.
    pub fn target(&self) -> f32 {
        if self.muted.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            0.0
        } else {
            (self
                .volume
                .load(std::sync::atomic::Ordering::Relaxed)
                .clamp(0, 100) as f32)
                / 100.0
        }
    }
}

pub trait AudioSink {
    /// Live gain handle applied in the device callback (None: sink applies the
    /// volume itself when queueing, like the null sink).
    fn gain(&self) -> Option<std::sync::Arc<Gain>> {
        None
    }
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

    #[test]
    fn ring_push_front_preserves_order_across_wrap() {
        let mut r = SampleRing::new(4);
        assert_eq!(r.push(&[1.0, 2.0, 3.0]), 3);
        let mut out = [0.0; 2];
        assert_eq!(r.pop_into(&mut out), 2);
        assert_eq!(out, [1.0, 2.0]);
        assert_eq!(r.push(&[4.0, 5.0]), 2); // logical [3, 4, 5] wrapped
        let mut one = [0.0; 1];
        assert_eq!(r.pop_into(&mut one), 1);
        assert_eq!(one, [3.0]);
        assert_eq!(r.push_front(&[9.0]), 1); // logical [9, 4, 5]
        let mut all = [0.0; 3];
        assert_eq!(r.pop_into(&mut all), 3);
        assert_eq!(all, [9.0, 4.0, 5.0]);
        assert!(r.is_empty());
    }

    #[test]
    fn ring_push_front_restores_unsent_tail_in_order() {
        let mut r = SampleRing::new(8);
        assert_eq!(r.push(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), 6);
        let mut out = [0.0; 4];
        assert_eq!(r.pop_into(&mut out), 4);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0]);
        // sink accepted only 2, so [3, 4] goes back in front of [5, 6]
        assert_eq!(r.push_front(&out[2..]), 2);
        let mut rest = [0.0; 4];
        assert_eq!(r.pop_into(&mut rest), 4);
        assert_eq!(rest, [3.0, 4.0, 5.0, 6.0]);
        assert!(r.is_empty());
    }

    #[test]
    fn ring_push_front_reports_partial_fit() {
        let mut r = SampleRing::new(3);
        assert_eq!(r.push(&[1.0, 2.0]), 2);
        // only one slot free; keeps the first sample of the slice
        assert_eq!(r.push_front(&[7.0, 8.0]), 1);
        let mut all = [0.0; 3];
        assert_eq!(r.pop_into(&mut all), 3);
        assert_eq!(all, [7.0, 1.0, 2.0]);
    }

    #[test]
    fn sink_config_display_matches_log_line() {
        let cfg = SinkConfig {
            sample_rate: 48_000,
            channels: 2,
            format: OutputFormat::F32,
        };
        assert_eq!(cfg.to_string(), "48000 Hz, 2 ch, f32");
        assert_eq!(OutputFormat::I16.to_string(), "i16");
    }

    #[test]
    fn config_exact_match_wins() {
        let ranges = [
            DeviceRange {
                channels: 2,
                min_rate: 44_100,
                max_rate: 96_000,
                format: OutputFormat::I16,
            },
            DeviceRange {
                channels: 2,
                min_rate: 44_100,
                max_rate: 48_000,
                format: OutputFormat::F32,
            },
        ];
        assert_eq!(
            choose_output_config(&ranges, 44_100, 2),
            Some(SinkConfig {
                sample_rate: 44_100,
                channels: 2,
                format: OutputFormat::F32,
            })
        );
    }

    #[test]
    fn config_prefers_rate_then_channels_then_f32() {
        // No exact 44.1 kHz: 48 kHz stereo i16 beats 96 kHz stereo f32.
        let ranges = [
            DeviceRange {
                channels: 2,
                min_rate: 96_000,
                max_rate: 96_000,
                format: OutputFormat::F32,
            },
            DeviceRange {
                channels: 2,
                min_rate: 48_000,
                max_rate: 48_000,
                format: OutputFormat::I16,
            },
        ];
        let chosen = choose_output_config(&ranges, 44_100, 2).unwrap();
        assert_eq!(
            chosen,
            SinkConfig {
                sample_rate: 48_000,
                channels: 2,
                format: OutputFormat::I16,
            }
        );

        // Same rate + channels: f32 preferred over i16 over u16.
        let formats = [
            DeviceRange {
                channels: 2,
                min_rate: 48_000,
                max_rate: 48_000,
                format: OutputFormat::U16,
            },
            DeviceRange {
                channels: 2,
                min_rate: 48_000,
                max_rate: 48_000,
                format: OutputFormat::I16,
            },
            DeviceRange {
                channels: 2,
                min_rate: 48_000,
                max_rate: 48_000,
                format: OutputFormat::F32,
            },
        ];
        assert_eq!(
            choose_output_config(&formats, 48_000, 2).unwrap().format,
            OutputFormat::F32
        );
        assert_eq!(
            choose_output_config(&formats[..2], 48_000, 2)
                .unwrap()
                .format,
            OutputFormat::I16
        );

        // Only a stereo range, mono stream requested: closest channel count.
        let only_stereo = [DeviceRange {
            channels: 2,
            min_rate: 48_000,
            max_rate: 48_000,
            format: OutputFormat::F32,
        }];
        assert_eq!(
            choose_output_config(&only_stereo, 48_000, 1).unwrap(),
            SinkConfig {
                sample_rate: 48_000,
                channels: 2,
                format: OutputFormat::F32,
            }
        );
    }

    #[test]
    fn config_clamps_rate_into_range_and_handles_empty() {
        let ranges = [DeviceRange {
            channels: 2,
            min_rate: 48_000,
            max_rate: 96_000,
            format: OutputFormat::F32,
        }];
        // 44.1 kHz not offered inside range: clamp to the range minimum.
        assert_eq!(
            choose_output_config(&ranges, 44_100, 2)
                .unwrap()
                .sample_rate,
            48_000
        );
        // 192 kHz above the range: clamp to maximum.
        assert_eq!(
            choose_output_config(&ranges, 192_000, 2)
                .unwrap()
                .sample_rate,
            96_000
        );
        assert_eq!(choose_output_config(&[], 48_000, 2), None);
        // Invalid ranges are ignored.
        let bad = [DeviceRange {
            channels: 0,
            min_rate: 0,
            max_rate: 0,
            format: OutputFormat::F32,
        }];
        assert_eq!(choose_output_config(&bad, 48_000, 2), None);
    }

    #[test]
    fn converter_is_identity_for_matching_formats() {
        let mut c = Converter::new(48_000, 2, 48_000, 2);
        assert!(c.is_identity());
        assert_eq!(c.process(&[0.1, 0.2, 0.3, 0.4]), vec![0.1, 0.2, 0.3, 0.4]);
    }

    #[test]
    fn converter_remaps_mono_to_stereo_and_stereo_to_mono() {
        let mut up = Converter::new(48_000, 1, 48_000, 2);
        assert_eq!(up.process(&[0.5, -0.5]), vec![0.5, 0.5, -0.5, -0.5]);

        let mut down = Converter::new(48_000, 2, 48_000, 1);
        assert_eq!(down.process(&[1.0, 3.0, 5.0, 7.0]), vec![2.0, 6.0]);
    }

    #[test]
    fn converter_resamples_44_1k_mono_to_48k_stereo() {
        let frames = 4410usize; // 100 ms at 44.1 kHz
        let input: Vec<f32> = vec![0.25; frames];
        let mut c = Converter::new(44_100, 1, 48_000, 2);
        let out = c.process(&input);
        assert_eq!(out.len() % 2, 0);
        let out_frames = out.len() / 2;
        let expected = 4800isize;
        assert!(
            (out_frames as isize - expected).abs() <= 1,
            "got {out_frames} frames"
        );
        assert!(out.iter().all(|s| (s - 0.25).abs() < 1e-6));
        for pair in out.as_chunks::<2>().0 {
            assert_eq!(pair[0], pair[1]);
        }
    }

    #[test]
    fn converter_linear_interpolation_positions() {
        // 2 Hz -> 4 Hz doubles the sample count; [0,1,2,3] gives midpoints.
        let mut c = Converter::new(2, 1, 4, 1);
        let out = c.process(&[0.0, 1.0, 2.0, 3.0]);
        let expected = [0.0_f32, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0];
        assert_eq!(out.len(), expected.len());
        for (got, want) in out.iter().zip(expected) {
            assert!((got - want).abs() < 1e-6, "got {got}, want {want}");
        }
    }

    #[test]
    fn converter_chunked_matches_one_shot() {
        let input: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.01).sin()).collect();
        let mut once = Converter::new(44_100, 1, 48_000, 2);
        let expected = once.process(&input);

        let mut chunked = Converter::new(44_100, 1, 48_000, 2);
        let mut got = Vec::new();
        for chunk in input.chunks(37) {
            got.extend(chunked.process(chunk));
        }
        assert_eq!(got.len(), expected.len());
        for (a, b) in got.iter().zip(&expected) {
            assert!((a - b).abs() < 1e-6, "got {a}, want {b}");
        }
    }

    #[test]
    fn converter_reset_discards_interpolation_state() {
        let mut c = Converter::new(2, 1, 4, 1);
        let first = c.process(&[0.0, 1.0, 2.0, 3.0]);
        let _ = c.process(&[9.0, 9.0]);
        c.reset();
        let again = c.process(&[0.0, 1.0, 2.0, 3.0]);
        assert_eq!(first, again);
    }
}
