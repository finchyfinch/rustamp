#!/usr/bin/env bash
# Build RustAmp for Linux as a plain native binary.
#
#   ./scripts/build-linux.sh                  # native build + tarball
#   ./scripts/build-linux.sh --target aarch64-unknown-linux-gnu
#   ./scripts/build-linux.sh --skip-tests
#
# The output is an ordinary executable and a tarball with an install script.
# No snap, no flatpak, no .deb: copy it wherever you like and run it. A
# Flatpak manifest is available separately in packaging/flatpak if you want
# one, but it is not needed.
#
# Build requirements (once, from your distribution's repositories):
#   Debian/Ubuntu  sudo apt install build-essential pkg-config libasound2-dev
#   Fedora         sudo dnf install gcc pkgconf-pkg-config alsa-lib-devel
#   Arch           sudo pacman -S base-devel alsa-lib
#
# Only ALSA's development headers are needed to compile. At runtime RustAmp
# uses libasound (present on every desktop install) and talks to X11 or
# Wayland through libraries the desktop already provides. File dialogs go
# through the XDG desktop portal over D-Bus, and the system tray speaks the
# StatusNotifierItem protocol over D-Bus directly, so there is no GTK or Qt
# dependency and no libappindicator to install.

set -euo pipefail

cd "$(dirname "$0")/.."

TARGET=""
OUT_DIR="dist"
RUN_TESTS=1

while [ $# -gt 0 ]; do
    case "$1" in
        --target) TARGET="$2"; shift 2 ;;
        --out) OUT_DIR="$2"; shift 2 ;;
        --skip-tests) RUN_TESTS=0; shift ;;
        -h|--help) sed -n '2,26p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

command -v cargo >/dev/null 2>&1 || {
    echo "cargo not found. Install Rust from https://rustup.rs and re-run." >&2
    exit 1
}

# Fail early with a useful message rather than deep inside a build script.
if ! pkg-config --exists alsa 2>/dev/null; then
    echo "warning: ALSA development files not found (pkg-config alsa)." >&2
    echo "         Install libasound2-dev / alsa-lib-devel and re-run." >&2
fi

TARGET_ARGS=()
BIN_DIR="target/release"
if [ -n "$TARGET" ]; then
    rustup target add "$TARGET" >/dev/null 2>&1 || true
    TARGET_ARGS=(--target "$TARGET")
    BIN_DIR="target/$TARGET/release"
fi

if [ "$RUN_TESTS" -eq 1 ]; then
    echo "== Running tests =="
    cargo test --workspace "${TARGET_ARGS[@]}"
fi

echo "== Building release =="
cargo build --release -p rustamp "${TARGET_ARGS[@]}"

BIN="$BIN_DIR/rustamp"
[ -x "$BIN" ] || { echo "expected $BIN to exist" >&2; exit 1; }

STAGE="$OUT_DIR/RustAmp-linux"
rm -rf "$STAGE"
mkdir -p "$STAGE/skins" "$STAGE/soundfont"
cp "$BIN" "$STAGE/"
cp -f README.md "$STAGE/" 2>/dev/null || true
cp -f LICENSE "$STAGE/" 2>/dev/null || true
cp -f assets/skins/*.wsz "$STAGE/skins/" 2>/dev/null || true
cp -f assets/skins/README.md "$STAGE/skins/" 2>/dev/null || true
# The General MIDI SoundFont, so .mid files play without any setup. It is
# GPL-licensed data shipped alongside the program, not linked into it.
cp -f assets/soundfont/* "$STAGE/soundfont/" 2>/dev/null || true
# The tag editor's font is compiled into the binary; its licence (OFL) has to
# travel with it.
cp -f assets/fonts/LICENSE "$STAGE/LICENSE-LiberationSans.txt" 2>/dev/null || true

# A desktop entry so it shows up in the applications menu once installed.
cat > "$STAGE/rustamp.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=RustAmp
Comment=A cross-platform Winamp 2 in Rust
Exec=rustamp %F
Icon=rustamp
Terminal=false
Categories=AudioVideo;Audio;Player;
MimeType=audio/mpeg;audio/flac;audio/ogg;audio/x-wav;audio/mp4;audio/x-aiff;audio/x-mpegurl;audio/x-scpls;audio/midi;audio/x-mod;audio/x-s3m;audio/x-xm;audio/x-it;
Actions=Enqueue;

[Desktop Action Enqueue]
Name=Enqueue in RustAmp
Exec=rustamp --enqueue %F
DESKTOP

cat > "$STAGE/install.sh" <<'INSTALL'
#!/usr/bin/env bash
# Install RustAmp for the current user. Nothing here needs root.
set -euo pipefail
cd "$(dirname "$0")"

PREFIX="${PREFIX:-$HOME/.local}"
install -Dm755 rustamp "$PREFIX/bin/rustamp"
install -Dm644 rustamp.desktop "$PREFIX/share/applications/rustamp.desktop"

# Extra skins live alongside the config so Options -> Skins finds them.
SKIN_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/RustAmp/skins"
mkdir -p "$SKIN_DIR"
cp -n skins/*.wsz "$SKIN_DIR/" 2>/dev/null || true

# The SoundFont goes next to the binary, where the player looks for it.
if [ -f soundfont/TimGM6mb.sf2 ]; then
    install -Dm644 soundfont/TimGM6mb.sf2 "$PREFIX/bin/soundfont/TimGM6mb.sf2"
fi

echo "Installed to $PREFIX/bin/rustamp"
case ":$PATH:" in
    *":$PREFIX/bin:"*) ;;
    *) echo "note: $PREFIX/bin is not on your PATH" ;;
esac
INSTALL
chmod +x "$STAGE/install.sh"

cat > "$STAGE/uninstall.sh" <<'UNINSTALL'
#!/usr/bin/env bash
set -euo pipefail
PREFIX="${PREFIX:-$HOME/.local}"
rm -f "$PREFIX/bin/rustamp" "$PREFIX/share/applications/rustamp.desktop"
echo "Removed RustAmp. Settings remain in ${XDG_CONFIG_HOME:-$HOME/.config}/RustAmp"
UNINSTALL
chmod +x "$STAGE/uninstall.sh"

TARBALL="$OUT_DIR/RustAmp-linux.tar.gz"
tar -czf "$TARBALL" -C "$OUT_DIR" "RustAmp-linux"

SIZE=$(du -h "$BIN" | cut -f1)
echo
echo "Built rustamp ($SIZE)"
echo "  folder:  $STAGE"
echo "  tarball: $TARBALL"
echo
echo "Run it straight away:  $STAGE/rustamp"
echo "Or install for your user:  $STAGE/install.sh"
