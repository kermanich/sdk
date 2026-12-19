//! Framing over a byte stream: 4 bytes length, then one CBOR message.
//!
//! Two shapes are enough: `Link`, a two-way stream of typed messages, and `call`/`serve`,
//! questions with one or more answers.
use crate::Fault;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{io, marker::PhantomData, path::Path, sync::Arc};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{UnixListener, UnixStream, unix::UCred},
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
    s: UnixStream,
    over: bool,
    t: PhantomData<T>,
}
pub async fn ask<Q: Serialize, A: DeserializeOwned>(path: &Path, q: &Q) -> Result<Answers<A>, Fault> {
    let no = |e: io::Error| Fault::new("Unreachable", format!("cannot reach {}: {e}", path.display()));
    let mut s = UnixStream::connect(path).await.map_err(no)?;
    send(&mut s, q).await.map_err(no)?;
    Ok(Answers { s, over: false, t: PhantomData })
}
impl<T: DeserializeOwned> Answers<T> {
    pub async fn next(&mut self) -> Result<Option<T>, Fault> {
        if self.over {
            return Ok(None);
        }
        match receive::<Answer<T>>(&mut self.s).await {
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

/// Sends answers before the last one.
pub struct Early<T>(mpsc::Sender<T>);
impl<T> Early<T> {
    /// False when the caller has gone.
    pub async fn send(&self, t: T) -> bool {
        self.0.send(t).await.is_ok()
    }
}

/// Answers questions until the listener fails. `f` gets the caller's user ID from the kernel.
/// When a caller hangs up, the future that works for it is dropped.
pub async fn serve<Q, A, F, Fut>(l: UnixListener, f: F) -> io::Result<()>
where
    Q: DeserializeOwned + Send + 'static,
    A: Serialize + Send + Sync + 'static,
    F: Fn(UCred, Q, Early<A>) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<A, Fault>> + Send,
{
    let f = Arc::new(f);
    loop {
        let (s, _) = l.accept().await?;
        let f = f.clone();
        tokio::spawn(async move {
            let Ok(who) = s.peer_cred() else { return };
            let (mut r, mut w) = s.into_split();
            let q = match receive::<Q>(&mut r).await {
                Ok(Some(q)) => q,
                Ok(None) => return,
                Err(e) => {
                    let bad = Fault::new("BadRequest", format!("cannot read the request: {e}"));
                    let _ = send(&mut w, &Answer::<A>::Fault(bad)).await;
                    return;
                }
            };
            let (tx, mut rx) = mpsc::channel(64);
            let work = f(who, q, Early(tx));
            tokio::pin!(work);
            let mut probe = [0u8; 1];
            let last = loop {
                tokio::select! {
                    biased;
                    Some(a) = rx.recv() => if send(&mut w, &Answer::Item(a)).await.is_err() { return },
                    x = &mut work => break x,
                    // The caller sends nothing more, so anything here means it hung up.
                    _ = r.read(&mut probe) => return,
                }
            };
            while let Ok(a) = rx.try_recv() {
                if send(&mut w, &Answer::Item(a)).await.is_err() {
                    return;
                }
            }
            let _ = send(&mut w, &last.map_or_else(Answer::Fault, Answer::Last)).await;
        });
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
