//! Signing in with an OpenID Connect provider. The core talks to the provider and checks what it says. The
//! console only shows pages and passes on, and a computer of a person proves its key.
use crate::tls::PublicKey;
use kermanich_model::Id;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A word that opens something. It is never printed.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Word(pub String);
impl fmt::Debug for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(hidden)")
    }
}

/// From people who are nobody yet. Only the console may ask, except where it says something else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// Whether there is a provider.
    Offer,
    /// The address at the provider. `proof` is the SHA-256 of a word that stays in this browser.
    Begin {
        proof: String,
    },
    /// What the provider gave to the browser. `issuer` as in RFC 9207, if it says so.
    Finish {
        state: String,
        code: Word,
        proof: Word,
        issuer: Option<String>,
    },
    /// Which of these sessions have ended.
    Ended {
        sessions: Vec<Word>,
    },
    End {
        session: Word,
    },
    /// Who wants to come in with this code from another computer.
    LookAt {
        session: Word,
        code: String,
    },
    /// This computer may do what the person of this session may, as long as the session.
    Allow {
        session: Word,
        code: String,
    },
    /// From the computer itself, over the network. Asked again until somebody has allowed it.
    Computer {
        key: PublicKey,
        name: String,
    },
    /// From the computer itself: it is no longer signed in.
    Leave {
        key: PublicKey,
    },
    /// From a job of a CI system, over the network. `token` is what its forge says about it, `rule` a name from
    /// `kermanich ci allow`.
    /// From a machine over the network, before `kermanich uninstall`: whether the installation still knows it.
    Machine {
        key: PublicKey,
        /// As it calls itself. The agent beside a core shows no key to it, so only this names it.
        node: Id,
    },
    Job {
        key: PublicKey,
        rule: String,
        token: Word,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    /// The issuer and the address of the console. `None`: there is no provider.
    Offer(Option<(String, String)>),
    Go {
        address: String,
    },
    In {
        session: Word,
        person: String,
        groups: Vec<String>,
        until: u64,
        /// Where other computers find the cores. There is no secret in it.
        token: Option<String>,
    },
    /// An owner has to accept this person first.
    Unknown {
        code: String,
    },
    /// By their place in the question.
    Ended(Vec<usize>),
    Computer {
        name: String,
        fingerprint: String,
    },
    /// A person types this code at the console.
    Waits {
        code: String,
        address: String,
    },
    Allowed {
        person: String,
        until: u64,
    },
    /// As which node or member. `None`: nobody with this key.
    Machine {
        known: Option<String>,
    },
    /// A job may plan for these namespaces.
    Job {
        namespaces: Vec<String>,
        until: u64,
    },
    Done,
}

/// How people sign in. The secret of the client is a `Secret`, and only its name is here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provider {
    /// `https://accounts.google.com`
    pub issuer: String,
    pub client: String,
    /// Namespace, label and key.
    pub secret: (String, String, String),
    /// The claim that lists groups. `None`: the provider has none, as Google.
    pub groups: Option<String>,
    /// Claims that have to be there with exactly this text, such as `hd` for one company at Google.
    pub require: Vec<(String, String)>,
    /// Address of the console, `https://console.example.com`. The provider sends browsers to `/signin` there.
    pub console: String,
    /// How long one sign-in lasts.
    pub session_ms: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PersonChange {
    /// Whoever got this code at the console is this person from now on.
    Accept {
        code: String,
    },
    /// Signed out at once, and nothing lets them in: no sign-in, no key, no role.
    Block,
    Unblock,
    /// Forgets them and their keys. With a role by a group they come back as somebody new.
    Remove,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeopleView {
    pub provider: Option<Provider>,
    /// What is missing before anybody can sign in.
    pub wrong: Option<String>,
    pub people: Vec<PersonView>,
    pub waiting: Vec<WaitingView>,
    /// Only in the answer to `Block` and `Remove`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Stopped>,
}
/// With what somebody came in until now, and what is left.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stopped {
    pub person: String,
    /// Browsers and computers that were signed in.
    pub sessions: u64,
    pub computers: u64,
    /// The fingerprints of their keys.
    pub keys: Vec<String>,
    /// There is an approver of this name. What that key signs still counts.
    pub approver: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonView {
    pub name: String,
    pub issuer: String,
    pub subject: String,
    /// What the provider calls them. It proves nothing.
    pub label: String,
    pub groups: Vec<String>,
    pub blocked: bool,
    pub by: String,
    pub since: u64,
    pub last: u64,
    pub sessions: u64,
    pub computers: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingView {
    pub code: String,
    pub label: String,
    pub subject: String,
    pub since: u64,
}
