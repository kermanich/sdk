//! A place in memory, that can hang or be away.
use kermanich_gate::{Bytes, Place, Said, Trouble};
use kermanich_proto::backup::{File, Kind};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, atomic::*},
};

#[derive(Clone, Default)]
pub struct Memory {
    pub files: Arc<Mutex<BTreeMap<File, Bytes>>>,
    /// It does not answer any more.
    pub hangs: Arc<AtomicBool>,
    pub away: Arc<AtomicBool>,
}
impl Memory {
    fn does<T: Send + 'static>(&self, f: impl FnOnce(&mut BTreeMap<File, Bytes>) -> T) -> Said<'_, T> {
        let r = f(&mut self.files.lock().unwrap());
        let (hangs, away) = (self.hangs.load(Ordering::Relaxed), self.away.load(Ordering::Relaxed));
        Box::pin(async move {
            if hangs {
                std::future::pending::<()>().await;
            }
            if away { Err(Trouble::Away("the line is cut".into())) } else { Ok(r) }
        })
    }
}
impl Place for Memory {
    fn list(&self, kind: Kind) -> Said<'_, Vec<(String, u64)>> {
        self.does(|m| {
            m.iter().filter(|f| f.0.kind == kind).map(|(f, b)| (f.name.clone(), b.len() as u64)).collect()
        })
    }
    fn size(&self, file: File) -> Said<'_, Option<u64>> {
        self.does(|m| m.get(&file).map(|b| b.len() as u64))
    }
    fn read(&self, file: File, from: u64, to: Option<u64>) -> Said<'_, Option<Bytes>> {
        self.does(|m| m.get(&file).map(|b| b.slice(from as usize..to.map_or(b.len(), |t| t as usize))))
    }
    fn write(&self, file: File, _: String, content: Bytes) -> Said<'_, ()> {
        self.does(|m| _ = m.insert(file, content))
    }
    fn remove(&self, file: File) -> Said<'_, ()> {
        self.does(|m| _ = m.remove(&file))
    }
}
