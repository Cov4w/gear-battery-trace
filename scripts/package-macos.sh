#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

APP_NAME="Gear Battery Trace"
BIN_NAME="gear-battery-trace"
BUNDLE_ID="com.cov4.gear-battery-trace"
VERSION="$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)"
ARCH="$(uname -m)"

DIST_DIR="$ROOT_DIR/dist"
APP_DIR="$DIST_DIR/$APP_NAME.app"
ZIP_PATH="$DIST_DIR/Gear-Battery-Trace-macos-$ARCH.zip"

echo "[1/4] Building release binary ($BIN_NAME v$VERSION)..."
cargo build --release

echo "[2/4] Assembling macOS .app bundle..."
rm -rf "$APP_DIR" "$ZIP_PATH"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$ROOT_DIR/target/release/$BIN_NAME" "$APP_DIR/Contents/MacOS/$BIN_NAME"
chmod +x "$APP_DIR/Contents/MacOS/$BIN_NAME"

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>$APP_NAME</string>
    <key>CFBundleDisplayName</key>
    <string>$APP_NAME</string>
    <key>CFBundleIdentifier</key>
    <string>$BUNDLE_ID</string>
    <key>CFBundleVersion</key>
    <string>$VERSION</string>
    <key>CFBundleShortVersionString</key>
    <string>$VERSION</string>
    <key>CFBundleExecutable</key>
    <string>$BIN_NAME</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSInputMonitoringUsageDescription</key>
    <string>무선 게이밍 기기(Logitech/Razer)의 배터리 잔량을 USB HID로 조회하기 위해 필요합니다.</string>
</dict>
</plist>
EOF

echo "[3/4] Applying ad-hoc code signature..."
codesign --force --deep --sign - "$APP_DIR"

echo "[4/4] Creating distributable zip archive..."
ditto -c -k --sequesterRsrc --keepParent "$APP_DIR" "$ZIP_PATH"

echo ""
echo "Done!"
echo "  App bundle : $APP_DIR"
echo "  Zip archive: $ZIP_PATH"
echo "  Install    : cp -R \"$APP_DIR\" /Applications/"
