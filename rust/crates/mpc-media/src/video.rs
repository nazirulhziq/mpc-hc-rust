use std::path::Path;

use ffmpeg::{
    ffi,
    format::Pixel,
    frame::Video,
    software::scaling::{Context, Flags},
};
use mpc_core::TimeMs;

use crate::{decode::Decoder, ffmpeg, ffmpeg_status, MediaError, StreamKind};

#[derive(Debug, Clone)]
pub struct VideoFrame {
    /// Presentation time relative to the container start, or [`crate::UNKNOWN_PTS_MS`].
    pub pts_ms: i64,
    pub width: u32,
    pub height: u32,
    /// Top-to-bottom rows of packed R, G, B, A bytes (8 bits each), no row padding.
    pub rgba: Vec<u8>,
}

pub struct VideoDecoder {
    decoder: Decoder,
    scaler: Option<Context>,
}

impl VideoDecoder {
    /// Open the video stream with the given container stream index.
    pub fn open(path: &Path, index: usize) -> Result<Self, MediaError> {
        Ok(Self {
            decoder: Decoder::open(path, index, StreamKind::Video)?,
            scaler: None,
        })
    }

    /// Seek to a media-relative time. Known-timestamp preroll frames are skipped.
    pub fn seek(&mut self, position: TimeMs) -> Result<(), MediaError> {
        self.decoder.seek(position)
    }

    /// Decode one frame, or return `None` after the decoder is drained.
    pub fn next_frame(&mut self) -> Result<Option<VideoFrame>, MediaError> {
        let mut source = Video::empty();
        let Some(pts_ms) = self.decoder.next(&mut source)? else {
            return Ok(None);
        };
        let (width, height, format) = (source.width(), source.height(), source.format());
        if width == 0 || height == 0 || format == Pixel::None {
            return Err(MediaError::InvalidFrame(
                "missing pixel format or dimensions",
            ));
        }
        if self.scaler.as_ref().is_none_or(|s| {
            let input = s.input();
            (input.width, input.height, input.format) != (width, height, format)
        }) {
            self.scaler = Some(Context::get(
                format,
                width,
                height,
                Pixel::RGBA,
                width,
                height,
                Flags::BILINEAR,
            )?);
        }
        let scaler = self
            .scaler
            .as_mut()
            .ok_or(MediaError::InvalidFrame("missing scaler"))?;
        let mut dest = Video::empty();
        dest.set_format(Pixel::RGBA);
        dest.set_width(width);
        dest.set_height(height);
        // SAFETY: dest is a fresh AVFrame with valid format and dimensions. Check
        // FFmpeg allocation and scaling results before accessing the output plane.
        unsafe {
            ffmpeg_status(ffi::av_frame_get_buffer(dest.as_mut_ptr(), 32))?;
            let src = &*source.as_ptr();
            let dst = &*dest.as_ptr();
            let rows = ffi::sws_scale(
                scaler.as_mut_ptr(),
                src.data.as_ptr().cast(),
                src.linesize.as_ptr(),
                0,
                src.height,
                dst.data.as_ptr(),
                dst.linesize.as_ptr(),
            );
            ffmpeg_status(rows)?;
            if rows != src.height {
                return Err(MediaError::InvalidFrame("incomplete RGBA output"));
            }
        }
        let stride = dest.stride(0);
        let row_bytes = (width as usize)
            .checked_mul(4)
            .filter(|&n| n <= stride)
            .ok_or(MediaError::InvalidFrame("invalid RGBA stride"))?;
        let len = row_bytes
            .checked_mul(height as usize)
            .ok_or(MediaError::InvalidFrame("RGBA size overflow"))?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(len)
            .map_err(MediaError::Allocation)?;
        for row in dest.data(0).chunks_exact(stride).take(height as usize) {
            rgba.extend_from_slice(&row[..row_bytes]);
        }
        Ok(Some(VideoFrame {
            pts_ms,
            width,
            height,
            rgba,
        }))
    }
}
