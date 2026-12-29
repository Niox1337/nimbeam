#!/bin/sh
# Build one static library for all the architectures in this Xcode target.
set -eu

PATH=$PATH:${CARGO_HOME:-$HOME/.cargo}/bin
workspace=$SRCROOT/../../..
target_dir=${CARGO_TARGET_DIR:-$workspace/target}
library=libnimbeam_phone.a

case $CONFIGURATION in
    # UITextField forwards input trait setters that objc2 checks by method lookup.
    Debug) profile=debug; flag='--config=profile.dev.package."objc2:0.6.5".debug-assertions=false' ;;
    *) profile=release; flag=--release ;;
esac

# Host build scripts use the Mac SDK.
unset SDKROOT
set --
for arch in $ARCHS; do
    case $PLATFORM_NAME-$arch in
        iphoneos-arm64) target=aarch64-apple-ios ;;
        iphonesimulator-arm64) target=aarch64-apple-ios-sim ;;
        iphonesimulator-x86_64) target=x86_64-apple-ios ;;
        *) echo "error: no Rust target for $PLATFORM_NAME on $arch" >&2; exit 1 ;;
    esac
    cargo rustc --locked --manifest-path "$workspace/Cargo.toml" --package nimbeam-phone \
        --lib --crate-type staticlib --target-dir "$target_dir" --target "$target" "$flag"
    set -- "$@" "$target_dir/$target/$profile/$library"
done

mkdir -p "$RUST_LIBRARY_DIR"
lipo -create "$@" -output "$RUST_LIBRARY_DIR/$library"
