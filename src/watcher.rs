//! Metadata monitoring stays on a sleeping background thread, including network paths.
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, SystemTime},
};
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
    exists: bool,
}
fn stamp(path: &PathBuf) -> Stamp {
    match fs::metadata(path) {
        Ok(m) => Stamp {
            size: m.len(),
            modified: m.modified().ok(),
            exists: true,
        },
        Err(_) => Stamp {
            size: 0,
            modified: None,
            exists: false,
        },
    }
}
pub struct Watcher {
    sender: Sender<Vec<PathBuf>>,
    pub events: Receiver<PathBuf>,
}
impl Watcher {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (sender, commands) = mpsc::channel::<Vec<PathBuf>>();
        let (changes, events) = mpsc::sync_channel(4);
        thread::Builder::new()
            .name("flydiff-watch".into())
            .spawn(move || {
                let mut paths = Vec::new();
                let mut stamps = Vec::new();
                loop {
                    match commands.recv_timeout(Duration::from_secs(1)) {
                        Ok(new) => {
                            paths = new;
                            stamps = paths.iter().map(stamp).collect();
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            for (path, previous) in paths.iter().zip(&mut stamps) {
                                let current = stamp(path);
                                if &current != previous {
                                    *previous = current;
                                    if changes.try_send(path.clone()).is_ok() {
                                        wake();
                                    }
                                }
                            }
                        }
                    }
                }
            })
            .expect("create file watcher");
        Self { sender, events }
    }
    pub fn watch(&self, paths: Vec<PathBuf>) {
        let _ = self.sender.send(paths);
    }
}
