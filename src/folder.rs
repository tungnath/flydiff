use std::{
    collections::BTreeMap,
    fs::{self, Metadata},
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Quick,
    Verified,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Equal,
    Unverified,
    Modified,
    LeftOnly,
    RightOnly,
    Error,
    Symlink,
}
impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Equal => "Identical",
            Self::Unverified => "Metadata matches (unverified)",
            Self::Modified => "Different",
            Self::LeftOnly => "Left only",
            Self::RightOnly => "Right only",
            Self::Error => "Error",
            Self::Symlink => "Matching symlink",
        }
    }
}
#[derive(Debug)]
pub struct Entry {
    pub relative: PathBuf,
    pub status: Status,
    pub detail: String,
}
struct Item {
    metadata: Option<Metadata>,
    symlink: bool,
    error: Option<String>,
}

fn walk(
    root: &Path,
    cancelled: &AtomicBool,
    progress: &mut impl FnMut(usize),
    visited: &mut usize,
) -> Result<BTreeMap<PathBuf, Item>, String> {
    if !root.is_dir() {
        return Err(format!("Not a folder: {}", root.display()));
    }
    let mut result = BTreeMap::new();
    let mut builder = ignore::WalkBuilder::new(root);
    builder
        .hidden(false)
        .follow_links(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git");
    for item in builder.build() {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        *visited += 1;
        if (*visited).is_multiple_of(256) {
            progress(*visited);
        }
        match item {
            Ok(item) => {
                let relative = item
                    .path()
                    .strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_path_buf();
                if relative.as_os_str().is_empty() || item.file_type().is_some_and(|t| t.is_dir()) {
                    continue;
                }
                let metadata = fs::symlink_metadata(item.path());
                result.insert(
                    relative,
                    Item {
                        symlink: item.file_type().is_some_and(|t| t.is_symlink()),
                        error: metadata.as_ref().err().map(ToString::to_string),
                        metadata: metadata.ok(),
                    },
                );
            }
            Err(error) => {
                result.insert(
                    PathBuf::from(format!("[walk error {}]", result.len())),
                    Item {
                        metadata: None,
                        symlink: false,
                        error: Some(error.to_string()),
                    },
                );
            }
        }
    }
    Ok(result)
}

fn files_equal(a: &Path, b: &Path, cancelled: &AtomicBool) -> Result<bool, String> {
    let mut a = fs::File::open(a).map_err(|e| e.to_string())?;
    let mut b = fs::File::open(b).map_err(|e| e.to_string())?;
    let before_a = a.metadata().map_err(|e| e.to_string())?;
    let before_b = b.metadata().map_err(|e| e.to_string())?;
    let mut equal = true;
    let (mut ab, mut bb) = ([0_u8; 65536], [0_u8; 65536]);
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        // read_exact per chunk avoids treating short reads as content differences.
        let an = fill(&mut a, &mut ab)?;
        let bn = fill(&mut b, &mut bb)?;
        if an != bn || ab[..an] != bb[..bn] {
            equal = false;
            break;
        }
        if an == 0 {
            break;
        }
    }
    let after_a = a.metadata().map_err(|e| e.to_string())?;
    let after_b = b.metadata().map_err(|e| e.to_string())?;
    if before_a.len() != after_a.len()
        || before_b.len() != after_b.len()
        || before_a.modified().ok() != after_a.modified().ok()
        || before_b.modified().ok() != after_b.modified().ok()
    {
        return Err("File changed during comparison; scan again".into());
    }
    Ok(equal)
}
fn fill(file: &mut fs::File, buf: &mut [u8]) -> Result<usize, String> {
    let mut used = 0;
    while used < buf.len() {
        match file.read(&mut buf[used..]) {
            Ok(0) => break,
            Ok(n) => used += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(used)
}

pub fn scan(
    left: &Path,
    right: &Path,
    mode: Mode,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(usize),
) -> Result<Vec<Entry>, String> {
    let mut visited = 0;
    let mut a = walk(left, cancelled, &mut progress, &mut visited)?;
    let mut b = walk(right, cancelled, &mut progress, &mut visited)?;
    let mut keys: Vec<_> = a.keys().chain(b.keys()).cloned().collect();
    keys.sort();
    keys.dedup();
    let mut result = Vec::with_capacity(keys.len());
    let mut last_progress = Instant::now();
    for (index, relative) in keys.into_iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if last_progress.elapsed().as_millis() > 100 {
            progress(visited + index);
            last_progress = Instant::now();
        }
        let (ai, bi) = (a.remove(&relative), b.remove(&relative));
        let status = match (&ai, &bi) {
            (Some(item), _) if item.error.is_some() => Err(item.error.clone().unwrap()),
            (_, Some(item)) if item.error.is_some() => Err(item.error.clone().unwrap()),
            (Some(_), None) => Ok(Status::LeftOnly),
            (None, Some(_)) => Ok(Status::RightOnly),
            (Some(ai), Some(bi)) => {
                if ai.symlink || bi.symlink {
                    if ai.symlink && bi.symlink {
                        fs::read_link(left.join(&relative))
                            .and_then(|at| {
                                fs::read_link(right.join(&relative)).map(|bt| {
                                    if at == bt {
                                        Status::Symlink
                                    } else {
                                        Status::Modified
                                    }
                                })
                            })
                            .map_err(|e| e.to_string())
                    } else {
                        Ok(Status::Modified)
                    }
                } else if let (Some(am), Some(bm)) = (&ai.metadata, &bi.metadata) {
                    if !am.is_file() || !bm.is_file() {
                        Err("Unsupported filesystem entry".into())
                    } else if am.len() != bm.len() {
                        Ok(Status::Modified)
                    } else if mode == Mode::Quick {
                        Ok(
                            if am
                                .modified()
                                .ok()
                                .zip(bm.modified().ok())
                                .is_some_and(|(a, b)| a == b)
                            {
                                Status::Unverified
                            } else {
                                Status::Modified
                            },
                        )
                    } else {
                        files_equal(&left.join(&relative), &right.join(&relative), cancelled).map(
                            |equal| {
                                if equal {
                                    Status::Equal
                                } else {
                                    Status::Modified
                                }
                            },
                        )
                    }
                } else {
                    Err("Metadata unavailable".into())
                }
            }
            _ => unreachable!(),
        };
        let (status, detail) = match status {
            Ok(status) => (status, String::new()),
            Err(error) => (Status::Error, error),
        };
        result.push(Entry {
            relative,
            status,
            detail,
        });
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    progress(visited + result.len());
    Ok(result)
}
