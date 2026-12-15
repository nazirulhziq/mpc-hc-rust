# MPC-HC → Rust rewrite (Windows)

Status: **M1 (in progress)** — SRT, WebVTT, and ASS/SSA dialogue parsers have tests.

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

Everything is Windows-only for the app; `mpc-core`/`mpc-subtitle` are OS-agnostic so
they are unit tested on Linux too.

## Conventions

- No `unsafe` outside small FFI shims that carry a `// SAFETY:` comment.
- Errors as `Result<_, E>` with typed errors, no panics on file input.
- Time is `TimeMs` (ms); DirectShow `REFERENCE_TIME` (100 ns) only at FFI edges.
- Keep the old C++ tree buildable while the Rust app is incomplete; the Rust app is a
  separate target until M7.
