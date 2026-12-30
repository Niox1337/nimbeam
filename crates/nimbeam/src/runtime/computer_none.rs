//! Systems on which agents cannot operate applications.

use super::Notify;
use crate::State;
use nimbeam_core::{Act, Ask, Seat, ServiceCall};

const NOT_HERE: &str = "This works only on a Mac.";

#[derive(Default)]
pub struct Computer;

impl Computer {
    pub fn tick(&mut self, _: &mut State) {}

    pub fn approval(&self, _: Seat, _: &Act) -> Result<Option<Ask>, String> {
        Err(NOT_HERE.into())
    }

    pub fn run(&mut self, _: Seat, _: Act, call: ServiceCall, _: &Notify) {
        call.reply(NOT_HERE, true)
    }
}

#[derive(Default)]
pub struct SetupJob;

pub fn set_up_computer(_: &mut State, _: &mut SetupJob, _: &Notify) {}
