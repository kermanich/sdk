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
