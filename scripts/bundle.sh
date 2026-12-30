#!/bin/sh
# Builds Nimbeam.app in dist/ for this Mac.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
app=dist/Nimbeam.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp crates/nimbeam/assets/Nimbeam.icns "$app/Contents/Resources/"
cargo build --release -p nimbeam -p nimbeam-server
cp target/release/nimbeam "$app/Contents/MacOS/Nimbeam"
# The programs for hosts reached over SSH are named after `uname -s` and `uname -m`.
servers="$app/Contents/Resources/servers"
mkdir -p "$servers"
cp target/release/nimbeam-server "$servers/$(uname -s)-$(uname -m)"
# The ar of macOS leaves out the object files of other systems.
ar="$PWD/target/zig-ar"
printf '#!/bin/sh\nexec zig ar "$@"\n' > "$ar"
chmod +x "$ar"
for arch in x86_64 aarch64; do
    target=$arch-unknown-linux-gnu
    if ! command -v zig >/dev/null || ! rustup target list --installed | grep -qx "$target"; then
        echo "Skipped $arch Linux hosts: zig and the Rust target $target are needed." >&2
        continue
    fi
    # zig names targets in another way than rustc and the cc crate.
    cc="$PWD/target/zig-cc-$arch"
    cat > "$cc" <<EOF
#!/bin/sh
for a do
    shift
    case \$a in --target=* | -Wl,--fix-cortex-a53-843419) ;; *) set -- "\$@" "\$a" ;; esac
done
exec zig cc -target $arch-linux-gnu.2.17 "\$@"
EOF
    chmod +x "$cc"
    name=$(echo "$target" | tr - _)
    env "CC_$name=$cc" "AR_$name=$ar" "CARGO_TARGET_$(echo "$name" | tr a-z A-Z)_LINKER=$cc" \
        cargo build --release -p nimbeam-server --target "$target"
    cp "target/$target/release/nimbeam-server" "$servers/Linux-$arch"
done
target=x86_64-pc-windows-gnu
if command -v zig >/dev/null && rustup target list --installed | grep -qx "$target"; then
    tools="$PWD/target/zig-windows"
    mkdir -p "$tools"
    cat > "$tools/synchronization.def" <<EOF
LIBRARY api-ms-win-core-synch-l1-2-0.dll
EXPORTS
WaitOnAddress
WakeByAddressSingle
WakeByAddressAll
EOF
    zig dlltool -m i386:x86-64 -d "$tools/synchronization.def" -l "$tools/libsynchronization.a"
    printf '#!/bin/sh\nexec zig dlltool "$@"\n' > "$tools/x86_64-w64-mingw32-dlltool"
    # zig brings the C runtime that rustc names one by one.
    cat > "$tools/zig-cc" <<EOF
#!/bin/sh
for a do
    shift
    case \$a in
        --target=* | -lgcc | -lgcc_eh | -lgcc_s | -l:libpthread.a | -Wl,-Bdynamic | -Wl,-Bstatic) ;;
        -lmsvcrt | -lmingw32 | -lmingwex | -nodefaultlibs | *rsbegin.o | *rsend.o) ;;
        -Wl,--disable-auto-image-base) ;;
        *) set -- "\$@" "\$a" ;;
    esac
done
exec zig cc -target x86_64-windows-gnu "\$@" -lunwind -L "$tools"
EOF
    chmod +x "$tools/zig-cc" "$tools/x86_64-w64-mingw32-dlltool"
    env "PATH=$tools:$PATH" "CC_x86_64_pc_windows_gnu=$tools/zig-cc" "AR_x86_64_pc_windows_gnu=$ar" \
        "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=$tools/zig-cc" \
        cargo build --release -p nimbeam-server --target "$target"
    cp "target/$target/release/nimbeam-server.exe" "$servers/Windows-x86_64"
else
    echo "Skipped Windows hosts: zig and the Rust target $target are needed." >&2
fi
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
