//! The relay as a program for a server of the user.
use nimbeam_link::serve_relay;
use nimbeam_style::{PHONE_ICON, phone_page};
use std::{net::TcpListener, process::ExitCode};

fn main() -> ExitCode {
    let address = std::env::args().nth(1);
    let address = address.as_deref().unwrap_or("127.0.0.1:47824");
    match TcpListener::bind(address) {
        Ok(listener) => {
            println!("Listening on {address}");
            serve_relay(&listener, (phone_page(true).leak().as_bytes(), PHONE_ICON));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Could not listen on {address}: {e}\nUsage: nimbeam-relay [address:port]");
            ExitCode::FAILURE
        }
    }
}
