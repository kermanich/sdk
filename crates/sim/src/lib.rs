//! A simulated cloud behind the `Engine` trait, with seeded faults and a judge.
//!
//! The cloud outlives its callers: clones share one state, so a test can drop a controller in the
//! middle of a call and start another. A call that was sent still lands. Time is `tokio::time`.
mod cloud;
mod engine;
mod judge;

pub use cloud::{Cloud, Entry, Fate, Faults, Thing};
pub use engine::{LISTING_DELAY, LONGEST_CALL};
pub use judge::{Claim, Damage};
