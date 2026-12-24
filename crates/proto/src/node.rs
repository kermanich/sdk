//! Messages between the core and a node's agent. The node dials.
//!
//! A copy is stopped only by an explicit `Stop`. A copy that the core does not mention is
//! reported in `Holding` and keeps running until the core answers for that ID.
use crate::{
    backup::BackupSource,
    disk::{CopyIs, Mark, Source},
    secrets::VersionRef,
    version::Program,
};
pub use crate::{care::*, join::*, network::*, numbers::*};
use kermanich_model::Id;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr},
};

pub const PROTOCOL: u32 = 1;
/// With lists as changes, terms of leaders, and networks of several nodes.
pub const PROTOCOL_MAX: u32 = 2;

// Read and used one at a time. A box would only make every use longer.
#[allow(clippy::large_enum_variant)]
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
        #[serde(default)]
        network: u64,
        /// Hosts of the `Edge` that are not served as it says, and why: the `route` of each. What was served
        /// before goes on, and so does everything else.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        left_out: BTreeMap<String, String>,
    },
    /// Some weight or copy of this revision could not be put in force. The old ones stay.
    ServicesRefused {
        revision: u64,
        why: String,
    },
    /// The same for the network. The node also takes no new copies until a revision fits.
    NetworkRefused {
        revision: u64,
        why: String,
    },
    /// When it changes, and after each connection.
    Proxy(ProxyState),
    /// How a backup ended. Again after a new connection, until the core sends `BackupOrder::Stop` for it.
    Backup(crate::backup::BackupSaid),
    /// The same for a test. Only for a core that has ordered one.
    BackupTested(crate::backup::BackupTested),
    /// How far a backup or a test is, once a minute. Only for a core that has ordered one.
    BackupMoves {
        run: Id,
        moves: crate::backup::Moves,
    },
    /// While the files of a backup come into the disk of this order: what that waits for. Empty: it goes on. Only when
    /// it changes, and only for an order with a backup, which no core gives that does not know this.
    Filling {
        volume: Id,
        revision: u64,
        waits: String,
    },
    /// Every 5 s. After a connection first those of the last 15 minutes.
    Numbers(Box<Numbers>),
    /// A change did not fit to what the node has.
    SendWhole(List),
    /// First and only question of a machine that is no node yet.
    Join(Box<JoinRequest>),
    /// Answer to `DoYouSee`.
    Seen {
        question: u64,
        node: Id,
        seen: bool,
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
// Read and used one at a time. A box would only make every use longer.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToNode {
    Welcome {
        protocol: u32,
        installation: String,
        now: u64,
        /// Rises with each leader. A node refuses an older one of the same `history`.
        #[serde(default)]
        term: u64,
        /// Changes when the store was restored from a backup. The node then keeps everything.
        #[serde(default)]
        history: String,
        /// The core that leads.
        #[serde(default)]
        program: Program,
        /// The newest format that may be written, also to the node's own disk.
        #[serde(default = "crate::version::first_format")]
        format: u32,
        /// Which store it is. The marks on disks of test environments name it (`disk::Mark`).
        #[serde(default)]
        identity: String,
    },
    /// This member does not lead. It closes the connection after this.
    NotLeader {
        leader: Option<CoreAt>,
    },
    /// All members that a node may dial from now on. An empty list is ignored.
    Cores(Vec<CoreAt>),
    /// Answer to `Join`.
    Joining(JoinAnswer),
    Network(Box<NetworkState>),
    NetworkChange(Box<NetworkChange>),
    ServicesChange(Box<ServicesChange>),
    /// Has this node answered you within the last 3 s?
    DoYouSee {
        question: u64,
        node: Id,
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
    /// Only to agents with the feature `looked-after`.
    Care(CareOrder),
    Services(Services),
    Edge(Edge),
    /// Only to agents with the feature `MOVES`.
    Moving(Moving),
    /// Only to agents with the feature `BACKS_UP`.
    Backup(crate::backup::BackupOrder),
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
    /// What it offers to copies: the machine without what it keeps for the system.
    pub cpu_milli: u64,
    pub memory_bytes: u64,
    pub slots: u32,
    /// First address of the node's range for copies.
    pub address: Ipv4Addr,
    /// The key that this node proves in TLS. Over a network it must be the one of the connection.
    #[serde(default)]
    pub key: Option<crate::tls::PublicKey>,
    /// What this agent can do beyond protocol 1: see `FEATURES`.
    #[serde(default)]
    pub features: Vec<String>,
    /// WireGuard's public key, in its usual base64. Empty: no tunnel.
    #[serde(default)]
    pub tunnel_key: String,
    /// Where other nodes reach the tunnel, as the machine itself sees it.
    #[serde(default)]
    pub endpoint: Option<std::net::SocketAddr>,
    /// Largest packet that fits through the tunnel from this machine.
    #[serde(default)]
    pub packet_size: u32,
    /// CPU and memory of the whole machine. `None`: an agent that offers all of it.
    #[serde(default)]
    pub whole: Option<(u64, u64)>,
    /// Its settings say that it shall run no programs. Counts only when the core sees it for the first
    /// time. Later people decide with `CloseNode` and `OpenNode`.
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub program: Program,
    /// The UUID that the firmware gives to this hardware. Its management controller names the same one, and
    /// that shows that the two belong together. Empty: the firmware has none.
    #[serde(default)]
    pub hardware: String,
    /// Every address of the machine with the length of its network, without ours and those that move.
    #[serde(default)]
    pub networks: Vec<(IpAddr, u8)>,
    /// Hardware addresses of its network cards.
    #[serde(default)]
    pub macs: Vec<[u8; 6]>,
    /// Why keys of this node do not open, so that it has no secrets, certificates or tunnel. Empty: they open,
    /// or the agent is older than this field. An agent says it once and starts anew when they open.
    #[serde(default)]
    pub locked: String,
    /// What the notes of this machine say about its installation: `test`, or empty. See `mode`.
    #[serde(default)]
    pub mode: String,
    /// Names in its `node.yaml` that nobody knows, one sentence for each. They do nothing.
    #[serde(default)]
    pub unknown: Vec<String>,
}
/// Everything that `Assignment::needs` may name.
pub const FEATURES: [&str; 6] =
    ["lasting-address", "host-access", "certificates", "registry-logins", "tokens", "shared-files"];
/// In `Hello::features` of a machine that can make encrypted volumes. Its agent is new enough, and the
/// machine has the program for it.
pub const ENCRYPTS: &str = "encrypted-volumes";
/// In `Hello::features` of an agent that makes snapshots and new volumes from them.
pub const SNAPSHOTS: &str = "volume-snapshots";
/// In `Hello::features` of an agent that knows `anew` in `VolumeWant::Exists`. An older one says `Missing` again.
pub const ANEW: &str = "volumes-anew";
/// How `FromNode::Filling::waits` begins while nothing comes. Any other text says how far it is.
pub const NOT_COMING: &str = "its backup does not come at the moment";
/// In `Hello::features` of an agent that uses disks of the cloud (EBS) and can let go of them.
pub const EBS: &str = "ebs";
/// The agent can map images of Ceph: the programs `rbd`, `rados` and `ceph` are there.
pub const CEPH: &str = "ceph-rbd";
/// In `Hello::features` of an agent that knows `SessionOrder::Connect`. An older one could not read the message.
pub const CONNECTS: &str = "connections";
/// In `Hello::features` of an agent that takes over addresses with VRRP.
pub const MOVES: &str = "moving-addresses";
/// In `Hello::features` of an agent that can announce the same addresses to routers with BGP. Others get no list
/// with `Moving::bgp`: they would settle it with VRRP.
pub const SPEAKS_BGP: &str = "bgp";
/// In `Hello::features` of an agent whose proxy answers `Edge::proofs`.
pub const PROVES: &str = "answers-on-port-80";
/// In `Hello::features` of an agent that knows `NetworkState::ways_out`. Others do not get the list.
pub const WAYS_OUT: &str = "ways-out-by-name";
/// Room before the data of an encrypted volume for what LUKS notes. Always the same and never left to
/// `cryptsetup`, because a disk that is copied to a machine with another default would be too small there.
pub const LUKS_BYTES: u64 = 16 << 20;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub copy: Id,
    pub revision: u64,
}
/// Volumes take their room only when they are written. So `promised` says what may come and `used` what is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pool {
    /// What all volumes together may be promised.
    pub bytes: u64,
    pub promised: u64,
    /// In percent, of data or of LVM's own notes, whichever is fuller. At 100 every volume fails.
    pub used: u8,
    /// Bytes that only snapshots still hold. `None`: there are no snapshots, or nobody can say, because a volume is
    /// switched off.
    #[serde(default)]
    pub held: Option<u64>,
}
/// Room of deleted files that was given back to the pool of a volume.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trimmed {
    /// When this was last done to the end, in seconds. 0: not yet.
    pub at: u64,
    /// Bytes that came back to the pool then.
    pub back: u64,
    /// Bytes that the volume gave up then, and that its snapshots still hold.
    pub held: u64,
    /// Why the last try did not get to the end. Empty: it did.
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pulse {
    /// Room for volumes. `None`: nobody has asked for a volume yet, the disk gives no answer, or the agent is
    /// older than this field.
    #[serde(default)]
    pub pool: Option<Pool>,
    pub memory_free: u64,
    pub disk_free: u64,
    pub disk_size: u64,
    pub clock: u64,
    /// Microseconds of all CPUs since the machine started.
    #[serde(default)]
    pub cpu_usec: u64,
    #[serde(default)]
    pub copies: Vec<CopyUse>,
    /// Copies that run and whose use could not be read, with the reason.
    #[serde(default)]
    pub missing: Vec<(Id, String)>,
    /// Nodes that answered this one within the last 3 s.
    #[serde(default)]
    pub saw: Vec<Id>,
    /// Certificates and tokens of copies that are due and that nobody could renew.
    #[serde(default)]
    pub late: Vec<Late>,
    /// Addresses that move, as far as this machine may have them.
    #[serde(default)]
    pub moving: Vec<MovingHere>,
    /// About the machine itself. `None`: an agent that is older than this field.
    #[serde(default)]
    pub care: Option<Box<Care>>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Late {
    pub copy: Id,
    /// `certificate`, or the file of a token.
    pub what: String,
    /// The old one works until then.
    pub until: u64,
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
    /// Share of the last 10 s in which something in the copy waited for a CPU, in 1/100 %.
    #[serde(default)]
    pub cpu_pressure: Option<u32>,
    #[serde(default)]
    pub memory_pressure: Option<u32>,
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
    /// Folders on servers of somebody else. No disk of a node belongs to them, so they bind the copy to none.
    #[serde(default)]
    pub shared: Vec<Shared>,
    /// The node fetches these itself, as one envelope for this copy.
    pub secrets: Vec<VersionRef>,
    /// Short names of this namespace resolve here: `shop.laptop.internal`.
    pub search_domain: String,
    pub grace_seconds: u32,
    /// What the node must be able to do, from `FEATURES`. One that it does not know makes it refuse
    /// the copy with `NotSupported`: nothing is left out in silence.
    #[serde(default)]
    pub needs: Vec<String>,
    /// Host name of the copy, such as `pg-0`. Otherwise its ID.
    #[serde(default)]
    pub name: Option<String>,
    /// Address that the copy keeps wherever it runs.
    #[serde(default)]
    pub lasting_address: Option<Ipv4Addr>,
    #[serde(default)]
    pub host: Option<HostAccess>,
    /// The node keeps a certificate for the copy in `/run/identity`.
    #[serde(default)]
    pub certificate: bool,
    /// The node keeps these in `/run/identity`.
    #[serde(default)]
    pub tokens: Vec<TokenFile>,
    /// For private registries. Their values come in the envelope of the copy.
    #[serde(default)]
    pub logins: Vec<Login>,
}
/// A folder on an NFS server, version 4.1. Many copies on many machines use it at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shared {
    pub volume: Id,
    pub container: String,
    pub path: String,
    pub read_only: bool,
    /// A name or an address. The machine looks it up, not the copy.
    pub server: String,
    /// The folder there.
    pub from: String,
}
/// Which secret opens a registry. No version: a new password is used for the next pull, and no copy starts
/// again because of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// `ghcr.io` or `ghcr.io/acme`. It is sent nowhere else.
    pub registry: String,
    pub namespace: Id,
    /// With the keys `username` and `password`.
    pub secret: Id,
    /// Another host that gives tokens for this registry, such as `gitlab.com`. Always with TLS.
    #[serde(default)]
    pub login_at: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenFile {
    pub audience: String,
    /// A name in `/run/identity`.
    pub file: String,
}
/// What a copy of a `NodeService` may use of the machine. The core has checked the grant.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostAccess {
    /// No address of its own: it uses the network of the machine.
    pub network: bool,
    pub folders: Vec<HostFolder>,
    /// `/dev/fuse`
    pub devices: Vec<String>,
    /// `CAP_NET_ADMIN`
    pub capabilities: Vec<String>,
    /// The signed object that allows this, for logs.
    pub grant: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostFolder {
    pub container: String,
    /// On the machine. Must exist.
    pub from: String,
    pub path: String,
    pub read_only: bool,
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

/// In seconds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRule {
    pub every: u64,
    pub keep: u64,
}
/// A snapshot on the same node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotSource {
    pub volume: Id,
    /// When it was made, in seconds. Its name.
    pub at: u64,
    /// Opens it, if that volume is encrypted.
    pub key: Option<VersionRef>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeOrder {
    pub volume: Id,
    pub revision: u64,
    pub want: VolumeWant,
    /// Nobody mounts it until an order comes without this: a capture or a reset, by its ID. An agent without
    /// `disk::COPIES` does not know this, and so it never says `VolumeState::closed`.
    #[serde(default)]
    pub closed_for: Option<Id>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolumeWant {
    /// `first` is true only until the core has once seen the volume. Later a missing volume is
    /// reported and never created again.
    Exists {
        bytes: u64,
        filesystem: String,
        first: bool,
        /// A new disk is encrypted with this. The node gets it from the courier with an envelope that is
        /// asked for under the ID of the volume. Without it the disk is not encrypted.
        #[serde(default)]
        key: Option<VersionRef>,
        /// The node makes them and lets them go by itself, so it goes on without the core.
        #[serde(default)]
        snapshots: Option<SnapshotRule>,
        /// A person wants one now. The time of the wish, in seconds, so that it is granted once. 0: nobody.
        #[serde(default)]
        take: u64,
        /// The new disk begins with this content. Without it nothing is made, least of all an empty disk.
        #[serde(default)]
        from: Option<SnapshotSource>,
        /// The same with the files of a backup. Only to agents with `BACKS_UP`: another one would not see this line.
        #[serde(default)]
        backup: Option<BackupSource>,
        /// The volume is lost, and a person decided that a new one takes its place: an empty one, or with `backup` one
        /// with its files. This names the decision: another one for each answer. A node accepts each once, only together with `first`, and only while it finds nothing
        /// of the old volume. `first` alone never says this, because the core can have missed that it was ready.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anew: Option<Id>,
    },
    /// Unmounted and renamed, content kept. Can be undone with `Exists { first: false }`.
    Trashed,
    /// Really removed. Sent only after the gate.
    Destroyed,
    /// A disk of the cloud, attached to this machine. Only for agents with `EBS`: another variant than
    /// `Exists`, so that no other agent can take it for a local disk.
    Attached {
        /// `vol-0abc`, by which the machine finds it.
        disk: String,
        bytes: u64,
        filesystem: String,
        /// As in `Exists`. Even then only a disk that can be read and is blank gets a file system.
        first: bool,
        /// It is always encrypted.
        key: VersionRef,
        /// As in `Exists`: the decision of a person for a disk that is blank and had content.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anew: Option<Id>,
    },
    /// Unmount it, close it, and never use it again: it goes to another machine.
    Released,
    /// An image of a Ceph cluster that somebody else runs. This machine maps it. Only for agents with `CEPH`.
    Image {
        is: CephImage,
        bytes: u64,
        filesystem: String,
        /// As in `Exists`. Once the image was complete on a machine, that machine no longer believes it.
        first: bool,
        /// It is always encrypted.
        key: VersionRef,
        over: TakeOver,
        /// The next three are as in `Exists`. No agent can do them yet, and each says so.
        #[serde(default)]
        snapshots: Option<SnapshotRule>,
        #[serde(default)]
        take: u64,
        #[serde(default)]
        from: Option<SnapshotSource>,
        #[serde(default)]
        backup: Option<BackupSource>,
        /// As in `Exists`: the decision of a person for an image that is gone or blank.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anew: Option<Id>,
    },
    /// The image is deleted with everything on it. Sent only after the gate, to any machine that can do it.
    ImageGone { is: CephImage, over: TakeOver },
    // The next four only in test installations, for agents with `disk::COPIES`. They are variants of their own, so that
    // no other agent takes them for something else.
    /// A disk of its own with the content of the volume `of`, which has to be closed for `capture` when it is made.
    /// Nothing ever writes to it. `Destroyed` removes it, and is sent only after the gate.
    Captured {
        of: Id,
        capture: Id,
        /// As in `Exists`.
        first: bool,
        key: Option<VersionRef>,
        /// Opens the volume that it is made from.
        key_of: Option<VersionRef>,
    },
    /// The copy `mark.number` is the disk of this volume.
    Copy {
        mark: Mark,
        bytes: u64,
        filesystem: String,
        /// True until this number was once seen.
        first: bool,
        key: Option<VersionRef>,
        from: Source,
        /// Copies with a lower number go. Never the base. 0: none.
        gone_below: u64,
    },
    /// Copy 1 becomes the base: nothing writes to it any more, and all later ones begin with it. It has to be closed.
    Base { mark: Mark, key: Option<VersionRef>, from: Source },
    /// All copies of this volume go, also the base. The machine compares the mark on each disk with this one.
    CopyGone { mark: Mark, from: Source },
}
impl VolumeWant {
    /// The backup that a new disk still has to be made from.
    pub fn backup(&self) -> Option<&BackupSource> {
        match self {
            VolumeWant::Exists { backup, .. } | VolumeWant::Image { backup, .. } => backup.as_ref(),
            _ => None,
        }
    }
}
/// Where the image `vol-<ID>` of a volume is, and with which login.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CephImage {
    /// The ID (`fsid`) of the cluster. Another cluster with the same address is not the same one.
    pub cluster: String,
    pub monitors: Vec<String>,
    pub pool: String,
    /// The RADOS namespace in the pool. Empty: none.
    #[serde(default)]
    pub space: String,
    /// `kermanich`, for `client.kermanich`.
    pub user: String,
    /// The secret of the user, under the name `key`.
    pub login: VersionRef,
}
/// In what a machine says about an image while a program still has it open. The core tells people by these words.
pub const TAKEN: &str = "the image was taken away from this machine";
/// What a machine may do with the lock of another client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TakeOver {
    /// Nothing.
    #[default]
    No,
    /// Put that client on the blocklist, read it back, and take the lock.
    ShutOut,
    /// The same. And it is proven that the machine that had the image is off, so a lock that names no single
    /// client can go as well.
    Off,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeState {
    pub volume: Id,
    pub revision: u64,
    pub state: VolumeIs,
    pub text: String,
    /// `None`: an agent that is older than this field.
    #[serde(default)]
    pub encrypted: Option<bool>,
    /// When the snapshots were made that are there, in seconds, the oldest first. `None` as above.
    #[serde(default)]
    pub snapshots: Option<Vec<u64>>,
    /// `None`: an agent that is older than this field, or a disk that is not trimmed.
    #[serde(default)]
    pub trim: Option<Trimmed>,
    /// No program has it open, and none will get it until the order for this capture or reset is over.
    #[serde(default)]
    pub closed: Option<Id>,
    /// All disks that carry the mark of this volume, read from LVM just now. `None`: it is no copy.
    #[serde(default)]
    pub copies: Option<Vec<CopyIs>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolumeIs {
    Ready,
    Trashed,
    Destroyed,
    /// It existed and cannot be found. A person has to decide.
    Missing,
    Failed,
    /// Nothing on this machine uses the disk of the cloud or the image any more, read back from the kernel.
    Released,
}

// ---- traffic ----

/// Complete picture of the services that programs on this node may call.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// How traffic is divided between versions. Empty: all copies get the same.
    #[serde(default)]
    pub split: Vec<Part>,
    /// Only a copy on the caller's own node is used: `NodeService`.
    #[serde(default)]
    pub same_node_only: bool,
}
/// Weights are relative: 5 and 95, or 1 and 19. A version that a split does not name gets nothing.
/// One that has no copy gives its share to the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub version: String,
    pub weight: u32,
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
    #[serde(default)]
    pub version: String,
    /// Where it runs. `None`: here.
    #[serde(default)]
    pub node: Option<Id>,
}

/// Is `namespace` one of these, or below one of them?
pub fn lets_in(allow: &[String], namespace: &str) -> bool {
    let below = |a: &String| {
        a == namespace || namespace.strip_prefix(a.trim_end_matches('/')).is_some_and(|r| r.starts_with('/'))
    };
    allow.iter().any(below)
}
/// Configuration of the Envoy that serves traffic from outside.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub revision: u64,
    pub http_port: u16,
    pub https_port: u16,
    pub hosts: Vec<EdgeHost>,
    /// Where the proxy sends spans. `None`: nowhere.
    #[serde(default)]
    pub tracing: Option<Tracing>,
    /// PEM: the authorities of the installation, the one that signs first. For people who call from this machine.
    #[serde(default)]
    pub roots: String,
    /// What an authority wants to read on port 80 while it checks a name.
    #[serde(default)]
    pub proofs: Vec<EdgeProof>,
    /// Namespaces whose rules may be served, with all below them. `None`: all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<Vec<String>>,
}
impl Edge {
    pub fn lets_in(&self, r: &EdgeRule) -> bool {
        let named = |l: &Vec<String>| r.namespace.as_ref().is_some_and(|n| lets_in(l, n));
        self.allow.as_ref().is_none_or(named)
    }
}
/// Answered by the proxy itself, before every route and also for a name that no route has. Nothing else below
/// `/.well-known/acme-challenge/` is taken from the program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeProof {
    pub host: String,
    pub token: String,
    pub text: String,
}
impl EdgeProof {
    pub fn path(&self) -> String {
        format!("/.well-known/acme-challenge/{}", self.token)
    }
}
/// Addresses that go to another machine when theirs fails, and the machines that may have them. The same for
/// all, so that every machine comes to the same order without asking anybody.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moving {
    pub revision: u64,
    pub addresses: Vec<MovingAddress>,
    pub machines: Vec<EdgeMachine>,
    /// The first in the order takes an address back when it works again. That breaks connections.
    pub preempt: bool,
    /// All machines have all addresses and announce them to these routers. `None`: one machine has each, by VRRP.
    #[serde(default)]
    pub bgp: Option<Bgp>,
    /// Must be true if `addresses` is empty. Otherwise the node keeps what it has.
    pub on_purpose_empty: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bgp {
    /// Number of our own autonomous system.
    pub asn: u32,
    pub routers: Vec<Router>,
    /// A lost machine is noticed after 0.9 s and not after 9 s, if the router does it too.
    pub bfd: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Router {
    pub address: IpAddr,
    pub asn: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovingAddress {
    pub address: IpAddr,
    /// Number of the virtual router in VRRP, 1 to 255. Other equipment in the network must not use it.
    pub number: u8,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeMachine {
    pub node: Id,
    pub name: String,
    /// As in `Hello::networks`. Nobody else is heard.
    pub networks: Vec<(IpAddr, u8)>,
    /// As in `Hello::macs`. Whoever has an address with one of these is no stranger.
    #[serde(default)]
    pub macs: Vec<[u8; 6]>,
    /// It gives up what it has and takes nothing, because of a drain for example.
    pub out: bool,
}
/// Whether this address belongs to that network. One that has room for a single address is none.
pub fn contains((net, bits): (IpAddr, u8), a: IpAddr) -> bool {
    match (net, a) {
        (IpAddr::V4(n), IpAddr::V4(a)) if (1..32).contains(&bits) => {
            (n.to_bits() ^ a.to_bits()) >> (32 - u32::from(bits)) == 0
        }
        (IpAddr::V6(n), IpAddr::V6(a)) if (1..128).contains(&bits) => {
            (n.to_bits() ^ a.to_bits()) >> (128 - u32::from(bits)) == 0
        }
        _ => false,
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovingHere {
    pub address: IpAddr,
    pub holds: bool,
    /// Why this machine could not take it now. Empty: it could, or has it.
    pub why: String,
    /// Hardware address of somebody else who uses the same address.
    pub stranger: Option<String>,
    /// It has the address, and yet not all is well: its messages do not go out, for example.
    #[serde(default)]
    pub but: String,
}
/// Where spans go, in OTLP.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tracing {
    /// A name or an address.
    pub host: String,
    pub port: u16,
    pub tls: bool,
    /// OTLP over HTTP and not over gRPC.
    pub http: bool,
    /// Share of the requests in millionths.
    pub sample: u32,
}
impl Tracing {
    /// From `http://10.0.0.5:4317`. Without a port: the usual one of OTLP.
    pub fn at(to: &str, http: bool, sample: u32) -> Result<Tracing, String> {
        let (tls, rest) = match (to.strip_prefix("http://"), to.strip_prefix("https://")) {
            (Some(r), _) => (false, r),
            (_, Some(r)) => (true, r),
            _ => return Err("must begin with http:// or https://".into()),
        };
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let usual = if http { 4318 } else { 4317 };
        let (host, port) = match rest.split_once(':') {
            Some((h, p)) => (h, p.parse().ok().filter(|p| *p > 0).ok_or("has no valid port")?),
            None => (rest, usual),
        };
        let t = Tracing { host: host.into(), port, tls, http, sample };
        t.check().map(|()| t)
    }
    /// Whatever comes over the network is checked again where it is used.
    pub fn check(&self) -> Result<(), String> {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
        let host = !self.host.is_empty() && self.host.len() <= 253 && self.host.chars().all(plain);
        if !host {
            return Err("needs the name or the IPv4 address of a machine, and nothing after the port".into());
        }
        if self.port == 0 || self.sample > 1_000_000 {
            return Err("has a port or a share that is not possible".into());
        }
        Ok(())
    }
}
/// The node makes and keeps the private keys and signs with its own local CA in build 1, so no
/// private key travels.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeHost {
    /// ID of the `Route`. Several with a `,` between them if they share these hosts, the owner first.
    pub route: String,
    pub hosts: Vec<String>,
    pub http: HttpMode,
    pub rules: Vec<EdgeRule>,
    /// Certificates of public names among `hosts`. The other hosts get one that the node signs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub certificates: Vec<EdgeCertificate>,
}
/// A certificate that an authority has signed. The node gets its key in an envelope, with `holder` in the place of the
/// copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeCertificate {
    pub hosts: Vec<String>,
    pub what: crate::secrets::VersionRef,
    /// PEM: the certificate, and what stands between it and the authority.
    pub chain: String,
    /// For whom the envelope is, if that is not `what.secret`: several names can share one secret that a person
    /// brought, each with another version of it.
    #[serde(default)]
    pub holder: Option<Id>,
}
impl EdgeCertificate {
    pub fn holder(&self) -> &Id {
        self.holder.as_ref().unwrap_or(&self.what.secret)
    }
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
    /// Where it was written, if the `Edge` has a list of those that are let in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
}
/// Can the proxy serve this name?
pub fn is_host(n: &str) -> bool {
    let plain = n.strip_prefix("*.").unwrap_or(n);
    let label = |l: &str| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    !plain.is_empty() && plain.split('.').all(label)
}
/// Envoy takes others too, but they would never fit a request.
pub fn is_path(p: &str) -> bool {
    p.starts_with('/') && !p.contains(['?', '#'])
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
    /// A connection to this port of the copy. What comes and goes is `Input` and `Output`. Only for an agent with
    /// `CONNECTS`.
    Connect {
        copy: Id,
        port: u16,
    },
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
