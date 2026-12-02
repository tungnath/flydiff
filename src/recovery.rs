//! Rope snapshots are cheap on the UI thread. Encoding and atomic journal writes run here.
use crate::document::Encoding;
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
};
#[derive(Clone)]
pub struct Snapshot {
    pub path: Option<PathBuf>,
    pub encoding: Encoding,
    pub text: ropey::Rope,
    pub fingerprint: Option<[u8; 32]>,
}
#[derive(Serialize, Deserialize)]
pub struct Record {
    pub path: Option<PathBuf>,
    pub encoding: Encoding,
    pub text: String,
    pub fingerprint: Option<[u8; 32]>,
}
#[derive(Serialize, Deserialize)]
pub struct Journal {
    pub schema: u32,
    pub documents: Vec<(usize, Record)>,
}
struct Queue {
    pending: Option<Vec<(usize, Snapshot)>>,
    stop: bool,
}
pub struct Recovery {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    handle: Option<thread::JoinHandle<()>>,
    pub errors: Receiver<String>,
}
impl Recovery {
    pub fn new(path: PathBuf) -> Self {
        Self::with_wake(path, Arc::new(|| {}))
    }
    pub fn with_wake(path: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (error_sender, errors) = mpsc::sync_channel(1);
        let queue = Arc::new((
            Mutex::new(Queue {
                pending: None,
                stop: false,
            }),
            Condvar::new(),
        ));
        let shared = queue.clone();
        let handle = thread::Builder::new()
            .name("flydiff-recovery".into())
            .spawn(move || {
                loop {
                    let next = {
                        let mut queue = shared.0.lock().unwrap();
                        while queue.pending.is_none() && !queue.stop {
                            queue = shared.1.wait(queue).unwrap();
                        }
                        if queue.pending.is_none() && queue.stop {
                            return;
                        }
                        queue.pending.take().unwrap()
                    };
                    if next.is_empty() {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    let journal = Journal {
                        schema: 1,
                        documents: next
                            .into_iter()
                            .map(|(side, s)| {
                                (
                                    side,
                                    Record {
                                        path: s.path,
                                        encoding: s.encoding,
                                        text: s.text.to_string(),
                                        fingerprint: s.fingerprint,
                                    },
                                )
                            })
                            .collect(),
                    };
                    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
                        let parent = path.parent().ok_or("No recovery directory")?;
                        std::fs::create_dir_all(parent)?;
                        let mut file = tempfile::NamedTempFile::new_in(parent)?;
                        serde_json::to_writer(file.as_file_mut(), &journal)?;
                        file.flush()?;
                        file.as_file().sync_all()?;
                        file.persist(&path)?;
                        Ok(())
                    })();
                    if let Err(error) = result {
                        let _ = error_sender.try_send(error.to_string());
                        wake();
                    }
                }
            })
            .expect("create recovery worker");
        Self {
            queue,
            handle: Some(handle),
            errors,
        }
    }
    pub fn update(&self, snapshots: Vec<(usize, Snapshot)>) {
        self.queue.0.lock().unwrap().pending = Some(snapshots);
        self.queue.1.notify_one();
    }
}
impl Drop for Recovery {
    fn drop(&mut self) {
        self.queue.0.lock().unwrap().stop = true;
        self.queue.1.notify_one();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
pub fn discover(directory: &std::path::Path) -> Vec<PathBuf> {
    let mut paths = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("recovery-") && n.ends_with(".json"))
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths
}
pub fn read(path: &std::path::Path) -> Result<Journal, String> {
    let reader = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
    let journal: Journal = serde_json::from_reader(reader).map_err(|e| e.to_string())?;
    if journal.schema != 1 || journal.documents.iter().any(|(side, _)| *side > 2) {
        return Err("Unsupported recovery journal".into());
    }
    Ok(journal)
}
