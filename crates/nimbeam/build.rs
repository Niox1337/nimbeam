fn main() {
    println!("cargo:rerun-if-changed=native");
    let mut build = cc::Build::new();
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos") => {
            build.compiler("clang").file("native/keys_mac.c");
            cc::Build::new()
                .compiler("clang")
                .flag("-fobjc-arc")
                .files([
                    "native/appearance_mac.m",
                    "native/closing_mac.m",
                    "native/keychain.m",
                    "native/notify_mac.m",
                    "native/pictures_mac.m",
                ])
                .compile("desktop_mac");
            for framework in [
                "AppKit",
                "Foundation",
                "CoreText",
                "ImageIO",
                "CoreGraphics",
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
                "native/keys_win.c",
                "native/pictures_win.c",
                "native/open_win.c",
                "native/config_win.c",
            ]);
            for lib in ["advapi32", "ole32", "shell32", "windowscodecs", "user32"] {
                println!("cargo:rustc-link-lib={lib}")
            }
        }
        _ => return,
    }
    build.compile("desktop");
}
