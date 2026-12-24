//! The words of a value: which variants of enums stand in it. A program from before cannot read a row or a message with
//! a word that it does not know, so nobody may write one before everybody can read it.
//!
//! The list of what published programs know is made from their own types (`sample::words`), never by hand: see
//! `compat/README.md` in the core repository.
//!
//! Prior art: `server/storage/wal/version.go` of etcd (Apache-2.0, commit 30b5a81e) looks at every field and every word
//! of a record of the log and knows the version that each needs. There each one is annotated by hand in the protocol, and
//! the answer says how far one can go back. Here a word without a line needs the newest format, so that a forgotten one
//! is refused and not written.
use crate::version::FORMAT;
use serde::{Serialize, ser};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// Every variant in this value, such as `Role::Tester`.
pub fn of<T: Serialize + ?Sized>(t: &T) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    // It keeps nothing but names, so only a type that refuses to be written can fail. Then nobody writes it either.
    let _ = t.serialize(&mut Look(&mut all));
    all
}

/// What published programs read: a word at a place, and the first format whose programs know it. A place is a table of
/// the store or a kind of message, because two types can have the same name.
pub struct Known {
    words: BTreeMap<String, u32>,
    /// The newest format that published programs read. 0: the list does not say it.
    pub published: u32,
}
impl Known {
    /// One line for each word: `<format> <place> <word>`. A line that cannot be read is a word that nobody knows.
    pub fn read(text: &str) -> Known {
        let one = |l: &str| {
            let (format, word) = l.split_once(' ')?;
            Some((word.to_owned(), format.parse().ok()?))
        };
        let published = text.lines().find_map(|l| l.strip_prefix("# published ")?.parse().ok()).unwrap_or(0);
        let words = text.lines().filter(|l| !l.starts_with('#')).filter_map(one).collect();
        Known { words, published }
    }
    /// The format that the store must have before this may be written.
    pub fn needs(&self, place: &str, word: &str) -> u32 {
        self.words.get(&format!("{place} {word}")).copied().unwrap_or(FORMAT)
    }
    /// The first word in `t` that programs of this format cannot read.
    pub fn too_new<T: Serialize + ?Sized>(&self, format: u32, place: &str, t: &T) -> Option<String> {
        if format >= FORMAT {
            return None;
        }
        of(t).into_iter().find(|w| self.needs(place, w) > format)
    }
    /// Those that are not in the list. They may be there only as long as `FORMAT` is above what is published: from then
    /// on published programs read `FORMAT`, and not these words.
    pub fn missing<'a>(&self, now: impl IntoIterator<Item = &'a String>) -> Vec<&'a String> {
        now.into_iter().filter(|w| !self.words.contains_key(*w)).collect()
    }
    /// For a test in each crate that has a list.
    pub fn check<'a>(&self, now: impl IntoIterator<Item = &'a String>) {
        assert!(self.published > 0 && self.words.len() > 100, "the list is empty: compat/run.sh makes it");
        assert!(
            self.words.values().all(|f| *f <= self.published),
            "a line for a format that is not published"
        );
        let new = self.missing(now);
        assert!(
            new.is_empty() || FORMAT > self.published,
            "published programs read format {FORMAT}, and not these words. Raise FORMAT in version.rs: {new:#?}"
        );
    }
    pub fn all(&self) -> impl Iterator<Item = (&str, u32)> {
        self.words.iter().map(|(w, f)| (w.as_str(), *f))
    }
}

/// Of the messages of `each_message`.
pub fn messages() -> &'static Known {
    static ALL: std::sync::LazyLock<Known> =
        std::sync::LazyLock::new(|| Known::read(include_str!("known.txt")));
    &ALL
}

struct Look<'a>(&'a mut BTreeSet<String>);
impl Look<'_> {
    fn add(&mut self, name: &str, variant: &str) {
        self.0.insert(format!("{name}::{variant}"));
    }
}
#[derive(Debug)]
struct No;
impl fmt::Display for No {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("it cannot be written")
    }
}
impl std::error::Error for No {}
impl ser::Error for No {
    fn custom<T: fmt::Display>(_: T) -> No {
        No
    }
}
type Done = Result<(), No>;

macro_rules! nothing {
    ($($f:ident $t:ty),*) => {
        $(fn $f(self, _: $t) -> Done {
            Ok(())
        })*
    };
}
impl<'a, 'b> ser::Serializer for &'b mut Look<'a> {
    type Ok = ();
    type Error = No;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;
    nothing! {
        serialize_bool bool, serialize_i8 i8, serialize_i16 i16, serialize_i32 i32, serialize_i64 i64,
        serialize_u8 u8, serialize_u16 u16, serialize_u32 u32, serialize_u64 u64, serialize_f32 f32,
        serialize_f64 f64, serialize_char char, serialize_str &str, serialize_bytes &[u8],
        serialize_unit_struct &'static str
    }
    fn serialize_unit(self) -> Done {
        Ok(())
    }
    fn serialize_none(self) -> Done {
        Ok(())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, t: &T) -> Done {
        t.serialize(self)
    }
    fn serialize_unit_variant(self, name: &'static str, _: u32, variant: &'static str) -> Done {
        self.add(name, variant);
        Ok(())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, t: &T) -> Done {
        t.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        t: &T,
    ) -> Done {
        self.add(name, variant);
        t.serialize(self)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Self, No> {
        Ok(self)
    }
    fn serialize_tuple(self, _: usize) -> Result<Self, No> {
        Ok(self)
    }
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, No> {
        Ok(self)
    }
    fn serialize_tuple_variant(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Self, No> {
        self.add(name, variant);
        Ok(self)
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Self, No> {
        Ok(self)
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, No> {
        Ok(self)
    }
    fn serialize_struct_variant(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        _: usize,
    ) -> Result<Self, No> {
        self.add(name, variant);
        Ok(self)
    }
    /// As on the wire and in the store.
    fn is_human_readable(&self) -> bool {
        false
    }
}
macro_rules! parts {
    ($($t:ident $f:ident),*) => {
        $(impl ser::$t for &mut Look<'_> {
            type Ok = ();
            type Error = No;
            fn $f<T: Serialize + ?Sized>(&mut self, t: &T) -> Done {
                t.serialize(&mut **self)
            }
            fn end(self) -> Done {
                Ok(())
            }
        })*
    };
}
parts! {
    SerializeSeq serialize_element, SerializeTuple serialize_element, SerializeTupleStruct serialize_field,
    SerializeTupleVariant serialize_field
}
impl ser::SerializeMap for &mut Look<'_> {
    type Ok = ();
    type Error = No;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, t: &T) -> Done {
        t.serialize(&mut **self)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, t: &T) -> Done {
        t.serialize(&mut **self)
    }
    fn end(self) -> Done {
        Ok(())
    }
}
macro_rules! named {
    ($($t:ident),*) => {
        $(impl ser::$t for &mut Look<'_> {
            type Ok = ();
            type Error = No;
            fn serialize_field<T: Serialize + ?Sized>(&mut self, _: &'static str, t: &T) -> Done {
                t.serialize(&mut **self)
            }
            fn end(self) -> Done {
                Ok(())
            }
        })*
    };
}
named! { SerializeStruct, SerializeStructVariant }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cluster::Role;

    #[derive(Serialize)]
    enum Deep {
        One(Vec<Option<Role>>),
        Two { map: BTreeMap<u8, (u8, Role)> },
        Three,
    }
    #[test]
    fn words_are_found_wherever_they_stand() {
        let v = (Deep::One(vec![None, Some(Role::Owner)]), [Deep::Three]);
        assert_eq!(of(&v).into_iter().collect::<Vec<_>>(), ["Deep::One", "Deep::Three", "Role::Owner"]);
        let v = Deep::Two { map: [(1, (2, Role::Tester))].into() };
        assert_eq!(of(&v).into_iter().collect::<Vec<_>>(), ["Deep::Two", "Role::Tester"]);
    }
    #[test]
    fn a_word_without_a_line_needs_the_newest_format() {
        let k =
            Known::read("# made by a program\n# published 2\n1 grants Role::Owner\nx grants Role::Tester\n");
        assert_eq!((k.needs("grants", "Role::Owner"), k.needs("grants", "Role::Tester")), (1, FORMAT));
        assert_eq!(k.needs("deletes", "Role::Owner"), FORMAT, "another place is another type");
        assert_eq!(k.too_new(1, "grants", &Role::Owner), None);
        assert_eq!(k.too_new(1, "grants", &Role::Tester).as_deref(), Some("Role::Tester"));
        assert_eq!(k.too_new(FORMAT, "grants", &Role::Tester), None);
        assert_eq!((k.published, k.missing(&["grants Role::Tester".to_owned()]).len()), (2, 1));
    }
}
