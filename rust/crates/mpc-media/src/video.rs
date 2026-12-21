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

/// Everything the swscale context depends on. The colour conversion matrix and
/// range are part of the key: HD BT.709 and SD BT.601 footage need different
/// matrices, and the frame's own `color_range` decides limited vs full range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScalerKey {
    width: u32,
    height: u32,
    format: Pixel,
    /// `SWS_CS_*` matrix used for YUV -> RGB.
    matrix: std::os::raw::c_int,
    /// True for full-range (JPEG / yuvj*) input.
    full_range: bool,
}

pub struct VideoDecoder {
    decoder: Decoder,
    scaler: Option<(ScalerKey, Context)>,
}

/// Map the frame's colour space to the swscale matrix. Unspecified metadata
/// falls back to the usual convention: HD and up is BT.709, below is BT.601.
fn sws_matrix(colorspace: ffmpeg::color::Space, height: u32) -> std::os::raw::c_int {
    use ffmpeg::color::Space as S;
    match colorspace {
        S::BT709 => ffi::SWS_CS_ITU709,
        S::FCC => ffi::SWS_CS_FCC,
        S::BT470BG | S::SMPTE170M => ffi::SWS_CS_SMPTE170M,
        S::SMPTE240M => ffi::SWS_CS_SMPTE240M,
        S::BT2020NCL | S::BT2020CL => ffi::SWS_CS_BT2020,
        _ => {
            if height >= 720 {
                ffi::SWS_CS_ITU709
            } else {
                ffi::SWS_CS_SMPTE170M
            }
        }
    }
}

/// True when the frame carries full-range (JPEG) YUV samples.
fn is_full_range(range: ffmpeg::color::Range, format: Pixel) -> bool {
    if matches!(range, ffmpeg::color::Range::JPEG) {
        return true;
    }
    matches!(
        format,
        Pixel::YUVJ420P | Pixel::YUVJ422P | Pixel::YUVJ444P | Pixel::YUVJ440P
    )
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
        // Read the colour tags before touching the frame buffer. swscale's
        // defaults are limited range + BT.601; without these two values HD
        // BT.709 footage came out with shifted hues compared with MPC-HC.
        let colorspace = source.color_space();
        let color_range = source.color_range();
        let matrix = sws_matrix(colorspace, height);
        let full_range = is_full_range(color_range, format);
        let key = ScalerKey {
            width,
            height,
            format,
            matrix,
            full_range,
        };
        if self.scaler.as_ref().is_none_or(|(k, _)| *k != key) {
            let mut context = Context::get(
                format,
                width,
                height,
                Pixel::RGBA,
                width,
                height,
                Flags::BILINEAR,
            )?;
            // SAFETY: coefficients table lives in libswscale and is only read
            // during this call; context is a valid SwsContext from Context::get.
            unsafe {
                let table = ffi::sws_getCoefficients(matrix);
                if table.is_null() {
                    return Err(MediaError::InvalidFrame("no colour matrix"));
                }
                ffi::sws_setColorspaceDetails(
                    context.as_mut_ptr(),
                    table,
                    i32::from(full_range),
                    table,
                    1, // RGB output is always full range
                    0,
                    1 << 16,
                    1 << 16,
                );
            }
            self.scaler = Some((key, context));
        }
        let scaler = &mut self
            .scaler
            .as_mut()
            .ok_or(MediaError::InvalidFrame("missing scaler"))?
            .1;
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
