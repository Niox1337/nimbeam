# Phones and other computers

A phone can start tasks on your computer, follow the threads, answer requests, send messages and photos, and review, commit or discard changes. Agents, code and conversations stay on the computer. There is no server in between.

## Connect

1. Open Settings → Devices on the computer and choose Add device.
2. Scan the code with the camera of the phone. It opens a page in the browser, which can also hand over to the app.

A code works once and for ten minutes. Phone and computer have to be in the same network, or in the same private network such as Tailscale or WireGuard. The default port is 47823.

## Control another computer

Nimbeam on one computer can control Nimbeam on another one in the same way.

1. On the computer to control, open Settings → Devices, choose Add device and copy the link.
2. On your own computer, open Settings → Devices, choose Add computer and paste the link.

Its threads then appear in the sidebar under its name. The same safety rules apply as for a phone.

## Safety

- Every connection is encrypted with the Noise protocol. Each phone has a key of its own, and the code carries the key of the computer.
- An answer counts only for the request, content and run that the phone has shown. Nothing is sent again after a lost connection.
- Permanent approvals and changes of settings are allowed on the computer only.
- Remove a phone in Settings → Devices and its connection ends at once.
- The page itself comes over plain HTTP. In a network you do not trust, use the app or a private network.

## Build the apps

Android needs the SDK (platform 36), NDK 28.2.13676358, `cargo-ndk` and the Rust target `aarch64-linux-android`:

```sh
cd crates/nimbeam-phone/android
./gradlew installDebug
```

iPhone needs Xcode, XcodeGen and the Rust target `aarch64-apple-ios` (`aarch64-apple-ios-sim` for the simulator):

```sh
cd crates/nimbeam-phone/ios
xcodegen generate
open Nimbeam.xcodeproj
```
