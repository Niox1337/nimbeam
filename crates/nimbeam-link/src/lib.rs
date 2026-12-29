//! The connection between Nimbeam and the phones and other computers that control it.
//! The computer listens, a phone connects to it directly and both prove who they are.

mod client;
mod message;
mod noise;
mod pair;
mod server;
pub mod session;
mod socket;

pub use client::{ClientEvent, Known, Phone, Target};
pub use message::*;
pub use noise::{Identity, KEY_BYTES, from_hex, random, to_hex};
pub use pair::{Invitation, SECRET_BYTES};
pub use server::{Event, Link, Server};
