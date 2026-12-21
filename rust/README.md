# MPC-HC Rust — workspace

The Rust player workspace. Feature overview, screenshots, downloads and controls live in the
[top-level README](../Readme.md); Linux install notes are in [ZORIN.md](../ZORIN.md); the
parity audit against legacy MPC-HC is in [docs/parity-mpc-hc-rust.md](../docs/parity-mpc-hc-rust.md).

Status: **v0.9.0** — the Win32/win-winit player shell, FFmpeg software decode, CPAL audio,
classic chrome (menubar, seek strip, transport row, context menu, panels), subtitles,
updates and MSI/`.deb` packaging are implemented. Hardware decode, DVD/Blu-ray, network
inputs and persistent settings are still open.

## Layout

```
rust/
  Cargo.toml                 workspace (version = release version)
  crates/mpc-core/           shared types (TimeMs, REFERENCE_TIME conversion)
  crates/mpc-subtitle/       subtitle model + SRT / WebVTT / ASS-SSA / PGS parsers
  crates/mpc-media/          FFmpeg probe, software audio/video decode, seek,
                             embedded subtitle decode (mkv/mp4/mov)
  crates/mpc-audio/          CPAL sink, sample ring, live gain, format negotiation
  crates/mpc-app/            player binary: winit + softbuffer, chrome, menus,
                             panels, playlist, osd, update
  packaging/windows/         WiX MSI + smoke scripts
  scripts/                   Linux packaging helpers
```

## Milestones

| # | Milestone | State |
|---|-----------|-------|
| M0 | Scaffold: workspace, CI, `mpc-core` types, SRT parser | done |
| M1 | Subtitle engine: SRT, WebVTT, ASS/SSA, PGS bitmap, sidecars, OSD font | done (burn-in still simple) |
| M2 | Media core: FFmpeg decode, CPAL output, softbuffer present, clock/sync | done (software only) |
| M3 | Player shell: winit window, open/play/pause/stop/seek/volume, seek strip, OSD | done |
| M4 | Shell features: playlist, settings, hotkeys, fullscreen, aspect fit, context menu, themes | done |
| M5 | Processing parity: audio level, filters/shaders panels | audio done, filters/shaders panels open |
| M6 | Formats & inputs: DVD, Blu-ray, HTTP/RTSP, tuner | open |
| M7 | Packaging: MSI + `.deb`, associations, smoke tests, updater | done for MSI/`.deb`; thumbnailer/crash reporter open |

## Building

```sh
cd rust
cargo test --workspace
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
cargo build --release -p mpc-app
```

`mpc-media` links dynamically via `ffmpeg-next`. On Ubuntu install `ffmpeg`,
`libavcodec-dev`, `libavformat-dev`, `libavutil-dev`, `libswscale-dev`,
`libswresample-dev`, `pkg-config`, `libclang-dev`, plus `libasound2-dev` for CPAL.
On Windows use the pinned BtbN shared SDK from `.github/workflows/rust.yml`: point
`FFMPEG_DIR` at its root, add its `bin` to `PATH`, install LLVM/libclang for bindgen
and WiX for the MSI. Media tests generate an MP4 with the `ffmpeg` CLI, so it must be
on `PATH`.

Release workflows (`.github/workflows/{rust,windows-release,linux-release,linux-smoke}.yml`)
fail when the pushed tag does not equal `rust/Cargo.toml`'s version.

## Conventions

- No `unsafe` outside small FFI shims that carry a `// SAFETY:` comment.
- Errors as `Result<_, E>` with typed errors; no panics on file input.
- Time is `TimeMs` (ms); DirectShow `REFERENCE_TIME` (100 ns) only at FFI edges.
- UI chrome is drawn in `mpc-app/src/chrome.rs` (layout) — layout tests assert the
  geometry at 1280×720, 640×360 and 320×200.
