#!/usr/bin/env bash
# Build dist/MobaScape-x86_64.AppImage: a splash-first launcher around the
# current checkout. The default launch runs the bundled snapshot immediately;
# MOBASCAPE_LIVE=1 builds the checkout, MOBASCAPE_UPDATE=1 fetches and builds.
# Rebuild this AppImage when the client, splash or artwork changes.
#
# Contents: AppRun, desktop file, icon, the checkout path and a snapshot
# rift-client binary as a fallback. No cache, no assets/: Jagex data never
# goes into the AppImage. Packing uses crates/appimage (squashfs + runtime),
# so no external tool is downloaded.
#
# Usage: tools/appimage/build.sh [--install]
#   --install  also copy it to ~/Applications and add a menu entry.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SRC="$ROOT/tools/appimage"
APPDIR="$ROOT/target/appimage/MobaScape.AppDir"
OUT="$ROOT/dist/MobaScape-x86_64.AppImage"

echo "==> building the game, splash, music studio and AppImage packer (release)"
cargo build --release -p rift-client -p rift-splash -p rift-music-tool -p rift-appimage --manifest-path "$ROOT/Cargo.toml"

echo "==> staging $APPDIR"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/scalable/apps"
install -m755 "$SRC/AppRun" "$APPDIR/AppRun"
install -m755 "$ROOT/target/release/rift-client" "$APPDIR/usr/bin/rift-client"
install -m755 "$ROOT/target/release/rift-splash" "$APPDIR/usr/bin/rift-splash"
install -m755 "$ROOT/target/release/rift-music-ui" "$APPDIR/usr/bin/rift-music-ui"
install -m644 "$SRC/splash.png" "$APPDIR/splash.png"
# Smaller payload = faster first extraction; keep it best-effort.
if command -v strip >/dev/null 2>&1; then
    strip --strip-all "$APPDIR/usr/bin/rift-client" "$APPDIR/usr/bin/rift-splash" "$APPDIR/usr/bin/rift-music-ui" 2>/dev/null || true
fi
install -m644 "$SRC/mobascape.desktop" "$APPDIR/mobascape.desktop"
install -m644 "$SRC/mobascape-music.desktop" "$APPDIR/mobascape-music.desktop"
install -m644 "$SRC/mobascape.desktop" "$APPDIR/usr/share/applications/mobascape.desktop"
install -m644 "$SRC/mobascape-music.desktop" "$APPDIR/usr/share/applications/mobascape-music.desktop"
install -m644 "$SRC/mobascape.svg" "$APPDIR/mobascape.svg"
install -m644 "$SRC/mobascape.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/mobascape.svg"
ln -sf mobascape.svg "$APPDIR/.DirIcon"
printf '%s\n' "$ROOT" >"$APPDIR/repo-path"
git -C "$ROOT" log -1 --format='%H %s' >"$APPDIR/snapshot-commit" 2>/dev/null || true

echo "==> packing $OUT"
# In-repo packer and runtime (crates/appimage): no appimagetool download.
"$ROOT/target/release/rift-appimage" "$ROOT/target/release/rift-appimage-runtime" "$APPDIR" "$OUT"

if [ "${1:-}" = "--install" ]; then
    APPS="$HOME/Applications"
    mkdir -p "$APPS" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/scalable/apps"
    cp -f "$OUT" "$APPS/MobaScape-x86_64.AppImage"
    cp -f "$SRC/mobascape.svg" "$HOME/.local/share/icons/hicolor/scalable/apps/mobascape.svg"
    sed "s|^Exec=.*|Exec=\"$APPS/MobaScape-x86_64.AppImage\" %U|" "$SRC/mobascape.desktop" \
        >"$HOME/.local/share/applications/mobascape.desktop"
    sed "s|^Exec=.*|Exec=\"$APPS/MobaScape-x86_64.AppImage\" --music|" "$SRC/mobascape-music.desktop" \
        >"$HOME/.local/share/applications/mobascape-music.desktop"
    command -v update-desktop-database >/dev/null && update-desktop-database -q "$HOME/.local/share/applications" || true
    echo "==> installed $APPS/MobaScape-x86_64.AppImage with game and music studio entries"
fi
