//! Restricted YAML 1.2: no anchors, aliases, tags, merge keys or repeated keys.
use kermanich_model::{Value, value::Map};
use saphyr_parser::{Event, Parser, ScalarStyle, Span};
use std::collections::BTreeMap;

pub const MAX_FILE: usize = 1 << 20;
/// 1 MiB can hold half a million values, and each needs a thousand times its size.
const MAX_EVENTS: usize = 400_000;
const MAX_PARTS: usize = 1_000_000;
const MAX_DEPTH: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileError {
    pub file: String,
    pub line: u32,
    pub what: String,
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.what)
    }
}
impl std::error::Error for FileError {}

pub type Path = Vec<String>;

/// One YAML document.
#[derive(Clone, Debug)]
pub struct Doc {
    pub value: Value,
    pub line: u32,
    /// Where each key or list item starts, in the order of the file.
    pub starts: Vec<(Path, u32)>,
    pub last_line: u32,
    lines: BTreeMap<Path, u32>,
}
impl Doc {
    /// Line of a path, or of the nearest parent that has one.
    pub fn line_of(&self, path: &[String]) -> u32 {
        (0..=path.len()).rev().find_map(|n| self.lines.get(&path[..n])).copied().unwrap_or(self.line)
    }
    /// The same for a dotted path as used in problems. Keys that contain dots are tried too.
    pub fn line_of_text(&self, dotted: &str) -> u32 {
        let mut best = (0, self.line);
        for (p, l) in &self.lines {
            let t = p.join(".");
            let inside = dotted == t || dotted.strip_prefix(&t).is_some_and(|r| r.starts_with('.'));
            if inside && t.len() > best.0 {
                best = (t.len(), *l);
            }
        }
        best.1
    }
}

struct Builder<'a> {
    file: &'a str,
    events: Vec<(Event<'a>, Span)>,
    at: usize,
    starts: Vec<(Path, u32)>,
    /// Lines covered by text, so that a `#` inside is not taken for a comment.
    scalars: Vec<(u32, usize, u32, usize)>,
    /// How many words all paths in `starts` have together. Each is a piece of memory of its own.
    parts: usize,
}

/// A parsed file: its documents and the text ranges of its scalars.
pub struct Parsed {
    pub docs: Vec<Doc>,
    pub scalars: Vec<(u32, usize, u32, usize)>,
}

pub fn parse(file: &str, text: &[u8]) -> Result<Vec<Doc>, FileError> {
    parse_all(file, text).map(|p| p.docs)
}

pub(crate) fn parse_all(file: &str, text: &[u8]) -> Result<Parsed, FileError> {
    let bad = |line: u32, what: &str| FileError { file: file.into(), line, what: what.into() };
    if text.len() > MAX_FILE {
        return Err(bad(0, "is larger than 1 MiB"));
    }
    let text = std::str::from_utf8(text).map_err(|_| bad(0, "is not UTF-8 text"))?;
    let mut events = Vec::new();
    let mut depth = 0usize;
    for e in Parser::new_from_str(text) {
        let (e, span) =
            e.map_err(|e| bad(e.marker().line() as u32, &format!("is not valid YAML: {}", e.info())))?;
        match e {
            Event::SequenceStart(..) | Event::MappingStart(..) => depth += 1,
            Event::SequenceEnd | Event::MappingEnd => depth -= 1,
            _ => {}
        }
        if depth > MAX_DEPTH {
            return Err(bad(span.start.line() as u32, "is nested too deeply"));
        }
        if events.len() >= MAX_EVENTS {
            return Err(bad(span.start.line() as u32, "has too many values for one file. Split it"));
        }
        events.push((e, span));
    }
    let mut b = Builder { file, events, at: 0, starts: vec![], scalars: vec![], parts: 0 };
    let mut docs = Vec::new();
    while b.at < b.events.len() {
        let (e, span) = b.take();
        if let Event::DocumentStart(_) = e {
            b.starts.clear();
            let first = b.line();
            let value = b.node(&mut vec![])?;
            let last_line = b.events[b.at].1.start.line() as u32;
            let starts = std::mem::take(&mut b.starts);
            let lines = starts.iter().cloned().collect();
            // `---` followed by nothing is not a document.
            if value != Value::Null {
                docs.push(Doc { value, line: first.max(span.start.line() as u32), starts, last_line, lines });
            }
        }
    }
    Ok(Parsed { docs, scalars: b.scalars })
}

impl<'a> Builder<'a> {
    fn take(&mut self) -> (Event<'a>, Span) {
        self.at += 1;
        self.events[self.at - 1].clone()
    }
    fn line(&self) -> u32 {
        self.events[self.at].1.start.line() as u32
    }
    fn bad(&self, line: u32, what: impl Into<String>) -> FileError {
        FileError { file: self.file.into(), line, what: what.into() }
    }
    fn plain(&self, anchor: usize, tagged: bool, line: u32) -> Result<(), FileError> {
        if anchor != 0 {
            return Err(self.bad(line, "anchors (`&name`) are not allowed"));
        }
        if tagged {
            return Err(self.bad(line, "tags (`!name`) are not allowed"));
        }
        Ok(())
    }
    fn start(&mut self, path: &Path, line: u32) -> Result<(), FileError> {
        self.parts += path.len();
        if self.parts > MAX_PARTS {
            return Err(self.bad(line, "has too many deeply nested values. Split it"));
        }
        self.starts.push((path.clone(), line));
        Ok(())
    }
    fn node(&mut self, path: &mut Path) -> Result<Value, FileError> {
        let (e, span) = self.take();
        let line = span.start.line() as u32;
        match e {
            Event::Scalar(text, style, anchor, tag) => {
                self.plain(anchor, tag.is_some(), line)?;
                self.scalars.push((line, span.start.col(), span.end.line() as u32, span.end.col()));
                Ok(if style == ScalarStyle::Plain {
                    plain_value(&text)
                } else {
                    Value::Text(text.into_owned())
                })
            }
            Event::SequenceStart(anchor, tag) => {
                self.plain(anchor, tag.is_some(), line)?;
                let mut l = Vec::new();
                while self.events[self.at].0 != Event::SequenceEnd {
                    path.push(l.len().to_string());
                    self.start(path, self.line())?;
                    l.push(self.node(path)?);
                    path.pop();
                }
                self.at += 1;
                Ok(Value::List(l))
            }
            Event::MappingStart(anchor, tag) => {
                self.plain(anchor, tag.is_some(), line)?;
                let mut m = Map::new();
                while self.events[self.at].0 != Event::MappingEnd {
                    let (k, span) = self.take();
                    let line = span.start.line() as u32;
                    let Event::Scalar(k, _, anchor, tag) = k else {
                        return Err(self.bad(line, "a key must be plain text"));
                    };
                    self.plain(anchor, tag.is_some(), line)?;
                    self.scalars.push((line, span.start.col(), span.end.line() as u32, span.end.col()));
                    if k == "<<" {
                        return Err(self.bad(line, "merge keys (`<<`) are not allowed"));
                    }
                    if m.contains_key(&*k) {
                        return Err(self.bad(line, format!("`{k}` is written twice")));
                    }
                    path.push(k.clone().into_owned());
                    self.start(path, line)?;
                    let v = self.node(path)?;
                    path.pop();
                    m.insert(k.into_owned(), v);
                }
                self.at += 1;
                Ok(Value::Map(m))
            }
            Event::Alias(_) => Err(self.bad(line, "aliases (`*name`) are not allowed")),
            _ => Err(self.bad(line, "something is missing here")),
        }
    }
}

/// Meaning of text without quotes. `yes`, `no`, `on`, `off` and `010` are text.
pub(crate) fn plain_value(s: &str) -> Value {
    match s {
        "" | "~" | "null" => return Value::Null,
        "true" => return Value::Bool(true),
        "false" => return Value::Bool(false),
        _ => {}
    }
    let digits = s.strip_prefix('-').unwrap_or(s);
    let number = |d: &str| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit());
    let no_zero = |d: &str| d == "0" || !d.starts_with('0');
    if number(digits) && no_zero(digits) {
        return s.parse().map_or_else(|_| Value::text(s), Value::Int);
    }
    if let Some((a, b)) = digits.split_once('.')
        && number(a)
        && number(b)
        && no_zero(a)
    {
        return Value::Decimal(s.into());
    }
    Value::text(s)
}
