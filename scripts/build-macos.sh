#!/usr/bin/env bash
# Build RustAmp for macOS as a self-contained .app bundle.
#
#   ./scripts/build-macos.sh                 # universal (Apple silicon + Intel)
#   ./scripts/build-macos.sh --arch arm64    # just this machine's architecture
#   ./scripts/build-macos.sh --dmg           # also produce a .dmg
#
# Audio goes through CoreAudio and the window through Cocoa, both part of
# macOS, so the bundle has no external dependencies.
#
# Build requirements: Xcode command line tools (xcode-select --install).

set -euo pipefail

cd "$(dirname "$0")/.."

ARCH="universal"
OUT_DIR="dist"
RUN_TESTS=1
MAKE_DMG=0

while [ $# -gt 0 ]; do
    case "$1" in
        --arch) ARCH="$2"; shift 2 ;;
        --out) OUT_DIR="$2"; shift 2 ;;
        --dmg) MAKE_DMG=1; shift ;;
        --skip-tests) RUN_TESTS=0; shift ;;
        -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

command -v cargo >/dev/null 2>&1 || {
    echo "cargo not found. Install Rust from https://rustup.rs and re-run." >&2
    exit 1
}

if [ "$RUN_TESTS" -eq 1 ]; then
    echo "== Running tests =="
    cargo test --workspace
fi

build_for() {
    local triple="$1"
    rustup target add "$triple" >/dev/null 2>&1 || true
    echo "== Building $triple =="
    cargo build --release -p rustamp --target "$triple"
}

case "$ARCH" in
    universal)
        build_for aarch64-apple-darwin
        build_for x86_64-apple-darwin
        BIN="target/rustamp-universal"
        mkdir -p "$(dirname "$BIN")"
        lipo -create -output "$BIN" \
            target/aarch64-apple-darwin/release/rustamp \
            target/x86_64-apple-darwin/release/rustamp
        ;;
    arm64|aarch64)
        build_for aarch64-apple-darwin
        BIN="target/aarch64-apple-darwin/release/rustamp"
        ;;
    x86_64|intel)
        build_for x86_64-apple-darwin
        BIN="target/x86_64-apple-darwin/release/rustamp"
        ;;
    *)
        echo "unknown --arch: $ARCH (use universal, arm64 or x86_64)" >&2
        exit 2
        ;;
esac

APP="$OUT_DIR/RustAmp.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/skins" "$APP/Contents/MacOS/soundfont"

cp "$BIN" "$APP/Contents/MacOS/rustamp"
chmod +x "$APP/Contents/MacOS/rustamp"
cp -f assets/skins/*.wsz "$APP/Contents/Resources/skins/" 2>/dev/null || true
cp -f assets/skins/README.md "$APP/Contents/Resources/skins/" 2>/dev/null || true
cp -f LICENSE "$APP/Contents/Resources/" 2>/dev/null || true
# Beside the executable, which is where the player looks for it.
cp -f assets/soundfont/* "$APP/Contents/MacOS/soundfont/" 2>/dev/null || true
# The tag editor's font is compiled into the binary; its licence (OFL) has to
# travel with it.
cp -f assets/fonts/LICENSE "$APP/Contents/Resources/LICENSE-LiberationSans.txt" 2>/dev/null || true

VERSION=$(grep -m1 '^version' Cargo.toml | sed 's/.*"\(.*\)".*/\1/')

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
  "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>              <string>RustAmp</string>
    <key>CFBundleDisplayName</key>       <string>RustAmp</string>
    <key>CFBundleIdentifier</key>        <string>org.rustamp.RustAmp</string>
    <key>CFBundleVersion</key>           <string>${VERSION}</string>
    <key>CFBundleShortVersionString</key><string>${VERSION}</string>
    <key>CFBundlePackageType</key>       <string>APPL</string>
    <key>CFBundleExecutable</key>        <string>rustamp</string>
    <key>LSMinimumSystemVersion</key>    <string>10.13</string>
    <!-- The skin draws its own title bar, so the window is borderless and
         the app is a normal foreground application with no menu bar chrome. -->
    <key>NSHighResolutionCapable</key>   <true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Audio file</string>
            <key>CFBundleTypeRole</key><string>Viewer</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.audio</string>
                <string>public.mp3</string>
                <string>public.aifc-audio</string>
                <string>org.xiph.flac</string>
                <string>public.mpeg-4-audio</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
PLIST

# An ad-hoc signature stops Gatekeeper refusing to launch an unsigned binary
# on Apple silicon. Replace with a Developer ID identity to distribute.
if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "$APP" 2>/dev/null \
        && echo "ad-hoc signed" \
        || echo "note: could not ad-hoc sign; the app still runs locally"
fi

if [ "$MAKE_DMG" -eq 1 ]; then
    DMG="$OUT_DIR/RustAmp.dmg"
    rm -f "$DMG"
    hdiutil create -volname RustAmp -srcfolder "$APP" -ov -format UDZO "$DMG" >/dev/null
    echo "  dmg: $DMG"
fi

echo
echo "Built $APP"
echo "Run it with: open '$APP'"
echo "Or from a terminal: '$APP/Contents/MacOS/rustamp'"
