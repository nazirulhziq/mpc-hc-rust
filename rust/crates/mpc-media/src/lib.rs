//! FFmpeg-backed probing and software decoding of local media files.
//!
//! Each decoder owns its demuxer. Timestamps and seek positions share the same
//! timeline, relative to the container start when FFmpeg reports one.

mod audio;
mod decode;
mod subtitle;
mod video;

use std::{
    fmt, io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use ffmpeg::{ffi, format, media, Rational, Rescale};
use ffmpeg_next as ffmpeg;
use mpc_core::TimeMs;

pub use audio::{AudioDecoder, AudioFrame};
pub use subtitle::{normalize_text, SubtitleDecoder, SubtitleEvent};
pub use video::{VideoDecoder, VideoFrame};

/// A decoded frame has no usable presentation timestamp.
pub const UNKNOWN_PTS_MS: i64 = i64::MIN;
const MILLIS: Rational = Rational(1, 1000);
const MICROS: Rational = Rational(1, ffi::AV_TIME_BASE);

#[derive(Debug)]
#[non_exhaustive]
pub enum MediaError {
    Ffmpeg(ffmpeg::Error),
    InvalidPath(PathBuf),
    PathResolution(io::Error),
    StreamNotFound(usize),
    WrongStreamKind {
        index: usize,
        expected: StreamKind,
        actual: StreamKind,
    },
    InvalidTimestamp(TimeMs),
    InvalidFrame(&'static str),
    Allocation(std::collections::TryReserveError),
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ffmpeg(error) => write!(f, "FFmpeg: {error}"),
            Self::InvalidPath(path) => {
                write!(f, "path is empty, non-UTF-8 or contains NUL: {path:?}")
            }
            Self::PathResolution(error) => write!(f, "could not resolve input path: {error}"),
            Self::StreamNotFound(index) => write!(f, "stream {index} not found"),
            Self::WrongStreamKind {
                index,
                expected,
                actual,
            } => {
                write!(f, "stream {index} is {actual:?}, expected {expected:?}")
            }
            Self::InvalidTimestamp(time) => write!(f, "invalid seek position: {} ms", time.as_ms()),
            Self::InvalidFrame(reason) => write!(f, "invalid decoded frame: {reason}"),
            Self::Allocation(error) => write!(f, "could not allocate frame buffer: {error}"),
        }
    }
}

impl std::error::Error for MediaError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Ffmpeg(error) => Some(error),
            Self::PathResolution(error) => Some(error),
            Self::Allocation(error) => Some(error),
            _ => None,
        }
    }
}

impl From<ffmpeg::Error> for MediaError {
    fn from(error: ffmpeg::Error) -> Self {
        Self::Ffmpeg(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Other,
}

impl From<media::Type> for StreamKind {
    fn from(kind: media::Type) -> Self {
        match kind {
            media::Type::Video => Self::Video,
            media::Type::Audio => Self::Audio,
            media::Type::Subtitle => Self::Subtitle,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamInfo {
    pub index: usize,
    pub kind: StreamKind,
    pub codec: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Average video rate when known, otherwise the nominal rate if available.
    pub fps: Option<f64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    /// FFmpeg's short container name (possibly a comma-separated list of aliases).
    pub format: String,
    pub duration: Option<TimeMs>,
    pub streams: Vec<StreamInfo>,
}

/// Read container and stream metadata without opening playback decoders.
pub fn probe(path: &Path) -> Result<MediaInfo, MediaError> {
    let input = open_input(path)?;
    let duration = input.duration();
    let streams = input
        .streams()
        .map(|stream| {
            let parameters = stream.parameters();
            let kind = StreamKind::from(parameters.medium());
            let mut info = StreamInfo {
                index: stream.index(),
                kind,
                codec: parameters.id().name().to_owned(),
                width: None,
                height: None,
                fps: None,
                sample_rate: None,
                channels: None,
            };
            // SAFETY: The borrowed parameters belong to this live stream. Read-only access
            // avoids opening a decoder just to report codec parameters.
            let raw = unsafe { &*parameters.as_ptr() };
            match kind {
                StreamKind::Video => {
                    info.width = positive(raw.width);
                    info.height = positive(raw.height);
                    info.fps =
                        valid_rate(stream.avg_frame_rate()).or_else(|| valid_rate(stream.rate()));
                }
                StreamKind::Audio => {
                    info.sample_rate = positive(raw.sample_rate);
                    info.channels =
                        positive(raw.ch_layout.nb_channels).and_then(|n| u16::try_from(n).ok());
                }
                _ => {}
            }
            info
        })
        .collect();
    Ok(MediaInfo {
        format: input.format().name().to_owned(),
        duration: (duration >= 0).then(|| TimeMs(duration.rescale(MICROS, MILLIS))),
        streams,
    })
}

fn positive(value: i32) -> Option<u32> {
    (value > 0).then_some(value as u32)
}

fn valid_rate(rate: Rational) -> Option<f64> {
    (rate.numerator() > 0 && rate.denominator() > 0).then(|| f64::from(rate))
}

fn open_input(path: &Path) -> Result<format::context::Input, MediaError> {
    // Upstream converts the path with unwraps. Validate before handing it off.
    fn validate(path: &Path) -> Result<(), MediaError> {
        if path
            .to_str()
            .is_some_and(|s| !s.is_empty() && !s.contains('\0'))
        {
            Ok(())
        } else {
            Err(MediaError::InvalidPath(path.to_owned()))
        }
    }
    validate(path)?;
    // An absolute filename avoids interpreting colon-prefixed relative names as URLs.
    let absolute = std::path::absolute(path).map_err(MediaError::PathResolution)?;
    validate(&absolute)?;
    static INIT: OnceLock<Result<(), ffmpeg::Error>> = OnceLock::new();
    (*INIT.get_or_init(ffmpeg::init))?;
    let mut options = ffmpeg::Dictionary::new();
    options.set("protocol_whitelist", "file");
    Ok(format::input_with_dictionary(&absolute, options)?)
}

fn ffmpeg_status(code: i32) -> Result<(), MediaError> {
    if code < 0 {
        Err(ffmpeg::Error::from(code).into())
    } else {
        Ok(())
    }
}
