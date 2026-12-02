//! Three-way merge. Overlapping base ranges are clustered before rendering either side.
use crate::diff::{Hunk, Lines, Options, compare};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Unresolved,
    Local,
    Remote,
    Both,
    Base,
}
#[derive(Clone, Debug)]
pub enum Part {
    Text(String),
    Conflict {
        base: String,
        local: String,
        remote: String,
        choice: Choice,
    },
}
#[derive(Clone, Debug)]
pub struct Merge {
    pub parts: Vec<Part>,
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    if a.is_empty() {
        b.start <= a.start && a.start <= b.end
    } else if b.is_empty() {
        a.start <= b.start && b.start <= a.end
    } else {
        a.start < b.end && b.start < a.end
    }
}
fn render_side(base: &Lines, side: &Lines, range: Range<usize>, changes: &[&Hunk]) -> String {
    let mut result = String::new();
    let mut cursor = range.start;
    for change in changes {
        result.push_str(base.slice(cursor..change.left.start));
        result.push_str(side.slice(change.right.clone()));
        cursor = change.left.end;
    }
    result.push_str(base.slice(cursor..range.end));
    result
}

pub fn merge(base: Arc<str>, local: Arc<str>, remote: Arc<str>) -> Merge {
    if local == remote {
        return Merge {
            parts: vec![Part::Text(local.to_string())],
        };
    }
    if base == local {
        return Merge {
            parts: vec![Part::Text(remote.to_string())],
        };
    }
    if base == remote {
        return Merge {
            parts: vec![Part::Text(local.to_string())],
        };
    }
    let base = Lines::new(base);
    let local = Lines::new(local);
    let remote = Lines::new(remote);
    let left = compare(base.clone(), local.clone(), Options::default());
    let right = compare(base.clone(), remote.clone(), Options::default());
    let mut changes: Vec<(bool, &Hunk)> = left
        .hunks
        .iter()
        .map(|h| (true, h))
        .chain(right.hunks.iter().map(|h| (false, h)))
        .collect();
    changes.sort_by_key(|(_, h)| (h.left.start, h.left.end));
    let mut parts = Vec::new();
    let mut cursor = 0;
    let mut index = 0;
    while index < changes.len() {
        let start = index;
        let mut range = changes[index].1.left.clone();
        index += 1;
        while index < changes.len() && overlaps(&range, &changes[index].1.left) {
            range.end = range.end.max(changes[index].1.left.end);
            index += 1;
        }
        parts.push(Part::Text(base.slice(cursor..range.start).to_owned()));
        let lc: Vec<_> = changes[start..index]
            .iter()
            .filter(|(local, _)| *local)
            .map(|(_, h)| *h)
            .collect();
        let rc: Vec<_> = changes[start..index]
            .iter()
            .filter(|(local, _)| !*local)
            .map(|(_, h)| *h)
            .collect();
        let a = render_side(&base, &local, range.clone(), &lc);
        let b = render_side(&base, &remote, range.clone(), &rc);
        if a == b || rc.is_empty() {
            parts.push(Part::Text(a));
        } else if lc.is_empty() {
            parts.push(Part::Text(b));
        } else {
            parts.push(Part::Conflict {
                base: base.slice(range.clone()).into(),
                local: a,
                remote: b,
                choice: Choice::Unresolved,
            });
        }
        cursor = range.end;
    }
    parts.push(Part::Text(base.slice(cursor..base.len()).into()));
    Merge { parts }
}
impl Merge {
    pub fn unresolved(&self) -> usize {
        self.parts
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    Part::Conflict {
                        choice: Choice::Unresolved,
                        ..
                    }
                )
            })
            .count()
    }
    pub fn output(&self) -> String {
        let mut result = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => result.push_str(text),
                Part::Conflict {
                    base,
                    local,
                    remote,
                    choice,
                } => match choice {
                    Choice::Base => result.push_str(base),
                    Choice::Local => result.push_str(local),
                    Choice::Remote => result.push_str(remote),
                    Choice::Both => {
                        result.push_str(local);
                        if !local.is_empty() && !local.ends_with('\n') && !remote.is_empty() {
                            result.push('\n');
                        }
                        result.push_str(remote);
                    }
                    Choice::Unresolved => {
                        if !result.is_empty() && !result.ends_with('\n') {
                            result.push('\n');
                        }
                        result.push_str("<<<<<<< LOCAL\n");
                        result.push_str(local);
                        if !local.ends_with('\n') {
                            result.push('\n');
                        }
                        result.push_str("||||||| BASE\n");
                        result.push_str(base);
                        if !base.ends_with('\n') {
                            result.push('\n');
                        }
                        result.push_str("=======\n");
                        result.push_str(remote);
                        if !remote.ends_with('\n') {
                            result.push('\n');
                        }
                        result.push_str(">>>>>>> REMOTE\n");
                    }
                },
            }
        }
        result
    }
}
