//! One active job and one replaceable pending job: edits cannot grow a work queue.
use crate::{
    diff::{self, Comparison, Lines, Options},
    document::Document,
    folder, merge,
};
use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

pub enum Job {
    Load(PathBuf, PathBuf, Options),
    Compare(ropey::Rope, ropey::Rope, Options),
    Folder(PathBuf, PathBuf, folder::Mode),
    Merge(PathBuf, PathBuf, PathBuf),
    Search(Arc<str>, String, usize),
    Save(Box<Document>, Option<PathBuf>),
    Restore(PathBuf),
}
pub enum Data {
    Loaded(Box<Document>, Box<Document>, Box<Comparison>),
    Compared(Box<Comparison>),
    Folder(Vec<folder::Entry>),
    Merged(merge::Merge, crate::document::Encoding),
    Search(Option<usize>),
    Saved(Box<Document>),
    Restored(Vec<(usize, Box<Document>)>),
}
pub enum Event {
    Progress(u64, usize),
    Done(u64, Duration, Result<Data, String>),
}
struct Request {
    id: u64,
    job: Job,
    cancelled: Arc<AtomicBool>,
}
struct Queue {
    pending: Option<Request>,
    stopped: bool,
}
pub struct Worker {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    cancelled: Arc<AtomicBool>,
    pub events: Receiver<Event>,
    serial: u64,
}
impl Default for Worker {
    fn default() -> Self {
        Self::new(Arc::new(|| {}))
    }
}
impl Worker {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let queue = Arc::new((
            Mutex::new(Queue {
                pending: None,
                stopped: false,
            }),
            Condvar::new(),
        ));
        let (sender, events) = mpsc::sync_channel(4);
        let shared = queue.clone();
        thread::Builder::new()
            .name("flydiff-worker".into())
            .spawn(move || run(shared, sender, wake))
            .expect("create comparison worker");
        Self {
            queue,
            cancelled: Arc::new(AtomicBool::new(false)),
            events,
            serial: 0,
        }
    }
    pub fn submit(&mut self, job: Job) -> u64 {
        self.cancel();
        self.serial += 1;
        self.cancelled = Arc::new(AtomicBool::new(false));
        let mut queue = self.queue.0.lock().unwrap();
        queue.pending = Some(Request {
            id: self.serial,
            job,
            cancelled: self.cancelled.clone(),
        });
        self.queue.1.notify_one();
        self.serial
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub fn invalidate(&mut self) -> u64 {
        self.cancel();
        self.serial += 1;
        self.queue.0.lock().unwrap().pending = None;
        self.serial
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
        let mut q = self.queue.0.lock().unwrap();
        q.stopped = true;
        q.pending = None;
        self.queue.1.notify_one();
    }
}
fn run(
    queue: Arc<(Mutex<Queue>, Condvar)>,
    sender: SyncSender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    loop {
        let request = {
            let mut q = queue.0.lock().unwrap();
            while q.pending.is_none() && !q.stopped {
                q = queue.1.wait(q).unwrap();
            }
            if q.stopped {
                return;
            }
            q.pending.take().unwrap()
        };
        let start = Instant::now();
        let cancelled = &request.cancelled;
        let result = (|| {
            Ok(match request.job {
                Job::Load(a, b, options) => {
                    let a = Document::load(&a)?;
                    if cancelled.load(Ordering::Relaxed) {
                        return Err("Cancelled".into());
                    }
                    let b = Document::load(&b)?;
                    let diff =
                        diff::compare(Lines::new(a.content()), Lines::new(b.content()), options);
                    Data::Loaded(Box::new(a), Box::new(b), Box::new(diff))
                }
                Job::Compare(a, b, options) => Data::Compared(Box::new(diff::compare(
                    Lines::new(a.to_string()),
                    Lines::new(b.to_string()),
                    options,
                ))),
                Job::Folder(a, b, mode) => {
                    Data::Folder(folder::scan(&a, &b, mode, cancelled, |n| {
                        if sender.try_send(Event::Progress(request.id, n)).is_ok() {
                            wake();
                        }
                    })?)
                }
                Job::Merge(base, local, remote) => {
                    let base = Document::load(&base)?;
                    let local = Document::load(&local)?;
                    let remote = Document::load(&remote)?;
                    let encoding = local.encoding;
                    Data::Merged(
                        merge::merge(
                            base.content().into(),
                            local.content().into(),
                            remote.content().into(),
                        ),
                        encoding,
                    )
                }
                Job::Search(text, query, start) => {
                    let start = start.min(text.len());
                    let found = text[start..]
                        .find(&query)
                        .map(|n| start + n)
                        .or_else(|| text[..start].find(&query));
                    Data::Search(found)
                }
                Job::Save(mut document, path) => {
                    if let Some(path) = path {
                        document.save_as(&path)?;
                    } else {
                        document.save()?;
                    }
                    Data::Saved(document)
                }
                Job::Restore(path) => Data::Restored(
                    crate::recovery::read(&path)?
                        .documents
                        .into_iter()
                        .map(|(side, record)| (side, Box::new(Document::restore(record))))
                        .collect(),
                ),
            })
        })();
        if !cancelled.load(Ordering::Relaxed) {
            wake();
            if sender
                .send(Event::Done(request.id, start.elapsed(), result))
                .is_err()
            {
                return;
            }
            wake();
        }
    }
}
