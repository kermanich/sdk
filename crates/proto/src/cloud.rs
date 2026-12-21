//! Messages for engines that act in somebody's cloud account: where, with which rights, and how
//! many calls may be made.
use crate::{Fault, secrets::Hidden};
use kermanich_model::{Link, Value};
use serde::{Deserialize, Serialize};

/// What happens to a difference that nobody ordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OnDrift {
    /// Shown and left alone.
    #[default]
    Report,
    /// Put right, as long as nothing is replaced, deleted or lost.
    Correct,
}

/// The account and region that the objects of a target live in. Never changes for an object.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Place {
    /// `aws`
    pub cloud: String,
    pub account: String,
    pub region: String,
}
impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}/{}", self.cloud, self.account, self.region)
    }
}

impl Place {
    /// The outside identity of an object: `123456789012/eu-north-1/vpc-1`.
    pub fn handle(&self, identifier: &str) -> String {
        format!("{}/{}/{identifier}", self.account, self.region)
    }
}

/// Short-lived keys for one call, or for at most an hour. They travel in requests, are never
/// written down, and cannot be printed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credential {
    pub key_id: String,
    pub secret: Hidden,
    pub session: Hidden,
    /// Milliseconds since 1970.
    pub expires: u64,
    /// What the account's own log will show.
    pub name: String,
}

/// Who goes first when calls are scarce. The first is the most urgent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub enum Urgency {
    InProgress,
    PersonWaits,
    #[default]
    Change,
    Drift,
    Sweep,
}

/// Everything about the cloud that belongs to one request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InCloud {
    pub place: Place,
    /// Permanent ID of the target, for the owner mark.
    pub target: String,
    /// False: read and compare, never write.
    pub manage: bool,
    /// True: the core agrees that a difference which nobody ordered is put right now.
    pub correct: bool,
    /// Missing: nobody lent one. Then nothing can be read, and nothing is considered gone.
    pub credential: Option<Credential>,
    pub urgency: Urgency,
}

/// A difference between what is wanted and what is there, without anyone having ordered it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drift {
    /// `spec.SecurityGroupIngress.2`
    pub path: String,
    /// `Null`: nothing was written, or the cloud chose.
    pub wanted: Value,
    pub found: Value,
    /// When it was first seen, in milliseconds since 1970. The core fills it in.
    #[serde(default)]
    pub since: u64,
    /// Who changed it, if the cloud says so.
    #[serde(default)]
    pub by: Option<String>,
    /// Can be put right without a new object and without losing anything.
    pub correctable: bool,
}

/// A question about an account and not about one object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub installation: String,
    pub cloud: InCloud,
    /// Empty: every kind that can be listed.
    pub kinds: Vec<String>,
}
/// One outside object of an account, whoever made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outside {
    pub kind: String,
    pub handle: String,
    /// The name the cloud knows it by.
    pub identifier: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inventory {
    pub found: Vec<Outside>,
    /// Kinds that could not be listed, and why. Their objects may exist.
    pub not_listed: Vec<(String, Fault)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdoptRequest {
    pub installation: String,
    pub cloud: InCloud,
    pub what: Outside,
}
/// An outside object as a spec. Nothing is written anywhere to make it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdoptResult {
    /// Without anything that equals what the cloud takes by itself.
    pub spec: Value,
    /// What only the cloud sets: identifiers and full names. Others may point to them.
    pub status: Value,
    /// A name for people, if the object has one.
    pub name: Option<String>,
    /// Fields that exist but can never be read back.
    pub cannot_check: Vec<String>,
    /// Paths that were left out because they equal the usual value.
    pub left_out: Vec<String>,
    /// Why this belongs to the cloud and not to a person, such as a default VPC.
    pub made_by_cloud: Option<String>,
    /// Owner mark of an installation, if there is one.
    pub owner: Option<String>,
}

/// One of the rights that a role lacks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingRight {
    /// `reader` or `writer`
    pub role: String,
    pub action: String,
}

// ---- the broker, which lends credentials ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    /// Plans, readings, drift and sweeps. Has no right to change anything.
    Reader,
    /// Only for `Perform`.
    Writer,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum BrokerRequest {
    Lend {
        place: Place,
        role: Role,
        /// Operation or purpose, for the account's own log.
        reason: String,
    },
    Health,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum BrokerReply {
    Credential(Credential),
    /// One line for each account.
    Health(Vec<(String, Result<String, Fault>)>),
}

// ---- call budgets, owned by the core ----

/// Engines ask before every call. The core answers when the call may be made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BudgetRequest {
    Take {
        place: Place,
        api: String,
        calls: u32,
        urgency: Urgency,
    },
    /// The cloud said "slower".
    Throttled {
        place: Place,
        api: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BudgetReply {
    Go,
}
/// How one budget is used, for `kermanich status aws`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetUse {
    pub place: Place,
    pub api: String,
    /// Calls a second allowed now, in thousandths.
    pub rate_milli: u64,
    pub calls: u64,
    pub throttled: u64,
    pub waiting: u32,
    /// Sum of all waiting times in milliseconds.
    pub waited_ms: u64,
}

/// One object in the report of an import.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Imported {
    pub kind: String,
    pub name: String,
    pub identifier: String,
}
/// What `kermanich import` found. The files are written by the command line, never by the core.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct ImportReport {
    /// File name and content.
    pub files: Vec<(String, String)>,
    pub imported: Vec<Imported>,
    /// Identifier and reason.
    pub unreadable: Vec<(String, String)>,
    /// Kinds that could not be listed, and why.
    pub not_listed: Vec<(String, String)>,
    pub made_by_cloud: Vec<(String, String)>,
    /// Objects of another installation. They are never touched.
    pub others: Vec<(String, String)>,
    /// Fields that cannot be checked, by object.
    pub cannot_check: Vec<(String, String)>,
    /// What a plan of these files would change. It must be empty; anything here is our fault.
    pub not_empty: Vec<(String, String)>,
    /// Objects that are not in the files, because a field of them looks like a secret, and which field.
    #[serde(default)]
    pub secrets: Vec<(String, String)>,
}
impl ImportReport {
    /// Pieces that each fit into a message. `add` puts them together again.
    pub fn pieces(self, most: usize) -> Vec<ImportReport> {
        let mut all = vec![ImportReport::default()];
        let mut size = 0;
        let mut room = |all: &mut Vec<ImportReport>, n: usize| {
            if size > 0 && size + n > most {
                all.push(ImportReport::default());
                size = 0;
            }
            size += n;
            all.len() - 1
        };
        macro_rules! split {
            ($($f:ident)*) => {$(
                for x in self.$f {
                    let i = room(&mut all, x.0.len() + x.1.len() + 32);
                    all[i].$f.push(x);
                }
            )*};
        }
        split!(files unreadable not_listed made_by_cloud others cannot_check not_empty secrets);
        for x in self.imported {
            let i = room(&mut all, x.kind.len() + x.name.len() + x.identifier.len() + 64);
            all[i].imported.push(x);
        }
        all
    }
    pub fn add(&mut self, o: ImportReport) {
        macro_rules! join {
            ($($f:ident)*) => {$(self.$f.extend(o.$f);)*};
        }
        join!(files imported unreadable not_listed made_by_cloud others cannot_check not_empty secrets);
    }
    /// A link that stands in a spec for a known identifier.
    pub fn link(label: &str, field: &str) -> Value {
        Link { from: label.into(), field: field.into(), suffix: String::new() }.value()
    }
}

// ---- what the command line asks about clouds ----

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CloudRequest {
    /// Reads a whole account and writes nothing anywhere.
    Import {
        place: Place,
        /// Folder of the new target, such as `targets/aws-test`.
        folder: String,
        /// Empty: every kind that can be listed.
        kinds: Vec<String>,
    },
    Status,
    /// Checks credentials and rights. `None`: every account that a target names.
    Doctor {
        place: Option<Place>,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CloudReply {
    Import(Box<ImportReport>),
    Status(CloudStatus),
    Doctor(Vec<RoleCheck>),
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct CloudStatus {
    pub accounts: Vec<AccountUse>,
    pub budgets: Vec<BudgetUse>,
    /// Object, its differences, and how often they were put right within a day.
    pub drift: Vec<(String, Vec<Drift>, u32)>,
    pub strays: Vec<Stray>,
    /// When strays were last looked for. An account that is not here was never looked at.
    #[serde(default)]
    pub swept: Vec<Swept>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Swept {
    pub place: Place,
    /// The last time that everything could be read. 0: never.
    pub at: u64,
    pub tried: u64,
    /// Why the last try failed. Empty: it did not.
    pub error: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountUse {
    pub place: Place,
    pub folder: String,
    pub manage: bool,
    pub correct: bool,
    pub objects: u32,
    /// The oldest last look at an object, in milliseconds since 1970. 0: one was never looked at
    /// since the core started.
    pub oldest_look: u64,
}
/// Something outside with our mark that no object knows. Only reported.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stray {
    pub place: Place,
    pub what: String,
    /// The object in its mark.
    pub object: String,
    pub since: u64,
}
/// One role of one account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoleCheck {
    pub place: Place,
    pub role: Role,
    /// It cannot be used at all, or nobody could find out.
    pub problem: Option<Fault>,
    /// Names of rights that it lacks.
    pub missing: Vec<String>,
}
