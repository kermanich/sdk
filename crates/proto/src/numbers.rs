//! What a node counts about traffic, by version of a service. Never written to the store.
//!
//! All counts only rise. `since` names the counter: when it differs from the last one, the counter
//! began again and the two must not be subtracted. A number that is not known is `Missing` with the
//! reason and never 0. A version without traffic is `Known` with 0.
use kermanich_model::Id;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Numbers {
    /// When the agent started, in milliseconds since 1970. A gap in `at` is a gap in the numbers.
    pub agent_started: u64,
    pub at: u64,
    pub versions: Vec<VersionNumbers>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionNumbers {
    pub service: Id,
    pub port: u16,
    pub version: String,
    /// What the proxy of this node saw. Only for `http` and `grpc`.
    pub http: Measured<HttpCounts>,
    /// Connections and flows that the kernel of this node led to a copy.
    pub connections: Measured<ConnectionCounts>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Measured<T> {
    Known(T),
    Missing(String),
}
impl<T> Measured<T> {
    pub fn known(&self) -> Option<&T> {
        match self {
            Measured::Known(t) => Some(t),
            Measured::Missing(_) => None,
        }
    }
}
/// One request counts once, whatever was tried again inside.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpCounts {
    pub since: u64,
    /// Requests that have ended.
    pub requests: u64,
    /// HTTP 5xx, a gRPC status that means a fault of the server, a reset, or a timeout.
    pub errors: u64,
    /// HTTP 4xx and the gRPC statuses that mean the same.
    pub client_errors: u64,
    /// Requests that are running now. The only number that can fall.
    pub active: u64,
    /// Upper bound in milliseconds, and how many requests took at most that long. The last bound is
    /// `u32::MAX` and counts all whose time is known: the proxy counts times some seconds later than
    /// `requests`, so only this number may be compared with the others.
    pub millis: Vec<(u32, u64)>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionCounts {
    pub since: u64,
    /// New connections, or flows for `udp`.
    pub opened: u64,
    /// Of these, those that the copy accepted. `None` for `udp`, which has no such answer.
    pub answered: Option<u64>,
    /// Of these, those that the copy refused before they were open. `None` for `udp`.
    pub refused: Option<u64>,
}
/// Who carries `http` and `grpc` between programs on this node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyState {
    /// False: the kernel does, for each connection instead of each request.
    pub serves: bool,
    pub why: String,
    pub at: u64,
}
