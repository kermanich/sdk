use kermanich_model::{Object, PlanLine};
use kermanich_proto::{BoxFuture, Fault, engine::*, wire};
use std::path::PathBuf;

/// An engine behind a socket.
pub struct Remote(pub PathBuf);

impl Remote {
    async fn ask(&self, r: Request) -> Result<Reply, Fault> {
        wire::call(&self.0, &r).await
    }
    /// For the methods that do not wait. They need no network behind the engine, so this is short.
    fn now(&self, r: Request) -> Reply {
        let work = || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
            rt.map_err(|e| Fault::new("NoRuntime", e.to_string()))?.block_on(self.ask(r))
        };
        let got = std::thread::scope(|s| s.spawn(work).join());
        match got {
            Ok(Ok(r)) => r,
            Ok(Err(f)) => panic!("the engine did not answer: {f}"),
            Err(p) => std::panic::resume_unwind(p),
        }
    }
}
fn odd() -> Fault {
    Fault::new("BadReply", "the engine answered another question")
}
fn unclear(f: Fault) -> Outcome {
    Outcome::Unclear { why: f.text }
}

impl Engine for Remote {
    fn describe(&self) -> Manifest {
        let Reply::Manifest(m) = self.now(Request::Describe) else { panic!("{}", odd()) };
        m
    }
    fn check(&self, o: &Object) -> Vec<Fault> {
        let Reply::Faults(f) = self.now(Request::Check(Box::new(o.clone()))) else { panic!("{}", odd()) };
        f
    }
    fn next(&self, s: &Subject) -> Next {
        let Reply::Next(n) = self.now(Request::Next(Box::new(s.clone()))) else { panic!("{}", odd()) };
        *n
    }
    fn read<'a>(&'a self, s: &'a Subject) -> BoxFuture<'a, Reading> {
        Box::pin(async {
            match self.ask(Request::Read(Box::new(s.clone()))).await {
                Ok(Reply::Reading(r)) => r,
                Ok(_) => Reading::CannotTell { why: odd().text },
                Err(f) => Reading::CannotTell { why: f.text },
            }
        })
    }
    fn plan<'a>(&'a self, i: &'a PlanInput) -> BoxFuture<'a, Result<Vec<PlanLine>, Fault>> {
        Box::pin(async {
            match self.ask(Request::Plan(Box::new(i.clone()))).await? {
                Reply::Plan(l) => Ok(l),
                _ => Err(odd()),
            }
        })
    }
    fn perform<'a>(&'a self, p: &'a Perform) -> BoxFuture<'a, Outcome> {
        Box::pin(async {
            match self.ask(Request::Perform(Box::new(p.clone()))).await {
                Ok(Reply::Outcome(o)) => o,
                Ok(_) => unclear(odd()),
                Err(f) => unclear(f),
            }
        })
    }
    fn find<'a>(&'a self, p: &'a Perform) -> BoxFuture<'a, Result<Vec<Found>, Fault>> {
        Box::pin(async {
            match self.ask(Request::Find(Box::new(p.clone()))).await? {
                Reply::Found(f) => Ok(f),
                _ => Err(odd()),
            }
        })
    }
    fn list<'a>(&'a self, installation: &'a str) -> BoxFuture<'a, Result<Vec<Found>, Fault>> {
        Box::pin(async {
            match self.ask(Request::List(installation.into())).await? {
                Reply::Found(f) => Ok(f),
                _ => Err(odd()),
            }
        })
    }
}
