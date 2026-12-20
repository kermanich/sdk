//! Framing over a byte stream: 4 bytes length, then one CBOR message.
//!
//! Two shapes are enough: `Link`, a two-way stream of typed messages, and `call`/`serve`,
//! questions with one or more answers.
use crate::Fault;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{io, marker::PhantomData, path::Path, sync::Arc};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{
        UnixListener, UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf, UCred},
    },
    sync::mpsc,
};

pub const MAX_FRAME: usize = 64 << 20;

pub fn encode<T: Serialize>(m: &T) -> io::Result<Vec<u8>> {
    minicbor_serde::to_vec(m).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
}
pub fn decode<T: DeserializeOwned>(b: &[u8]) -> io::Result<T> {
    minicbor_serde::from_slice(b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
}

pub async fn send<T: Serialize>(w: &mut (impl AsyncWrite + Unpin), m: &T) -> io::Result<()> {
    let b = encode(m)?;
    if b.len() > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message too large"));
    }
    w.write_all(&(b.len() as u32).to_be_bytes()).await?;
    w.write_all(&b).await?;
    w.flush().await
}
/// `None` when the other side closed between two messages. Not safe to cancel halfway.
pub async fn receive<T: DeserializeOwned>(r: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<T>> {
    let mut n = [0u8; 4];
    if r.read(&mut n[..1]).await? == 0 {
        return Ok(None);
    }
    r.read_exact(&mut n[1..]).await?;
    let n = u32::from_be_bytes(n) as usize;
    if n > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message too large"));
    }
    let mut b = Vec::new();
    // Grows with what really arrives, not with what the length claims.
    if r.take(n as u64).read_to_end(&mut b).await? != n {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    decode(&b).map(Some)
}

/// Both directions of a stream, each with its own task. Dropping it closes the connection.
pub struct Link<Out, In> {
    pub out: mpsc::Sender<Out>,
    pub inn: mpsc::Receiver<In>,
    tasks: Vec<tokio::task::AbortHandle>,
}
impl<Out, In> Drop for Link<Out, In> {
    fn drop(&mut self) {
        self.tasks.iter().for_each(tokio::task::AbortHandle::abort);
    }
}
impl<Out: Serialize + Send + Sync + 'static, In: DeserializeOwned + Send + 'static> Link<Out, In> {
    pub fn new<S: AsyncRead + AsyncWrite + Send + 'static>(s: S) -> Link<Out, In> {
        let (mut r, mut w) = tokio::io::split(s);
        let (out, mut from) = mpsc::channel::<Out>(256);
        let (to, inn) = mpsc::channel::<In>(256);
        let a = tokio::spawn(async move {
            while let Some(m) = from.recv().await {
                if send(&mut w, &m).await.is_err() {
                    break;
                }
            }
            let _ = w.shutdown().await;
        });
        let b = tokio::spawn(async move {
            while let Ok(Some(m)) = receive(&mut r).await {
                if to.send(m).await.is_err() {
                    break;
                }
            }
        });
        Link { out, inn, tasks: vec![a.abort_handle(), b.abort_handle()] }
    }
}

#[derive(Serialize, Deserialize)]
enum Answer<T> {
    Item(T),
    Last(T),
    Fault(Fault),
}

/// One question on a fresh connection. `next` gives each answer; the last one is followed by `None`.
pub struct Answers<T> {
    r: OwnedReadHalf,
    /// Closing this side means: nobody listens any more.
    _open: Option<OwnedWriteHalf>,
    over: bool,
    t: PhantomData<T>,
}
/// Says more after a question. Dropping it ends the conversation.
pub struct More<I>(OwnedWriteHalf, PhantomData<I>);
impl<I: Serialize> More<I> {
    pub async fn send(&mut self, i: &I) -> io::Result<()> {
        send(&mut self.0, i).await
    }
}
async fn dial<Q: Serialize>(path: &Path, q: &Q) -> Result<(OwnedReadHalf, OwnedWriteHalf), Fault> {
    let no = |e: io::Error| Fault::new("Unreachable", format!("cannot reach {}: {e}", path.display()));
    let (r, mut w) = UnixStream::connect(path).await.map_err(no)?.into_split();
    send(&mut w, q).await.map_err(no)?;
    Ok((r, w))
}
pub async fn ask<Q: Serialize, A: DeserializeOwned>(path: &Path, q: &Q) -> Result<Answers<A>, Fault> {
    let (r, w) = dial(path, q).await?;
    Ok(Answers { r, _open: Some(w), over: false, t: PhantomData })
}
/// A question that more messages follow, for `serve_talk`.
pub async fn talk<Q: Serialize, I: Serialize, A: DeserializeOwned>(
    path: &Path,
    q: &Q,
) -> Result<(More<I>, Answers<A>), Fault> {
    let (r, w) = dial(path, q).await?;
    Ok((More(w, PhantomData), Answers { r, _open: None, over: false, t: PhantomData }))
}
impl<T: DeserializeOwned> Answers<T> {
    pub async fn next(&mut self) -> Result<Option<T>, Fault> {
        if self.over {
            return Ok(None);
        }
        match receive::<Answer<T>>(&mut self.r).await {
            Ok(Some(Answer::Item(t))) => Ok(Some(t)),
            Ok(Some(Answer::Last(t))) => {
                self.over = true;
                Ok(Some(t))
            }
            Ok(Some(Answer::Fault(f))) => Err(f),
            Ok(None) => Err(Fault::new("Interrupted", "the other side closed before it answered")),
            Err(e) => Err(Fault::new("Interrupted", format!("the answer broke off: {e}"))),
        }
    }
}
/// One question, one answer.
pub async fn call<Q: Serialize, A: DeserializeOwned>(path: &Path, q: &Q) -> Result<A, Fault> {
    let mut a = ask(path, q).await?;
    a.next().await?.ok_or_else(|| Fault::new("Interrupted", "no answer"))
}

/// One question, one answer, on a connection that exists already.
pub async fn call_over<Q: Serialize, A: DeserializeOwned>(
    mut s: impl AsyncRead + AsyncWrite + Unpin,
    q: &Q,
) -> Result<A, Fault> {
    let broken = |e: io::Error| Fault::new("Interrupted", format!("the connection broke: {e}"));
    send(&mut s, q).await.map_err(broken)?;
    match receive::<Answer<A>>(&mut s).await.map_err(broken)? {
        Some(Answer::Item(t) | Answer::Last(t)) => Ok(t),
        Some(Answer::Fault(f)) => Err(f),
        None => Err(Fault::new("Interrupted", "the other side closed before it answered")),
    }
}

/// Sends answers before the last one.
pub struct Early<T>(mpsc::Sender<T>);
impl<T> Early<T> {
    /// False when the caller has gone.
    pub async fn send(&self, t: T) -> bool {
        self.0.send(t).await.is_ok()
    }
}

/// For callers that say nothing after their question. Whatever they send means that they left.
#[derive(Deserialize)]
enum Nothing {}

/// Answers questions until the listener fails. `f` gets the caller's user ID from the kernel.
/// When a caller hangs up, the future that works for it is dropped.
pub async fn serve<Q, A, F, Fut>(l: UnixListener, f: F) -> io::Result<()>
where
    Q: DeserializeOwned + Send + 'static,
    A: Serialize + Send + Sync + 'static,
    F: Fn(UCred, Q, Early<A>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<A, Fault>> + Send,
{
    serve_talk(l, move |who, q, early, _: mpsc::Receiver<Nothing>| f(who, q, early)).await
}
/// The same for callers that may say more. What the handler does not take in stays in the socket, so
/// a fast caller waits.
pub async fn serve_talk<Q, I, A, F, Fut>(l: UnixListener, f: F) -> io::Result<()>
where
    Q: DeserializeOwned + Send + 'static,
    I: DeserializeOwned + Send + 'static,
    A: Serialize + Send + Sync + 'static,
    F: Fn(UCred, Q, Early<A>, mpsc::Receiver<I>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<A, Fault>> + Send,
{
    let f = Arc::new(f);
    loop {
        let (s, _) = l.accept().await?;
        let f = f.clone();
        tokio::spawn(async move {
            let Ok(who) = s.peer_cred() else { return };
            if let Some((s, q)) = question::<Q>(s).await {
                answer(s, |early, more| f(who, q, early, more)).await;
            }
        });
    }
}
/// The question that a caller begins with. `None`: there is none, and the caller knows.
pub async fn question<Q: DeserializeOwned>(mut s: UnixStream) -> Option<(UnixStream, Q)> {
    match receive::<Q>(&mut s).await {
        Ok(q) => q.map(|q| (s, q)),
        Err(e) => {
            let bad = Fault::new("BadRequest", format!("cannot read the request: {e}"));
            refuse(s, bad).await;
            None
        }
    }
}
pub async fn refuse(mut s: UnixStream, f: Fault) {
    let _ = send(&mut s, &Answer::<()>::Fault(f)).await;
}
/// Answers one question that has been read already.
pub async fn answer<I, A, Fut>(s: UnixStream, f: impl FnOnce(Early<A>, mpsc::Receiver<I>) -> Fut)
where
    I: DeserializeOwned,
    A: Serialize,
    Fut: Future<Output = Result<A, Fault>>,
{
    let (r, mut w) = s.into_split();
    let (tx, mut rx) = mpsc::channel(64);
    let (more, inbox) = mpsc::channel(4);
    let work = f(Early(tx), inbox);
    let left = until_left(r, more);
    tokio::pin!(work, left);
    let last = loop {
        tokio::select! {
            biased;
            Some(a) = rx.recv() => {
                // A caller that leaves while it is not reading must be noticed too.
                let a = Answer::Item(a);
                tokio::select! {
                    sent = send(&mut w, &a) => if sent.is_err() { return },
                    () = &mut left => return,
                }
            }
            x = &mut work => break x,
            () = &mut left => return,
        }
    };
    while let Ok(a) = rx.try_recv() {
        if send(&mut w, &Answer::Item(a)).await.is_err() {
            return;
        }
    }
    let _ = send(&mut w, &last.map_or_else(Answer::Fault, Answer::Last)).await;
}
/// Passes messages on, and returns when the caller has left or says something that nobody expects.
async fn until_left<I: DeserializeOwned>(mut r: OwnedReadHalf, to: mpsc::Sender<I>) {
    while let Ok(Some(m)) = receive::<I>(&mut r).await {
        let sent = to.send(m);
        tokio::pin!(sent);
        loop {
            tokio::select! {
                s = &mut sent => match s {
                    Ok(()) => break,
                    Err(_) => return,
                },
                // Unread messages hide the end of the stream, so the kernel is asked for it.
                () = tokio::time::sleep(std::time::Duration::from_secs(1)) => {
                    let state = r.ready(tokio::io::Interest::READABLE);
                    if state.await.is_ok_and(|x| x.is_read_closed()) {
                        return;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::{FromNode, Pulse, ToNode};

    fn path(n: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("kerm-wire-{n}-{}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }
    #[tokio::test]
    async fn answers_stream_and_faults() {
        let p = path("a");
        let l = UnixListener::bind(&p).unwrap();
        tokio::spawn(serve(l, |_, q: u32, early: Early<u32>| async move {
            for i in 0..q {
                early.send(i).await;
            }
            if q == 7 { Err(Fault::new("Seven", "no").fix("take six")) } else { Ok(100) }
        }));
        let mut a = ask::<_, u32>(&p, &3u32).await.unwrap();
        let mut got = vec![];
        while let Some(x) = a.next().await.unwrap() {
            got.push(x);
        }
        assert_eq!(got, [0, 1, 2, 100]);
        assert_eq!(call::<_, u32>(&p, &0u32).await.unwrap(), 100);
        let mut a = ask::<_, u32>(&p, &7u32).await.unwrap();
        for _ in 0..7 {
            a.next().await.unwrap();
        }
        assert_eq!(a.next().await.unwrap_err().fix, "take six");
        assert_eq!(call::<_, u32>(&path("none"), &0u32).await.unwrap_err().code, "Unreachable");
    }
    #[tokio::test]
    async fn a_conversation_and_its_end() {
        struct Ends(mpsc::UnboundedSender<u32>, u32);
        impl Drop for Ends {
            fn drop(&mut self) {
                let _ = self.0.send(self.1);
            }
        }
        let p = path("talk");
        let l = UnixListener::bind(&p).unwrap();
        let (ended, mut end) = mpsc::unbounded_channel();
        tokio::spawn(serve_talk(l, move |_, q: u32, early: Early<u32>, mut more: mpsc::Receiver<u32>| {
            let e = Ends(ended.clone(), q);
            async move {
                let _e = e;
                if q == 2 {
                    early.send(0).await;
                    std::future::pending::<()>().await; // Never takes anything in.
                }
                let mut sum = 0;
                while let Some(i) = more.recv().await {
                    if i == 0 {
                        return Ok(sum);
                    }
                    sum += i;
                    early.send(i).await;
                }
                Ok(99)
            }
        }));
        let (mut say, mut hear) = talk::<_, u32, u32>(&p, &1u32).await.unwrap();
        say.send(&5).await.unwrap();
        assert_eq!(hear.next().await.unwrap(), Some(5));
        say.send(&6).await.unwrap();
        say.send(&0).await.unwrap();
        assert_eq!((hear.next().await.unwrap(), hear.next().await.unwrap()), (Some(6), Some(11)));
        assert_eq!(end.recv().await, Some(1));
        // Somebody who leaves ends the work, also with messages that nobody has read.
        let (mut say, mut hear) = talk::<_, u32, u32>(&p, &2u32).await.unwrap();
        assert_eq!(hear.next().await.unwrap(), Some(0));
        for i in 1..50 {
            say.send(&i).await.unwrap();
        }
        drop((say, hear));
        let limit = std::time::Duration::from_secs(5);
        assert_eq!(tokio::time::timeout(limit, end.recv()).await.unwrap(), Some(2));
    }
    #[tokio::test]
    async fn link_both_ways() {
        let (a, b) = tokio::io::duplex(64);
        let mut a: Link<FromNode, ToNode> = Link::new(a);
        let mut b: Link<ToNode, FromNode> = Link::new(b);
        a.out.send(FromNode::Pulse(Pulse::default())).await.unwrap();
        assert_eq!(b.inn.recv().await, Some(FromNode::Pulse(Pulse::default())));
        b.out.send(ToNode::AllSent { revision: 9 }).await.unwrap();
        assert_eq!(a.inn.recv().await, Some(ToNode::AllSent { revision: 9 }));
        drop(a);
        assert_eq!(b.inn.recv().await, None);
    }
}
