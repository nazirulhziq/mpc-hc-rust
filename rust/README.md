# MPC-HC → Rust rewrite (Windows)

Status: **M1, M2 and M5 subtitles in progress** — subtitle parser tests, FFmpeg software probing, decoding, and seeking, plus embedded container subtitle decoding (mkv/mp4/mov).

Target: a Rust-only Media Player Classic – Home Cinema for **Windows**, replacing the
C++/Win32/DirectShow implementation in this repository. GPL-2.0-or-later, same as MPC-HC.

Why a rewrite and not a port: the existing tree is 200,649 lines of C++ (594 `.cpp`
files) built on MFC, Win32 and DirectShow/EVR. `rust-anything` has no C++ adapter and
cannot record a Windows-only `mpc-hc.exe` on this Linux box, so there is no
unit-by-unit verification: each new Rust unit is instead gated by its own tests
(`cargo test`, `clippy -D warnings`, `fmt --check` in `.github/workflows/rust.yml`).

## Layout

```
rust/
  Cargo.toml                 workspace
  crates/mpc-core/           shared types (TimeMs, REFERENCE_TIME conversion)
  crates/mpc-subtitle/       subtitle model + parsers (SRT, WebVTT, ASS/SSA dialogue)
  crates/mpc-media/          FFmpeg probe + software audio/video decode and seek + embedded subtitle decode (mkv/mp4/mov)
  crates/…                   added per milestone below
```

## Milestones

| # | Milestone | What ships | Gate |
|---|-----------|------------|------|
| M0 | Scaffold | workspace, CI (windows-latest + ubuntu), `mpc-core` time types, SRT parser | `cargo test --workspace` green on both OS in CI |
| M1 | Subtitle engine | SRT complete, WebVTT, ASS/SSA (dialogue + styles subset), PGS/SUP bitmap, libass-compatible layout, OSD font | golden-image tests vs libass/known renders |
| M2 | Media core | FFmpeg decode (audio+video), WASAPI audio out, D3D11 swapchain present, clock/sync | play a sample file end-to-end on a Windows runner |
| M3 | Player shell | main window (win32 via `windows` crate), open/pause/seek/speed, timeline + OSD, chapters | manual smoke + screenshot in CI |
| M4 | Shell features | playlist, settings, hotkeys, fullscreen, aspect ratio, zoom/pan&scan, multi-monitor | UI tests / smoke |
| M5 | Processing parity | audio switcher/normalise, ffmpeg filter graph (brightness/contrast/hue), shaders | filter unit tests |
| M6 | Formats & inputs | DVD (libdvdnav/read), Blu-ray (libbluray), HTTP/RTSP, TV tuner | per-format playback tests |
| M7 | Packaging | MSI installer, file associations, thumbnailer, crash reporter, updater | MSI built in CI, install smoke |

## Linux / Zorin OS

The x86-64 `mpc-app` MVP also runs on Linux. Zorin OS 17 uses Ubuntu 22.04
as its base; Zorin OS 18 uses Ubuntu 24.04. The Linux smoke workflow installs
the `.deb` and checks playback under Xvfb on both Ubuntu bases. See
[ZORIN.md](../ZORIN.md) for `.deb` and tarball install commands, runtime
dependencies, and keyboard controls. Playback controls are keyboard-only;
the app does not render subtitles yet.

## Launching the player

Start `mpc-app` with no arguments to open the idle window. Drop files onto it,
press **O** to pick files, or pass paths on the command line. Multiple paths form
a playlist. Linux uses the desktop file chooser portal (with a Zenity fallback).
On Linux, drag and drop works on X11/XWayland. On native Wayland, press **O**
or run `env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET mpc-app` to use XWayland.
On Windows, release builds open without a console. Startup failures show a
message box and are logged to `%LOCALAPPDATA%\mpc-app\mpc-app.log`.

## FFmpeg development dependencies

`mpc-media` links dynamically via `ffmpeg-next`. On Ubuntu, install `ffmpeg`,
`libavcodec-dev`, `libavformat-dev`, `libavutil-dev`, `libswscale-dev`,
`libswresample-dev`, `pkg-config`, and `libclang-dev`. On Windows, use the pinned
BtbN shared SDK in `.github/workflows/rust.yml`: point `FFMPEG_DIR` at its root,
add its `bin` directory to `PATH`, and install LLVM/libclang for bindgen. Run
`cargo test --workspace` from `rust/`. Media tests generate an MP4 with the CLI;
CI treats a missing `ffmpeg` executable as a failure.

This crate handles local files and software decode only. Each decoder owns a
separate demuxer. No hardware decode, audio output, or video presentation yet.

## Conventions

- No `unsafe` outside small FFI shims that carry a `// SAFETY:` comment.
- Errors as `Result<_, E>` with typed errors, no panics on file input.
- Time is `TimeMs` (ms); DirectShow `REFERENCE_TIME` (100 ns) only at FFI edges.
- Keep the old C++ tree buildable while the Rust app is incomplete; the Rust app is a
  separate target until M7.
