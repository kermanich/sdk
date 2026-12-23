//! Changes one value in a file and leaves every other character alone: comments, order, quotes.
//! The result is read back, and anything but the wanted change is refused.
use crate::{
    format::{Writer, count_comments, write},
    yaml::{Doc, FileError, parse},
};
use kermanich_model::{Definition, Value, value::Map};
use saphyr_parser::{Event, Parser, Span};
use std::iter::Peekable;

/// Line from 1 and column from 0, in characters.
type Spot = (usize, usize);

struct Node {
    start: Spot,
    end: Spot,
    is: Is,
}
enum Is {
    Scalar,
    List { items: Vec<Node> },
    Map { flow: bool, entries: Vec<Entry> },
}
struct Entry {
    key: String,
    at: Spot,
    key_end: Spot,
    value: Node,
}

/// Sets the value at `path` of the object `kind`/`name`, such as `["spec", "copies"]`, or removes it.
/// `definition` gives the place of a new field.
pub fn set(
    file: &str,
    text: &str,
    (kind, name): (&str, &str),
    path: &[&str],
    value: Option<&Value>,
    definition: Option<&Definition>,
) -> Result<String, FileError> {
    let docs = parse(file, text.as_bytes())?;
    let named = |v: &Value, k: &str, t: &str| v.get(k).and_then(Value::as_text) == Some(t);
    let mine: Vec<usize> = (0..docs.len())
        .filter(|i| named(&docs[*i].value, "kind", kind) && named(&docs[*i].value, "name", name))
        .collect();
    let [n] = mine[..] else {
        let what = format!("describes {kind}/{name} {} times, not once", mine.len());
        return Err(FileError { file: file.into(), line: 0, what });
    };
    set_in(file, text, &docs, n, path, value, definition)
}
/// Pins a package of a `target.yaml` to a commit. `None`: the file has no such package, or twice.
pub fn set_pin(file: &str, text: &str, package: &str, commit: &str) -> Result<Option<String>, FileError> {
    let docs = parse(file, text.as_bytes())?;
    let list = docs.first().and_then(|d| d.value.get("packages")).and_then(Value::as_list);
    let of = |p: &Value| p.get("from").and_then(Value::as_text).map(|f| f.trim_matches('/') == package);
    let all = list.unwrap_or_default().iter().enumerate().filter(|(_, p)| of(p) == Some(true));
    let [(i, _)] = all.collect::<Vec<_>>()[..] else { return Ok(None) };
    let path = ["packages", &i.to_string(), "commit"];
    set_in(file, text, &docs, 0, &path, Some(&commit.into()), None).map(Some)
}
fn set_in(
    file: &str,
    text: &str,
    docs: &[Doc],
    n: usize,
    path: &[&str],
    value: Option<&Value>,
    definition: Option<&Definition>,
) -> Result<String, FileError> {
    let bad = |line: usize, what: &str| FileError { file: file.into(), line: line as u32, what: what.into() };
    let by_hand = |line: usize| bad(line, "is written in a way that only the text editor can change here");
    let mut wanted = docs[n].value.clone();
    if !put(&mut wanted, path, value.cloned()) {
        return Err(bad(docs[n].line as usize, "has no such place"));
    }
    if wanted == docs[n].value {
        return Ok(text.into());
    }
    let root = trees(text).into_iter().nth(n).ok_or_else(|| by_hand(0))?;
    let mut e = Edit { lines: Lines::new(text), text: text.into() };
    e.change(&root, path, value, definition).map_err(by_hand)?;

    // The proof: the same documents, one of them with the wanted value, and no comment lost.
    let again = parse(file, e.text.as_bytes())?;
    let same = again.len() == docs.len()
        && again
            .iter()
            .enumerate()
            .all(|(i, d)| d.value == if i == n { wanted.clone() } else { docs[i].value.clone() });
    let comments = |t: &str| count_comments(file, t.as_bytes());
    if !same || (value.is_some() && comments(&e.text)? < comments(text)?) {
        return Err(by_hand(docs[n].line as usize));
    }
    Ok(e.text)
}

/// False when the way leads through something that is no map and no list element.
fn put(v: &mut Value, path: &[&str], new: Option<Value>) -> bool {
    let Some((first, rest)) = path.split_first() else { return false };
    match v {
        Value::List(l) => {
            let Some(x) = first.parse::<usize>().ok().and_then(|i| l.get_mut(i)) else { return false };
            if rest.is_empty() {
                let Some(new) = new else { return false };
                *x = new;
                return true;
            }
            put(x, rest, new)
        }
        Value::Map(m) if rest.is_empty() => {
            match new {
                Some(n) => m.insert((*first).into(), n),
                None => m.remove(*first),
            };
            true
        }
        Value::Map(m) => {
            let gone = new.is_none();
            if gone && !m.contains_key(*first) {
                return true;
            }
            let x = m.entry((*first).into()).or_insert_with(|| Value::Map(Map::new()));
            let ok = put(x, rest, new);
            // A map that is left empty goes too: it would say nothing.
            if gone && path.len() > 1 && *x == Value::Map(Map::new()) && *first != "spec" {
                m.remove(*first);
            }
            ok
        }
        _ => false,
    }
}

fn trees(text: &str) -> Vec<Node> {
    let mut events = Parser::new_from_str(text).map_while(Result::ok).peekable();
    let mut out = vec![];
    while let Some((e, _)) = events.next() {
        if matches!(e, Event::DocumentStart(_))
            && let Some(n) = node(&mut events, text)
            // `---` followed by nothing is not a document, here as in `parse`.
            && !(matches!(n.is, Is::Scalar) && n.start == n.end)
        {
            out.push(n);
        }
    }
    out
}
fn spot(m: &saphyr_parser::Marker) -> Spot {
    (m.line(), m.col())
}
fn node<'a>(events: &mut Peekable<impl Iterator<Item = (Event<'a>, Span)>>, text: &str) -> Option<Node> {
    let (e, span) = events.next()?;
    let (start, mut end) = (spot(&span.start), spot(&span.end));
    let opens = |c: char| text.lines().nth(start.0 - 1).and_then(|l| l.chars().nth(start.1)) == Some(c);
    let is = match e {
        Event::SequenceStart(..) => {
            let (flow, mut items) = (opens('['), vec![]);
            while !matches!(events.peek()?.0, Event::SequenceEnd) {
                items.push(node(events, text)?);
            }
            let close = events.next()?.1;
            end = if flow { spot(&close.end) } else { items.last().map_or(start, |i: &Node| i.end) };
            Is::List { items }
        }
        Event::MappingStart(..) => {
            let (flow, mut entries) = (opens('{'), vec![]);
            while !matches!(events.peek()?.0, Event::MappingEnd) {
                let (Event::Scalar(k, ..), at) = events.next()? else { return None };
                let value = node(events, text)?;
                let key_end = spot(&at.end);
                entries.push(Entry { key: k.into_owned(), at: spot(&at.start), key_end, value });
            }
            let close = events.next()?.1;
            end = if flow {
                spot(&close.end)
            } else {
                entries.last().map_or(start, |e: &Entry| e.value.end.max(e.key_end))
            };
            Is::Map { flow, entries }
        }
        Event::Scalar(..) => Is::Scalar,
        _ => return None,
    };
    Some(Node { start, end, is })
}

/// Byte offset of each line.
struct Lines(Vec<usize>);
impl Lines {
    fn new(t: &str) -> Lines {
        Lines([0].into_iter().chain(t.match_indices('\n').map(|(i, _)| i + 1)).collect())
    }
}
struct Edit {
    text: String,
    lines: Lines,
}
impl Edit {
    fn line(&self, n: usize) -> &str {
        let from = self.lines.0.get(n - 1).copied().unwrap_or(self.text.len());
        self.text[from..].split('\n').next().unwrap_or("")
    }
    fn at(&self, (line, col): Spot) -> usize {
        let from = self.lines.0.get(line - 1).copied().unwrap_or(self.text.len());
        let inside = self.text[from..].char_indices().nth(col).map_or(self.text.len() - from, |c| c.0);
        from + inside
    }
    /// The error is the line that cannot be changed.
    fn change(
        &mut self,
        n: &Node,
        path: &[&str],
        v: Option<&Value>,
        d: Option<&Definition>,
    ) -> Result<(), usize> {
        let (mut n, mut done) = (n, 0);
        // The deepest map on the way, with the number of the entry in it.
        let mut holder: Option<(&Node, usize)> = None;
        while done < path.len() {
            let next = match &n.is {
                Is::Map { entries, .. } => match entries.iter().position(|e| e.key == path[done]) {
                    Some(i) => {
                        holder = Some((n, i));
                        &entries[i].value
                    }
                    None => break,
                },
                Is::List { items } => {
                    holder = None;
                    path[done].parse::<usize>().ok().and_then(|i| items.get(i)).ok_or(n.start.0)?
                }
                Is::Scalar => return Err(n.start.0),
            };
            n = next;
            done += 1;
        }
        match (done == path.len(), v) {
            (true, Some(v)) => self.replace(n, holder, v),
            (false, Some(v)) => self.add(n, &path[..done], &path[done..], v, d),
            (true, None) => {
                let (map, i) = holder.ok_or(n.start.0)?;
                let only = matches!(&map.is, Is::Map { entries, .. } if entries.len() == 1);
                if only && path.len() > 2 {
                    return self.change_again(path, d);
                }
                self.remove(map, i)
            }
            (false, None) => Ok(()),
        }
    }
    /// The map would be empty, so it goes as a whole.
    fn change_again(&mut self, path: &[&str], d: Option<&Definition>) -> Result<(), usize> {
        let t = self.text.clone();
        for root in trees(&t) {
            if self.change(&root, &path[..path.len() - 1], None, d).is_ok() && self.text != t {
                return Ok(());
            }
        }
        Err(0)
    }
    fn replace(&mut self, n: &Node, holder: Option<(&Node, usize)>, v: &Value) -> Result<(), usize> {
        let whole = n.start.0 == n.end.0;
        let block = matches!(&n.is, Is::Map { flow: false, .. })
            || matches!(&n.is, Is::List { .. }) && !self.text[self.at(n.start)..].starts_with('[');
        if !whole || block {
            return Err(n.start.0);
        }
        let new = inline(v);
        if n.start == n.end {
            // Nothing is written there, as in `spec:`. The value goes behind the colon.
            let (Node { is: Is::Map { entries, .. }, .. }, i) = holder.ok_or(n.start.0)? else {
                return Err(n.start.0);
            };
            let from = self.at(entries[i].key_end);
            let colon = from + self.text[from..].find(':').ok_or(n.start.0)? + 1;
            self.text.insert_str(colon, &format!(" {new}"));
        } else {
            let (a, b) = (self.at(n.start), self.at(n.end));
            self.text.replace_range(a..b, &new);
        }
        Ok(())
    }
    fn add(
        &mut self,
        n: &Node,
        above: &[&str],
        rest: &[&str],
        v: &Value,
        d: Option<&Definition>,
    ) -> Result<(), usize> {
        let Is::Map { flow, entries } = &n.is else { return Err(n.start.0) };
        let inner = rest[1..].iter().rev().fold(v.clone(), |v, k| Value::map([(*k, v)]));
        let new = Value::map([(rest[0], inner)]);
        if *flow {
            let body = inline(&new);
            let body = &body[1..body.len() - 1];
            match entries.last() {
                Some(l) => {
                    let end = self.at(l.value.end.max(l.key_end));
                    self.text.insert_str(end, &format!(", {body}"));
                }
                None => {
                    let open = self.at(n.start) + 1;
                    self.text.insert_str(open, body);
                }
            }
            return Ok(());
        }
        let first = entries.first().ok_or(n.start.0)?;
        let indent = first.at.1;
        let block: String = write(&new, None)
            .lines()
            .map(|l| format!("{}{l}\n", " ".repeat(indent)).replace("  \n", "\n"))
            .collect();
        let w = Writer::ranks(d);
        let rank = |k: &str| w.rank(&above.iter().map(|s| (*s).to_owned()).collect(), k);
        let later = entries.iter().skip(1).find(|e| d.is_some() && rank(&e.key) > rank(rest[0]));
        let line = match later {
            Some(e) => {
                // Comments above a field belong to it.
                let mut l = e.at.0;
                while l > 1 && self.line(l - 1).trim_start().starts_with('#') {
                    l -= 1;
                }
                l
            }
            None => self.below(n.end),
        };
        let at = self.at((line, 0));
        if at == self.text.len() && !self.text.ends_with('\n') {
            self.text.push('\n');
            self.text.push_str(&block);
        } else {
            self.text.insert_str(at, &block);
        }
        Ok(())
    }
    /// The line after a node. A block of text ends at the start of the next line.
    fn below(&self, end: Spot) -> usize {
        if end.1 == 0 { end.0 } else { end.0 + 1 }
    }
    fn remove(&mut self, map: &Node, i: usize) -> Result<(), usize> {
        let Is::Map { flow, entries } = &map.is else { return Err(map.start.0) };
        let (e, end) = (&entries[i], entries[i].value.end.max(entries[i].key_end));
        let (a, b) = if *flow {
            match (i.checked_sub(1).map(|p| &entries[p]), entries.get(i + 1)) {
                (_, Some(next)) => (self.at(e.at), self.at(next.at)),
                (Some(p), None) => (self.at(p.value.end.max(p.key_end)), self.at(end)),
                (None, None) => (self.at(e.at), self.at(end)),
            }
        } else {
            if !self.line(e.at.0).chars().take(e.at.1).all(|c| c == ' ') {
                return Err(e.at.0); // It stands behind the dash of a list.
            }
            (self.at((e.at.0, 0)), self.at((self.below(end), 0)))
        };
        self.text.replace_range(a..b, "");
        Ok(())
    }
}
/// A value on one line.
fn inline(v: &Value) -> String {
    let path = vec!["0".to_owned()];
    Writer::ranks(None).inline(v, &path)
}

#[cfg(test)]
mod tests {
    use super::*;
    const FILE: &str = r#"# The shop
kind: Service
name: shop   # its name
spec:
  copies: 3 # three of them
  pod:
    containers:
      main:
        image: "a/b@sha256:00"
        args: [serve]
        env: {COPY: {self: name}}
  # how it gets out
  rollout: {firstCopyFor: 5s}
---
kind: Config
name: shop
spec:
  values:
    a: 1
    # last
    b: ü
  empty:
---
kind: Volume
name: v
spec:
  size: 1Gi"#;
    #[test]
    fn a_pin_leaves_the_parameters_alone() {
        let t = "target: x\npackages:\n  - from: packages/shop\n    commit: aa\n    # where\n    parameters: {domain: a.example.com, copies: 3}\n";
        let new = set_pin("t.yaml", t, "packages/shop", "bb").unwrap().unwrap();
        assert_eq!(new, t.replace("aa", "bb"));
        let short = "packages: [{from: packages/shop, parameters: {copies: 3}}]\n";
        let new = set_pin("t.yaml", short, "packages/shop", "bb").unwrap().unwrap();
        assert!(new.contains("parameters: {copies: 3}") && new.contains("commit: bb"), "{new}");
    }
    fn ok(of: (&str, &str), path: &str, v: Option<Value>) -> String {
        let def = kermanich_definition();
        let d = (of.0 == "Service").then_some(&def);
        set("f", FILE, of, &path.split('.').collect::<Vec<_>>(), v.as_ref(), d)
            .unwrap_or_else(|e| panic!("{path}: {e}"))
    }
    /// Only the order of fields matters here.
    fn kermanich_definition() -> Definition {
        let t = "definition: core/Service\nversion: 1.0.0\nspec:\n  copies: {type: int, min: 0, max: 9}\n  pod: {type: any}\n  maxDown: {type: int, min: 0, max: 9}\n  rollout: {type: any}\n";
        let d = parse("d", t.as_bytes()).unwrap().remove(0);
        Definition::from_value(&d.value, &|p| d.line_of_text(p)).unwrap()
    }
    /// Lines that differ: gone and new.
    fn diff(new: &str) -> (Vec<String>, Vec<String>) {
        let (a, b): (Vec<_>, Vec<_>) = (FILE.lines().collect(), new.lines().collect());
        let only =
            |x: &[&str], y: &[&str]| x.iter().filter(|l| !y.contains(l)).map(|l| (*l).to_owned()).collect();
        (only(&a, &b), only(&b, &a))
    }
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }
    #[test]
    fn only_the_changed_lines() {
        let shop = ("Service", "shop");
        for (of, path, v, gone, new) in [
            (
                shop,
                "spec.copies",
                Some(Value::Int(5)),
                vec!["  copies: 3 # three of them"],
                vec!["  copies: 5 # three of them"],
            ),
            (
                shop,
                "spec.pod.containers.main.image",
                Some("c/d@sha256:11".into()),
                vec!["        image: \"a/b@sha256:00\""],
                vec!["        image: c/d@sha256:11"],
            ),
            (
                shop,
                "spec.pod.containers.main.args.0",
                Some("x y".into()),
                vec!["        args: [serve]"],
                vec!["        args: [x y]"],
            ),
            (
                shop,
                "spec.rollout.deadline",
                Some("1m".into()),
                vec!["  rollout: {firstCopyFor: 5s}"],
                vec!["  rollout: {firstCopyFor: 5s, deadline: 1m}"],
            ),
            (shop, "spec.maxDown", Some(Value::Int(1)), vec![], vec!["  maxDown: 1"]),
            (
                shop,
                "spec.pod.containers.main.resources.cpu",
                Some("1".into()),
                vec![],
                vec!["        resources:", "          cpu: \"1\""],
            ),
            (shop, "spec.copies", None, vec!["  copies: 3 # three of them"], vec![]),
            (shop, "spec.rollout.firstCopyFor", None, vec!["  rollout: {firstCopyFor: 5s}"], vec![]),
            (("Config", "shop"), "spec.values.b", Some("ö".into()), vec!["    b: ü"], vec!["    b: ö"]),
            (
                ("Config", "shop"),
                "spec.empty",
                Some(Value::Bool(true)),
                vec!["  empty:"],
                vec!["  empty: true"],
            ),
            (("Config", "shop"), "spec.values.c", Some(Value::Int(1)), vec![], vec!["    c: 1"]),
            (("Volume", "v"), "spec.size", Some("2Gi".into()), vec!["  size: 1Gi"], vec!["  size: 2Gi"]),
            (("Volume", "v"), "spec.filesystem", Some("ext4".into()), vec![], vec!["  filesystem: ext4"]),
        ] {
            let t = ok(of, path, v);
            assert_eq!(diff(&t), (s(&gone), s(&new)), "{path}\n{t}");
        }
        // In the order of the definition, above the comment of the next field.
        assert!(
            ok(shop, "spec.maxDown", Some(Value::Int(1))).contains("  maxDown: 1\n  # how it gets out\n")
        );
        assert_eq!(ok(shop, "spec.copies", Some(Value::Int(3))), FILE);
        assert_eq!(ok(shop, "spec.maxDown", None), FILE);
    }
    #[test]
    fn refuses_what_it_cannot_do_cleanly() {
        for (of, path, v) in [
            (("Service", "shop"), "spec.pod", Some(Value::Int(1))),
            (("Service", "shop"), "spec.copies.x", Some(Value::Int(1))),
            (("Service", "shop"), "spec.pod.containers.main.args.7", Some(Value::Int(1))),
            (("Service", "other"), "spec.copies", Some(Value::Int(1))),
        ] {
            let p: Vec<&str> = path.split('.').collect();
            assert!(set("f", FILE, of, &p, v.as_ref(), None).is_err(), "{path}");
        }
        assert!(set("f", "kind: [", ("A", "b"), &["spec"], None, None).is_err());
    }
    proptest::proptest! {
        #[test]
        fn never_panics_and_never_lies(t in "[ a-c#:\\-\n'\"{}\\[\\],|>0-9]{0,60}", n in 0i64..9) {
            let t = format!("kind: A\nname: b\nspec:\n  a: 1\n  b:\n{t}\n");
            if let Ok(x) = set("f", &t, ("A", "b"), &["spec", "a"], Some(&Value::Int(n)), None) {
                let v = parse("f", x.as_bytes()).unwrap().remove(0).value;
                proptest::prop_assert_eq!(v.get("spec.a"), Some(&Value::Int(n)));
            }
        }
    }
}
