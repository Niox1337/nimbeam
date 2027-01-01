/// Writes the icon as a compiled resource, the group with id 1 and its pictures from id 1.
fn icon_resource(icon: &[u8]) -> Vec<u8> {
    fn add(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(32u32.to_le_bytes());
        for n in [0xffff, kind, 0xffff, id, 0, 0, 0x1010, 0x409, 0, 0, 0, 0] {
            out.extend(n.to_le_bytes())
        }
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0)
    }
    let mut out = Vec::new();
    add(&mut out, 0, 0, &[]);
    let mut group = icon[..6].to_vec();
    let count = u16::from_le_bytes([icon[4], icon[5]]);
    for (id, entry) in (1..=count).zip(icon[6..].as_chunks::<16>().0) {
        let at = |i: usize| u32::from_le_bytes(entry[i..i + 4].try_into().unwrap()) as usize;
        add(&mut out, 3, id, &icon[at(12)..][..at(8)]);
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes())
    }
    add(&mut out, 14, 1, &group);
    out
}

fn main() {
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=assets/Nimbeam.ico");
    let mut build = cc::Build::new();
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => {
            build.compiler("clang").file("native/keys_mac.c");
            cc::Build::new()
                .compiler("clang")
                .flag("-fobjc-arc")
                .files([
                    "native/appearance_mac.m",
                    "native/awake_mac.m",
                    "native/closing_mac.m",
                    "native/computer_mac.m",
                    "native/frames_mac.m",
                    "native/keychain.m",
                    "native/notify_mac.m",
                    "native/pictures_mac.m",
                    "native/speech_mac.m",
                    "native/wheel_mac.m",
                ])
                .compile("desktop_mac");
            for framework in [
                "AppKit",
                "AVFoundation",
                "Carbon",
                "Speech",
                "Foundation",
                "CoreText",
                "ImageIO",
                "IOKit",
                "CoreGraphics",
                "CoreMedia",
                "Security",
                "UserNotifications",
            ] {
                println!("cargo:rustc-link-lib=framework={framework}")
            }
        }
        Ok("linux") => {
            build.files([
                "native/appearance_linux.c",
                "native/keys_linux.c",
                "native/pictures_linux.c",
            ]);
            println!("cargo:rustc-link-lib=dl")
        }
        Ok("windows") => {
            build.files([
                "native/appearance_win.c",
                "native/computer_win.c",
                "native/keys_win.c",
                "native/pictures_win.c",
                "native/open_win.c",
                "native/config_win.c",
                "native/frames_win.c",
                "native/wheel_win.c",
            ]);
            let resource = std::env::var("OUT_DIR").unwrap() + "/icon.res";
            let icon = std::fs::read("assets/Nimbeam.ico").unwrap();
            std::fs::write(&resource, icon_resource(&icon)).unwrap();
            println!("cargo:rustc-link-arg-bins={resource}");
            for lib in [
                "advapi32",
                "ole32",
                "shell32",
                "windowscodecs",
                "user32",
                "gdi32",
                "dwmapi",
                "version",
            ] {
                println!("cargo:rustc-link-lib={lib}")
            }
        }
        _ => return,
    }
    build.compile("desktop");
}
