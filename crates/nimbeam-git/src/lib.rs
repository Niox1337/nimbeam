pub mod git;
pub mod hash;
pub mod process;
pub mod shell;

#[cfg(windows)]
mod local;

#[cfg(test)]
pub(crate) mod test_util;
