//! Device audio output through `cpal`: WASAPI on Windows, ALSA on Linux.
//!
//! The device's supported output configurations are queried first and the
//! closest match to the stream format is chosen (f32, i16 or u16 — converted
//! to f32 in the device callback). [`CpalSink::config`] reports the chosen
//! rate/channels/format so the app can resample/remap into it before queueing.
//! The decoder queues interleaved f32 samples with [`CpalSink::queue`]; the
//! device callback pops them and fills silence on underrun.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::{
    choose_output_config, AudioError, AudioSink, DeviceRange, Gain, OutputFormat, SampleRing,
    SinkConfig,
};

/// A running output stream feeding from a [`SampleRing`].
pub struct CpalSink {
    ring: Arc<Mutex<SampleRing>>,
    gain: Arc<Gain>,
    stream: cpal::Stream,
    paused: AtomicBool,
    config: SinkConfig,
}

impl CpalSink {
    /// Open the default output device, choosing the closest supported
    /// configuration to `sample_rate` / `channels`.
    ///
    /// The sink ring is sized for about two seconds of the chosen device
    /// format (at least 4096 interleaved samples).
    pub fn open(sample_rate: u32, channels: u16) -> Result<Self, AudioError> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| AudioError::NoDevice("no default output device".into()))?;

        let ranges: Vec<DeviceRange> = match device.supported_output_configs() {
            Ok(configs) => configs
                .filter_map(|range| {
                    Some(DeviceRange {
                        channels: range.channels(),
                        min_rate: range.min_sample_rate().0,
                        max_rate: range.max_sample_rate().0,
                        format: cpal_format(range.sample_format())?,
                    })
                })
                .collect(),
            Err(_) => Vec::new(),
        };

        let config = choose_output_config(&ranges, sample_rate, channels)
            .or_else(|| default_device_config(&device))
            .ok_or_else(|| {
                AudioError::StreamConfig(format!(
                    "no supported f32/i16/u16 output format (wanted {sample_rate} Hz, {channels} ch)"
                ))
            })?;

        match Self::open_with_config(&device, config) {
            Ok(sink) => Ok(sink),
            Err(first) => {
                match default_device_config(&device).filter(|fallback| *fallback != config) {
                    Some(fallback) => Self::open_with_config(&device, fallback).map_err(|_| first),
                    None => Err(first),
                }
            }
        }
    }

    fn open_with_config(device: &cpal::Device, config: SinkConfig) -> Result<Self, AudioError> {
        let channels = usize::from(config.channels.max(1));
        let capacity = (config.sample_rate as usize * channels * 2).max(4096);
        let ring = Arc::new(Mutex::new(SampleRing::new(capacity)));
        let stream_config = cpal::StreamConfig {
            channels: config.channels,
            sample_rate: cpal::SampleRate(config.sample_rate),
            buffer_size: cpal::BufferSize::Default,
        };

        let gain = Arc::new(Gain::default());
        let stream = match config.format {
            OutputFormat::F32 => {
                build_stream::<f32>(device, &stream_config, Arc::clone(&ring), Arc::clone(&gain))?
            }
            OutputFormat::I16 => {
                build_stream::<i16>(device, &stream_config, Arc::clone(&ring), Arc::clone(&gain))?
            }
            OutputFormat::U16 => {
                build_stream::<u16>(device, &stream_config, Arc::clone(&ring), Arc::clone(&gain))?
            }
        };

        stream
            .play()
            .map_err(|e| AudioError::StreamStart(e.to_string()))?;

        Ok(CpalSink {
            ring,
            gain,
            stream,
            paused: AtomicBool::new(false),
            config,
        })
    }

    /// The device configuration this sink was opened with.
    pub fn config(&self) -> SinkConfig {
        self.config
    }

    /// Samples currently queued (for diagnostics / tests).
    pub fn queued(&self) -> usize {
        self.ring
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }
}

fn cpal_format(format: cpal::SampleFormat) -> Option<OutputFormat> {
    match format {
        cpal::SampleFormat::F32 => Some(OutputFormat::F32),
        cpal::SampleFormat::I16 => Some(OutputFormat::I16),
        cpal::SampleFormat::U16 => Some(OutputFormat::U16),
        _ => None,
    }
}

fn default_device_config(device: &cpal::Device) -> Option<SinkConfig> {
    let supported = device.default_output_config().ok()?;
    Some(SinkConfig {
        sample_rate: supported.sample_rate().0,
        channels: supported.channels(),
        format: cpal_format(supported.sample_format())?,
    })
}

/// Conversion from the app's f32 samples to the device sample type.
trait FromSampleValue: cpal::SizedSample {
    fn from_sample_value(sample: f32) -> Self;
}

impl FromSampleValue for f32 {
    fn from_sample_value(sample: f32) -> Self {
        sample.clamp(-1.0, 1.0)
    }
}

impl FromSampleValue for i16 {
    fn from_sample_value(sample: f32) -> Self {
        (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16
    }
}

impl FromSampleValue for u16 {
    fn from_sample_value(sample: f32) -> Self {
        ((sample.clamp(-1.0, 1.0) * 32767.0).round() as i32 + 32768) as u16
    }
}

fn build_stream<T: FromSampleValue + Send + 'static>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    ring: Arc<Mutex<SampleRing>>,
    gain: Arc<Gain>,
) -> Result<cpal::Stream, AudioError> {
    let mut scratch: Vec<f32> = Vec::new();
    let mut current = 1.0f32;
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _info: &cpal::OutputCallbackInfo| {
                scratch.resize(data.len(), 0.0);
                let n = {
                    let mut r = ring.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    r.pop_into(&mut scratch)
                };
                // Smooth per-sample ramp towards the live target: a mute click
                // lands within a few milliseconds and never pops.
                let target = gain.target();
                for (index, out) in data.iter_mut().enumerate() {
                    current += (target - current) * 0.02;
                    if (target - current).abs() < 1e-4 {
                        current = target;
                    }
                    let sample = if index < n { scratch[index] } else { 0.0 };
                    *out = T::from_sample_value(sample * current);
                }
            },
            |err| {
                eprintln!("mpc-audio: output stream error: {err}");
            },
            None,
        )
        .map_err(|e| AudioError::StreamConfig(e.to_string()))
}

impl AudioSink for CpalSink {
    fn gain(&self) -> Option<Arc<Gain>> {
        Some(Arc::clone(&self.gain))
    }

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
