use serde::{Deserialize, Serialize};
use std::fmt;

const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// Permanent ID: 48 bits of milliseconds and 80 random bits, as 26 characters. Never reused.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Id(String);

impl Id {
    /// `random` uses its low 80 bits.
    pub fn from_parts(millis: u64, random: u128) -> Id {
        let n = ((millis as u128 & 0xffff_ffff_ffff) << 80) | (random & ((1 << 80) - 1));
        let s = (0..26).rev().map(|i| ALPHABET[(n >> (i * 5)) as usize & 31] as char).collect();
        Id(s)
    }
    /// From the real clock and random source. Simulated code uses `from_parts`.
    pub fn fresh() -> Id {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let mut r = [0u8; 16];
        getrandom::fill(&mut r).expect("the system has no random numbers");
        Id::from_parts(now, u128::from_le_bytes(r))
    }
    pub fn parse(s: &str) -> Option<Id> {
        let ok = s.len() == 26 && s.as_bytes()[0] <= b'7' && s.bytes().all(|b| ALPHABET.contains(&b));
        ok.then(|| Id(s.to_owned()))
    }
    /// When it was made, in milliseconds since 1970.
    pub fn millis(&self) -> u64 {
        let digit = |c: &u8| ALPHABET.iter().position(|a| a == c).unwrap_or(0) as u64;
        self.0.as_bytes()[..10].iter().fold(0, |n, c| (n << 5) | digit(c))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// Last eight characters: random enough for names that people read.
    pub fn short(&self) -> &str {
        &self.0[18..]
    }
}
impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl TryFrom<String> for Id {
    type Error = String;
    fn try_from(s: String) -> Result<Id, String> {
        Id::parse(&s).ok_or_else(|| format!("`{s}` is not an ID"))
    }
}
impl From<Id> for String {
    fn from(i: Id) -> String {
        i.0
    }
}

/// `<cell>.<number>`. Revisions of different cells have no order.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Revision {
    pub cell: String,
    pub number: u64,
}
impl PartialOrd for Revision {
    fn partial_cmp(&self, o: &Revision) -> Option<std::cmp::Ordering> {
        (self.cell == o.cell).then(|| self.number.cmp(&o.number))
    }
}
impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.cell, self.number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_sort_by_time_and_parse() {
        let (a, b) = (Id::from_parts(1000, u128::MAX), Id::from_parts(1001, 0));
        assert!(a < b);
        assert_eq!(Id::parse(a.as_str()), Some(a));
        assert_eq!(Id::parse("8zzzzzzzzzzzzzzzzzzzzzzzzz"), None);
        assert_eq!(Id::parse("01k9x3m7q2v8r4t6w0y1z5abci"), None);
        assert_ne!(Id::fresh(), Id::fresh());
    }
    #[test]
    fn cells_do_not_compare() {
        let r = |c: &str, n| Revision { cell: c.into(), number: n };
        assert!(r("a1", 1) < r("a1", 2));
        assert_eq!(r("a1", 1).partial_cmp(&r("b1", 2)), None);
    }
}

#[cfg(test)]
mod when {
    use super::Id;
    #[test]
    fn an_id_says_when_it_was_made() {
        for t in [0, 1, 31, 32, 1_770_000_159_000, (1 << 48) - 1] {
            assert_eq!(Id::from_parts(t, u128::MAX).millis(), t);
            assert_eq!(Id::from_parts(t, 0).millis(), t);
        }
    }
}
