//! Nimbeam on a phone: follows the threads of the computer and answers their requests. The
//! projects in `android/` and `ios/` package it. Empty on other systems.
#![cfg(any(test, target_os = "android", target_os = "ios"))]

mod app;
mod host;
#[cfg(test)]
mod tests;
mod view;

use nimbeam_link::session;

#[cfg(any(target_os = "android", target_os = "ios"))]
fn options() -> cpui::Options {
    cpui::Options::new("Nimbeam").themes(
        view::theme(false, &<_>::default()),
        view::theme(true, &<_>::default()),
    )
}

/// Called by the system once the activity exists.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(android: cpui::AndroidApp) {
    let Some(dir) = android.internal_data_path() else {
        return;
    };
    let host = host::Android::new(&android);
    if let Err(error) = cpui::run(android, options(), app::Remote::new(dir, host)) {
        eprintln!("nimbeam: {error}")
    }
}

/// Called by `main` in `ios/main.m`. Returns only if the app cannot start.
#[cfg(target_os = "ios")]
#[unsafe(no_mangle)]
extern "C" fn nimbeam_main(directory: *const std::ffi::c_char) {
    use std::{
        ffi::{CStr, OsStr},
        os::unix::ffi::OsStrExt,
        path::PathBuf,
    };

    // SAFETY: The host holds the directory URL throughout this call.
    let bytes = unsafe { CStr::from_ptr(directory) }.to_bytes();
    let dir = PathBuf::from(OsStr::from_bytes(bytes));
    if let Err(error) = cpui::run(options(), app::Remote::new(dir, host::Apple)) {
        eprintln!("nimbeam: {error}")
    }
}
