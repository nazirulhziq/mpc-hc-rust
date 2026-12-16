//! Device audio output through `cpal`: WASAPI on Windows, ALSA on Linux.
//!
//! Kept deliberately small: f32 output only (shared-mode WASAPI mixes in f32),
//! one stream, one ring. The decoder queues interleaved f32 samples with
//! [`CpalSink::queue`]; the device callback pops them and fills silence on
//! underrun.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::{AudioError, AudioSink, SampleRing};

/// A running output stream feeding from a [`SampleRing`].
pub struct CpalSink {
    ring: Arc<Mutex<SampleRing>>,
    stream: cpal::Stream,
    paused: AtomicBool,
}

impl CpalSink {
    /// Open the default output device at `sample_rate` / `channels`.
    ///
    /// `queue_capacity_samples` is the ring size in interleaved samples; about
    /// 500 ms at 48 kHz stereo (`48_000 * 2 / 2`) is a safe default.
    pub fn open(
        sample_rate: u32,
        channels: u16,
        queue_capacity_samples: usize,
    ) -> Result<Self, AudioError> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| AudioError::NoDevice("no default output device".into()))?;

        let config = cpal::StreamConfig {
            channels: channels.max(1),
            sample_rate: cpal::SampleRate(sample_rate),
            buffer_size: cpal::BufferSize::Default,
        };

        // Only f32 is handled; if the device refuses, report it rather than
        // silently converting at the wrong gain.
        let ring = Arc::new(Mutex::new(SampleRing::new(queue_capacity_samples)));
        let callback_ring = Arc::clone(&ring);

        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _info: &cpal::OutputCallbackInfo| {
                    let mut r = callback_ring
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let n = r.pop_into(data);
                    data[n..].fill(0.0);
                },
                |err| {
                    eprintln!("mpc-audio: output stream error: {err}");
                },
                None,
            )
            .map_err(|e| AudioError::StreamConfig(e.to_string()))?;

        stream
            .play()
            .map_err(|e| AudioError::StreamStart(e.to_string()))?;

        Ok(CpalSink {
            ring,
            stream,
            paused: AtomicBool::new(false),
        })
    }

    /// Samples currently queued (for diagnostics / tests).
    pub fn queued(&self) -> usize {
        self.ring
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }
}

impl AudioSink for CpalSink {
    fn queue(&self, samples: &[f32]) -> usize {
        self.ring
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(samples)
    }

    fn clear(&self) {
        self.ring
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    fn set_paused(&self, paused: bool) {
        if self.paused.swap(paused, Ordering::Relaxed) == paused {
            return;
        }
        if paused {
            let _ = self.stream.pause();
        } else {
            let _ = self.stream.play();
        }
    }
}
