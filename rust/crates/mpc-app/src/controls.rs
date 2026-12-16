use std::sync::atomic::Ordering;

use mpc_core::TimeMs;
use mpc_player::PlayState;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::Fullscreen;

use crate::osd::{fraction_to_ms, MouseAction, SeekBar};
use crate::playlist::Direction;
use crate::{diagnostic, now_ms, App, VOLUME_STEP};

impl App {
    pub(super) fn toggle_playback(&mut self, now: i64) {
        if self.player.state() == PlayState::Empty {
            return;
        }
        let was_ended = self.player.state() == PlayState::Ended;
        match self.player.toggle(now) {
            Ok(()) => {
                if was_ended {
                    let position = self.player.position_at(now).as_ms();
                    self.reset_output(position);
                }
                if let Some(sink) = &self.sink {
                    sink.set_paused(self.player.state() != PlayState::Playing);
                }
            }
            Err(e) => diagnostic(format_args!("mpc-app: play/pause failed: {e}")),
        }
    }

    pub(super) fn fullscreen(&self) {
        if let Some(window) = &self.window {
            window.set_fullscreen(if window.fullscreen().is_some() {
                None
            } else {
                Some(Fullscreen::Borderless(None))
            });
        }
    }

    pub(super) fn change_volume(&mut self, delta: i32) {
        self.player.set_volume(self.player.volume() + delta);
        self.volume.store(self.player.volume(), Ordering::Relaxed);
    }

    pub(super) fn switch_track(&mut self, direction: Direction) {
        for i in self.playlist.candidates(direction) {
            let path = self.playlist.path(i).to_path_buf();
            match self.open_track(&path) {
                Ok(()) => {
                    self.playlist.select(i);
                    return;
                }
                Err(e) => diagnostic(format_args!("mpc-app: {e}")),
            }
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(super) fn pick_files(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let was_playing = self.player.state() == PlayState::Playing;
        if was_playing {
            self.toggle_playback(now_ms());
        }
        if let Some(paths) = rfd::FileDialog::new()
            .set_title("Open media files")
            .set_parent(window.as_ref())
            .pick_files()
        {
            if let Err(e) = self.open_files(paths) {
                crate::report_error(format_args!("{e}"));
            }
        }
        if was_playing && self.player.state() == PlayState::Paused {
            self.toggle_playback(now_ms());
        }
    }

    pub(super) fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    pub(super) fn mouse_action(&mut self, action: Option<MouseAction>, now: i64) {
        match action {
            Some(MouseAction::Seek(fraction)) => {
                if let Some(duration) = self.player.duration() {
                    self.seek_to(TimeMs(fraction_to_ms(fraction, duration.as_ms())), now);
                }
            }
            Some(MouseAction::Toggle) => self.toggle_playback(now),
            Some(MouseAction::Fullscreen) => self.fullscreen(),
            None => {}
        }
    }

    pub(super) fn pointer_event(&mut self, event: WindowEvent) {
        let now = now_ms();
        let bar = self.window.as_ref().and_then(|window| {
            self.player.duration().filter(|d| d.as_ms() > 0)?;
            let size = window.inner_size();
            SeekBar::new(size.width as usize, size.height as usize)
        });
        let action = match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.osd.motion((position.x, position.y), bar, now)
            }
            WindowEvent::CursorEntered { .. } => None,
            WindowEvent::CursorLeft { .. } => {
                self.osd.cursor_left();
                return;
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => match state {
                ElementState::Pressed => self.osd.press(bar, self.current.is_some(), now),
                ElementState::Released => self.osd.release(),
            },
            WindowEvent::MouseInput { .. } => None,
            WindowEvent::MouseWheel { delta, .. } => {
                let x11_legacy = matches!(delta, MouseScrollDelta::LineDelta(_, y) if y.abs() == 1.0)
                    && self.window.as_ref().is_some_and(|window| {
                        window.display_handle().is_ok_and(|display| {
                            matches!(
                                display.as_raw(),
                                RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_)
                            )
                        })
                    });
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(pos) => pos.y,
                };
                let direction = if y > 0.0 { 1 } else { -1 };
                if y != 0.0 && self.osd.wheel_step(direction, x11_legacy, now) {
                    self.change_volume(direction * VOLUME_STEP);
                }
                None
            }
            WindowEvent::Focused(false) => {
                self.osd.cancel_pointer();
                self.request_redraw();
                return;
            }
            _ => return,
        };
        self.osd.reveal(now);
        self.mouse_action(action, now);
        self.request_redraw();
    }
}
