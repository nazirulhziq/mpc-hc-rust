# MPC-HC Rust

A **Rust rewrite of Media Player Classic – Home Cinema** for Windows and Linux
(Zorin OS / Ubuntu). Same player, same classic chrome, same muscle memory — rewritten
from scratch in Rust on winit + softbuffer + FFmpeg + CPAL.

Current release: **v0.9.0** — see [Releases](https://github.com/nazirulhziq/mpc-hc-rust/releases).

![MPC-HC Rust playing a clip on Windows](docs/images/player-windows.png)

GPL-2.0-or-later (`rust/Cargo.toml`). The upstream C++ tree is still in this repository
(`src/`, `include/`, `lib/`, GPL-3.0 per `COPYING.txt`) as the reference for behaviour; the
Rust app lives in [`rust/`](rust/) and is what ships.

## Download

| Platform | Package |
| --- | --- |
| Windows (x64) | `mpc-app_<version>_x64_en-US.msi` (installer, file associations) or `mpc-app-windows-x64.zip` (portable) |
| Linux (x64) | `mpc-app_<version>_amd64.deb` or `mpc-app-linux-x64.tar.gz` (portable) |

FFmpeg shared libraries are bundled — no system FFmpeg, no Rust toolchain needed.
Linux install and runtime dependencies: see [ZORIN.md](ZORIN.md).

## What it does

**Chrome — classic MPC-HC layout**

- Menu bar: `File · View · Play · Navigate · Favourites · Subtitle · Options · Help`,
  dropdowns with hover highlight. When the window is narrow the titles compact to
  `File · View · Play · Nav · Fav · Sub · Opt · Help` and padding shrinks, so nothing
  overlaps while resizing. Hit targets always match the drawn labels.
- Thin **seek strip** above the transport row: progress track, knob, `mm:ss / mm:ss`
  readout. Hovering the *track* shows a time bubble at the cursor position and a marker
  on the bar; hovering the volume slider does not.
- Transport row underneath: `play · pause · stop · |◀ prev · ◀◀ slower · ▶▶ faster · ▶| next · step`,
  then the volume icon + slider and fullscreen on the right. The double-arrow buttons step the
  playback speed down/up (0.25x · 0.5x · 0.75x · 1x · 1.25x · 1.5x · 2x · 3x · 4x ladder, audio resampled to match, badge `Speed 1.50x`
  in the video corner; jumps of 5/10/30 s live in `Navigate`). No open-folder button in the
  toolbar — use `File → Open` or **O**.
- The active transport state is highlighted (pause glows while playing, play glows while
  paused); clicking the video shows a translucent **ghost play/pause disc** that fades out.
- Volume: **one** speaker icon on the slider head that doubles as the mute toggle
  (mute = speaker with ×); arcs follow the level (3 / 2 / 1 / 0).
- Title bar shows just the media name (`clip.mp4`) or `MPC-HC Rust` when idle.
- Fonts: Inter TTF rasterised through `ab_glyph`, sized in system-DPI-scaled units so the
  UI follows Windows/Linux display scaling.
- Status bar ("stats for nerds") is **hidden by default**; enable it in
  `Options → Settings → Show status bar (stats)`.
- Settings persist across restarts (`settings.conf` next to the favourites store):
  volume, theme, accent, status bar, subtitles, auto-update, fullscreen-on-start.
- Right-click context menu on the video (play/pause, stop, seek, fullscreen, subtitle,
  properties, …).
- Menus follow the classic grouping: `File` (open, properties, close), `View` (status bar,
  playlist, fullscreen, on top, auto-fit/stretch, half/normal/double size), `Play`
  (transport, step, speed, volume, mute), `Navigate`, `Favourites`, `Subtitle`,
  `Options` (settings, properties, theme picks), `Help` (about, check for updates).
- `Properties` shows the container, file size, media length, created date, video stream
  (codec · resolution · fps), audio stream (codec · sample rate · layout), stream counts,
  plus live state/position/speed/volume.
- Appearance: `Options → Settings` — dark / mid / light / midnight themes, five accent
  colours, and the app icon picker.

**Playback**

- FFmpeg software decode for video and audio, one demuxer per stream; seeking keeps the
  last decoded frame on screen until the next one is ready (no black flash).
- Clock-paced audio output through CPAL (WASAPI on Windows, ALSA/Pulse on Linux) with a
  look-ahead ring buffer, stream-rate/format detection, and lossless integer ring.
- **Volume and mute are applied live in the audio callback** with a ~20 ms ramp — the
  click lands on the next audio buffer instead of waiting for queued samples to drain.
- Window auto-fits the video's true aspect ratio on open (and re-fits to the actual decoded
  frame, so rotated/anamorphic clips don't keep letterbox/pillarbox bars), re-centres itself
  above the taskbar, and keeps decoding during live resize — the picture keeps moving while
  you drag the border. Minimum window size is 300×200.
- Vertical, square and ultrawide clips are fitted, never zoomed/cropped.
- Playlist, fullscreen, chapters, OSD messages, subtitle sidecar loading (`filename.srt`,
  etc.) with cycle/toggle, embedded subtitles decoded in mkv/mp4/mov.
- **End of media stops on the last frame** — no auto-next, no loop. Press Play (or pick a
  playlist item) to start again.
- Drag & drop and `Open with`; command-line paths (several paths form a playlist).

**Updates**

- `Options → Settings → Check for updates automatically` queries the GitHub
  `releases/latest` endpoint at startup and pops the About panel when a newer tag exists.
- `Help → About → Check for updates` does the same on demand.
- **Seamless install:** pressing Download downloads the right asset (`.msi` / `.deb` /
  tarball) to the temp directory and runs it — `msiexec /i <msi> /passive /norestart` on
  Windows (the app exits so the MSI can replace the binaries), `xdg-open` on Linux. No
  browser round-trip.
- All helper processes (update check, download) are spawned with `CREATE_NO_WINDOW`, so no
  console window ever flashes on screen.

## Controls

| Key | Action |
| --- | --- |
| Space | Play / pause |
| ← / → | Seek ∓5 s |
| ↑ / ↓ | Volume ±5 |
| M | Mute |
| S | Stop |
| N / P | Next / previous in playlist |
| L | Toggle playlist |
| V / C | Toggle / cycle subtitles |
| F | Fullscreen |
| O | Open media |
| Esc / Q | Exit |

## Building from source

```sh
cd rust
cargo test --workspace        # 131 app tests + crate tests
cargo clippy --all-targets -- -D warnings
cargo build --release -p mpc-app
```

**Windows** — MSVC toolchain, Rust stable, LLVM/libclang (bindgen), and the pinned BtbN
FFmpeg shared SDK used by CI: set `FFMPEG_DIR` to the SDK root, put its `bin` on `PATH`,
and install WiX for the MSI. `.github/workflows/windows-release.yml` builds the MSI, zip and
runs the smoke launch; `.github/workflows/linux-release.yml` builds the `.deb` and tarball.

**Linux / Zorin** — `libasound2-dev`, `pkg-config`, `clang`/`libclang-dev`, plus
`ffmpeg` dev packages or a shared FFmpeg SDK:

```sh
export FFMPEG_DIR=/path/to/ffmpeg-sdk
export LD_LIBRARY_PATH="$FFMPEG_DIR/lib"
export BINDGEN_EXTRA_CLANG_ARGS="-I/usr/include -I/usr/include/x86_64-linux-gnu"
cargo build --release -p mpc-app
```

Release workflows fail if the tagged version does not match `rust/Cargo.toml`, so a release
is always exactly one version. See `.github/workflows/rust.yml` (workspace tests on Windows
and Ubuntu), `windows-release.yml`, `linux-release.yml`. Smoke screenshots from the CI run
are published as workflow artifacts (this README's screenshot comes from one).

## Workspace

```
rust/crates/
  mpc-core/       shared time types, REFERENCE_TIME conversion
  mpc-subtitle/   subtitle model + SRT / WebVTT / ASS-SSA parsers + PGS bitmap
  mpc-media/      FFmpeg probe, software audio/video decode, seek, embedded subtitle decode
  mpc-audio/      CPAL output sink, sample ring, live gain, format negotiation
  mpc-app/        the player: winit window, softbuffer chrome, menus, panels, input
```

Modules in `mpc-app`: `chrome` (layout + drawing of menu/toolbar/seek strip/status),
`menu`, `panel` (Settings/About/Properties), `context` (right-click), `controls`
(actions + panel hits), `theme` (palette), `icons` (vector glyphs, 4× supersampled),
`text` (Inter TTF, DPI-scaled), `playlist`, `sidecars`, `favourites`, `audio`, `osd`,
`subtitle_render`, `diagnostics`, `update`.

Earlier milestone notes and the parity audit live in
[`docs/parity-mpc-hc-rust.md`](docs/parity-mpc-hc-rust.md) and [`rust/README.md`](rust/README.md).

## Known gaps / next

- `Play → Filters…` / `Shaders…` panels (decoder chain info, HQ scaling toggle).
- Properties does not show codec bitrates or per-stream language/title yet.
- Speed changes resample audio (pitch follows speed); no time-stretch / pitch preservation.
- Hardware decode (D3D11/DXVA, VAAPI), no WASAPI exclusive, no DVD/Blu-ray, no HTTP/RTSP.
- Linux update installs via the desktop package handler instead of silently.

## Provenance

Behaviour is modelled on [mpc-hc/mpc-hc](https://github.com/mpc-hc/mpc-hc) (GPL-3.0); the
legacy C++/Win32/DirectShow tree remains in this repository for reference and is not built
by the Rust release workflows. The original MPC-HC readme is kept at
[`docs/Readme-upstream.md`](docs/Readme-upstream.md).
