//! What a machine says about itself beyond its copies: its hardware, updates that are due, and its power. Comes
//! with every `Pulse`. What cannot be read is `Missing` with the reason, and never looks like "well".
pub use crate::numbers::Measured;
use serde::{Deserialize, Serialize};

/// In `Hello::features` of an agent that says `Care` and takes orders about it.
pub const LOOKED_AFTER: &str = "looked-after";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Care {
    /// `None`: not looked yet.
    #[serde(default)]
    pub hardware: Option<Hardware>,
    /// `None`: not looked yet.
    #[serde(default)]
    pub updates: Option<Updates>,
    /// The order that was taken last.
    #[serde(default)]
    pub work: Option<Work>,
    /// `None`: this machine is not told of any UPS.
    #[serde(default)]
    pub power: Option<Power>,
}

// ---- the UPS behind the machine ----

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Power {
    /// `rack1@10.0.0.5:3493`. Machines that say the same hang on the same battery.
    pub ups: String,
    /// The last that was known for sure. Silence does not change it.
    pub is: PowerIs,
    pub since: u64,
    /// Percent, and seconds, if the UPS says them.
    pub charge: Option<u8>,
    pub runtime: Option<u64>,
    /// Why nobody knows how it is now.
    pub silent: Option<String>,
    /// A member of the store runs here, so this machine goes last.
    pub member: bool,
    /// The machine goes down: the step, and whether it is done.
    pub down: Option<(DownStep, bool)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PowerIs {
    Unknown,
    Mains,
    Battery,
    /// On battery, and nearly empty.
    Low,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DownStep {
    /// Copies without data of their own end.
    Programs,
    /// Databases and the rest.
    Data,
    Off,
}

// ---- updates of the system ----

/// What is due. A look at what is there, without asking the servers for anything new.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Updates {
    /// When the servers were asked last, by the clock of the machine. 0: never.
    pub at: u64,
    /// Security updates, as far as the lists of `at` know them.
    pub due: Measured<Vec<Package>>,
    /// How many others there are. They are not installed by themselves.
    pub others: u32,
    /// Why the machine should start again. Empty: no reason is known.
    pub reboot: Vec<String>,
    /// Its own settings let it start again without asking anybody.
    pub alone: bool,
    /// ID of the order that had ended when this was looked at.
    pub after: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    pub from: String,
    pub to: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub id: String,
    pub state: WorkState,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkState {
    Runs,
    Done,
    Failed(String),
}
/// The core sends the same order again until `Care::work` says how it ended. One with a known ID is not
/// done twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CareOrder {
    /// Ask the package servers what is new.
    Look { id: String },
    /// Load the packages, install nothing.
    Fetch { id: String, packages: Vec<Package> },
    /// Install exactly these versions, and nothing else.
    Install { id: String, packages: Vec<Package> },
    /// Start again, but only if this is still the boot that is meant.
    Reboot { id: String, boot: String },
    /// The UPS is nearly empty. There is no way back to an earlier step.
    Down { step: DownStep },
}

// ---- hardware ----

/// Counts are of the last 24 hours, also over a reboot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hardware {
    /// By the clock of the machine, as `Pulse::clock`.
    pub at: u64,
    pub memory: Measured<Memory>,
    pub disks: Vec<Disk>,
    pub heat: Measured<Heat>,
    pub ports: Vec<Port>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    /// Errors that ECC has put right. Without ECC, or without a driver for it, nobody knows.
    pub corrected: Measured<Corrected>,
    /// Of memory or of a processor, from the counters and from the kernel log.
    pub uncorrected: u64,
    /// What the kernel no longer uses because it was broken, in bytes, since the machine started.
    pub lost: u64,
    /// Machine checks of which the log does not say how bad they were.
    pub checks: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Corrected {
    pub all: u64,
    /// The module with the most, and how many.
    pub module: String,
    pub most: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    /// `sda`
    pub name: String,
    pub model: String,
    /// To find it in the rack.
    pub serial: String,
    pub state: Measured<DiskState>,
    /// It could be read at some time before.
    pub known: bool,
    /// Places that could not be read or written, new within 24 hours.
    pub errors: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskState {
    pub at: u64,
    /// The disk itself says that it fails, in our words. Empty: it says that it is well.
    pub failing: Vec<String>,
    /// Percent of the writing that it was built for. May be more than 100.
    pub worn: Option<u32>,
    /// Spare room in percent, and the limit that the maker has set.
    pub spare: Option<(u8, u8)>,
    /// Places that wait to be replaced now.
    pub bad: u64,
    pub celsius: Option<i64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heat {
    /// The one that is nearest to its limit.
    pub sensor: String,
    /// Thousandths of a degree Celsius.
    pub now: i64,
    /// `None`: no sensor names one, so nobody can say whether it is too hot.
    pub limit: Option<i64>,
    /// How often processors were slowed down because of heat within the last 10 minutes.
    pub slowed: u64,
}
/// A real network port that is switched on, or a member of a bond.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Port {
    pub name: String,
    pub carrier: bool,
    /// It had one at some time before. An empty socket is no fault.
    pub known: bool,
    pub bond: Option<String>,
}
