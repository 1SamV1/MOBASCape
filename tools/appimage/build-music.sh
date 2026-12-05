#!/usr/bin/env bash
# Build dist/MobaScape-Music-Studio-x86_64.AppImage, a standalone GUI and CLI
# for composing and fine-tuning MobaScape music. It is independent of the game
# AppImage: it includes rift-music-ui + rift-music only, not rift-client or the
# startup splash, and never starts the game.
#
# It still uses the checkout as its workspace (data/music, data/music.json,
# local .cache SoundFonts/renders), and records the checkout path in the image.
#
# Usage: tools/appimage/build-music.sh [--install]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SRC="$ROOT/tools/appimage"
APPDIR="$ROOT/target/appimage/MobaScape-Music.AppDir"
OUT="$ROOT/dist/MobaScape-Music-Studio-x86_64.AppImage"

echo "==> building the music studio and AppImage packer (release)"
cargo build --release -p rift-music-tool -p rift-appimage --manifest-path "$ROOT/Cargo.toml"

echo "==> staging $APPDIR"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/scalable/apps"
install -m755 "$SRC/AppRun-music" "$APPDIR/AppRun"
install -m755 "$ROOT/target/release/rift-music-ui" "$APPDIR/usr/bin/rift-music-ui"
install -m755 "$ROOT/target/release/rift-music" "$APPDIR/usr/bin/rift-music"
mkdir -p "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/scalable/apps"
install -m644 "$SRC/mobascape-music.desktop" "$APPDIR/mobascape-music.desktop"
install -m644 "$SRC/mobascape-music.desktop" "$APPDIR/usr/share/applications/mobascape-music.desktop"
install -m644 "$SRC/mobascape.svg" "$APPDIR/mobascape.svg"
install -m644 "$SRC/mobascape.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/mobascape.svg"
ln -sf mobascape.svg "$APPDIR/.DirIcon"
printf '%s\n' "$ROOT" >"$APPDIR/repo-path"
git -C "$ROOT" log -1 --format='%H %s' >"$APPDIR/snapshot-commit" 2>/dev/null || true
if command -v strip >/dev/null 2>&1; then
    strip --strip-all "$APPDIR/usr/bin/rift-music-ui" "$APPDIR/usr/bin/rift-music" 2>/dev/null || true
fi

echo "==> packing $OUT"
"$ROOT/target/release/rift-appimage" "$ROOT/target/release/rift-appimage-runtime" "$APPDIR" "$OUT"

if [ "${1:-}" = "--install" ]; then
    APPS="$HOME/Applications"
    mkdir -p "$APPS" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/scalable/apps"
    cp -f "$OUT" "$APPS/MobaScape-Music-Studio-x86_64.AppImage"
    cp -f "$SRC/mobascape.svg" "$HOME/.local/share/icons/hicolor/scalable/apps/mobascape.svg"
    sed "s|^Exec=.*|Exec=\"$APPS/MobaScape-Music-Studio-x86_64.AppImage\" %U|" \
        "$SRC/mobascape-music.desktop" >"$HOME/.local/share/applications/mobascape-music.desktop"
    command -v update-desktop-database >/dev/null && update-desktop-database -q "$HOME/.local/share/applications" || true
    echo "==> installed $APPS/MobaScape-Music-Studio-x86_64.AppImage and the Music Studio menu entry"
fi
