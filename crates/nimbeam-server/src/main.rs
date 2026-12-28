//! The program that Nimbeam starts on a host to work in the project folders there.
use std::process::ExitCode;

fn main() -> ExitCode {
    match nimbeam_core::serve() {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
