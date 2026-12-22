//! Questions about the machines of an installation: its nodes, and the members of the store.
use crate::{
    care::{Care, Package},
    node::CoreAt,
    signin::{PeopleView, PersonChange, Provider},
    tls::PublicKey,
    version::Program,
    wire,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterRequest {
    Nodes,
    /// Answered with a token for one machine, once, within 15 minutes.
    AddNode {
        name: String,
        labels: BTreeMap<String, String>,
    },
    /// Answered with a token like `AddNode`, for a machine that is a node already and has lost its keys, or
    /// whose keys somebody may have. It stays the same node. The old key counts until `AcceptNode`.
    ReplaceKey {
        name: String,
    },
    /// A person has compared the fingerprint with the one on the machine's screen.
    AcceptNode {
        name: String,
        fingerprint: String,
    },
    Label {
        name: String,
        set: BTreeMap<String, String>,
        remove: Vec<String>,
    },
    /// The node gets no new copies, and its copies move. Ends by itself after `for_ms`.
    Drain {
        name: String,
        reason: String,
        for_ms: u64,
    },
    Undrain {
        name: String,
    },
    /// The machine gets no new copies until `OpenNode`, also after restarts. What runs there stays. Also
    /// for a name whose token was made and not used yet.
    CloseNode {
        name: String,
        reason: String,
    },
    OpenNode {
        name: String,
    },
    /// A person states that this machine is off, in the boot with this ID, and will not come back by
    /// itself. Volumes may then be used elsewhere.
    ConfirmDead {
        name: String,
        boot: String,
        reason: String,
    },
    /// Refused while anything is left on it.
    RemoveNode {
        name: String,
    },
    Members,
    /// Answered with a token for one more member of the store.
    AddMember {
        name: String,
    },
    /// From a machine that wants to become a member. Asking again is the same request.
    JoinMember(Box<JoinMember>),
    /// Refused if two or four voting members would remain.
    RetireMember {
        name: String,
    },
    /// Another member takes the lead.
    HandOver,
    /// Answered by the member on this machine itself, after reading everything that it has.
    Content,
    /// For the backup: the member on this machine writes down everything that it has, if it leads.
    SaveStore,
    /// A backup is complete, and was read back.
    BackedUp(BackupView),
    /// After a restore: a person states that the machines from before are gone. Until then nothing that
    /// runs, and nothing in a cloud, is touched.
    Release {
        reason: String,
        /// Names of the machines that count as dead from now on. When they are not exactly those that the
        /// core has not heard, it answers with the right list and does nothing.
        dead: Vec<String>,
    },
    /// Which format may be written, and who could read which. From any member.
    Format,
    /// From now on programs of the release before cannot come back. Refused unless every member reads it.
    RaiseFormat {
        to: u32,
    },
    /// Who may do what.
    Grants,
    /// Replaces the role that this person has in exactly this namespace.
    Grant {
        person: String,
        namespace: String,
        role: Role,
    },
    Ungrant {
        person: String,
        namespace: String,
    },
    /// Whoever proves this key over the network is this person. Answered with `Token`: where the cores are.
    AddKey {
        person: String,
        key: PublicKey,
    },
    RemoveKey {
        fingerprint: String,
    },
    Keys,
    /// Which namespaces may use which zones and accounts.
    Shares,
    Share(Share),
    Unshare(Share),
    /// Limits that hold in this namespace or somewhere below it, with what is taken of them.
    Limits {
        namespace: String,
    },
    /// Changes only what is named. `None` lifts that part, and a limit without any part is gone.
    SetLimit {
        namespace: String,
        change: BTreeMap<Counted, Option<u64>>,
    },
    /// Who signs the tokens of workloads, and the files that outsiders need to check them.
    Issuer,
    SetIssuer {
        address: String,
        /// Also when copies have tokens of the address before.
        replace: bool,
    },
    NewIssuerKey,
    /// Signs with this key from now on.
    UseIssuerKey {
        version: u32,
        /// Without the wait and without a look at the published files.
        now: bool,
    },
    /// Removes the keys before the one that signs.
    DropIssuerKeys {
        now: bool,
    },
    /// What needs a person now, who is told, and whether that works.
    Alerts,
    /// Nobody is told for this time. 0 ends it.
    QuietAlerts {
        /// `None`: all of them.
        alert: Option<String>,
        for_ms: u64,
        reason: String,
    },
    /// Sends everybody a message that says it is a test.
    TestAlerts,
    /// What the machines say about their hardware, and what follows from it.
    Health,
    /// Which machines the updates of the system would take next, and why. Changes nothing.
    Updates,
    /// Now, without waiting for the window, and also after a stop.
    StartUpdates,
    /// No machine begins any more. One that has begun is finished.
    StopUpdates {
        reason: String,
    },
    /// The sign-in provider, who has come from it, and who waits.
    People,
    /// `None`: nobody signs in with a provider any more.
    SetProvider(Option<Box<Provider>>),
    ChangePerson {
        name: String,
        change: PersonChange,
    },
    /// How each machine can be switched off, and what happens there now.
    Power,
    /// `None`: only people switch this machine off from now on.
    SetPower {
        name: String,
        to: Option<Box<PowerControl>>,
    },
    /// Reads the state through the management controller, and changes nothing.
    CheckPower {
        name: String,
    },
    /// The Ceph clusters for volumes.
    Ceph,
    /// `None`: forget it. Not while a volume uses it.
    SetCeph {
        name: String,
        to: Option<Box<CephCluster>>,
    },
    /// Switches a machine on that the core has switched off, or that is lost.
    SwitchOn {
        name: String,
        reason: String,
    },
}
/// A Ceph cluster that somebody else runs, for volumes of the class `ceph`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CephCluster {
    pub monitors: Vec<String>,
    /// `ceph fsid`
    pub cluster: String,
    pub pool: String,
    /// The RADOS namespace in the pool. Empty: none.
    #[serde(default)]
    pub space: String,
    /// `kermanich`, for `client.kermanich`.
    pub user: String,
    /// Namespace and label of the `Secret` with the key `key`.
    pub secret: (String, String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CephView {
    pub name: String,
    pub is: CephCluster,
    pub by: String,
    pub since: u64,
    /// How many volumes use it.
    pub volumes: u64,
    /// Machines that have what it takes.
    pub machines: Vec<String>,
    /// What does not work, in words.
    pub wrong: String,
}
/// The management controller (BMC) of a machine, which speaks Redfish.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerControl {
    /// `https://10.0.0.21`, without a path.
    pub address: String,
    /// `/redfish/v1/Systems/1`. Empty: the only one that the controller has.
    pub system: String,
    /// Namespace and label of the `Secret` with the keys `username` and `password`.
    pub secret: (String, String),
    /// SHA-256 of its certificate, in hex. `None`: an authority that the machines of the core trust has
    /// signed it.
    pub certificate: Option<String>,
    /// The core may switch the machine off without asking, when it is lost and something waits for that.
    pub automatic: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerView {
    /// The machine.
    pub name: String,
    /// `None`: nobody but a person can switch it off.
    pub is: Option<PowerControl>,
    pub by: String,
    pub since: u64,
    /// When the controller was read last without a fault. 0: never.
    pub checked: u64,
    /// The controller names the same hardware ID as the machine itself.
    pub same: bool,
    /// What does not work, in words.
    pub wrong: String,
    /// What the core does with the machine now, or why it does nothing.
    pub now: String,
    /// The operation that waits for a signature.
    pub asks: Option<String>,
    /// `on`, `off` or another word of the controller. Only in the answer to `CheckPower`.
    pub power: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertsView {
    pub alerts: Vec<AlertView>,
    pub receivers: Vec<ReceiverView>,
    pub quiet: Vec<QuietView>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertView {
    /// `ready:/shop/Service/orders`
    pub name: String,
    pub text: String,
    pub next: String,
    pub urgent: bool,
    /// When it began, not when it was told.
    pub since: u64,
    /// 0: it goes on.
    pub ended: u64,
    /// Since when it was not seen any more, or 0. It ends when this lasts for five minutes.
    #[serde(default)]
    pub away: u64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiverView {
    pub name: String,
    /// `webhook`, `mail`, or `alive` for the address that hears that the core is there.
    pub kind: String,
    /// When it took the last message, or 0.
    pub last: u64,
    /// Why the last attempt did not work.
    pub wrong: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietView {
    /// `None`: all alerts.
    pub alert: Option<String>,
    pub until: u64,
    pub by: String,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuerView {
    /// Empty: nobody has set one, and no copy gets a token.
    pub address: String,
    /// What has to be readable below the address: path and content.
    pub files: Vec<(String, String)>,
    pub keys: Vec<IssuerKey>,
    /// What is wrong with the published files. `None`: they are as they have to be.
    pub wrong: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuerKey {
    pub version: u32,
    pub id: String,
    pub made: u64,
    pub signs: bool,
    /// When it may sign or go, in milliseconds. 0: it signs.
    pub ready: u64,
}
/// What a namespace can have a limit of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Counted {
    /// Reserved, in thousandths of a CPU.
    Cpu,
    /// Reserved, in bytes.
    Memory,
    /// Sizes of `Volume`s on our own machines, in bytes.
    Disk,
    Copies,
}
impl Counted {
    pub const ALL: [Counted; 4] = [Counted::Cpu, Counted::Memory, Counted::Disk, Counted::Copies];
    /// An amount for people, rounded up. They must never read that nothing is missing when something is.
    pub fn say(self, n: u64) -> String {
        match self {
            Counted::Cpu if n.is_multiple_of(1000) => format!("{} CPU", n / 1000),
            Counted::Cpu => format!("{n}m CPU"),
            Counted::Memory => format!("{} MiB of memory", n.div_ceil(1 << 20)),
            Counted::Disk => format!("{} MiB of disk", n.div_ceil(1 << 20)),
            Counted::Copies => format!("{n} {}", if n == 1 { "copy" } else { "copies" }),
        }
    }
}
/// For a namespace and everything below it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LimitView {
    pub namespace: String,
    pub most: BTreeMap<Counted, u64>,
    pub taken: BTreeMap<Counted, u64>,
    pub by: String,
    pub since: u64,
}
/// A thing outside of the namespaces that some of them may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ShareOf {
    /// `corp.example` and every name below it.
    Zone,
    /// An account in a cloud, by its ID.
    Account,
}
impl ShareOf {
    pub fn name(self) -> &'static str {
        match self {
            ShareOf::Zone => "zone",
            ShareOf::Account => "account",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    pub of: ShareOf,
    pub name: String,
    /// It and everything below it.
    pub namespace: String,
    /// For an account: may also change it, not only look.
    pub manage: bool,
}
/// Each one may do what those before it may.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Role {
    Viewer,
    /// Changes what runs.
    Developer,
    /// Permits, answers, drains.
    Operator,
    /// Says who may do what, and reads secrets by running commands in copies.
    Owner,
}
impl Role {
    pub const ALL: [(&'static str, Role); 4] = [
        ("viewer", Role::Viewer),
        ("developer", Role::Developer),
        ("operator", Role::Operator),
        ("owner", Role::Owner),
    ];
    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|x| x.1 == self).map_or("", |x| x.0)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinMember {
    pub secret: String,
    /// Made together with the empty store.
    pub id: u64,
    pub name: String,
    /// `host:port` for the other members.
    pub address: String,
    pub key: PublicKey,
    #[serde(default)]
    pub program: Program,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClusterReply {
    Nodes(Vec<NodeView>),
    Members(Vec<MemberView>),
    Token(String),
    /// Two members at the same revision have the same hash, or one of them is wrong.
    Content {
        member: String,
        revision: u64,
        hash: String,
    },
    /// The file lies on this machine, for a moment.
    Saved {
        path: String,
        revision: u64,
        /// Something was written since the last backup.
        changed: bool,
        last: Option<BackupView>,
    },
    Noted,
    People(Box<PeopleView>),
    /// What the new member will have to know.
    Joined {
        installation: String,
        members: Vec<PublicKey>,
    },
    /// `now` may be written. The members as for `Members`.
    Format {
        now: u32,
        members: Vec<MemberView>,
    },
    Grants(Vec<GrantView>),
    Shares(Vec<Share>),
    Keys(Vec<KeyView>),
    Limits(Vec<LimitView>),
    Issuer(IssuerView),
    Alerts(AlertsView),
    Health(Vec<HealthView>),
    Power(Vec<PowerView>),
    Ceph(Vec<CephView>),
    Updates(Box<UpdatesView>),
}
/// For `kermanich updates`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatesView {
    /// The owner has said that machines are to be updated.
    pub declared: bool,
    /// The window in words. `None`: only when a person starts them.
    pub window: Option<String>,
    pub open: bool,
    /// A person has started them.
    pub started: bool,
    /// Since when nothing begins, and why.
    pub stopped: Option<(u64, String)>,
    /// In the order in which they come.
    pub machines: Vec<DueView>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueView {
    pub name: String,
    /// `up to date`, `due`, `unknown: ...`, or what is done there now.
    pub state: String,
    pub packages: Vec<Package>,
    pub reboot: Vec<String>,
    /// Updates that are not about security. They are left alone.
    pub others: u32,
    /// When it asked the package servers last. 0: never.
    pub asked: u64,
    /// It may start again without asking anybody.
    pub alone: bool,
    /// Programs that stop in place, because their disk lies there.
    pub stops: Vec<String>,
    /// Why it would not begin now.
    pub why: Vec<String>,
    /// When and why it was passed over.
    pub skipped: Option<(u64, String)>,
}
/// One machine, for `kermanich node health`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthView {
    pub name: String,
    /// `None`: it is not connected, or its agent is too old to say anything.
    pub care: Option<Box<Care>>,
    pub faults: Vec<FaultView>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaultView {
    /// `disk-sda/failing`
    pub name: String,
    pub grade: Grade,
    pub text: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Grade {
    /// Nobody can say.
    Unknown,
    /// Plan a repair.
    Soon,
    /// Data or programs are in danger now.
    Serious,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupView {
    pub name: String,
    /// Where it lies.
    pub to: String,
    pub member: String,
    /// Milliseconds since 1970.
    pub time: u64,
    pub revision: u64,
    pub size: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyView {
    pub person: String,
    pub fingerprint: String,
    pub by: String,
    pub since: u64,
    /// Last hour in which it was used, or 0.
    pub used: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GrantView {
    pub person: String,
    pub namespace: String,
    pub role: Role,
    pub by: String,
    pub since: u64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodeView {
    pub name: String,
    pub id: String,
    /// `joining`, `ready`, `closed`, `silent`, `unreachable`, `lost`, `dead`, `off` (the core has switched it
    /// off), `barred` (it came back in the boot that counts as over)
    pub state: String,
    pub why: String,
    pub since: u64,
    pub labels: BTreeMap<String, String>,
    pub copies: u32,
    pub cpu_milli: (u64, u64),
    pub memory_bytes: (u64, u64),
    pub address: String,
    pub boot: String,
    /// Of its key. Compare it before accepting.
    pub fingerprint: String,
    /// What still stands in the way of a drain.
    pub left: Vec<String>,
    /// Of its agent, when it last said hello.
    #[serde(default)]
    pub program: Program,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MemberView {
    pub name: String,
    pub id: u64,
    pub address: String,
    pub leads: bool,
    pub votes: bool,
    /// Last record that it has applied, and milliseconds since it said so.
    pub applied: Option<(u64, u64)>,
    /// `None`: it has not said it since the member that answers has started.
    #[serde(default)]
    pub program: Option<Program>,
}

/// What `kermanich member add` prints, as `kc1.` and base64 of CBOR.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberToken {
    pub cores: Vec<CoreAt>,
    pub installation: String,
    pub name: String,
    pub secret: String,
    /// For the same machine as a node, a `kj1.` token.
    #[serde(default)]
    pub node: Option<String>,
}
const MARK: &str = "kc1.";
impl MemberToken {
    pub fn write(&self) -> std::io::Result<String> {
        Ok(format!("{MARK}{}", crate::join::base64(&wire::encode(self)?)))
    }
    pub fn read(text: &str) -> Option<MemberToken> {
        wire::decode(&crate::join::unbase64(text.trim().strip_prefix(MARK)?)?).ok()
    }
}
