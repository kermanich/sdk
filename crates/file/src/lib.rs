//! Reads, merges and writes kermanich files. No I/O: callers pass contents.
pub mod edit;
pub mod format;
pub mod known;
pub mod load;
pub mod parameters;
pub mod secret;
pub mod swap;
pub mod yaml;

pub use format::{format, write};
pub use load::{
    Account, Desired, Files, Loaded, Read, Seen, Target, load, look, look_at_package, rule, valid_name,
};
pub use parameters::Given;
pub use yaml::{Doc, FileError, parse};
