/// What the user asks for in the settings of computer use.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ComputerWork {
    Install,
    /// Lets the driver guide the user through the two permissions of the system.
    Grant,
}

/// The program that operates applications for agents, as the settings show it.
#[derive(Default)]
pub struct ComputerSetup {
    /// None until the folder was looked at.
    pub installed: Option<bool>,
    /// The share of the download that has arrived.
    pub loading: Option<f32>,
    /// Whether the system lets it work. None until it was asked.
    pub granted: Option<bool>,
    pub asking: bool,
    pub problem: String,
    pub work: Option<ComputerWork>,
}
