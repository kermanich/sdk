//! Deterministic CBOR (RFC 8949, section 4.2.1) for `Value`: shortest integers, definite
//! lengths, map keys sorted by their encoded bytes. The decoder refuses everything else, so
//! one value has exactly one encoding.
use crate::{Id, Value, value::Map};

const DECIMAL: u64 = 40_001;
const UNKNOWN: u64 = 40_002;
const SECRET: u64 = 40_003;
const MAX_DEPTH: usize = 64;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("bad data at byte {at}: {what}")]
pub struct DecodeError {
    pub at: usize,
    pub what: &'static str,
}

pub fn encode(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write(v, &mut out);
    out
}

fn head(major: u8, n: u64, out: &mut Vec<u8>) {
    let m = major << 5;
    match n {
        0..=23 => out.push(m | n as u8),
        24..=0xff => out.extend([m | 24, n as u8]),
        0x100..=0xffff => {
            out.push(m | 25);
            out.extend((n as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            out.push(m | 26);
            out.extend((n as u32).to_be_bytes());
        }
        _ => {
            out.push(m | 27);
            out.extend(n.to_be_bytes());
        }
    }
}
fn text(s: &str, out: &mut Vec<u8>) {
    head(3, s.len() as u64, out);
    out.extend(s.as_bytes());
}

fn write(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Null => out.push(0xf6),
        Value::Bool(b) => out.push(if *b { 0xf5 } else { 0xf4 }),
        Value::Int(i) if *i >= 0 => head(0, *i as u64, out),
        Value::Int(i) => head(1, !*i as u64, out),
        Value::Text(s) => text(s, out),
        Value::Bytes(b) => {
            head(2, b.len() as u64, out);
            out.extend(b);
        }
        Value::List(l) => {
            head(4, l.len() as u64, out);
            l.iter().for_each(|x| write(x, out));
        }
        Value::Map(m) => {
            head(5, m.len() as u64, out);
            // Encoded order is "shorter key first, then bytes", which differs from text order.
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
            for k in keys {
                text(k, out);
                write(&m[k], out);
            }
        }
        Value::Decimal(s) => {
            head(6, DECIMAL, out);
            text(s, out);
        }
        Value::Unknown { until, why } => {
            head(6, UNKNOWN, out);
            head(4, 2, out);
            text(until, out);
            text(why, out);
        }
        Value::Secret { secret, version, key } => {
            head(6, SECRET, out);
            head(4, 3, out);
            text(secret.as_str(), out);
            head(0, *version, out);
            text(key, out);
        }
    }
}

pub fn decode(b: &[u8]) -> Result<Value, DecodeError> {
    let mut r = Reader { b, at: 0 };
    let v = r.value(0)?;
    if r.at == b.len() { Ok(v) } else { Err(r.err("extra bytes at the end")) }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn err(&self, what: &'static str) -> DecodeError {
        DecodeError { at: self.at, what }
    }
    fn take(&mut self, n: u64) -> Result<&'a [u8], DecodeError> {
        let left = (self.b.len() - self.at) as u64;
        if n > left {
            return Err(self.err("ends too early"));
        }
        let s = &self.b[self.at..self.at + n as usize];
        self.at += n as usize;
        Ok(s)
    }
    fn head(&mut self) -> Result<(u8, u64), DecodeError> {
        let first = self.take(1)?[0];
        let (major, low) = (first >> 5, first & 31);
        if major == 7 {
            return Ok((7, low as u64));
        }
        let (n, least) = match low {
            0..=23 => (low as u64, 0),
            24 => (self.take(1)?[0] as u64, 24),
            25 => (u16::from_be_bytes(self.take(2)?.try_into().unwrap()) as u64, 0x100),
            26 => (u32::from_be_bytes(self.take(4)?.try_into().unwrap()) as u64, 0x1_0000),
            27 => (u64::from_be_bytes(self.take(8)?.try_into().unwrap()), 0x1_0000_0000),
            _ => return Err(self.err("open-ended length")),
        };
        if n < least { Err(self.err("number is not in its shortest form")) } else { Ok((major, n)) }
    }
    fn text(&mut self) -> Result<String, DecodeError> {
        match self.head()? {
            (3, n) => {
                let s = self.take(n)?;
                std::str::from_utf8(s).map(str::to_owned).map_err(|_| self.err("text is not UTF-8"))
            }
            _ => Err(self.err("expected text")),
        }
    }
    fn expect_list(&mut self, n: u64) -> Result<(), DecodeError> {
        if self.head()? == (4, n) { Ok(()) } else { Err(self.err("wrong shape in a tagged value")) }
    }
    fn value(&mut self, depth: usize) -> Result<Value, DecodeError> {
        if depth > MAX_DEPTH {
            return Err(self.err("nested too deeply"));
        }
        Ok(match self.head()? {
            (0, n) => Value::Int(i64::try_from(n).map_err(|_| self.err("number too large"))?),
            (1, n) => Value::Int(!i64::try_from(n).map_err(|_| self.err("number too small"))?),
            (2, n) => Value::Bytes(self.take(n)?.to_vec()),
            (3, n) => {
                let s = self.take(n)?;
                Value::Text(std::str::from_utf8(s).map_err(|_| self.err("text is not UTF-8"))?.to_owned())
            }
            (4, n) => {
                let mut l = Vec::with_capacity(n.min(1024) as usize);
                for _ in 0..n {
                    l.push(self.value(depth + 1)?);
                }
                Value::List(l)
            }
            (5, n) => {
                let mut m = Map::new();
                let mut last: Option<String> = None;
                for _ in 0..n {
                    let k = self.text()?;
                    if let Some(l) = &last
                        && (l.len(), l) >= (k.len(), &k)
                    {
                        return Err(self.err("map keys are not sorted or repeat"));
                    }
                    let v = self.value(depth + 1)?;
                    m.insert(k.clone(), v);
                    last = Some(k);
                }
                Value::Map(m)
            }
            (6, DECIMAL) => Value::Decimal(self.text()?),
            (6, UNKNOWN) => {
                self.expect_list(2)?;
                Value::Unknown { until: self.text()?, why: self.text()? }
            }
            (6, SECRET) => {
                self.expect_list(3)?;
                let secret = Id::parse(&self.text()?).ok_or_else(|| self.err("bad ID"))?;
                let (0, version) = self.head()? else {
                    return Err(self.err("bad version"));
                };
                Value::Secret { secret, version, key: self.text()? }
            }
            (7, 20) => Value::Bool(false),
            (7, 21) => Value::Bool(true),
            (7, 22) => Value::Null,
            _ => return Err(self.err("kind of value we do not use")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn any_value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::Int),
            ".{0,30}".prop_map(Value::Text),
            "[0-9]{1,5}\\.[0-9]{1,5}".prop_map(Value::Decimal),
            prop::collection::vec(any::<u8>(), 0..300).prop_map(Value::Bytes),
            (".{0,9}", ".{0,9}").prop_map(|(until, why)| Value::Unknown { until, why }),
            (any::<u64>(), ".{0,9}").prop_map(|(version, key)| Value::Secret {
                secret: Id::from_parts(1, 2),
                version,
                key
            }),
        ];
        leaf.prop_recursive(4, 64, 8, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..8).prop_map(Value::List),
                prop::collection::btree_map(".{0,12}", inner, 0..8).prop_map(Value::Map),
            ]
        })
    }
    proptest! {
        #[test]
        fn round_trip(v in any_value()) {
            let b = encode(&v);
            prop_assert_eq!(decode(&b).unwrap(), v);
        }
        #[test]
        fn garbage_never_panics_and_is_canonical(b in prop::collection::vec(any::<u8>(), 0..200)) {
            if let Ok(v) = decode(&b) { prop_assert_eq!(encode(&v), b); }
        }
    }
}
