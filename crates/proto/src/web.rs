//! What `kermanich ui` says to the web console on `/run/kermanich-ui/login.sock`. The kernel tells the
//! console who asks, so there is no password.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// A code that signs the caller in once, within two minutes.
    Login,
    /// Ends every session of the caller; as root, those of everybody.
    SignOut,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Open { address: String, code: String, seconds: u32 },
    Done(String),
}
