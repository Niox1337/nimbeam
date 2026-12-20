pub mod diff;
pub mod edit;
pub mod git;
pub mod graph;
pub mod hash;
pub mod lines;
pub mod process;
pub mod shell;

pub use lines::LineEnding;

#[cfg(windows)]
mod local;

#[cfg(test)]
pub(crate) mod test_util;
