//! A bucket behind signed requests. Who signs them and who sends them is not decided here.
use crate::{Place, Said, Trouble};
use hyper::body::Bytes;
use kermanich_proto::backup::{Ask, File, Kind, Signed, is_hash};
use std::time::Duration;

/// For one page of a list, after the first try.
const TRIES: u32 = 4;

#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub status: u16,
    /// What the header says. For `HEAD` there is no body.
    pub length: Option<u64>,
    pub body: Bytes,
}
pub trait Sender: Send + Sync + 'static {
    fn sign(&self, ask: Ask) -> Said<'_, Signed>;
    /// `Err` only if there was no answer at all.
    fn send(&self, q: Signed, body: Bytes) -> Said<'_, Answer>;
}
#[derive(Clone)]
pub struct Bucket<S>(pub S);

/// The text of every `<name>`. Enough for answers whose content we wrote ourselves.
fn tags<'a>(xml: &'a str, name: &str) -> impl Iterator<Item = &'a str> + use<'a> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    let mut rest = xml;
    std::iter::from_fn(move || {
        let from = rest.find(&open)? + open.len();
        let to = from + rest[from..].find(&close)?;
        let found = &rest[from..to];
        rest = &rest[to + close.len()..];
        Some(found)
    })
}
fn code(a: &Answer) -> String {
    let text = String::from_utf8_lossy(&a.body);
    let c = tags(&text, "Code").next().unwrap_or("");
    c.chars().filter(|c| c.is_ascii_alphanumeric()).take(60).collect()
}
fn trouble(a: &Answer) -> Trouble {
    let said = format!("the bucket answers {} {}", a.status, code(a)).trim_end().to_owned();
    match a.status {
        408 | 429 | 500.. => Trouble::Away(said),
        _ => Trouble::No(said),
    }
}
/// The files on one page, and whether more follow.
fn page(kind: Kind, a: &Answer) -> Result<(Vec<(String, u64)>, bool), Trouble> {
    let odd = |why: &str| Trouble::Away(format!("the list of the bucket {why}"));
    let text = std::str::from_utf8(&a.body).map_err(|_| odd("cannot be understood"))?;
    // A page that was cut must not look like a short one.
    if !text.trim_end().ends_with("</ListBucketResult>") {
        return Err(odd("breaks off"));
    }
    let more = match tags(text, "IsTruncated").next() {
        Some("true") => true,
        Some("false") => false,
        _ => return Err(odd("does not say whether it is complete")),
    };
    let mut files = vec![];
    for c in tags(text, "Contents") {
        let size = tags(c, "Size").next().and_then(|s| s.parse().ok());
        let (Some(key), Some(size)) = (tags(c, "Key").next(), size) else {
            return Err(odd("cannot be understood"));
        };
        let name = key.rsplit('/').next().unwrap_or("");
        // Something else in this folder is not from restic, and stays.
        if is_hash(name) && key.ends_with(&File { kind, name: name.into() }.path()) {
            files.push((name.to_owned(), size));
        }
    }
    Ok((files, more))
}

impl<S: Sender> Bucket<S> {
    async fn call(&self, ask: Ask, body: Bytes) -> Result<Answer, Trouble> {
        self.0.send(self.0.sign(ask).await?, body).await
    }
    /// One page, with some patience. restic would ask for the whole list again, and on a bad line a long one would
    /// never end.
    async fn page(&self, kind: Kind, after: Option<String>) -> Result<(Vec<(String, u64)>, bool), Trouble> {
        let mut n = 0;
        loop {
            let r = match self.call(Ask::List { kind, after: after.clone() }, Bytes::new()).await {
                Ok(a) if a.status == 200 => page(kind, &a),
                Ok(a) => Err(trouble(&a)),
                Err(t) => Err(t),
            };
            match r {
                Err(Trouble::Away(_)) if n < TRIES => n += 1,
                r => return r,
            }
            tokio::time::sleep(Duration::from_millis(100 << n)).await;
        }
    }
}
impl<S: Sender> Place for Bucket<S> {
    fn list(&self, kind: Kind) -> Said<'_, Vec<(String, u64)>> {
        Box::pin(async move {
            let odd = |why: &str| Err(Trouble::Away(format!("the list of the bucket {why}")));
            let mut all: Vec<(String, u64)> = vec![];
            loop {
                let after = all.last().map(|f| f.0.clone());
                let (files, more) = self.page(kind, after.clone()).await?;
                // Also ends with a bucket that gives the same page again and again.
                let first = files.first().is_none_or(|f| after.is_none_or(|a| a < f.0));
                if !first || !files.is_sorted_by(|a, b| a.0 < b.0) {
                    return odd("is not in order");
                }
                if more && files.is_empty() {
                    return odd("goes on without files");
                }
                all.extend(files);
                if !more {
                    return Ok(all);
                }
            }
        })
    }
    fn size(&self, file: File) -> Said<'_, Option<u64>> {
        Box::pin(async move {
            let a = self.call(Ask::Size(file), Bytes::new()).await?;
            match (a.status, a.length) {
                (200, Some(n)) => Ok(Some(n)),
                (200, None) => Err(Trouble::Away("the bucket does not say how large a file is".into())),
                (404, _) => Ok(None),
                _ => Err(trouble(&a)),
            }
        })
    }
    fn read(&self, file: File, from: u64, to: Option<u64>) -> Said<'_, Option<Bytes>> {
        Box::pin(async move {
            let a = self.call(Ask::Read { file, from, to }, Bytes::new()).await?;
            let b = match a.status {
                206 => a.body,
                // It does not know ranges and gives everything.
                200 => a.body.slice((from as usize).min(a.body.len())..),
                404 if code(&a) == "NoSuchKey" => return Ok(None),
                _ => return Err(trouble(&a)),
            };
            match to.map(|to| (to - from) as usize) {
                Some(n) if b.len() < n => {
                    Err(Trouble::Away("the bucket gave less than it was asked for".into()))
                }
                Some(n) => Ok(Some(b.slice(..n))),
                None => Ok(Some(b)),
            }
        })
    }
    fn write(&self, file: File, sha256: String, content: Bytes) -> Said<'_, ()> {
        Box::pin(async move {
            let a = self.call(Ask::Write { file, sha256 }, content).await?;
            if a.status == 200 { Ok(()) } else { Err(trouble(&a)) }
        })
    }
    fn remove(&self, file: File) -> Said<'_, ()> {
        Box::pin(async move {
            let a = self.call(Ask::Remove(file), Bytes::new()).await?;
            if matches!(a.status, 200 | 204) { Ok(()) } else { Err(trouble(&a)) }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Gives these answers, one after the other, and notes what was asked.
    #[derive(Default)]
    struct Script(Mutex<Vec<Answer>>, Mutex<Vec<Ask>>);
    impl Sender for Script {
        fn sign(&self, ask: Ask) -> Said<'_, Signed> {
            self.1.lock().unwrap().push(ask);
            let (method, host, target) = (String::new(), String::new(), String::new());
            Box::pin(async move { Ok(Signed { method, host, tls: true, target, headers: vec![], ca: None }) })
        }
        fn send(&self, _: Signed, _: Bytes) -> Said<'_, Answer> {
            let mut l = self.0.lock().unwrap();
            // The last one stays.
            let a = if l.len() > 1 { l.remove(0) } else { l[0].clone() };
            Box::pin(async move { Ok(a) })
        }
    }
    fn says<const N: usize>(answers: [(u16, String); N]) -> Bucket<Script> {
        let all = answers.map(|(status, t)| Answer { status, length: None, body: t.into() });
        Bucket(Script(Mutex::new(all.into()), Mutex::default()))
    }
    fn name(c: char) -> String {
        c.to_string().repeat(64)
    }
    fn a_page(names: &str, more: bool) -> String {
        let one = |c| format!("<Contents><Key>p/{}</Key><Size>7</Size></Contents>", index(c).path());
        let files: String = names.chars().map(one).collect();
        format!("<ListBucketResult><IsTruncated>{more}</IsTruncated>{files}</ListBucketResult>")
    }
    fn index(c: char) -> File {
        File { kind: Kind::Index, name: name(c) }
    }
    #[tokio::test(start_paused = true)]
    async fn a_page_that_fails_is_asked_for_again_and_not_the_whole_list() {
        let busy = || (503, String::new());
        let b = says([(200, a_page("ab", true)), busy(), busy(), (200, a_page("c", false))]);
        assert_eq!(b.list(Kind::Index).await.unwrap().len(), 3);
        let asked = b.0.1.lock().unwrap();
        let after = |n: usize| asked[n].clone() == Ask::List { kind: Kind::Index, after: Some(name('b')) };
        assert!(asked.len() == 4 && after(1) && after(2) && after(3), "{asked:?}");
    }
    #[tokio::test(start_paused = true)]
    async fn a_list_is_whole_or_an_error() {
        let b = says([(200, a_page("ab", true)), (200, a_page("c", false))]);
        let l = b.list(Kind::Index).await.unwrap();
        assert_eq!(l, ['a', 'b', 'c'].map(|c| (name(c), 7)));
        assert_eq!(b.0.1.lock().unwrap()[1], Ask::List { kind: Kind::Index, after: Some(name('b')) });
        assert_eq!(says([(200, a_page("", false))]).list(Kind::Index).await, Ok(vec![]));

        let whole = a_page("ab", false);
        for (status, bad) in [
            (200, String::new()),
            (200, "<html>please sign in</html>".into()),
            (200, whole[..whole.len() - 30].to_owned()),
            (200, whole.replace("<IsTruncated>false</IsTruncated>", "")),
            (200, whole.replace("<Size>7</Size>", "")),
            (200, a_page("ba", false)),
            (200, a_page("", true)),
            (404, "<Error><Code>NoSuchBucket</Code></Error>".into()),
            (403, String::new()),
            (500, String::new()),
        ] {
            let r = says([(status, bad.clone())]).list(Kind::Index).await;
            assert!(r.is_err(), "{status} {bad}");
        }
        // The same page for ever.
        let b = says([(200, a_page("ab", true)), (200, a_page("ab", true))]);
        assert!(b.list(Kind::Index).await.is_err());
    }
    #[tokio::test]
    async fn other_files_in_the_folder_are_not_shown() {
        let odd = a_page("a", false).replace(&name('a'), "notes.txt");
        assert_eq!(says([(200, odd)]).list(Kind::Index).await, Ok(vec![]));
        // An index is no snapshot, whatever its name.
        assert_eq!(says([(200, a_page("a", false))]).list(Kind::Snapshot).await, Ok(vec![]));
    }
    #[tokio::test]
    async fn only_a_clear_answer_means_that_a_file_is_not_there() {
        let says_no = |code: &str| (404, format!("<Error><Code>{code}</Code></Error>"));
        assert_eq!(says([says_no("NoSuchKey")]).read(index('a'), 0, None).await, Ok(None));
        assert!(says([says_no("NoSuchBucket")]).read(index('a'), 0, None).await.is_err());
        assert!(says([(404, String::new())]).read(index('a'), 0, None).await.is_err());
        let away = says([(503, String::new())]).read(index('a'), 0, None).await;
        assert!(matches!(away, Err(Trouble::Away(_))));
        assert!(matches!(says([(403, String::new())]).size(index('a')).await, Err(Trouble::No(_))));
    }
    #[tokio::test]
    async fn a_part_has_the_length_that_was_asked_for() {
        let part = |status, t: &str| says([(status, t.to_owned())]);
        assert_eq!(part(206, "cde").read(index('a'), 2, Some(5)).await, Ok(Some("cde".into())));
        assert_eq!(part(200, "abcdef").read(index('a'), 2, Some(5)).await, Ok(Some("cde".into())));
        assert_eq!(part(200, "abcdef").read(index('a'), 4, None).await, Ok(Some("ef".into())));
        assert!(part(206, "cd").read(index('a'), 2, Some(5)).await.is_err());
    }
}
