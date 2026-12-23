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
mod icons;
mod idle;
mod mediainfo;
mod menu;
mod osd;
mod panel;
mod playlist;
mod text;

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
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

mod sidecars;
mod subtitle_render;
mod theme;
mod update;

use diagnostics::{report_error, write as diagnostic};
use menu::Action;
use osd::Osd;
use playlist::Playlist;
use text::Canvas;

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
    /// Video display size from the container probe, when the stream reports one.
    video_size: Option<(u32, u32)>,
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
    /// Live gain handle of the device sink (mute/volume applied per callback).
    sink_gain: Option<std::sync::Arc<mpc_audio::Gain>>,
    sink_target: Option<StreamFormat>,
    audio_format: Option<StreamFormat>,
    resampler: Converter,
    /// Speed-change resampler: keeps audio in step at rates other than 1x.
    speed: audio::SpeedResampler,
    pacer: AudioPacer,
    ring: Arc<Mutex<SampleRing>>,
    volume: Arc<AtomicI32>,
    muted: Arc<AtomicI32>,

    name: String,
    /// Human-readable media summary rows for the Properties panel.
    media_info: Vec<(String, String)>,
    current_path: Option<PathBuf>,
    /// Video display size of the current track, used by auto-fit.
    video_dims: Option<(u32, u32)>,
    /// `View → Auto-fit window to video` (in-memory, on by default).
    auto_fit: bool,
    /// A fit was requested before the window existed; apply it once it does.
    fit_pending: bool,
    /// After a seek the held frame is stale: let the first decoded frame at
    /// the new position replace it even if its pts is slightly ahead.
    seek_stale: bool,
    /// Pending GitHub update check (result arrives on this channel).
    update_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// Pending seamless update install (download + run installer).
    install_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// True once the startup check already popped the About panel.
    update_prompted: bool,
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
        let video_stream = info.streams.iter().find(|s| s.kind == StreamKind::Video);
        let video_idx = video_stream.map(|s| s.index);
        let video_size = video_stream.and_then(|s| match (s.width, s.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
            _ => None,
        });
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
            video_size,
        })
    }
}

impl App {
    fn new() -> Self {
        let chrome = chrome::Chrome::with_settings(panel::Settings::load());
        theme::set_theme(chrome.settings.theme);
        theme::set_accent(chrome.settings.accent);
        let mut player = Player::new();
        player.set_volume(chrome.settings.volume);
        let mut subtitles = sidecars::Sidecars::default();
        subtitles.set_enabled(chrome.settings.subtitles_visible);
        Self {
            window: None,
            context: None,
            surface: None,
            failed: false,
            window_ready: false,
            presented_video: false,
            player,
            video: None,
            audio: None,
            pending: None,
            current: None,
            last_pts: 0,
            subtitles,
            sink: None,
            sink_gain: None,
            sink_target: None,
            audio_format: None,
            resampler: Converter::new(48_000, 2, 48_000, 2),
            speed: audio::SpeedResampler::default(),
            pacer: AudioPacer::new(),
            ring: Arc::new(Mutex::new(SampleRing::new(RING_SAMPLES))),
            volume: Arc::new(AtomicI32::new(chrome.settings.volume)),
            muted: Arc::new(AtomicI32::new(0)),
            name: String::new(),
            media_info: Vec::new(),
            current_path: None,
            video_dims: None,
            auto_fit: true,
            fit_pending: false,
            seek_stale: false,
            update_rx: None,
            install_rx: None,
            update_prompted: false,
            favourites: favourites::Favourites::load_default(),
            playlist: Playlist::default(),
            dropped: Vec::new(),
            osd: Osd::default(),
            chrome,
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
        // Container metadata first, decoded first frame as the fallback.
        let video_dims = source.video_size.or_else(|| {
            video
                .as_ref()
                .filter(|f| f.width > 0 && f.height > 0)
                .map(|f| (f.width, f.height))
        });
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
        self.media_info = mediainfo::describe(path);
        self.subtitles = sidecars::Sidecars::new(path);
        self.subtitles
            .set_enabled(self.chrome.settings.subtitles_visible);
        self.player.open(source, now_ms());
        self.current_path = Some(path.to_path_buf());
        self.video_dims = video_dims;
        self.fit_window_to_video();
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

    /// Resize the window to the current video's aspect ratio (windowed mode
    /// only) so a vertical clip gets a tall window with no pillarbox. Does
    /// nothing when auto-fit is off or the track has no video; if the window
    /// does not exist yet the request is remembered for `resumed`.
    pub(crate) fn fit_window_to_video(&mut self) {
        if !self.auto_fit {
            return;
        }
        let Some((vw, vh)) = self.video_dims else {
            return;
        };
        let Some(window) = self.window.clone() else {
            self.fit_pending = true;
            return;
        };
        if window.fullscreen().is_some() {
            return;
        }
        let (avail_w, avail_h) = monitor_work_area(&window);
        let chrome_h = windowed_chrome_height(&window, self.chrome.settings.show_status);
        let (w, h) = window_for_aspect(vw, vh, avail_w, avail_h, chrome_h);
        let _ = window.request_inner_size(LogicalSize::new(w as f64, h as f64));
        // Moving the window is on us: a bigger inner size grows from the old
        // top-left corner and would push the status bar under the taskbar.
        let (mon_w, mon_h) = monitor_logical_size(&window);
        let (x, y) = window_origin(mon_w, mon_h, w, h);
        window.set_outer_position(LogicalPosition::new(x as f64, y as f64));
        self.fit_pending = false;
    }

    /// Flip `View → Auto-fit window to video`; turning it back on re-fits the
    /// current video immediately.
    pub(crate) fn toggle_auto_fit(&mut self) {
        self.auto_fit = !self.auto_fit;
        if self.auto_fit {
            self.fit_window_to_video();
        }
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
                // Keep showing the pre-seek frame (no black flash) until the
                // decoder delivers the frame at the new position.
                self.seek_stale = true;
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
            self.sink_gain = None;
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
            self.sink_gain = sink.gain();
            if let Some(g) = &self.sink_gain {
                g.volume
                    .store(self.volume.load(Ordering::Relaxed), Ordering::Relaxed);
                g.muted
                    .store(self.muted.load(Ordering::Relaxed), Ordering::Relaxed);
            }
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
        // `current` is intentionally kept: holding the old frame while the
        // decoder repositions avoids the black flash during seeks.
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
            if pts > position_ms && self.current.is_some() && !self.seek_stale {
                break;
            }
            let mut frame = self.pending.take().expect("pending is set");
            frame.pts_ms = pts;
            self.last_pts = pts;
            if frame.width != 0 && frame.height != 0 {
                let dims = (frame.width, frame.height);
                if self.video_dims != Some(dims) {
                    self.video_dims = Some(dims);
                    // Probe dims can differ from the decoded frame (rotation /
                    // anamorphic): refit the window to the real picture so no
                    // letterbox or pillarbox remains.
                    self.fit_pending = self.auto_fit;
                }
            }
            self.current = Some(frame);
            self.seek_stale = false;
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
        // At speeds other than 1x the clock drains the ring faster/slower; the
        // samples themselves must be compressed/stretched to match.
        let channels = self
            .audio_format
            .map(|f| f.channels as usize)
            .unwrap_or(frame.channels as usize);
        let converted = self.speed.process(&converted, channels, self.player.rate());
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
        // Volume / mute are applied in the device callback (CpalSink::gain), so
        // a mute click is audible immediately; nothing is attenuated here.
        let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        pump_ring_into_sink(
            &mut ring,
            sink.as_ref(),
            &mut self.drain,
            &mut self.scaled,
            100,
            false,
        );
    }

    fn update_title(&mut self, _now: i64) -> Option<String> {
        if self.last_title.elapsed().as_millis() < 400 {
            return None;
        }
        self.last_title = Instant::now();
        let title = if self.name.is_empty() {
            "MPC-HC Rust".to_string()
        } else {
            self.name.clone()
        };
        Some(title)
    }

    /// Kick off a background GitHub release check (no-op while one is running).
    pub(crate) fn start_update_check(&mut self) {
        if self.update_rx.is_some() {
            return;
        }
        self.chrome.update = update::State::Checking;
        self.update_rx = Some(update::spawn_check());
        self.request_redraw();
    }

    /// Seamless update: download the installer for the newest release and
    /// launch it. The app exits on Windows once the installer is running so
    /// msiexec can replace the binaries.
    pub(crate) fn start_update_install(&mut self, tag: String) {
        if self.install_rx.is_some() || self.update_rx.is_some() {
            return;
        }
        self.chrome.update = update::State::Installing(tag);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(update::download_and_install());
        });
        self.install_rx = Some(rx);
        self.request_redraw();
    }

    fn poll_install(&mut self) -> bool {
        let Some(rx) = &self.install_rx else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(name)) => {
                self.install_rx = None;
                diagnostic(format_args!("mpc-app: update installer started ({name})"));
                self.chrome.update = update::State::UpToDate;
                #[cfg(windows)]
                {
                    self.exit_requested = true;
                }
                self.request_redraw();
                false
            }
            Ok(Err(e)) => {
                self.install_rx = None;
                diagnostic(format_args!("mpc-app: update install failed: {e}"));
                self.chrome.update = update::State::Failed(e);
                self.request_redraw();
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.install_rx = None;
                false
            }
        }
    }

    /// Drain the background update check. Returns true while one is pending.
    fn poll_update(&mut self) -> bool {
        let installing = self.poll_install();
        let Some(rx) = &self.update_rx else {
            return installing;
        };
        match rx.try_recv() {
            Ok(Ok(tag)) => {
                self.update_rx = None;
                if update::is_newer(update::CURRENT, &tag) {
                    self.chrome.update = update::State::Available(tag.clone());
                    if self.chrome.settings.auto_update && !self.update_prompted {
                        self.update_prompted = true;
                        self.chrome.panel.open(crate::panel::PanelKind::About);
                    }
                    self.request_redraw();
                } else {
                    self.chrome.update = update::State::UpToDate;
                    self.request_redraw();
                }
                false
            }
            Ok(Err(e)) => {
                self.update_rx = None;
                diagnostic(format_args!("mpc-app: update check failed: {e}"));
                self.chrome.update = update::State::Failed(e);
                self.request_redraw();
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.update_rx = None;
                false
            }
        }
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
        let layout = chrome::Layout::compute(
            dw,
            dh,
            fullscreen,
            chrome_visible,
            self.chrome.settings.show_status,
        );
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
                media_info: &self.media_info,
                play_state,
                position_ms,
                duration_ms,
                volume,
                muted,
                rate,
                video_size,
                name: &self.name,
                now_ms: now,
            };
            chrome::draw(&mut canvas, &view);
        }
        buffer.present()?;
        self.osd.note_drawn(now, chrome_visible && fullscreen);
        if !self.window_ready {
            self.window_ready = true;
            text::set_ui_scale(window.scale_factor() as f32);
            diagnostic(format_args!("window ready"));
            if self.chrome.settings.auto_update {
                self.start_update_check();
            }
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

/// Minimum inner window size (logical px) the aspect fit never goes below.
const MIN_INNER_W: u32 = 320;
const MIN_INNER_H: u32 = 240;
/// Fraction of the monitor work area the auto-fit video height aims for.
const FIT_WORK_FRACTION: f64 = 0.90;

/// Inner window size (width, height) whose video area has the aspect ratio of
/// a `vw`x`vh` video, so a 9:16 clip opens as a tall window with no side bars
/// (classic MPC-HC auto-zoom). The video height targets 90% of the work area
/// left after the window's chrome bars (`avail_h - chrome_h`); when the video
/// is wider than the monitor it is clamped by `avail_w` instead. The window
/// height adds `chrome_h` back because the bars are stacked above and below
/// the picture. Whole logical pixels, aspect kept within half a pixel, and
/// never smaller than 320x240 inner.
fn window_for_aspect(vw: u32, vh: u32, avail_w: u32, avail_h: u32, chrome_h: u32) -> (u32, u32) {
    let min = (MIN_INNER_W, MIN_INNER_H);
    if vw == 0 || vh == 0 || avail_w == 0 {
        return min;
    }
    let work_h = avail_h.saturating_sub(chrome_h);
    if work_h == 0 {
        return min;
    }
    let mut th = ((work_h as f64) * FIT_WORK_FRACTION).round().max(1.0);
    let mut tw = (th * vw as f64 / vh as f64).round().max(1.0);
    if tw > avail_w as f64 {
        tw = avail_w as f64;
        th = (tw * vh as f64 / vw as f64).round().max(1.0);
    }
    let w = (tw.min(u32::MAX as f64) as u32).max(MIN_INNER_W);
    let h = ((th + chrome_h as f64).min(u32::MAX as f64) as u32).max(MIN_INNER_H);
    (w, h)
}

/// Logical work area of the window's current monitor: the monitor's physical
/// size divided by its scale factor, minus a fixed allowance for the taskbar
/// and the OS window frame (`winit` does not expose the work area, so this is
/// the closest approximation that works on both Windows and Linux).
fn monitor_work_area(window: &Window) -> (u32, u32) {
    /// Taskbar (~48 logical px on Windows) plus the titlebar/frame (~31 px).
    const TASKBAR_ALLOWANCE: u32 = 80;
    let monitor = window
        .current_monitor()
        .or_else(|| window.primary_monitor());
    let Some(monitor) = monitor else {
        return (1280, 720 - TASKBAR_ALLOWANCE);
    };
    let size = monitor.size();
    let scale = monitor.scale_factor();
    let w = (size.width as f64 / scale).floor();
    let h = ((size.height as f64 / scale).floor() - TASKBAR_ALLOWANCE as f64).max(0.0);
    (
        (w.max(MIN_INNER_W as f64)) as u32,
        (h.max(MIN_INNER_H as f64)) as u32,
    )
}

/// Monitor size in logical px (0,0 fallback when no monitor is known).
fn monitor_logical_size(window: &Window) -> (u32, u32) {
    let monitor = window
        .current_monitor()
        .or_else(|| window.primary_monitor());
    let Some(monitor) = monitor else {
        return (1280, 720);
    };
    let size = monitor.size();
    let scale = monitor.scale_factor();
    (
        (size.width as f64 / scale).floor().max(1.0) as u32,
        (size.height as f64 / scale).floor().max(1.0) as u32,
    )
}

/// Logical-px allowance for the OS window frame: borders + title bar.
const FRAME_W: u32 = 16;
const FRAME_H: u32 = 31;
/// Taskbar height assumed when centring (Windows default with one row).
const TASKBAR_H: u32 = 48;
/// Gap kept between the window frame and the monitor edges.
const SCREEN_MARGIN: i32 = 8;

/// Top-left outer position that centres an `inner_w`x`inner_h` window above the
/// taskbar, accounting for the OS frame. Clamped so the window (frame included)
/// never spills off the screen or under the taskbar.
fn window_origin(mon_w: u32, mon_h: u32, inner_w: u32, inner_h: u32) -> (i32, i32) {
    let outer_w = inner_w + FRAME_W;
    let outer_h = inner_h + FRAME_H;
    let work_w = mon_w.saturating_sub(SCREEN_MARGIN as u32 * 2);
    let work_h = mon_h
        .saturating_sub(TASKBAR_H)
        .saturating_sub(SCREEN_MARGIN as u32 * 2);
    let x = if outer_w >= work_w {
        SCREEN_MARGIN
    } else {
        SCREEN_MARGIN + (work_w - outer_w) as i32 / 2
    };
    let y = if outer_h >= work_h {
        SCREEN_MARGIN
    } else {
        SCREEN_MARGIN + (work_h - outer_h) as i32 / 2
    };
    (x, y)
}

/// Height in logical px of the windowed chrome bars (menu + toolbar + status)
/// for the window's current size, derived from `Layout::compute` so it tracks
/// the layout rules; falls back to a 1280x720 measurement before the window
/// has a non-zero size. `inner_size` is physical px, so it is divided by the
/// scale factor first: the fit works in logical pixels end to end.
fn windowed_chrome_height(window: &Window, show_status: bool) -> u32 {
    let size = window.inner_size();
    let scale = window.scale_factor();
    let (w, h) = if size.width == 0 || size.height == 0 {
        (1280, 720)
    } else {
        (
            (size.width as f64 / scale).round() as usize,
            (size.height as f64 / scale).round() as usize,
        )
    };
    let layout = chrome::Layout::compute(w, h, false, true, show_status);
    h.saturating_sub(layout.video.h) as u32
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
            .with_min_inner_size(LogicalSize::new(300.0, 200.0))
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
        // A file opened before the window existed (startup args, drop) fits now.
        self.fit_window_to_video();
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
                // Drive the pipeline here too: on Windows the live resize loop
                // delivers WM_PAINT without running about_to_wait, so ticking
                // only there freezes the picture while the audio keeps going.
                if self.player.state() != PlayState::Empty {
                    let now = now_ms();
                    let pos = self.player.position_at(now).as_ms();
                    self.pump_audio_decode(pos);
                    self.pump_audio();
                    let _ = self.advance_video(pos);
                    let _ = self.subtitles.update(pos);
                }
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

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if !self.failed && self.window_ready && self.chrome.settings != panel::Settings::load() {
            self.chrome.settings.persist();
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
        if self.fit_pending {
            self.fit_window_to_video();
        }
        let checking = self.poll_update();
        if self.player.state() == PlayState::Empty {
            event_loop.set_control_flow(if checking {
                ControlFlow::Poll
            } else {
                ControlFlow::Wait
            });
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
                // End of media: hold the last frame and stay ended. No auto-next
                // and no replay — the user presses Play (or picks a playlist
                // item) to start again.
                if let Some(sink) = &self.sink {
                    sink.set_paused(true);
                }
                self.request_redraw();
            }
        }
        let now = now_ms();
        let pos = self.player.position_at(now).as_ms();
        self.pump_audio_decode(pos);
        self.pump_audio();
        let subtitle_changed = self.subtitles.update(pos);
        let flash_active = self
            .chrome
            .flash
            .is_some_and(|f| now - f.at_ms < chrome::FLASH_MS);
        if flash_active
            && self
                .chrome
                .flash
                .is_some_and(|f| now - f.at_ms >= chrome::FLASH_MS)
        {
            self.chrome.flash = None;
        }
        if self.advance_video(pos) || subtitle_changed || self.osd.needs_redraw(now) || flash_active
        {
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

#[cfg(test)]
mod aspect_tests {
    use super::{window_for_aspect, MIN_INNER_H, MIN_INNER_W};

    /// 1080p work area minus an 80 px taskbar/frame allowance, 82 px chrome.
    const WORK_W: u32 = 1920;
    const WORK_H: u32 = 1080;
    const CHROME: u32 = 82;

    fn check(vw: u32, vh: u32, avail_w: u32, avail_h: u32, chrome_h: u32) -> (u32, u32) {
        let (w, h) = window_for_aspect(vw, vh, avail_w, avail_h, chrome_h);
        assert!(
            w >= MIN_INNER_W && h >= MIN_INNER_H,
            "{w}x{h} below minimum"
        );
        let video_h = h as f64 - chrome_h as f64;
        let ideal_w = video_h * vw as f64 / vh as f64;
        assert!(
            (w as f64 - ideal_w).abs() <= 1.0 || w == MIN_INNER_W || h == MIN_INNER_H,
            "{vw}x{vh}: window {w}x{h} aspect off by {} px",
            (w as f64 - ideal_w).abs()
        );
        (w, h)
    }

    #[test]
    fn vertical_1080x1920_opens_tall_with_no_pillarbox() {
        let (w, h) = check(1080, 1920, WORK_W, WORK_H, CHROME);
        assert_eq!((w, h), (505, 980));
        assert!(h > w, "vertical video must get a tall window");
        let ratio = w as f64 / (h - CHROME) as f64;
        assert!((ratio - 1080.0 / 1920.0).abs() < 0.001, "ratio {ratio}");
    }

    #[test]
    fn landscape_1920x1080_fills_ninety_percent() {
        assert_eq!(check(1920, 1080, WORK_W, WORK_H, CHROME), (1596, 980));
    }

    #[test]
    fn four_by_three_1440x1080() {
        assert_eq!(check(1440, 1080, WORK_W, WORK_H, CHROME), (1197, 980));
    }

    #[test]
    fn uhd_3840x2160_matches_1080p() {
        assert_eq!(check(3840, 2160, WORK_W, WORK_H, CHROME), (1596, 980));
    }

    #[test]
    fn tiny_256x144_scales_up_to_work_area() {
        assert_eq!(check(256, 144, WORK_W, WORK_H, CHROME), (1596, 980));
    }

    #[test]
    fn ultrawide_is_clamped_by_width() {
        // 21:9 at 90% height would be 2133 px wide; clamp to the work width.
        let (w, h) = check(2560, 1080, WORK_W, WORK_H, CHROME);
        assert_eq!((w, h), (1920, 892));
        assert!(w <= WORK_W && h <= WORK_H);
    }

    #[test]
    fn absurd_sizes_clamp_without_overflow() {
        // Square and huge: fits the nominal 90% of work height, still sane.
        let (w, h) = check(u32::MAX, u32::MAX, u32::MAX, u32::MAX, 80);
        assert!(w >= MIN_INNER_W && h >= MIN_INNER_H);
        // Ultra-wide extreme: clamped by the work width, height collapses to
        // the inner minimum.
        let (w, h) = check(u32::MAX, 1, WORK_W, WORK_H, CHROME);
        assert_eq!((w, h), (WORK_W, MIN_INNER_H));
        // Ultra-tall extreme: width collapses to the inner minimum.
        let (w, h) = check(1, u32::MAX, WORK_W, WORK_H, CHROME);
        assert_eq!((w, h), (MIN_INNER_W, 980));
    }

    #[test]
    fn degenerate_zero_sizes_fall_back_to_minimum() {
        let min = (MIN_INNER_W, MIN_INNER_H);
        assert_eq!(window_for_aspect(0, 0, WORK_W, WORK_H, CHROME), min);
        assert_eq!(window_for_aspect(1920, 0, WORK_W, WORK_H, CHROME), min);
        assert_eq!(window_for_aspect(0, 1080, WORK_W, WORK_H, CHROME), min);
        assert_eq!(window_for_aspect(1920, 1080, 0, WORK_H, CHROME), min);
        assert_eq!(window_for_aspect(1920, 1080, WORK_W, 0, CHROME), min);
        assert_eq!(window_for_aspect(1920, 1080, WORK_W, 40, CHROME), min);
    }

    #[test]
    fn fitted_window_width_is_valid_for_fit_rect() {
        // The auto-fitted video area leaves no bars: fit_rect is a no-op box.
        let (w, h) = window_for_aspect(1080, 1920, WORK_W, WORK_H, CHROME);
        let video = (w, h - CHROME);
        assert!(video.0 > 0 && video.1 > 0);
        let ratio_video = video.0 as f64 / video.1 as f64;
        assert!((ratio_video - 0.5625).abs() < 0.002);
    }
}

#[cfg(test)]
mod origin_tests {
    use super::window_origin;

    #[test]
    fn fitted_window_stays_above_the_taskbar() {
        // 16:9 clip fitted on a 1024x768 monitor: inner 889x632.
        let (x, y) = window_origin(1024, 768, 889, 632);
        assert!(x >= 0 && y >= 0, "origin off screen: {x},{y}");
        assert!(x + (889 + 16) <= 1024, "window spills right: x={x}");
        assert!(
            y + (632 + 31) <= 768 - 48,
            "window spills under taskbar: y={y}"
        );
    }

    #[test]
    fn tall_window_is_centred_horizontally_and_clamped_vertically() {
        let (x, y) = window_origin(1920, 1080, 360, 760);
        assert_eq!(x, 8 + (1920 - 16 - 376) / 2);
        assert_eq!(y, 8 + (1080 - 48 - 16 - 791) / 2);
    }

    #[test]
    fn oversize_window_keeps_the_margin() {
        let (x, y) = window_origin(800, 600, 2000, 1500);
        assert_eq!((x, y), (8, 8));
    }
}
