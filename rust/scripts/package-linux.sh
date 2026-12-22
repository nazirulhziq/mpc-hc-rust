#!/usr/bin/env bash
set -euo pipefail
VER="${GITHUB_REF_NAME#v}"
if ! [[ "$VER" =~ ^[0-9] ]]; then
  VER=$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')
fi
DIST="$GITHUB_WORKSPACE/dist"
STAGE="$DIST/mpc-app-linux-x64"
rm -rf "$STAGE" "$DIST/debroot"
mkdir -p "$STAGE/bin" "$STAGE/lib"
cp target/release/mpc-app "$STAGE/bin/mpc-app"
# Only the FFmpeg libraries the player links; avfilter/avdevice are unused.
for f in "$FFMPEG_DIR"/lib/lib*.so*; do
  case "$(basename "$f")" in
    libavfilter*|libavdevice*) continue ;;
  esac
  cp -a "$f" "$STAGE/lib/"
done
strip "$STAGE/bin/mpc-app" || true
tar -czf "$DIST/mpc-app-linux-x64.tar.gz" -C "$DIST" mpc-app-linux-x64

DEB="$DIST/debroot"
mkdir -p "$DEB/DEBIAN" "$DEB/usr/lib/mpc-app/bin" "$DEB/usr/lib/mpc-app/lib" \
         "$DEB/usr/bin" "$DEB/usr/share/applications" \
         "$DEB/usr/share/icons/hicolor/256x256/apps"
cp crates/mpc-app/assets/icon-256.png "$DEB/usr/share/icons/hicolor/256x256/apps/mpc-app.png"
cp "$STAGE/bin/mpc-app" "$DEB/usr/lib/mpc-app/bin/mpc-app"
cp -a "$STAGE/lib/." "$DEB/usr/lib/mpc-app/lib/"
ln -sf ../lib/mpc-app/bin/mpc-app "$DEB/usr/bin/mpc-app"
cat > "$DEB/usr/share/applications/mpc-app.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=MPC-HC Rust
Comment=Media player (Rust rewrite of MPC-HC)
Exec=mpc-app %f
Icon=mpc-app
Terminal=false
Categories=AudioVideo;Video;Player;
MimeType=video/mp4;video/x-matroska;video/webm;video/mpeg;audio/mpeg;audio/flac;audio/x-wav;
EOF
SIZE=$(du -sk "$DEB/usr" | cut -f1)
cat > "$DEB/DEBIAN/control" <<EOF
Package: mpc-app
Version: ${VER}
Section: video
Priority: optional
Architecture: amd64
Installed-Size: ${SIZE}
Depends: libasound2, libx11-6, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libgcc-s1, libc6
Maintainer: nazirul <nazirulhaziq5784@gmail.com>
Description: MPC-HC Rust rewrite - media player (MVP)
 A from-scratch Rust rewrite of MPC-HC: FFmpeg decode, cpal/WASAPI-ALSA
 audio output, winit window with softbuffer present.
EOF
dpkg-deb --build "$DEB" "$DIST/mpc-app_${VER}_amd64.deb"
ls -la "$DIST"
