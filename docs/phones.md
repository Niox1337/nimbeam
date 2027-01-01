# Phones and other computers

A phone can start tasks on your computer, follow the threads, answer requests, send messages and photos, and review, commit or discard changes. Agents, code and conversations stay on the computer. In the same network the two connect directly.

## Connect

1. Open Settings → Devices on the computer and choose Add device.
2. Scan the code with the camera of the phone. It opens a page in the browser, which can also hand over to the app.

A code works once and for ten minutes. Phone and computer have to be in the same network, or in the same private network such as Tailscale or WireGuard, unless you turn on the relay. The default port is 47823.

A paired device takes over the interface language and the colors of the computer. It follows its own light or dark setting while the computer follows the system.

## Start a task

Open Projects from the thread list to edit a description or roadmap, open a chat or start a new task in that project. Project commands and settings stay on the computer.

A new task uses a folder and an agent that Nimbeam knows. Turn on "Let devices choose folders and add agents" in Settings → Devices and a device can also look for any other folder on the disks of the computer and turn on an agent that is installed there. It is off by default. Install an agent and sign in to it on the computer.

## From other networks

Turn on "Reach this computer from other networks" in Settings → Devices. It is off by default. The computer then keeps a connection to a relay at `link.nimbeam.niox.lol`, and paired devices reach it there. The computer has to be on and Nimbeam has to run.

- Apps and other computers try the direct way first and use the relay when there is none. A device that was paired before learns about the relay the next time it connects in the same network.
- The code leads to a page of the relay over HTTPS. The page always goes through the relay. A browser that used the page of the computer before has to scan a new code.
- The relay passes on encrypted packets. It cannot read them and keeps nothing. It sees the addresses of both sides, the public key of the computer, and when and how much they send.
- Only the computer with the private key can wait for its devices at the relay.

### Your own relay

`nimbeam-relay` is one program for a server that the computer and the devices can reach. It keeps nothing and needs no settings.

1. Build it with `cargo build --release -p nimbeam-relay`, or take it from a release for Linux.
2. Run it. It listens on `127.0.0.1:47824`, another address can follow the name of the program.
3. Put HTTPS in front of it, for example with `caddy reverse-proxy --from relay.example.com --to 127.0.0.1:47824`. A server in front has to keep the `Host` header, pass on WebSockets and set `X-Forwarded-For`.
4. Enter `https://relay.example.com` under Relay in Settings → Devices.

An address with `http://` works too. Use it only in a private network, because the page could be changed on its way.

The same relay also runs on Cloudflare Workers. Change the address in `relay/wrangler.jsonc` and run `relay/deploy.sh`.

After a change of the relay, apps and other computers learn the new address the next time they connect in the same network. Browsers have to scan a new code. Everyone who knows the address of a relay can use it for their own computer, but nobody can read or reach yours without being paired.

## Control another computer

Nimbeam on one computer can control Nimbeam on another one in the same way.

1. On the computer to control, open Settings → Devices, choose Add device and copy the link.
2. On your own computer, open Settings → Devices, choose Add computer and paste the link.

Its threads then appear in the sidebar under its name. The same safety rules apply as for a phone.

## Safety

- Every connection is encrypted with the Noise protocol. Each phone has a key of its own, and the code carries the key of the computer.
- An answer counts only for the request, content and run that the phone has shown. Nothing is sent again after a lost connection.
- A phone sees the names of the folders on the computer and can turn on an installed agent only if you allow it. Permanent approvals, Bypass, logins and all other settings stay on the computer.
- Remove a phone in Settings → Devices and its connection ends at once.
- Without the relay the page itself comes over plain HTTP. In a network you do not trust, use the app, the relay or a private network.
- With the relay the page comes from whoever runs it. The apps do not depend on that.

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
