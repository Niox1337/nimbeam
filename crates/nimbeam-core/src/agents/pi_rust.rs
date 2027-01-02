use crate::*;
use std::{fs, path::Path};

pub(crate) const PI_RUST: &str = "pi-rust";

pub(crate) fn pi_rust_profile() -> Profile {
    Profile {
        label: "Pi Rust",
        program: PI_RUST,
        install: "https://github.com/yannelli/pi-rust",
        installer: [
            "curl -fsSL https://raw.githubusercontent.com/yannelli/pi-rust/main/install.sh | sh",
            "powershell -ExecutionPolicy ByPass -c \"irm https://raw.githubusercontent.com/yannelli/pi-rust/main/install.ps1 | iex\"",
        ],
        apps: &[],
        edit_modes: &["auto"],
        read_modes: &["auto"],
        sign_in: &[],
        sign_in_word: "/login",
        signed_in: &[],
        sign_out: &[],
        account_var: "",
        token_vars: &[],
        arguments: |_| vec!["--mode".into(), "acp".into()],
        opening: acp_opening,
        reply: acp_reply,
        decode: decode_acp,
    }
}

/// The other Pi is a script or a small starter for one.
const PROGRAM_BYTES: u64 = 10_000_000;

/// Whether the `pi` at this path is the Rust program. The single program of the other Pi has its
/// package file beside it.
pub(crate) fn is_pi_rust(path: &Path) -> bool {
    let Ok(path) = fs::canonicalize(path) else {
        return false;
    };
    path.file_stem()
        .is_some_and(|name| name == "pi" || name == PI_RUST)
        && !path.with_file_name("package.json").exists()
        && fs::metadata(&path).is_ok_and(|m| m.len() > PROGRAM_BYTES)
}

#[cfg(unix)]
#[test]
fn only_a_program_without_a_package_is_the_rust_pi() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = std::env::temp_dir().join(format!("nimbeam-pi-{}", std::process::id()));
    let folder = |name: &str, bytes: u64| {
        let folder = dir.join(name);
        fs::create_dir_all(&folder).unwrap();
        let file = fs::File::create(folder.join("pi")).unwrap();
        file.set_len(bytes).unwrap();
        fs::set_permissions(folder.join("pi"), fs::Permissions::from_mode(0o700)).unwrap();
        folder
    };
    let script = folder("script", 90);
    let packed = folder("packed", PROGRAM_BYTES + 1);
    fs::write(packed.join("package.json"), "{}").unwrap();
    let shim = dir.join("shim");
    fs::create_dir_all(&shim).unwrap();
    fs::copy(packed.join("pi"), dir.join("volta-shim")).unwrap();
    symlink(dir.join("volta-shim"), shim.join("pi")).unwrap();
    let rust = folder("rust", PROGRAM_BYTES + 1);
    let dirs = [rust.clone(), script.clone(), packed, shim];
    let found = |name| crate::runtime::locate::locate_in(name, &dirs);
    assert_eq!(found("pi"), script.join("pi").to_str().map(Into::into));
    assert_eq!(
        crate::runtime::locate::locate_in("pi", &dirs[..1]),
        found(PI_RUST)
    );
    assert_eq!(found(PI_RUST), rust.join("pi").to_str().map(Into::into));
    fs::remove_dir_all(dir).unwrap()
}
