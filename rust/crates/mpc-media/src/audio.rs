use std::{path::Path, ptr};

use ffmpeg::{ffi, frame::Audio};
use mpc_core::TimeMs;

use crate::{decode::Decoder, ffmpeg, ffmpeg_status, MediaError, StreamKind};

#[derive(Debug, Clone)]
pub struct AudioFrame {
    /// Presentation time relative to the container start, or [`crate::UNKNOWN_PTS_MS`].
    pub pts_ms: i64,
    /// Packed f32 samples in FFmpeg channel order, interleaved by sample frame.
    pub samples: Vec<f32>,
    pub channels: u16,
    pub sample_rate: u32,
}

pub struct AudioDecoder {
    decoder: Decoder,
}

impl AudioDecoder {
    /// Open the audio stream with the given container stream index.
    pub fn open(path: &Path, index: usize) -> Result<Self, MediaError> {
        Ok(Self {
            decoder: Decoder::open(path, index, StreamKind::Audio)?,
        })
    }

    /// Seek to a media-relative time, dropping whole known-timestamp audio frames
    /// that start before it. Does not trim audio within a frame.
    pub fn seek(&mut self, position: TimeMs) -> Result<(), MediaError> {
        self.decoder.seek(position)
    }

    /// Decode one frame, or return `None` after the decoder is drained.
    pub fn next_frame(&mut self) -> Result<Option<AudioFrame>, MediaError> {
        let mut source = Audio::empty();
        let Some(pts_ms) = self.decoder.next(&mut source)? else {
            return Ok(None);
        };
        convert(&source, pts_ms).map(Some)
    }
}

struct Resampler(*mut ffi::SwrContext);

impl Drop for Resampler {
    fn drop(&mut self) {
        // SAFETY: This guard exclusively owns the context (or holds null).
        unsafe { ffi::swr_free(&mut self.0) };
    }
}

fn convert(source: &Audio, pts_ms: i64) -> Result<AudioFrame, MediaError> {
    // SAFETY: FFmpeg populated this live frame, including a valid channel layout
    // and extended_data planes for nb_samples. The input stays alive throughout.
    let raw = unsafe { &*source.as_ptr() };
    let channels = u16::try_from(raw.ch_layout.nb_channels)
        .ok()
        .filter(|&n| n > 0)
        .ok_or(MediaError::InvalidFrame("invalid channel count"))?;
    let rate = raw.sample_rate;
    let count = raw.nb_samples;
    if rate <= 0 || count <= 0 || raw.extended_data.is_null() {
        return Err(MediaError::InvalidFrame(
            "invalid audio rate or sample data",
        ));
    }
    let len = (count as usize)
        .checked_mul(usize::from(channels))
        .ok_or(MediaError::InvalidFrame("audio size overflow"))?;
    let mut samples = Vec::<f32>::new();
    samples
        .try_reserve_exact(len)
        .map_err(MediaError::Allocation)?;
    samples.resize(len, 0.0);

    let mut swr = Resampler(ptr::null_mut());
    // SAFETY: Layouts are valid for this call. FFmpeg copies them into the context.
    // A default layout uses no allocated custom map. The packed output has one
    // plane of count * channels f32s; input plane sizes are FFmpeg's decoded sizes.
    unsafe {
        let mut default_layout = std::mem::zeroed();
        let layout = if raw.ch_layout.order == ffi::AVChannelOrder::AV_CHANNEL_ORDER_UNSPEC {
            ffi::av_channel_layout_default(&mut default_layout, i32::from(channels));
            &default_layout
        } else {
            &raw.ch_layout
        };
        ffmpeg_status(ffi::swr_alloc_set_opts2(
            &mut swr.0,
            layout,
            ffi::AVSampleFormat::AV_SAMPLE_FMT_FLT,
            rate,
            layout,
            source.format().into(),
            rate,
            0,
            ptr::null_mut(),
        ))?;
        ffmpeg_status(ffi::swr_init(swr.0))?;
        // Pass a plane table: FFmpeg versions differ in its outer pointer constness.
        let mut planes = [samples.as_mut_ptr().cast::<u8>()];
        let written = ffi::swr_convert(
            swr.0,
            planes.as_mut_ptr(),
            count,
            raw.extended_data.cast(),
            count,
        );
        ffmpeg_status(written)?;
        // No rate conversion: packing or changing sample type should not buffer samples.
        if written != count {
            return Err(MediaError::InvalidFrame("incomplete float audio output"));
        }
    }
    Ok(AudioFrame {
        pts_ms,
        samples,
        channels,
        sample_rate: rate as u32,
    })
}
