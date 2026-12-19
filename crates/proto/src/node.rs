//! Messages between the core and a node's agent. The node dials.
//!
//! A copy is stopped only by an explicit `Stop`. A copy that the core does not mention is
//! reported in `Holding` and keeps running until the core answers for that ID.
use crate::secrets::VersionRef;
use kermanich_model::Id;
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

pub const PROTOCOL: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FromNode {
    Hello(Hello),
    /// Every copy on the node, sent after each connection and before anything else.
    Holding(Vec<Held>),
    Copy(CopyState),
    Volume(VolumeState),
    /// Every 5 s. Never written to the store.
    Pulse(Pulse),
    /// `Services` or `Edge` with this revision is in force, read back from the kernel and Envoy.
    Applied {
        services: u64,
        edge: u64,
    },
    /// Problem with the edge configuration. The previous one stays in force.
    EdgeRefused {
        revision: u64,
        why: String,
    },
    Session {
        session: Id,
        event: SessionEvent,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToNode {
    Welcome {
        protocol: u32,
        installation: String,
        now: u64,
    },
    Assign(Box<Assignment>),
    Stop {
        copy: Id,
        reason: String,
    },
    /// Answer to a held copy that the core still wants.
    Keep {
        copy: Id,
    },
    Volume(VolumeOrder),
    Services(Services),
    Edge(Edge),
    /// Everything known at this revision has been sent.
    AllSent {
        revision: u64,
    },
    Session {
        session: Id,
        order: SessionOrder,
    },
    Refused {
        why: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub node: Id,
    pub name: String,
    pub boot: String,
    pub agent_version: String,
    pub protocol_min: u32,
    pub protocol_max: u32,
    /// `linux/arm64`
    pub platform: String,
    pub kernel: String,
    pub cpu_milli: u64,
    pub memory_bytes: u64,
    pub slots: u32,
    /// First address of the node's range for copies.
    pub address: Ipv4Addr,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub copy: Id,
    pub revision: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pulse {
    pub memory_free: u64,
    pub disk_free: u64,
    pub disk_size: u64,
    pub clock: u64,
    /// Microseconds of all CPUs since the machine started.
    #[serde(default)]
    pub cpu_usec: u64,
    #[serde(default)]
    pub copies: Vec<CopyUse>,
}
/// Read from the control group of a copy. Counters only rise, so a lost pulse loses nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyUse {
    pub copy: Id,
    pub cpu_usec: u64,
    /// Without files that the kernel can drop at any time.
    pub memory: u64,
    pub out_of_memory: u64,
    /// Through the edge proxy, if a `Route` leads here: all, and those that failed.
    pub requests: Option<(u64, u64)>,
}

// ---- copies ----

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub copy: Id,
    /// Rises whenever the core changes this assignment. An older one is refused.
    pub revision: u64,
    /// `Service/shop`
    pub workload: String,
    pub workload_id: Id,
    pub namespace_path: String,
    /// Hash of template, configuration and secret versions.
    pub version: String,
    pub restart: Restart,
    pub containers: Vec<Container>,
    pub volumes: Vec<Mount>,
    /// The node fetches these itself, as one envelope for this copy.
    pub secrets: Vec<VersionRef>,
    /// Short names of this namespace resolve here: `shop.laptop.internal`.
    pub search_domain: String,
    pub grace_seconds: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Restart {
    Always,
    /// A job: runs to the end. The node enforces the deadline without the core.
    Never {
        deadline_seconds: u32,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Setup,
    Sidecar,
    Main,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Container {
    pub name: String,
    pub role: Role,
    /// Setup containers that must have finished and sidecars that must have started.
    pub after: Vec<String>,
    /// Always with a digest.
    pub image: String,
    pub command: Option<Vec<String>>,
    pub args: Option<Vec<String>>,
    pub workdir: Option<String>,
    pub user: Option<(u32, u32)>,
    pub env: Vec<(String, EnvValue)>,
    pub files: Vec<File>,
    pub ports: Vec<Port>,
    /// Path and size of temporary space. Equal `name`s in one copy share it.
    pub scratch: Vec<Scratch>,
    pub cpu_milli: u64,
    pub cpu_max_milli: Option<u64>,
    pub memory_bytes: u64,
    pub processes: u32,
    pub started: Option<Check>,
    pub ready: Option<Check>,
    pub stuck: Option<Check>,
    pub stop_signal: Option<String>,
    /// Entries of `relax`: `root-user`, `writable-root`.
    pub relax: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnvValue {
    Text(String),
    Secret {
        what: VersionRef,
        key: String,
    },
    /// Filled in by the node: `name`, `address`, `node`, `cpu`, `memory`.
    Own(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub content: FileContent,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileContent {
    Plain(Vec<u8>),
    Secret { what: VersionRef, key: String },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Port {
    pub name: String,
    pub number: u16,
    pub udp: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scratch {
    pub path: String,
    /// A file name of ASCII letters, digits, `-`, `_` and `.`. Containers of one copy that use the
    /// same name share the space.
    pub name: String,
    pub bytes: u64,
    pub memory: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub probe: Probe,
    pub every_ms: u32,
    pub timeout_ms: u32,
    pub failures: u32,
    /// For `started`: total time allowed.
    pub within_ms: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Probe {
    Http {
        port: u16,
        path: String,
    },
    Tcp {
        port: u16,
    },
    Exec {
        command: Vec<String>,
    },
    /// Running for this long is enough.
    Running {
        ms: u32,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mount {
    pub volume: Id,
    pub container: String,
    pub path: String,
    pub read_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Waiting,
    Starting,
    /// Running. `ready` says whether it should get traffic.
    Running,
    Leaving,
    /// A job ended by itself.
    Finished,
    /// Control group empty and volumes unmounted, read back from the kernel.
    Gone,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyState {
    pub copy: Id,
    pub revision: u64,
    pub phase: Phase,
    pub ready: bool,
    pub address: Option<Ipv4Addr>,
    pub restarts: u32,
    /// Of the main container, if it ended.
    pub exit_code: Option<i32>,
    /// Fixed code: `ImageNotFound`, `OutOfMemory`, `CheckFailed`, `SecretsUnavailable`, …
    pub reason: String,
    pub text: String,
    /// End of the output of the container that failed.
    pub last_output: String,
    pub at: u64,
}

// ---- volumes ----

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeOrder {
    pub volume: Id,
    pub revision: u64,
    pub want: VolumeWant,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolumeWant {
    /// `first` is true only until the core has once seen the volume. Later a missing volume is
    /// reported and never created again.
    Exists { bytes: u64, filesystem: String, first: bool },
    /// Unmounted and renamed, content kept. Can be undone with `Exists { first: false }`.
    Trashed,
    /// Really removed. Sent only after the gate.
    Destroyed,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeState {
    pub volume: Id,
    pub revision: u64,
    pub state: VolumeIs,
    pub text: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolumeIs {
    Ready,
    Trashed,
    Destroyed,
    /// It existed and cannot be found. A person has to decide.
    Missing,
    Failed,
}

// ---- traffic ----

/// Complete picture of the services that programs on this node may call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Services {
    pub revision: u64,
    pub services: Vec<Service>,
    /// Must be true if `services` is empty. Otherwise the node keeps what it has.
    pub on_purpose_empty: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Service {
    pub id: Id,
    /// Full names that resolve to `address`: `shop.shop.laptop.internal`.
    pub names: Vec<String>,
    pub address: Ipv4Addr,
    pub ports: Vec<ServicePort>,
    /// Why there are no targets, such as `scaled to zero`. Without it the node keeps the last list.
    pub no_targets_because: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServicePort {
    pub port: u16,
    pub udp: bool,
    /// `http`, `grpc`, `tcp` or `udp`
    pub protocol: String,
    pub targets: Vec<Target>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub copy: Id,
    pub address: Ipv4Addr,
    pub port: u16,
}

/// Configuration of the Envoy that serves traffic from outside.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub revision: u64,
    pub http_port: u16,
    pub https_port: u16,
    pub hosts: Vec<EdgeHost>,
}
/// The node makes and keeps the private keys and signs with its own local CA in build 1, so no
/// private key travels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeHost {
    pub route: String,
    pub hosts: Vec<String>,
    pub http: HttpMode,
    pub rules: Vec<EdgeRule>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HttpMode {
    Redirect,
    Serve,
    Off,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeRule {
    /// Exact, or a prefix by whole segments when it ends in `/`.
    pub path: String,
    pub service: Id,
    pub port: u16,
    pub timeout_ms: u32,
}

// ---- sessions ----

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionOrder {
    Logs {
        copy: Id,
        container: String,
        tail: u32,
        follow: bool,
    },
    Exec {
        copy: Id,
        container: String,
        command: Vec<String>,
        terminal: bool,
        #[serde(default)]
        size: Option<Size>,
    },
    Input(Vec<u8>),
    EndOfInput,
    Size(Size),
    /// The caller has passed on output of this `cost`.
    Taken(u64),
    Close,
}
/// Each side of a session sends at most this much that the other has not confirmed with `Taken`.
/// So a slow reader slows the program down, and fills nobody's memory.
pub const WINDOW: u64 = 256 << 10;
/// What a message with this many bytes takes of the window. Short ones cost memory too.
pub fn cost(bytes: usize) -> u64 {
    (bytes as u64 + 1024).min(WINDOW)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub rows: u16,
    pub cols: u16,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionEvent {
    Output {
        error: bool,
        bytes: Vec<u8>,
        /// Of a log line: when it was written, in milliseconds since 1970.
        #[serde(default)]
        at: u64,
    },
    /// The program has taken input of this `cost`.
    Taken(u64),
    Ended {
        exit_code: Option<i32>,
        why: String,
    },
}
