use std::path::Path;

use ffmpeg::{
    codec, codec::subtitle::Rect as SubtitleRect, ffi, format, Packet, Rational, Rescale, Subtitle,
};
use mpc_core::TimeMs;

use crate::{ffmpeg, ffmpeg_status, open_input, MediaError, StreamKind, MICROS, MILLIS};

/// One decoded subtitle cue from an embedded container stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleEvent {
    /// Cue start relative to the container start, in milliseconds.
    pub start_ms: i64,
    /// Cue end relative to the container start, when the stream provides one.
    pub end_ms: Option<i64>,
    /// Normalised plain text with line breaks preserved as `\n`.
    pub text: String,
}

/// Decoder for text subtitle streams embedded in a container (mkv/mp4/mov).
pub struct SubtitleDecoder {
    input: format::context::Input,
    codec: codec::decoder::Subtitle,
    index: i32,
    time_base: Rational,
    start_us: i64,
    finished: bool,
    seek_target: Option<i64>,
    last_emitted: Option<SubtitleEvent>,
}

impl SubtitleDecoder {
    /// Open the subtitle stream with the given container stream index.
    pub fn open(path: &Path, index: usize) -> Result<Self, MediaError> {
        let input = open_input(path)?;
        let stream = input
            .stream(index)
            .ok_or(MediaError::StreamNotFound(index))?;
        let index_i32 = i32::try_from(index).map_err(|_| MediaError::StreamNotFound(index))?;
        let parameters = stream.parameters();
        let actual = StreamKind::from(parameters.medium());
        if actual != StreamKind::Subtitle {
            return Err(MediaError::WrongStreamKind {
                index,
                expected: StreamKind::Subtitle,
                actual,
            });
        }
        let decoder =
            codec::decoder::find(parameters.id()).ok_or(ffmpeg::Error::DecoderNotFound)?;
        let time_base = stream.time_base();
        if time_base.numerator() <= 0 || time_base.denominator() <= 0 {
            return Err(ffmpeg::Error::InvalidData.into());
        }
        let mut context = codec::context::Context::from_parameters(parameters)?.decoder();
        context.set_packet_time_base(time_base);
        let codec = context.open_as(decoder)?.subtitle()?;
        // SAFETY: The live input owns this format context; only its start time is read.
        let start_us = unsafe { (*input.as_ptr()).start_time };
        let start_us = if start_us == ffi::AV_NOPTS_VALUE {
            0
        } else {
            start_us
        };
        Ok(Self {
            input,
            codec,
            index: index_i32,
            time_base,
            start_us,
            finished: false,
            seek_target: None,
            last_emitted: None,
        })
    }

    /// Seek to a media-relative time. Events starting before the target are skipped.
    pub fn seek(&mut self, position: TimeMs) -> Result<(), MediaError> {
        let ms = position.as_ms();
        let us = ms
            .checked_mul(1000)
            .and_then(|us| us.checked_add(self.start_us))
            .filter(|_| ms >= 0)
            .ok_or(MediaError::InvalidTimestamp(position))?;
        let timestamp = us.rescale(MICROS, self.time_base);
        if timestamp == ffi::AV_NOPTS_VALUE {
            return Err(MediaError::InvalidTimestamp(position));
        }
        // SAFETY: The input owns the context, index is validated at open, and
        // timestamp uses that stream's time base as required by av_seek_frame.
        ffmpeg_status(unsafe {
            ffi::av_seek_frame(
                self.input.as_mut_ptr(),
                self.index,
                timestamp,
                ffi::AVSEEK_FLAG_BACKWARD,
            )
        })?;
        self.codec.flush();
        self.finished = false;
        self.seek_target = Some(ms);
        self.last_emitted = None;
        Ok(())
    }

    /// Decode the next subtitle event, or return `None` after the stream ends.
    pub fn next_event(&mut self) -> Result<Option<SubtitleEvent>, MediaError> {
        while !self.finished {
            let mut packet = Packet::empty();
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() == self.index as usize => {}
                Ok(()) => continue,
                Err(ffmpeg::Error::Eof) => {
                    self.finished = true;
                    break;
                }
                Err(error) => return Err(error.into()),
            }
            let mut raw = Subtitle::new();
            let decoded = self.codec.decode(&packet, &mut raw);
            // SAFETY: avcodec_decode_subtitle2 initialises `raw`; the FFmpeg doc requires
            // avsubtitle_free on every subtitle it returns, and reading happens before free.
            let event = match decoded {
                Ok(true) => {
                    let event = extract_event(&raw, self.start_us);
                    unsafe { ffi::avsubtitle_free(raw.as_mut_ptr()) };
                    event
                }
                Ok(false) => None,
                Err(error) => {
                    unsafe { ffi::avsubtitle_free(raw.as_mut_ptr()) };
                    return Err(error.into());
                }
            };
            let Some(event) = event else {
                continue;
            };
            if self
                .seek_target
                .is_some_and(|target| event.start_ms < target)
            {
                continue;
            }
            self.seek_target = None;
            if self.last_emitted.as_ref() == Some(&event) {
                continue;
            }
            self.last_emitted = Some(event.clone());
            return Ok(Some(event));
        }
        Ok(None)
    }
}

fn extract_event(raw: &Subtitle, start_us: i64) -> Option<SubtitleEvent> {
    // AVSubtitle.pts is the packet pts in AV_TIME_BASE units.
    let pts_us = raw.pts()?;
    let start_ms = pts_us
        .checked_sub(start_us)?
        .rescale(MICROS, MILLIS)
        .checked_add(i64::from(raw.start()))?;
    let end_ms = match raw.end() {
        0 => None,
        duration => Some(start_ms.checked_add(i64::from(duration))?),
    };
    let mut parts = Vec::new();
    for rect in raw.rects() {
        match rect {
            SubtitleRect::Text(text) => parts.push(text.get().to_owned()),
            SubtitleRect::Ass(ass) => {
                let line = ass.get();
                // FFmpeg ASS rects carry "ReadOrder,Layer,Style,Name,MarginL,MarginR,
                // MarginV,Effect,Text"; keep only the Text field.
                let payload = line.splitn(9, ',').nth(8).unwrap_or(line);
                parts.push(payload.to_owned());
            }
            SubtitleRect::Bitmap(_) | SubtitleRect::None(_) => {}
        }
    }
    let text = normalize_text(&parts.join("\n"));
    if text.is_empty() {
        return None;
    }
    Some(SubtitleEvent {
        start_ms,
        end_ms,
        text,
    })
}

/// Strip ASS override blocks and normalise escape sequences to plain text.
pub fn normalize_text(input: &str) -> String {
    let mut stripped = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '{' {
            for inner in chars.by_ref() {
                if inner == '}' {
                    break;
                }
            }
        } else {
            stripped.push(ch);
        }
    }
    let mut text = String::with_capacity(stripped.len());
    let mut chars = stripped.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek() {
                Some('N') | Some('n') => {
                    chars.next();
                    text.push('\n');
                }
                Some('h') => {
                    chars.next();
                    text.push(' ');
                }
                _ => text.push(ch),
            }
        } else if ch == '\r' {
            // Line endings are normalised to \n below.
        } else {
            text.push(ch);
        }
    }
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.trim_end())
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines.join("\n")
}
