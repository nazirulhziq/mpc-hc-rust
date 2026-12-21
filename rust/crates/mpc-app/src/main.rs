#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! MPC-HC Rust rewrite — player application.
//!
//! A single window that opens a media playlist, decodes video (FFmpeg
//! through `mpc-media`), plays its audio (cpal: WASAPI on Windows, ALSA on
//! Linux; null sink elsewhere) and shows the picture scaled to the window.
//!
//! Keys: Space play/pause · Left/Right seek ±5 s · Up/Down volume · M mute ·
//! V toggle subtitles · C cycle sidecars · F fullscreen · N/P next/previous ·
//! L playlist · O open files · Q/Esc close.
//!
//! Everything runs on the UI thread: the winit event loop ticks the
//! `mpc-player` state machine, pulls decoded audio into a `SampleRing` that the
//! audio callback drains, and advances video frames up to the clock position.

mod audio;
mod chrome;
mod context;
mod controls;
mod diagnostics;
mod favourites;
mod font;
mod idle;
mod menu;
mod osd;
mod panel;
mod playlist;

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mpc_audio::{AudioSink, Converter, NullSink, SampleRing};
use mpc_core::TimeMs;
use mpc_media::{AudioDecoder, AudioFrame, StreamKind, VideoDecoder, VideoFrame, UNKNOWN_PTS_MS};
use mpc_player::{MediaSource, PlayState, Player, PlayerError};

use audio::{pump_ring_into_sink, AudioPacer, PaceAction, StreamFormat};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

mod sidecars;
mod subtitle_render;

use diagnostics::{report_error, write as diagnostic};
use font::Canvas;
use menu::Action;
use osd::Osd;
use playlist::{Direction, Playlist};

const SEEK_STEP_MS: i64 = 5_000;
const VOLUME_STEP: i32 = 5;
const RING_SAMPLES: usize = 48_000 * 2 * 2; // ~2 s of 48 kHz stereo
const TITLE: &str = "MPC-HC Rust";

fn now_ms() -> i64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(Instant::now);
    start.elapsed().as_millis() as i64
}

/// Decoders behind the player's `MediaSource` interface.
struct Source {
    duration: Option<TimeMs>,
    video: Option<Rc<RefCell<VideoDecoder>>>,
    audio: Option<Rc<RefCell<AudioDecoder>>>,
    audio_format: Option<StreamFormat>,
}

impl MediaSource for Source {
    fn duration(&self) -> Option<TimeMs> {
        self.duration
    }

    fn seek(&mut self, to: TimeMs) -> Result<(), PlayerError> {
        if let Some(v) = &self.video {
            v.borrow_mut()
                .seek(to)
                .map_err(|e| PlayerError::Seek(e.to_string()))?;
        }
        if let Some(a) = &self.audio {
            a.borrow_mut()
                .seek(to)
                .map_err(|e| PlayerError::Seek(e.to_string()))?;
        }
        Ok(())
    }
}

struct App {
    window: Option<Arc<Window>>,
    context: Option<softbuffer::Context<Arc<Window>>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    failed: bool,
    window_ready: bool,
    presented_video: bool,

    player: Player<Source>,
    video: Option<Rc<RefCell<VideoDecoder>>>,
    audio: Option<Rc<RefCell<AudioDecoder>>>,
    pending: Option<VideoFrame>,
    current: Option<VideoFrame>,
    last_pts: i64,
    subtitles: sidecars::Sidecars,

    sink: Option<Box<dyn AudioSink>>,
    sink_target: Option<StreamFormat>,
    audio_format: Option<StreamFormat>,
    resampler: Converter,
    pacer: AudioPacer,
    ring: Arc<Mutex<SampleRing>>,
    volume: Arc<AtomicI32>,
    muted: Arc<AtomicI32>,

    name: String,
    current_path: Option<PathBuf>,
    favourites: favourites::Favourites,
    playlist: Playlist,
    dropped: Vec<PathBuf>,
    osd: Osd,
    chrome: chrome::Chrome,
    exit_requested: bool,
    last_title: Instant,
    drain: Vec<f32>,
    scaled: Vec<f32>,
}

impl Source {
    fn open(path: &Path) -> Result<Self, mpc_media::MediaError> {
        let info = mpc_media::probe(path)?;
        let video_idx = info
            .streams
            .iter()
            .find(|s| s.kind == StreamKind::Video)
            .map(|s| s.index);
        let audio_idx = info
            .streams
            .iter()
            .find(|s| s.kind == StreamKind::Audio)
            .map(|s| s.index);
        let audio_format = info
            .streams
            .iter()
            .find(|s| s.kind == StreamKind::Audio)
            .and_then(|s| {
                let rate = s.sample_rate?;
                let channels = s.channels?;
                (rate > 0 && channels > 0).then(|| StreamFormat::new(rate, channels))
            });

        let video = match video_idx {
            Some(i) => Some(Rc::new(RefCell::new(VideoDecoder::open(path, i)?))),
            None => None,
        };
        let audio = match audio_idx {
            Some(i) => Some(Rc::new(RefCell::new(AudioDecoder::open(path, i)?))),
            None => None,
        };

        Ok(Self {
            duration: info.duration,
            video,
            audio,
            audio_format,
        })
    }
}

impl App {
    fn new() -> Self {
        Self {
            window: None,
            context: None,
            surface: None,
            failed: false,
            window_ready: false,
            presented_video: false,
            player: Player::new(),
            video: None,
            audio: None,
            pending: None,
            current: None,
            last_pts: 0,
            subtitles: sidecars::Sidecars::default(),
            sink: None,
            sink_target: None,
            audio_format: None,
            resampler: Converter::new(48_000, 2, 48_000, 2),
            pacer: AudioPacer::new(),
            ring: Arc::new(Mutex::new(SampleRing::new(RING_SAMPLES))),
            volume: Arc::new(AtomicI32::new(100)),
            muted: Arc::new(AtomicI32::new(0)),
            name: String::new(),
            current_path: None,
            favourites: favourites::Favourites::load_default(),
            playlist: Playlist::default(),
            dropped: Vec::new(),
            osd: Osd::default(),
            chrome: chrome::Chrome::default(),
            exit_requested: false,
            last_title: Instant::now() - Duration::from_secs(5),
            drain: vec![0.0; 4096],
            scaled: vec![0.0; 4096],
        }
    }

    fn open_track(&mut self, path: &Path) -> Result<(), String> {
        if !path.is_file() {
            return Err(format!("no such file: {}", path.display()));
        }
        let failed = |e| format!("could not open {}: {e}", path.display());
        let source = Source::open(path).map_err(failed)?;
        if source.video.is_none() && source.audio.is_none() {
            return Err(format!("{} has no audio or video stream", path.display()));
        }
        // Detect initial decode failures before replacing the current track.
        let video = source
            .video
            .as_ref()
            .map(|v| v.borrow_mut().next_frame())
            .transpose()
            .map_err(failed)?
            .flatten();
        let audio = source
            .audio
            .as_ref()
            .map(|a| a.borrow_mut().next_frame())
            .transpose()
            .map_err(failed)?
            .flatten();
        self.reset_output(0);
        self.pending = video;
        if source.audio.is_some() {
            let stream_format = audio
                .as_ref()
                .map(|f| StreamFormat::new(f.sample_rate, f.channels))
                .or(source.audio_format)
                .unwrap_or(StreamFormat::new(48_000, 2));
            self.configure_audio_output(Some(stream_format));
            if let Some(sink) = &self.sink {
                sink.set_paused(false);
            }
            match audio {
                Some(frame) => self.pacer.push_frame(frame),
                None => self.pacer.mark_eof(),
            }
        } else {
            self.configure_audio_output(None);
        }
        self.video.clone_from(&source.video);
        self.audio.clone_from(&source.audio);
        self.name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.subtitles = sidecars::Sidecars::new(path);
        self.player.open(source, now_ms());
        self.current_path = Some(path.to_path_buf());
        self.osd.cancel_pointer();
        self.osd.reveal(now_ms());
        self.last_title = Instant::now() - Duration::from_secs(1);
        self.request_redraw();
        Ok(())
    }

    fn open_files(&mut self, paths: Vec<PathBuf>) -> Result<(), String> {
        let mut first_error = None;
        for (index, path) in paths.iter().enumerate() {
            match self.open_track(path) {
                Ok(()) => {
                    let visible = self.playlist.visible;
                    self.playlist = Playlist::new(paths);
                    self.playlist.select(index);
                    self.playlist.visible = visible;
                    return Ok(());
                }
                Err(e) => {
                    if paths.len() > 1 {
                        diagnostic(format_args!("mpc-app: {e}"));
                    }
                    first_error.get_or_insert(e);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, message: std::fmt::Arguments<'_>) {
        self.failed = true;
        report_error(message);
        event_loop.exit();
    }

    pub(crate) fn seek_relative(&mut self, delta_ms: i64) {
        if self.player.state() == PlayState::Empty {
            return;
        }
        let now = now_ms();
        let target = self
            .player
            .position_at(now)
            .as_ms()
            .saturating_add(delta_ms);
        self.seek_to(TimeMs(target), now);
    }

    pub(crate) fn seek_to(&mut self, target: TimeMs, now: i64) {
        match self.player.seek(target, now) {
            Ok(()) => {
                let position = self.player.position_at(now).as_ms();
                self.reset_output(position);
                self.last_pts = position;
            }
            Err(e) => diagnostic(format_args!("mpc-app: seek failed: {e}")),
        }
    }

    /// Open (or rebuild) the device sink for the stream format and point the
    /// resampler at the chosen device format. With no audio stream the sink is
    /// closed and nothing is opened.
    fn configure_audio_output(&mut self, stream: Option<StreamFormat>) {
        let Some(stream) = stream else {
            self.sink = None;
            self.sink_target = None;
            self.audio_format = None;
            self.resampler = Converter::new(48_000, 2, 48_000, 2);
            self.ring = Arc::new(Mutex::new(SampleRing::new(RING_SAMPLES)));
            return;
        };
        let reuse = self.sink.is_some() && self.audio_format == Some(stream);
        if !reuse {
            let (sink, target) = build_sink(stream.sample_rate, stream.channels);
            diagnostic(format_args!("audio sink: {}", target.description));
            let capacity =
                (target.sample_rate as usize * usize::from(target.channels) * 2).max(4096);
            self.sink = Some(sink);
            self.sink_target = Some(StreamFormat::new(target.sample_rate, target.channels));
            self.audio_format = Some(stream);
            self.ring = Arc::new(Mutex::new(SampleRing::new(capacity)));
        }
        let target = self.sink_target.unwrap_or(stream);
        self.resampler = Converter::new(
            stream.sample_rate,
            stream.channels,
            target.sample_rate,
            target.channels,
        );
    }

    /// Clear both rings and audio conversion state, re-arm the pacer at
    /// `position_ms` so decoding refills from `position - 50 ms`.
    fn reset_output(&mut self, position_ms: i64) {
        if let Some(sink) = &self.sink {
            sink.clear();
        }
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.resampler.reset();
        self.pacer.seek(position_ms);
        self.pending = None;
        self.current = None;
        self.last_pts = 0;
    }

    /// Pull the next frame that should be on screen for `position_ms`.
    fn advance_video(&mut self, position_ms: i64) -> bool {
        let Some(decoder) = self.video.clone() else {
            return false;
        };
        let mut presented = false;
        loop {
            if self.pending.is_none() {
                match decoder.borrow_mut().next_frame() {
                    Ok(Some(frame)) => self.pending = Some(frame),
                    Ok(None) => break,
                    Err(e) => {
                        diagnostic(format_args!("mpc-app: video decode failed: {e}"));
                        break;
                    }
                }
            }
            let pts = match self.pending.as_ref() {
                Some(f) if f.pts_ms != UNKNOWN_PTS_MS => f.pts_ms,
                Some(_) => self.last_pts + 33,
                None => break,
            };
            if pts > position_ms && self.current.is_some() {
                break;
            }
            let mut frame = self.pending.take().expect("pending is set");
            frame.pts_ms = pts;
            self.last_pts = pts;
            self.current = Some(frame);
            presented = true;
            if pts + 500 < position_ms {
                continue;
            }
            break;
        }
        presented
    }

    /// Decode audio frames paced by the playback clock, converting them to
    /// the sink's device format and queueing them in the app ring.
    fn pump_audio_decode(&mut self, position_ms: i64) {
        if self.player.state() != PlayState::Playing {
            return;
        }
        let Some(audio) = self.audio.clone() else {
            return;
        };
        for _ in 0..64 {
            let has_space = {
                let ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
                ring.space() > ring.capacity() / 2
            };
            match self.pacer.step(position_ms, has_space) {
                PaceAction::Emit(frame) => self.queue_decoded_audio(frame),
                PaceAction::Decode => match audio.borrow_mut().next_frame() {
                    Ok(Some(frame)) => self.pacer.push_frame(frame),
                    Ok(None) => self.pacer.mark_eof(),
                    Err(e) => {
                        diagnostic(format_args!("mpc-app: audio decode failed: {e}"));
                        self.pacer.mark_eof();
                    }
                },
                PaceAction::Wait | PaceAction::Eof => break,
            }
        }
    }

    fn queue_decoded_audio(&mut self, frame: AudioFrame) {
        let converted = self.resampler.process(&frame.samples);
        if converted.is_empty() {
            return;
        }
        let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        let accepted = ring.push(&converted);
        if accepted < converted.len() {
            diagnostic(format_args!(
                "mpc-app: audio ring overflow ({} of {} samples accepted)",
                accepted,
                converted.len()
            ));
        }
    }

    /// Move decoded audio from the ring into the device sink with the current
    /// volume/mute applied. Lossless: a partial sink accept leaves the unsent
    /// tail at the front of the ring for the next pump.
    fn pump_audio(&mut self) {
        let Some(sink) = &self.sink else { return };
        let vol = self.volume.load(Ordering::Relaxed);
        let muted = self.muted.load(Ordering::Relaxed) != 0;
        let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        pump_ring_into_sink(
            &mut ring,
            sink.as_ref(),
            &mut self.drain,
            &mut self.scaled,
            vol,
            muted,
        );
    }

    fn update_title(&mut self, now: i64) -> Option<String> {
        if self.last_title.elapsed().as_millis() < 400 {
            return None;
        }
        self.last_title = Instant::now();
        let pos = self.player.position_at(now);
        let dur = self
            .player
            .duration()
            .map(|d| d.format_hms())
            .unwrap_or_else(|| "--:--".into());
        let state = match self.player.state() {
            PlayState::Playing => "|>",
            PlayState::Paused => "||",
            PlayState::Ended | PlayState::Stopped => "[]",
            PlayState::Empty => "",
        };
        Some(format!(
            "{} MPC-HC Rust | {} | {} / {} | {:.2}x | vol {}{}{}",
            state,
            self.name,
            pos.format_hms(),
            dur,
            self.player.rate(),
            self.player.volume(),
            if self.player.is_muted() {
                " (muted)"
            } else {
                ""
            },
            self.subtitles.title_suffix(),
        ))
    }

    fn present(&mut self) -> Result<(), softbuffer::SoftBufferError> {
        let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else {
            return Ok(());
        };
        let _ = self.context.as_ref();
        let now = now_ms();
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        surface.resize(w, h)?;
        let mut buffer = surface.buffer_mut()?;
        let dw = size.width as usize;
        let dh = size.height as usize;
        let fullscreen = window.fullscreen().is_some();
        let chrome_visible = !fullscreen
            || self.osd.visible(now)
            || self.chrome.menu.is_open()
            || self.chrome.panel.is_open()
            || self.chrome.context.is_open();
        let layout = chrome::Layout::compute(dw, dh, fullscreen, chrome_visible);
        buffer.fill(0);
        let frame = self
            .current
            .as_ref()
            .filter(|f| f.width != 0 && f.height != 0 && layout.video.w > 0 && layout.video.h > 0);
        if let Some(frame) = frame {
            let sw = frame.width as usize;
            let sh = frame.height as usize;
            // Keep the decoded frame pristine so cue changes also work on held frames.
            let text = self.subtitles.text();
            let composited = (!text.is_empty()).then(|| {
                let mut copy = frame.clone();
                subtitle_render::draw_subtitle(&mut copy, text);
                copy
            });
            let rgba = &composited.as_ref().unwrap_or(frame).rgba;
            // Fit inside the video area preserving the video's aspect ratio
            // (letterbox for wide video, pillarbox for vertical video), or
            // stretch to fill the whole video area when the context menu's
            // Video Size / Aspect > Fill mode is active.
            let (ox, oy, tw, th) = if self.chrome.fill {
                (0, 0, layout.video.w, layout.video.h)
            } else {
                fit_rect(layout.video.w, layout.video.h, sw, sh)
            };
            let vx = layout.video.x;
            let vy = layout.video.y;
            for y in 0..th {
                let sy = (y * sh / th).min(sh - 1);
                let row_src = sy * sw * 4;
                let row_dst = (vy + oy + y) * dw + vx + ox;
                for x in 0..tw {
                    let sx = (x * sw / tw).min(sw - 1);
                    let i = row_src + sx * 4;
                    let (r, g, b) = (rgba[i], rgba[i + 1], rgba[i + 2]);
                    buffer[row_dst + x] = ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
                }
            }
        }
        let play_state = self.player.state();
        let position_ms = self.player.position_at(now).as_ms();
        let duration_ms = self.player.duration().map(TimeMs::as_ms);
        let volume = self.player.volume();
        let muted = self.player.is_muted();
        let rate = self.player.rate();
        let video_size = self.current.as_ref().map(|f| (f.width, f.height));
        let mut canvas = Canvas::new(&mut buffer, dw, dh);
        if play_state == PlayState::Empty {
            idle::draw(&mut canvas, window, layout.video);
        } else if self.playlist.visible {
            self.playlist.draw(&mut canvas, layout.video);
        }
        if chrome_visible {
            let view = chrome::ChromeView {
                layout: &layout,
                state: &self.chrome,
                favourites: self.favourites.items(),
                play_state,
                position_ms,
                duration_ms,
                volume,
                muted,
                rate,
                video_size,
                name: &self.name,
            };
            chrome::draw(&mut canvas, &view);
        }
        buffer.present()?;
        self.osd.note_drawn(now, chrome_visible && fullscreen);
        if !self.window_ready {
            self.window_ready = true;
            diagnostic(format_args!("window ready"));
        }
        if self.current.is_some() && !self.presented_video {
            self.presented_video = true;
            diagnostic(format_args!("first video frame presented"));
        }
        Ok(())
    }
}

/// Largest aspect-preserving rectangle (offset x, offset y, width, height) that
/// fits a `sw`x`sh` video inside a `dw`x`dh` window.
fn fit_rect(dw: usize, dh: usize, sw: usize, sh: usize) -> (usize, usize, usize, usize) {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return (0, 0, dw, dh);
    }
    let scale = f64::min(dw as f64 / sw as f64, dh as f64 / sh as f64);
    let tw = ((sw as f64 * scale).round() as usize).clamp(1, dw);
    let th = ((sh as f64 * scale).round() as usize).clamp(1, dh);
    ((dw - tw) / 2, (dh - th) / 2, tw, th)
}

/// What the sink was opened with; `description` is logged verbatim, e.g.
/// `48000 Hz, 2 ch, f32`.
struct SinkTarget {
    sample_rate: u32,
    channels: u16,
    description: String,
}

fn build_sink(rate: u32, channels: u16) -> (Box<dyn AudioSink>, SinkTarget) {
    #[cfg(any(windows, target_os = "linux"))]
    {
        match mpc_audio::cpal_sink::CpalSink::open(rate, channels) {
            Ok(sink) => {
                let config = sink.config();
                let target = SinkTarget {
                    sample_rate: config.sample_rate,
                    channels: config.channels,
                    description: config.to_string(),
                };
                return (Box::new(sink), target);
            }
            Err(e) => diagnostic(format_args!(
                "mpc-app: audio device unavailable ({e}); running silent"
            )),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = (rate, channels);
    (
        Box::new(NullSink::new()),
        SinkTarget {
            sample_rate: rate,
            channels,
            description: format!("{rate} Hz, {channels} ch, null"),
        },
    )
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(TITLE)
            .with_window_icon(Some(idle::icon()))
            .with_min_inner_size(LogicalSize::new(280.0, 120.0))
            .with_inner_size(LogicalSize::new(896.0, 504.0));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.fail(event_loop, format_args!("could not create window: {e}"));
                return;
            }
        };
        let context = match softbuffer::Context::new(window.clone()) {
            Ok(c) => c,
            Err(e) => {
                self.fail(
                    event_loop,
                    format_args!("could not create the present context: {e}"),
                );
                return;
            }
        };
        let surface = match softbuffer::Surface::new(&context, window.clone()) {
            Ok(s) => s,
            Err(e) => {
                self.fail(
                    event_loop,
                    format_args!("could not create the present surface: {e}"),
                );
                return;
            }
        };
        self.context = Some(context);
        self.surface = Some(surface);
        self.osd.reveal(now_ms());
        if self.chrome.settings.fullscreen_on_start {
            window.set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        }
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) => self.request_redraw(),
            // Winit delivers one event per file in a single drop. Open the batch together.
            WindowEvent::DroppedFile(path) => self.dropped.push(path),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => {
                let now = now_ms();
                self.osd.reveal(now);
                self.request_redraw();
                match code {
                    KeyCode::Escape => {
                        if self.chrome.panel.is_open() {
                            self.chrome.panel.close();
                            self.chrome.settings.persist();
                        } else if !self.chrome.context.escape() && !self.chrome.menu.escape() {
                            event_loop.exit();
                        }
                    }
                    KeyCode::KeyQ => event_loop.exit(),
                    KeyCode::Space => self.dispatch(Action::TogglePlay, now),
                    KeyCode::ArrowLeft => self.dispatch(Action::SeekRelative(-SEEK_STEP_MS), now),
                    KeyCode::ArrowRight => self.dispatch(Action::SeekRelative(SEEK_STEP_MS), now),
                    KeyCode::ArrowUp => self.change_volume(VOLUME_STEP),
                    KeyCode::ArrowDown => self.change_volume(-VOLUME_STEP),
                    KeyCode::KeyV => self.dispatch(Action::SubtitleToggle, now),
                    KeyCode::KeyC => self.dispatch(Action::SubtitleCycle, now),
                    KeyCode::KeyF => self.dispatch(Action::ToggleFullscreen, now),
                    KeyCode::KeyN => self.dispatch(Action::NextTrack, now),
                    KeyCode::KeyP => self.dispatch(Action::PreviousTrack, now),
                    KeyCode::KeyL => self.dispatch(Action::TogglePlaylist, now),
                    KeyCode::KeyO => self.dispatch(Action::OpenFile, now),
                    KeyCode::KeyM => self.dispatch(Action::ToggleMute, now),
                    KeyCode::KeyS => self.dispatch(Action::Stop, now),
                    _ => {}
                }
            }
            WindowEvent::KeyboardInput { .. } => {
                self.osd.reveal(now_ms());
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.present() {
                    self.fail(
                        event_loop,
                        format_args!("could not present the window: {e}"),
                    );
                }
            }
            event => self.pointer_event(event),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.exit_requested {
            event_loop.exit();
            return;
        }
        if !self.dropped.is_empty() {
            let paths = std::mem::take(&mut self.dropped);
            if let Err(e) = self.open_files(paths) {
                report_error(format_args!("{e}"));
            }
        }
        if self.player.state() == PlayState::Empty {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        event_loop.set_control_flow(ControlFlow::Poll);
        let now = now_ms();
        self.tick_pointer(now);
        let action = self.osd.tick(now);
        self.click_action(action, now);
        if !self.chrome.dragging_seek() {
            let state = self.player.state();
            self.player.tick(now);
            if state != PlayState::Ended && self.player.state() == PlayState::Ended {
                self.switch_track(Direction::Next);
            }
        }
        let now = now_ms();
        let pos = self.player.position_at(now).as_ms();
        self.pump_audio_decode(pos);
        self.pump_audio();
        let subtitle_changed = self.subtitles.update(pos);
        if self.advance_video(pos) || subtitle_changed || self.osd.needs_redraw(now) {
            self.request_redraw();
        }
        if let Some(title) = self.update_title(now) {
            if let Some(w) = &self.window {
                w.set_title(&title);
            }
        }
    }
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    diagnostic(format_args!("start args={args:?}"));
    if args.len() == 1 && args[0] == "--help" {
        println!("usage: mpc-app [media-file ...]");
        return;
    }
    let mut app = App::new();
    if let Err(e) = app.open_files(args.into_iter().map(PathBuf::from).collect()) {
        report_error(format_args!("{e}"));
        std::process::exit(1);
    }
    let event_loop = match EventLoop::new() {
        Ok(e) => e,
        Err(e) => {
            report_error(format_args!("event loop: {e}"));
            std::process::exit(1);
        }
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        report_error(format_args!("{e}"));
        std::process::exit(1);
    }
    if app.failed {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod fit_tests {
    use super::fit_rect;

    #[test]
    fn wide_video_fills_width_and_letterboxes() {
        assert_eq!(fit_rect(1280, 720, 1920, 1080), (0, 0, 1280, 720));
    }

    #[test]
    fn vertical_video_is_pillarboxed_not_stretched() {
        let (ox, oy, tw, th) = fit_rect(1280, 720, 1080, 1920);
        assert_eq!((ox, oy, tw, th), (437, 0, 405, 720));
    }

    #[test]
    fn square_video_centres_in_wide_window() {
        assert_eq!(fit_rect(1280, 720, 500, 500), (280, 0, 720, 720));
    }

    #[test]
    fn degenerate_sizes_do_not_panic() {
        assert_eq!(fit_rect(0, 0, 0, 0), (0, 0, 0, 0));
        assert_eq!(fit_rect(10, 0, 100, 100), (0, 0, 10, 0));
    }
}
