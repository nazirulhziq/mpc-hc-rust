# MPC-HC Rust on Linux / Zorin OS

Use the x86-64 builds on Zorin OS 17 (Ubuntu 22.04 base) or Zorin OS 18
(Ubuntu 24.04 base). CI tests the Ubuntu bases under Xvfb, not the Zorin
desktop itself.

## Install the `.deb` (recommended)

Download `mpc-app_*_amd64.deb` from [GitHub Releases](https://github.com/nazirulhziq/mpc-hc-rust/releases)
into `~/Downloads`, keeping only the version you want to install there:

```sh
cd ~/Downloads
sudo apt install ./mpc-app_*_amd64.deb
mpc-app /path/to/video.mp4
```

APT installs the runtime dependencies and registers a desktop entry. You can
also open a media file with **MPC-HC Rust** from your file manager.

## Run the portable tarball

Download `mpc-app-linux-x64.tar.gz` from the same release into `~/Downloads`.
Install the runtime dependencies listed below, then keep `bin` and `lib`
together when extracting the archive:

```sh
sudo apt update
. /etc/os-release
case "${UBUNTU_CODENAME:-$VERSION_CODENAME}" in
  jammy) alsa_package=libasound2 ;;
  noble) alsa_package=libasound2t64 ;;
  *) printf 'Expected an Ubuntu 22.04 or 24.04 base\n' >&2; exit 1 ;;
esac
sudo apt install "$alsa_package" libx11-6 libxcb1 libxkbcommon0 \
  libxkbcommon-x11-0 libwayland-client0 libgcc-s1 libc6
mkdir -p "$HOME/.local/opt"
tar -xzf "$HOME/Downloads/mpc-app-linux-x64.tar.gz" -C "$HOME/.local/opt"
"$HOME/.local/opt/mpc-app-linux-x64/bin/mpc-app" /path/to/video.mp4
```

Both packages bundle FFmpeg shared libraries. No system FFmpeg CLI, Rust
toolchain, or development headers needed. For source builds, see
[rust/README.md](rust/README.md) and install `libasound2-dev` for CPAL.

## Controls and limits

| Key | Action |
| --- | --- |
| Space | Play / pause |
| Left / Right | Seek backward / forward 5 seconds |
| Up / Down | Raise / lower volume by 5 points |
| M | Toggle mute |
| S | Stop |
| N / P | Next / previous playlist item |
| L | Toggle playlist |
| V / C | Toggle / cycle subtitles |
| F | Fullscreen |
| O | Open media |
| Q / Esc | Quit |

The window has the full classic chrome (menus, seek strip, transport row, right-click
context menu, Settings/About panels), scales with the system DPI factor, and follows
the `MPC-HC Rust` desktop entry for files opened from the file manager. Subtitles are
rendered from sidecar files and embedded tracks. A graphical session is required. If
ALSA cannot open an audio device, video playback continues silently and the app logs
the audio error to stderr.