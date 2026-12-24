//! What a node must lead where, and allow, as meaning and not as rules of a kernel. And how the two
//! lists that can get long travel: as changes from one revision to the next.
use crate::node::{Service, Services};
use kermanich_model::Id;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddr},
};

/// Complete picture for one node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkState {
    pub revision: u64,
    /// False: every program may reach every other one, and `status` has to say so.
    pub enforce: bool,
    /// For links of copies and for the tunnel. 0 until the core knows it.
    pub packet_size: u32,
    /// Every other node of the cell.
    pub peers: Vec<Peer>,
    /// Every copy in the cell that a program here may talk to, and those on this node.
    pub copies: Vec<CopyAt>,
    pub allows: Vec<Allow>,
    /// Ways to one server outside each. Only for agents with `WAYS_OUT`: another one would not see the field, and
    /// then its checksum of a change would not fit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ways_out: Vec<WayOut>,
    /// Names that lead to copies and not to a service: `pg-0.db.shop.laptop.internal`.
    pub names: Vec<NameEntry>,
    /// Ports of the machine itself that are open. `None`: the machine's own firewall is left alone.
    pub host: Option<Vec<HostPort>>,
    /// Must be true if `peers`, `copies` and `allows` are all empty. Otherwise the node keeps what
    /// it has.
    pub on_purpose_empty: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    pub node: Id,
    pub name: String,
    /// WireGuard's public key, in its usual base64.
    pub key: String,
    /// `None`: not known yet. The tunnel then learns it from the other side.
    pub endpoint: Option<SocketAddr>,
    /// First address of its range of 256 for copies.
    pub address: Ipv4Addr,
    /// Lasting addresses of copies that run there now.
    pub lasting: Vec<Ipv4Addr>,
}
/// Whether this can be a public key of WireGuard. It ends up in a file of settings on every node, so
/// anything else, such as a line break, must not get there.
pub fn is_tunnel_key(k: &str) -> bool {
    let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'+' || c == b'/';
    matches!(k.as_bytes(), [rest @ .., b'='] if rest.len() == 43 && rest.iter().all(|c| plain(*c)))
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyAt {
    pub copy: Id,
    pub node: Id,
    pub address: Ipv4Addr,
    pub workload: Id,
}
/// Permission for new connections. Answers need none.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Allow {
    pub from: End,
    pub to: End,
    /// Of the copy, not of the service. `None`: all.
    pub port: Option<u16>,
    pub udp: bool,
    /// File and line that gave it, for `why`: `shop/api.yaml:12`.
    pub because: String,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum End {
    Workload(Id),
    /// Every workload of the installation.
    AnyWorkload,
    /// Everything that is not ours, except link-local addresses, which nothing opens.
    Outside,
    /// `203.0.113.0/24`
    Addresses(String),
    /// Programs on the machines themselves, and checks by the agent.
    Nodes,
    /// The proxies that serve a `Route`.
    Edge,
}
/// A way for one program to one TCP port of one server that is not ours. `Allow` has no name for such an end, because
/// an agent that does not know one would refuse the whole state.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WayOut {
    pub from: Id,
    /// An address, or a name in small letters. The machine of the copy opens the addresses that the copy itself was
    /// told for this name.
    pub host: String,
    pub port: u16,
    pub because: String,
}
/// Whether a way out may lead there: one IPv4 address, or one plain name. Never a pattern.
pub fn is_host(h: &str) -> bool {
    let part = |p: &str| {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_';
        !p.is_empty() && p.len() <= 63 && p.bytes().all(plain)
    };
    // What looks like an address has to be one: `10.1` means something else to each program.
    let digits = h.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if digits { h.parse::<Ipv4Addr>().is_ok() } else { h.len() <= 253 && h.split('.').all(part) }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameEntry {
    pub name: String,
    pub addresses: Vec<Ipv4Addr>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPort {
    pub port: u16,
    pub udp: bool,
    /// Empty: from everywhere.
    pub from: Vec<String>,
    pub because: String,
}

/// A change of a list whose entries have a name of their own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change<T> {
    pub put: Vec<T>,
    pub remove: Vec<String>,
}
trait Keyed: Clone + PartialEq {
    fn key(&self) -> String;
}
impl Keyed for Service {
    fn key(&self) -> String {
        self.id.to_string()
    }
}
impl Keyed for Peer {
    fn key(&self) -> String {
        self.node.to_string()
    }
}
impl Keyed for CopyAt {
    fn key(&self) -> String {
        self.copy.to_string()
    }
}
impl Keyed for Allow {
    fn key(&self) -> String {
        format!("{:?} {:?} {:?} {}", self.from, self.to, self.port, self.udp)
    }
}
impl Keyed for NameEntry {
    fn key(&self) -> String {
        self.name.clone()
    }
}
fn by_key<T: Keyed>(l: &[T]) -> BTreeMap<String, &T> {
    l.iter().map(|t| (t.key(), t)).collect()
}
/// One entry for each key, in the order of keys. Both sides compare this form.
fn sorted<T: Keyed>(l: &[T]) -> Vec<T> {
    by_key(l).into_values().cloned().collect()
}
fn between<T: Keyed>(old: &[T], new: &[T]) -> Change<T> {
    let (o, n) = (by_key(old), by_key(new));
    Change {
        put: n.iter().filter(|(k, t)| o.get(*k) != Some(t)).map(|(_, t)| (*t).clone()).collect(),
        remove: o.keys().filter(|k| !n.contains_key(*k)).cloned().collect(),
    }
}
fn apply<T: Keyed>(old: &[T], c: &Change<T>) -> Vec<T> {
    let mut all = by_key(old);
    all.retain(|k, _| !c.remove.contains(k));
    all.extend(by_key(&c.put));
    all.into_values().cloned().collect()
}
fn checksum<T: Serialize>(t: &T) -> String {
    let b = crate::wire::encode(t).unwrap_or_default();
    kermanich_model::Value::Bytes(b).digest()
}

/// Which list a node asks for in full, because a change did not fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum List {
    Services,
    Network,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServicesChange {
    pub from: u64,
    pub to: u64,
    pub services: Change<Service>,
    pub on_purpose_empty: bool,
    pub checksum: String,
}
impl Services {
    fn sorted(&self) -> Services {
        Services { services: sorted(&self.services), ..self.clone() }
    }
    pub fn change_to(&self, new: &Services) -> ServicesChange {
        ServicesChange {
            from: self.revision,
            to: new.revision,
            services: between(&self.services, &new.services),
            on_purpose_empty: new.on_purpose_empty,
            checksum: checksum(&new.sorted()),
        }
    }
    /// `None`: ask for the whole list.
    pub fn changed(&self, c: &ServicesChange) -> Option<Services> {
        let new = Services {
            revision: c.to,
            services: apply(&self.services, &c.services),
            on_purpose_empty: c.on_purpose_empty,
        };
        (self.revision == c.from && checksum(&new) == c.checksum).then_some(new)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkChange {
    pub from: u64,
    pub to: u64,
    pub enforce: bool,
    pub packet_size: u32,
    pub peers: Change<Peer>,
    pub copies: Change<CopyAt>,
    pub allows: Change<Allow>,
    pub names: Change<NameEntry>,
    pub host: Option<Vec<HostPort>>,
    /// All of them: there are few.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ways_out: Vec<WayOut>,
    pub on_purpose_empty: bool,
    pub checksum: String,
}
impl NetworkState {
    pub fn is_empty(&self) -> bool {
        self.peers.is_empty() && self.copies.is_empty() && self.allows.is_empty()
    }
    fn sorted(&self) -> NetworkState {
        NetworkState {
            peers: sorted(&self.peers),
            copies: sorted(&self.copies),
            allows: sorted(&self.allows),
            names: sorted(&self.names),
            ..self.clone()
        }
    }
    pub fn change_to(&self, new: &NetworkState) -> NetworkChange {
        NetworkChange {
            from: self.revision,
            to: new.revision,
            enforce: new.enforce,
            packet_size: new.packet_size,
            peers: between(&self.peers, &new.peers),
            copies: between(&self.copies, &new.copies),
            allows: between(&self.allows, &new.allows),
            names: between(&self.names, &new.names),
            host: new.host.clone(),
            ways_out: new.ways_out.clone(),
            on_purpose_empty: new.on_purpose_empty,
            checksum: checksum(&new.sorted()),
        }
    }
    /// `None`: ask for the whole list.
    pub fn changed(&self, c: &NetworkChange) -> Option<NetworkState> {
        let new = NetworkState {
            revision: c.to,
            enforce: c.enforce,
            packet_size: c.packet_size,
            peers: apply(&self.peers, &c.peers),
            copies: apply(&self.copies, &c.copies),
            allows: apply(&self.allows, &c.allows),
            names: apply(&self.names, &c.names),
            host: c.host.clone(),
            ways_out: c.ways_out.clone(),
            on_purpose_empty: c.on_purpose_empty,
        };
        (self.revision == c.from && checksum(&new) == c.checksum).then_some(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(n: u64) -> Id {
        Id::from_parts(5, n.into())
    }
    /// Any state from any seed, always the same.
    fn network(seed: u64) -> NetworkState {
        let r = |k: u64, of: u64| {
            let x = (seed * 1000 + k + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            (x ^ x >> 31).wrapping_mul(0xbf58_476d_1ce4_e5b9) >> 33
        } % of;
        let copy = |n: u64| CopyAt {
            copy: id(n),
            node: id(r(n, 3)),
            address: Ipv4Addr::new(100, 64, r(n + 100, 3) as u8, n as u8),
            workload: id(r(n + 200, 5)),
        };
        let allow = |n: u64| Allow {
            from: End::Workload(id(n)),
            to: End::Outside,
            port: n.is_multiple_of(2).then_some(80),
            udp: false,
            because: format!("a.yaml:{}", r(n + 300, 4)),
        };
        let way = |n: u64| WayOut {
            from: id(n),
            host: format!("backup{}.example.com", r(n + 600, 3)),
            port: 443,
            because: "a.yaml:1".into(),
        };
        NetworkState {
            revision: seed,
            copies: (0..20).rev().filter(|n| r(n + 400, 3) > 0).map(copy).collect(),
            allows: (0..9).filter(|n| r(n + 500, 2) > 0).map(allow).collect(),
            ways_out: (0..r(700, 3)).map(way).collect(),
            on_purpose_empty: seed.is_multiple_of(2),
            ..NetworkState::default()
        }
    }
    #[test]
    fn a_way_out_leads_to_one_server() {
        for good in
            ["backup.example.com", "keeper", "192.0.2.7", "s3.eu-west-1.example.com", "_x.example.com"]
        {
            assert!(is_host(good), "{good}");
        }
        let long = format!("{}.com", "a".repeat(64));
        for bad in [
            "",
            ".",
            "*.example.com",
            "a..b",
            "Backup.example.com",
            "a.",
            "192.0.2",
            "192.0.2.0/24",
            "a b",
            "a;b",
            &long,
        ] {
            assert!(!is_host(bad), "{bad}");
        }
    }
    /// An agent of before has to find the state that it knows, also in the checksum of a change.
    #[test]
    fn without_ways_out_nothing_is_said_of_them() {
        let s = NetworkState { ways_out: vec![], ..network(1) };
        for text in
            [crate::wire::encode(&s).unwrap(), crate::wire::encode(&network(0).change_to(&s)).unwrap()]
        {
            assert!(!String::from_utf8_lossy(&text).contains("ways_out"));
        }
    }
    #[test]
    fn changes_lead_to_the_same_list() {
        let mut held = network(0);
        for seed in 1..200 {
            let new = network(seed);
            let c = held.change_to(&new);
            let c: NetworkChange = crate::wire::decode(&crate::wire::encode(&c).unwrap()).unwrap();
            assert_eq!(network(seed + 1000).changed(&c), None, "another start, seed {seed}");
            let mut wrong = held.clone();
            wrong.copies.push(CopyAt { copy: id(99), ..held.copies[0].clone() });
            assert_eq!(wrong.changed(&c), None, "the same revision with other content, seed {seed}");
            held = held.changed(&c).unwrap_or_else(|| panic!("seed {seed}"));
            assert_eq!(held, new.sorted(), "seed {seed}");
        }
    }
}
