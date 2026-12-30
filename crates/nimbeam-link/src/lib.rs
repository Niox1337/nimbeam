//! The connection between Nimbeam and the phones and other computers that control it.
//! The computer listens, a phone connects to it directly or through a relay and both prove who
//! they are.

mod client;
mod hub;
mod message;
mod noise;
mod pair;
mod relay;
mod server;
pub mod session;
mod socket;
mod tls;

pub use client::{ClientEvent, Known, Phone, Target};
pub use hub::serve_relay;
pub use message::*;
pub use noise::{Identity, KEY_BYTES, from_hex, random, to_hex};
pub use pair::{Invitation, SECRET_BYTES};
pub use relay::{RELAY, Relay};
pub use server::{Event, Link, Server};
pub use socket::Proxies;
