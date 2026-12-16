//! MPC-HC Rust rewrite — player application.
//!
//! A single window that opens a media playlist, decodes video (FFmpeg
//! through `mpc-media`), plays its audio (cpal: WASAPI on Windows, ALSA on
//! Linux; null sink elsewhere) and shows the picture scaled to the window.
//!
//! Keys: Space play/pause · Left/Right seek ±5 s · Up/Down volume · M mute ·
//! V toggle subtitles · C cycle sidecars · F fullscreen · N/P next/previous ·
//! L playlist · Q/Esc close.
//!
//! Everything runs on the UI thread: the winit event loop ticks the
//! `mpc-player` state machine, pulls decoded audio into a `SampleRing` that the
//! audio callback drains, and advances video frames up to the clock position.

mod controls;
mod font;
mod osd;
mod playlist;

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mpc_audio::{apply_volume, AudioSink, NullSink, SampleRing};
use mpc_core::TimeMs;
use mpc_media::{AudioDecoder, StreamKind, VideoDecoder, VideoFrame, UNKNOWN_PTS_MS};
use mpc_player::{MediaSource, PlayState, Player, PlayerError};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

mod sidecars;
mod subtitle_render;

use font::Canvas;
use osd::Osd;
use playlist::{Direction, Playlist};

const SEEK_STEP_MS: i64 = 5_000;
const VOLUME_STEP: i32 = 5;
const RING_SAMPLES: usize = 48_000 * 2 * 2; // ~2 s of 48 kHz stereo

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

    player: Player<Source>,
    video: Option<Rc<RefCell<VideoDecoder>>>,
    audio: Option<Rc<RefCell<AudioDecoder>>>,
    pending: Option<VideoFrame>,
    current: Option<VideoFrame>,
    last_pts: i64,
    subtitles: sidecars::Sidecars,

    sink: Box<dyn AudioSink>,
    ring: Arc<Mutex<SampleRing>>,
    volume: Arc<AtomicI32>,
    muted: Arc<AtomicI32>,

    name: String,
    playlist: Playlist,
    osd: Osd,
    last_title: Instant,
    drain: Vec<f32>,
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
        })
    }
}

impl App {
    fn new(playlist: Playlist) -> Result<Self, mpc_media::MediaError> {
        let path = playlist.path(0);
        let source = Source::open(path)?;
        let video = source.video.clone();
        let audio = source.audio.clone();
        let ring = Arc::new(Mutex::new(SampleRing::new(RING_SAMPLES)));
        let volume = Arc::new(AtomicI32::new(100));
        let muted = Arc::new(AtomicI32::new(0));

        let sink = build_sink(48_000, 2);

        let mut player = Player::new();
        let subtitles = sidecars::Sidecars::new(path);
        player.open(source, now_ms());

        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());

        Ok(App {
            window: None,
            context: None,
            surface: None,
            player,
            video,
            audio,
            pending: None,
            current: None,
            last_pts: 0,
            subtitles,
            sink,
            ring,
            volume,
            muted,
            name,
            playlist,
            osd: Osd::default(),
            last_title: Instant::now() - Duration::from_secs(5),
            drain: vec![0.0; 4096],
        })
    }

    fn seek_relative(&mut self, delta_ms: i64) {
        let now = now_ms();
        let target = self
            .player
            .position_at(now)
            .as_ms()
            .saturating_add(delta_ms);
        self.seek_to(TimeMs(target), now);
    }

    fn seek_to(&mut self, target: TimeMs, now: i64) {
        match self.player.seek(target, now) {
            Ok(()) => {
                self.reset_output();
                self.last_pts = self.player.position_at(now).as_ms();
            }
            Err(e) => eprintln!("mpc-app: seek failed: {e}"),
        }
    }

    fn reset_output(&mut self) {
        self.sink.clear();
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).clear();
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
                        eprintln!("mpc-app: video decode failed: {e}");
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

    /// Decode audio frames into the ring whenever the device has drained it.
    fn pump_audio_decode(&mut self) {
        if self.player.state() != PlayState::Playing {
            return;
        }
        let Some(audio) = self.audio.clone() else {
            return;
        };
        for _ in 0..8 {
            let space = {
                let ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
                ring.space() > ring.capacity() / 2
            };
            if !space {
                break;
            }
            match audio.borrow_mut().next_frame() {
                Ok(Some(frame)) => {
                    let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = ring.push(&frame.samples);
                }
                Ok(None) => break,
                Err(e) => {
                    eprintln!("mpc-app: audio decode failed: {e}");
                    break;
                }
            }
        }
    }

    /// Move decoded audio from the ring into the device sink with the current
    /// volume/mute applied.
    fn pump_audio(&mut self) {
        loop {
            let n = {
                let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
                ring.pop_into(&mut self.drain)
            };
            if n == 0 {
                break;
            }
            let vol = self.volume.load(Ordering::Relaxed);
            let muted = self.muted.load(Ordering::Relaxed) != 0;
            apply_volume(&mut self.drain[..n], vol, muted);
            let accepted = self.sink.queue(&self.drain[..n]);
            if accepted < n {
                break;
            }
            if n < self.drain.len() {
                break;
            }
        }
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

    fn present(&mut self) {
        let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else {
            return;
        };
        let _ = self.context.as_ref();
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };
        let dw = size.width as usize;
        let dh = size.height as usize;
        if let Some(frame) = self
            .current
            .as_ref()
            .filter(|f| f.width != 0 && f.height != 0)
        {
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
            for y in 0..dh {
                let sy = y * sh / dh;
                let row_src = sy * sw * 4;
                let row_dst = y * dw;
                for x in 0..dw {
                    let sx = x * sw / dw;
                    let i = row_src + sx * 4;
                    let (r, g, b) = (rgba[i], rgba[i + 1], rgba[i + 2]);
                    buffer[row_dst + x] = ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
                }
            }
        } else {
            buffer.fill(0);
        }
        let now = now_ms();
        let mut canvas = Canvas::new(&mut buffer, dw, dh);
        self.playlist.draw(&mut canvas);
        self.osd.draw(
            &mut canvas,
            now,
            self.player.position_at(now).as_ms(),
            self.player.duration().map(TimeMs::as_ms),
        );
        let _ = buffer.present();
    }
}

fn build_sink(rate: u32, channels: u16) -> Box<dyn AudioSink> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        match mpc_audio::cpal_sink::CpalSink::open(rate, channels, RING_SAMPLES) {
            Ok(sink) => return Box::new(sink),
            Err(e) => eprintln!("mpc-app: audio device unavailable ({e}); running silent"),
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = (rate, channels);
    Box::new(NullSink::new())
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("MPC-HC Rust")
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("mpc-app: could not create window: {e}");
                event_loop.exit();
                return;
            }
        };
        let context = match softbuffer::Context::new(window.clone()) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("mpc-app: could not create the present context: {e}");
                event_loop.exit();
                return;
            }
        };
        let surface = match softbuffer::Surface::new(&context, window.clone()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("mpc-app: could not create the present surface: {e}");
                event_loop.exit();
                return;
            }
        };
        self.context = Some(context);
        self.surface = Some(surface);
        self.osd.reveal(now_ms());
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
                    KeyCode::Escape | KeyCode::KeyQ => event_loop.exit(),
                    KeyCode::Space => self.toggle_playback(now),
                    KeyCode::ArrowLeft => self.seek_relative(-SEEK_STEP_MS),
                    KeyCode::ArrowRight => self.seek_relative(SEEK_STEP_MS),
                    KeyCode::ArrowUp => self.change_volume(VOLUME_STEP),
                    KeyCode::ArrowDown => self.change_volume(-VOLUME_STEP),
                    KeyCode::KeyV => self.subtitles.toggle(),
                    KeyCode::KeyC => self.subtitles.cycle(),
                    KeyCode::KeyF => self.fullscreen(),
                    KeyCode::KeyN => self.switch_track(Direction::Next),
                    KeyCode::KeyP => self.switch_track(Direction::Previous),
                    KeyCode::KeyL => self.playlist.visible = !self.playlist.visible,
                    KeyCode::KeyM => {
                        self.player.toggle_mute();
                        self.muted
                            .store(i32::from(self.player.is_muted()), Ordering::Relaxed);
                    }
                    _ => {}
                }
            }
            WindowEvent::KeyboardInput { .. } => {
                self.osd.reveal(now_ms());
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => self.present(),
            event => self.pointer_event(event),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Poll);
        let now = now_ms();
        let action = self.osd.tick(now);
        self.mouse_action(action, now);
        if !self.osd.dragging() {
            let state = self.player.state();
            self.player.tick(now);
            if state != PlayState::Ended && self.player.state() == PlayState::Ended {
                self.switch_track(Direction::Next);
            }
        }
        let now = now_ms();
        let pos = self.player.position_at(now).as_ms();
        self.pump_audio_decode();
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
    let paths = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let Some(playlist) = Playlist::new(paths) else {
        eprintln!("usage: mpc-app <media-file> [media-file ...]");
        std::process::exit(2);
    };
    let path = playlist.path(0);
    if !path.is_file() {
        eprintln!("mpc-app: no such file: {}", path.display());
        std::process::exit(2);
    }
    let app = match App::new(playlist) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("mpc-app: {e}");
            std::process::exit(1);
        }
    };
    let event_loop = match EventLoop::new() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("mpc-app: event loop: {e}");
            std::process::exit(1);
        }
    };
    let mut app = app;
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("mpc-app: {e}");
        std::process::exit(1);
    }
}
