//! The canonical form: `kind`, `name`, `spec`, then the order of the definition; two spaces; no
//! defaults. The formatter reads its own output back and refuses rather than lose a comment.
use crate::yaml::{Doc, FileError, Path, parse_all, plain_value};
use kermanich_model::{Definition, Type, Value};
use std::collections::BTreeMap;

const WIDTH: usize = 100;

#[derive(Default)]
struct Comments {
    before: BTreeMap<Path, Vec<String>>,
    beside: BTreeMap<Path, String>,
    /// Above the first key: describes the whole document and stays on top.
    top: Vec<String>,
    end: Vec<String>,
}

/// Writes plain data in the canonical form. `definition` gives the order of fields.
pub fn write(v: &Value, definition: Option<&Definition>) -> String {
    let mut w = Writer { out: String::new(), c: Comments::default(), d: definition };
    w.block(v, &mut vec![], 0);
    w.out
}

/// Formats a file. `find` looks a definition up by kind.
pub fn format(
    file: &str,
    text: &[u8],
    find: &dyn Fn(&str) -> Option<Definition>,
) -> Result<String, FileError> {
    let parsed = parse_all(file, text)?;
    let source = std::str::from_utf8(text).unwrap_or_default();
    let comments = find_comments(source, &parsed.scalars);
    let total = comments.len();
    let mut left = comments.into_iter().peekable();
    let mut out = String::new();
    let mut kept = 0;
    let n = parsed.docs.len();
    let mut values = Vec::new();
    for (i, doc) in parsed.docs.iter().enumerate() {
        let until = if i + 1 == n { u32::MAX } else { doc.last_line };
        let mut mine = Vec::new();
        while left.peek().is_some_and(|c| c.line <= until) {
            mine.extend(left.next());
        }
        kept += mine.len();
        let d = doc.value.get("kind").and_then(Value::as_text).and_then(find);
        let mut v = doc.value.clone();
        if let (Some(d), Value::Map(m)) = (&d, &mut v)
            && let Some(s) = m.get_mut("spec")
        {
            *s = d.without_defaults(s);
        }
        let mut w = Writer { out: String::new(), c: attach(doc, mine), d: d.as_ref() };
        for c in std::mem::take(&mut w.c.top) {
            w.out += &c;
            w.out.push('\n');
        }
        w.block(&v, &mut vec![], 0);
        for c in std::mem::take(&mut w.c.end) {
            w.out += &c;
            w.out.push('\n');
        }
        if i > 0 {
            out += "---\n";
        }
        out += &w.out;
        values.push(v);
    }
    let no = |what: &str| FileError { file: file.into(), line: 0, what: what.into() };
    let again = parse_all(file, out.as_bytes())?;
    if again.docs.iter().map(|d| &d.value).ne(values.iter()) {
        return Err(no("cannot be formatted without changing its meaning. This is a bug in kermanich"));
    }
    if kept != total || find_comments(&out, &again.scalars).len() != total {
        return Err(no(
            "has a comment in a place where formatting would lose it. Put it on a line of its own",
        ));
    }
    Ok(out)
}

pub(crate) fn count_comments(file: &str, text: &[u8]) -> Result<usize, FileError> {
    let p = parse_all(file, text)?;
    Ok(find_comments(std::str::from_utf8(text).unwrap_or_default(), &p.scalars).len())
}
struct Comment {
    line: u32,
    alone: bool,
    text: String,
}
fn find_comments(source: &str, scalars: &[(u32, usize, u32, usize)]) -> Vec<Comment> {
    let mut out = Vec::new();
    for (i, l) in source.lines().enumerate() {
        let line = i as u32 + 1;
        let chars: Vec<char> = l.chars().collect();
        let covered = |col: usize| {
            scalars.iter().any(|&(l1, c1, l2, c2)| (l1, c1) <= (line, col) && (line, col) < (l2, c2))
        };
        let hash = (0..chars.len())
            .find(|&c| chars[c] == '#' && (c == 0 || chars[c - 1].is_whitespace()) && !covered(c));
        if let Some(c) = hash {
            let alone = chars[..c].iter().all(|x| x.is_whitespace());
            let text: String = chars[c..].iter().collect();
            out.push(Comment { line, alone, text: text.trim_end().into() });
        }
    }
    out
}
fn attach(doc: &Doc, comments: Vec<Comment>) -> Comments {
    let mut c = Comments::default();
    for x in comments {
        if x.alone {
            match doc.starts.iter().find(|(_, l)| *l > x.line) {
                Some((p, _)) if *p == doc.starts[0].0 => c.top.push(x.text),
                Some((p, _)) => c.before.entry(p.clone()).or_default().push(x.text),
                None => c.end.push(x.text),
            }
        } else {
            match doc.starts.iter().find(|(_, l)| *l == x.line) {
                Some((p, _)) if !c.beside.contains_key(p) => {
                    c.beside.insert(p.clone(), x.text);
                }
                Some((p, _)) => c.before.entry(p.clone()).or_default().push(x.text),
                // Such as a comment beside the closing bracket of a long list.
                None => match doc.starts.iter().rev().find(|(_, l)| *l < x.line) {
                    Some((p, _)) => c.before.entry(p.clone()).or_default().push(x.text),
                    None => c.end.push(x.text),
                },
            }
        }
    }
    c
}

pub(crate) struct Writer<'a> {
    out: String,
    c: Comments,
    d: Option<&'a Definition>,
}
impl<'a> Writer<'a> {
    /// Only for the order of fields and for values on one line.
    pub(crate) fn ranks(d: Option<&'a Definition>) -> Writer<'a> {
        Writer { out: String::new(), c: Comments::default(), d }
    }
    pub(crate) fn rank(&self, path: &Path, key: &str) -> (u32, u32) {
        if path.is_empty() {
            let i = ["definition", "version", "target", "kind", "name", "installation", "namespace", "spec"]
                .iter()
                .position(|k| *k == key);
            return (i.map_or(99, |i| i as u32), 0);
        }
        let mut f = match (self.d, path[0].as_str()) {
            (Some(d), "spec") => &d.spec,
            _ => return (0, 0),
        };
        for p in &path[1..] {
            f = match &f.ty {
                Type::Object(m) => match m.get(p) {
                    Some(f) => f,
                    None => return (0, 0),
                },
                Type::List(f) | Type::Map(f) => f,
                _ => return (0, 0),
            };
        }
        match &f.ty {
            Type::Object(m) => (m.get(key).map_or(u32::MAX, |f| f.order), 0),
            _ => (0, 0),
        }
    }
    fn keys<'v>(&self, m: &'v kermanich_model::value::Map, path: &Path) -> Vec<&'v String> {
        let mut k: Vec<&String> = m.keys().collect();
        k.sort_by_key(|k| (self.rank(path, k), *k));
        k
    }
    /// On one line, if that is how this value is written: anything but a map or list of maps.
    fn flow(&self, v: &Value, path: &Path, used: usize) -> Option<String> {
        let one = match v {
            Value::List(l) if l.iter().all(scalar) => self.inline(v, path),
            // A short map is one line only as a list item, such as `- {ref: …, as: DB}`.
            Value::Map(m) if m.values().all(scalar) && path.last().is_some_and(|p| is_index(p)) => {
                self.inline(v, path)
            }
            Value::Map(m) if m.is_empty() => "{}".into(),
            v if scalar(v) => return Some(self.inline(v, path)),
            _ => return None,
        };
        let inner = self.c.before.keys().chain(self.c.beside.keys());
        let commented = inner.into_iter().any(|p| p.len() > path.len() && p.starts_with(path));
        (one.len() + used <= WIDTH && !commented).then_some(one)
    }
    pub(crate) fn inline(&self, v: &Value, path: &Path) -> String {
        match v {
            Value::List(l) => {
                format!("[{}]", l.iter().map(|x| self.inline(x, path)).collect::<Vec<_>>().join(", "))
            }
            Value::Map(m) => {
                let items: Vec<String> = self
                    .keys(m, path)
                    .into_iter()
                    .map(|k| format!("{}: {}", text(k), self.inline(&m[k], path)))
                    .collect();
                format!("{{{}}}", items.join(", "))
            }
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Decimal(s) => s.clone(),
            Value::Text(s) => text(s),
            Value::Bytes(_) | Value::Unknown { .. } | Value::Secret { .. } => "\"(not plain data)\"".into(),
        }
    }
    fn before(&mut self, path: &Path, pad: &str) {
        for c in self.c.before.remove(path).unwrap_or_default() {
            self.out += &format!("{pad}{c}\n");
        }
    }
    fn beside(&mut self, path: &Path) {
        if let Some(c) = self.c.beside.remove(path) {
            self.out += "  ";
            self.out += &c;
        }
        self.out.push('\n');
    }
    fn block(&mut self, v: &Value, path: &mut Path, indent: usize) {
        let pad = " ".repeat(indent);
        match v {
            Value::Map(m) if !m.is_empty() => {
                for (i, k) in self.keys(m, path).into_iter().enumerate() {
                    path.push(k.clone());
                    // The first key of a list item continues the line of its dash.
                    let item = i == 0 && self.out.ends_with("- ");
                    if !item {
                        self.before(path, &pad);
                        self.out += &pad;
                    }
                    self.out += &format!("{}:", text(k));
                    self.value(&m[k], path, indent);
                    path.pop();
                }
            }
            Value::List(l) if !l.is_empty() => {
                for (i, x) in l.iter().enumerate() {
                    path.push(i.to_string());
                    self.before(path, &pad);
                    if let Value::Map(m) = x
                        && let Some(first) = self.keys(m, path).first()
                    {
                        let mut p = path.clone();
                        p.push((*first).clone());
                        self.before(&p, &pad);
                    }
                    self.out += &format!("{pad}- ");
                    match self.flow(x, path, indent + 2) {
                        Some(s) => {
                            self.out += &s;
                            self.beside(path);
                        }
                        None => {
                            // A comment beside the dash goes above it.
                            if let Some(c) = self.c.beside.remove(path) {
                                let at = self.out.len() - pad.len() - 2;
                                self.out.insert_str(at, &format!("{pad}{c}\n"));
                            }
                            if matches!(x, Value::List(_)) {
                                self.out.pop();
                                self.out.push('\n');
                            }
                            self.block(x, path, indent + 2);
                        }
                    }
                    path.pop();
                }
            }
            v => {
                self.out += &self.inline(v, path);
                self.out.push('\n');
            }
        }
    }
    fn value(&mut self, v: &Value, path: &mut Path, indent: usize) {
        if let Value::Text(s) = v
            && let Some(body) = literal(s)
        {
            self.out += if s.ends_with('\n') { " |" } else { " |-" };
            self.beside(path);
            for l in body {
                self.out +=
                    &if l.is_empty() { "\n".into() } else { format!("{}{l}\n", " ".repeat(indent + 2)) };
            }
            return;
        }
        let last = path.last().map_or(0, String::len);
        match self.flow(v, path, indent + last + 2) {
            Some(s) => {
                self.out.push(' ');
                self.out += &s;
                self.beside(path);
            }
            None => {
                self.beside(path);
                self.block(v, path, indent + 2);
            }
        }
    }
}
fn scalar(v: &Value) -> bool {
    !matches!(v, Value::Map(_) | Value::List(_))
}
fn is_index(p: &str) -> bool {
    p.bytes().all(|b| b.is_ascii_digit())
}
/// Lines of a text that is written as a block, if it can be.
fn literal(s: &str) -> Option<Vec<&str>> {
    let body = s.strip_suffix('\n').unwrap_or(s);
    let ok = body.contains('\n')
        && !body.ends_with('\n')
        && !body.starts_with([' ', '\n'])
        && body.chars().all(|c| {
            c == '\n' || !c.is_control() && !matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}' | '\u{feff}')
        })
        && body.lines().all(|l| !l.ends_with(' '));
    ok.then(|| body.split('\n').collect())
}
/// A text with quotes only where they are needed.
fn text(s: &str) -> String {
    let plain = !s.is_empty()
        && plain_value(s) == Value::text(s)
        && s.chars().all(|c| c.is_alphanumeric() || "-_./@:+%=*() ".contains(c))
        && !s.contains(": ")
        && !s.ends_with([':', ' '])
        && !s.starts_with(['-', ' ', '*', '@', '%', ':', '=', '.'])
        && !s.contains(" #");
    if plain {
        return s.into();
    }
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}') => {
                out += &format!("\\U{:08x}", c as u32)
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const MESSY: &str = r#"# The shop
name: shop   # its name
kind: Service
spec:
  # ports first
  ports: [{port: 80, to: http, protocol: http}]   # public
  pod: {containers: {main: {image: "a/b@sha256:00", command: [sh, -c, "echo '# no comment'"]}}}
  uses:
    # the database
    - ref: Postgres/orders
      as: DB
    - {ref: Config/x, at: /etc/x}
  script: |
    line # not a comment
    # neither
  copies: 3
# the end
---
kind: Config
name: c
"#;
    #[test]
    fn keeps_comments_and_settles() {
        let a = format("f", MESSY.as_bytes(), &|_| None).unwrap();
        for want in [
            "# The shop\nkind: Service\n",
            "name: shop  # its name",
            "    # the database\n    - {as: DB, ref: Postgres/orders}",
            "# the end\n---\n",
        ] {
            assert!(a.contains(want), "{want:?} not in\n{a}");
        }
        assert_eq!(format("f", a.as_bytes(), &|_| None).unwrap(), a);
    }
    fn plain() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::Int),
            "[1-9][0-9]{0,4}\\.[0-9]{1,5}".prop_map(Value::Decimal),
            "\\PC{0,20}".prop_map(Value::Text),
            "[ a-z#:\\-\n\t'\"{}\\[\\],&*!|>%@`0-9]{0,30}".prop_map(Value::Text),
        ];
        leaf.prop_recursive(4, 40, 6, |i| {
            prop_oneof![
                prop::collection::vec(i.clone(), 0..5).prop_map(Value::List),
                prop::collection::btree_map("[a-zA-Z0-9 .:#\\-]{1,10}", i, 0..5).prop_map(Value::Map)
            ]
        })
    }
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1500))]
        #[test]
        fn what_is_written_reads_back(v in prop::collection::btree_map("[a-z]{1,8}", plain(), 1..6)) {
            let v = Value::Map(v);
            let s = write(&v, None);
            let back = crate::parse("f", s.as_bytes()).map_err(|e| TestCaseError::fail(format!("{e}\n{s}")))?;
            prop_assert_eq!(back.len(), 1);
            prop_assert_eq!(&back[0].value, &v, "{}", s);
            prop_assert_eq!(format("f", s.as_bytes(), &|_| None).unwrap(), s);
        }
        #[test]
        fn garbage_never_panics(s in "[ a-z#:\\-\n'\"{}\\[\\],&*!|>0-9]{0,80}") {
            let _ = format("f", s.as_bytes(), &|_| None);
        }
    }
}
