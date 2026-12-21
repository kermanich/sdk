//! Reads, merges and writes kermanich files. No I/O: callers pass contents.
pub mod edit;
pub mod format;
pub mod load;
pub mod secret;
pub mod yaml;

pub use format::{format, write};
pub use load::{Account, Desired, Files, Loaded, Read, Target, load, valid_name};
pub use yaml::{Doc, FileError, parse};
