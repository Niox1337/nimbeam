#!/bin/sh
# Builds Nimbeam.app in dist/ for this Mac, or for the Rust target given as the argument.
# With a target the app holds no programs for hosts of other systems.
set -eu
cd "$(dirname "$0")/.."
target=${1-}
built=target/${target:+$target/}release
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
app=dist/Nimbeam.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp crates/nimbeam/assets/Nimbeam.icns "$app/Contents/Resources/"
cargo build --release -p nimbeam -p nimbeam-server ${target:+--target "$target"}
cp "$built/nimbeam" "$app/Contents/MacOS/Nimbeam"
# The programs for hosts reached over SSH are named after `uname -s` and `uname -m`.
servers="$app/Contents/Resources/servers"
mkdir -p "$servers"
case ${target:-$(uname -m)} in
    x86_64*) arch=x86_64 ;;
    *) arch=arm64 ;;
esac
cp "$built/nimbeam-server" "$servers/Darwin-$arch"
if [ -z "$target" ]; then sh scripts/servers.sh "$servers"; fi
if command -v zstd >/dev/null; then
    zstd -19 -q --rm "$servers"/*
fi
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key><string>en</string>
    <key>CFBundleLocalizations</key><array><string>en</string><string>zh-Hans</string></array>
    <key>CFBundleName</key><string>Nimbeam</string>
    <key>CFBundleDisplayName</key><string>Nimbeam</string>
    <key>CFBundleIdentifier</key><string>dev.nimbeam.app</string>
    <key>CFBundleExecutable</key><string>Nimbeam</string>
    <key>CFBundleIconFile</key><string>Nimbeam</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSEnvironment</key><dict><key>MallocSpaceEfficient</key><string>1</string></dict>
    <key>LSMinimumSystemVersion</key><string>15.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSLocalNetworkUsageDescription</key><string>Nimbeam connects to your SSH hosts and paired phones.</string>
    <key>NSMicrophoneUsageDescription</key><string>Nimbeam listens while you speak a prompt.</string>
    <key>NSSpeechRecognitionUsageDescription</key><string>Nimbeam turns the prompt you speak into text.</string>
</dict>
</plist>
EOF
mkdir "$app/Contents/Resources/zh-Hans.lproj"
cat > "$app/Contents/Resources/zh-Hans.lproj/InfoPlist.strings" <<EOF
NSLocalNetworkUsageDescription = "Nimbeam 需要连接你的 SSH 主机和已配对的手机。";
NSMicrophoneUsageDescription = "Nimbeam 会在你口述提示词时使用麦克风。";
NSSpeechRecognitionUsageDescription = "Nimbeam 会把你口述的提示词转成文字。";
EOF
codesign --force --sign - "$app"
echo "$app"
