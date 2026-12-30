#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    let _ = nimbeam_core::own_program();
    if let Some(code) = nimbeam_core::run_if_askpass() {
        return code.into();
    }
    if let Some(code) = nimbeam::terminal::run_if_helper() {
        return code;
    }
    if std::env::args().nth(1).as_deref() == Some(nimbeam::KEY_HELPER) {
        return nimbeam::key_helper().into();
    }
    if std::env::args().nth(1).as_deref() == Some(nimbeam_core::SERVICE_ARG) {
        return match nimbeam_core::serve_tool() {
            Ok(()) => 0.into(),
            Err(_) => 2.into(),
        };
    }
    match nimbeam::launch() {
        Ok(()) => 0.into(),
        Err(error) => {
            eprintln!("{error}");
            2.into()
        }
    }
}
