use std::path::Path;

use ffmpeg::{codec, ffi, format, Frame, Packet, Rational, Rescale};
use mpc_core::TimeMs;

use crate::{
    ffmpeg, ffmpeg_status, open_input, MediaError, StreamKind, MICROS, MILLIS, UNKNOWN_PTS_MS,
};

pub(crate) struct Decoder {
    input: format::context::Input,
    codec: codec::decoder::Opened,
    index: i32,
    time_base: Rational,
    start_us: i64,
    draining: bool,
    finished: bool,
    seek_target: Option<i64>,
}

impl Decoder {
    pub(crate) fn open(
        path: &Path,
        index: usize,
        expected: StreamKind,
    ) -> Result<Self, MediaError> {
        let input = open_input(path)?;
        let stream = input
            .stream(index)
            .ok_or(MediaError::StreamNotFound(index))?;
        let index_i32 = i32::try_from(index).map_err(|_| MediaError::StreamNotFound(index))?;
        let parameters = stream.parameters();
        let actual = StreamKind::from(parameters.medium());
        if expected != actual {
            return Err(MediaError::WrongStreamKind {
                index,
                expected,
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
        let codec = context.open_as(decoder)?;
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
            draining: false,
            finished: false,
            seek_target: None,
        })
    }

    pub(crate) fn seek(&mut self, position: TimeMs) -> Result<(), MediaError> {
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
        self.draining = false;
        self.finished = false;
        self.seek_target = Some(ms);
        Ok(())
    }

    pub(crate) fn next(&mut self, frame: &mut Frame) -> Result<Option<i64>, MediaError> {
        while !self.finished {
            match self.codec.receive_frame(frame) {
                Ok(()) => {
                    let pts_ms = frame
                        .timestamp()
                        .or_else(|| frame.pts())
                        .map(|ts| ts.rescale(self.time_base, MICROS))
                        .filter(|&us| us != ffi::AV_NOPTS_VALUE)
                        .and_then(|us| us.checked_sub(self.start_us))
                        .map_or(UNKNOWN_PTS_MS, |us| us.rescale(MICROS, MILLIS));
                    if self
                        .seek_target
                        .is_some_and(|target| pts_ms != UNKNOWN_PTS_MS && pts_ms < target)
                    {
                        continue;
                    }
                    if pts_ms != UNKNOWN_PTS_MS {
                        self.seek_target = None;
                    }
                    return Ok(Some(pts_ms));
                }
                Err(ffmpeg::Error::Eof) => self.finished = true,
                Err(ffmpeg::Error::Other {
                    errno: ffmpeg::error::EAGAIN,
                }) if !self.draining => {
                    self.feed()?;
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(None)
    }

    fn feed(&mut self) -> Result<(), MediaError> {
        loop {
            let mut packet = Packet::empty();
            // Packet::read preserves demux errors that the upstream packets() iterator skips.
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() == self.index as usize => {
                    return Ok(self.codec.send_packet(&packet)?);
                }
                Ok(()) => {}
                Err(ffmpeg::Error::Eof) => {
                    self.draining = true;
                    return Ok(self.codec.send_eof()?);
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
}
