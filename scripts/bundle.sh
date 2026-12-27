#!/bin/sh
# Builds Nimbeam.app in dist/ for this Mac.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
app=dist/Nimbeam.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp crates/nimbeam/assets/Nimbeam.icns "$app/Contents/Resources/"
cargo build --release -p nimbeam
cp target/release/nimbeam "$app/Contents/MacOS/Nimbeam"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Nimbeam</string>
    <key>CFBundleDisplayName</key><string>Nimbeam</string>
    <key>CFBundleIdentifier</key><string>dev.nimbeam.app</string>
    <key>CFBundleExecutable</key><string>Nimbeam</string>
    <key>CFBundleIconFile</key><string>Nimbeam</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>15.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
codesign --force --sign - "$app"
echo "$app"
