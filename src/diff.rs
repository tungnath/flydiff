//! Byte-preserving line diffs and a compact, virtualized alignment index.
use imara_diff::{Algorithm, InternedInput};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub ignore_whitespace: bool,
    pub ignore_case: bool,
    pub ignore_line_endings: bool,
}

#[derive(Clone, Debug)]
pub struct Lines {
    pub text: Arc<str>,
    starts: Vec<usize>,
    pub max_line_bytes: usize,
}

impl Lines {
    pub fn new(text: impl Into<Arc<str>>) -> Self {
        let text = text.into();
        let mut starts = vec![0];
        let mut last = 0;
        let mut max_line_bytes = 0;
        for index in memchr::memchr_iter(b'\n', text.as_bytes()) {
            max_line_bytes = max_line_bytes.max(index + 1 - last);
            last = index + 1;
            starts.push(index + 1);
        }
        max_line_bytes = max_line_bytes.max(text.len() - last);
        Self {
            text,
            starts,
            max_line_bytes,
        }
    }
    pub fn len(&self) -> usize {
        self.starts.len() - usize::from(self.text.is_empty() || self.text.ends_with('\n'))
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn offset(&self, line: usize) -> usize {
        self.starts.get(line).copied().unwrap_or(self.text.len())
    }
    pub fn raw(&self, line: usize) -> &str {
        &self.text[self.offset(line)..self.offset(line + 1)]
    }
    pub fn display(&self, line: usize) -> &str {
        self.raw(line).trim_end_matches('\n').trim_end_matches('\r')
    }
    pub fn slice(&self, range: Range<usize>) -> &str {
        &self.text[self.offset(range.start)..self.offset(range.end)]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub left: Range<usize>,
    pub right: Range<usize>,
}

#[derive(Clone, Debug)]
struct Segment {
    row: usize,
    count: usize,
    left: Range<usize>,
    right: Range<usize>,
    hunk: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Comparison {
    pub left: Lines,
    pub right: Lines,
    pub hunks: Vec<Hunk>,
    segments: Vec<Segment>,
    hunk_rows: Vec<usize>,
    pub overview: [bool; 256],
    pub rows: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub hunk: Option<usize>,
}

fn tokens(lines: &Lines, options: Options) -> Vec<std::borrow::Cow<'_, str>> {
    (0..lines.len())
        .map(|line| {
            let raw = lines.raw(line);
            let value = if options.ignore_line_endings {
                raw.trim_end_matches('\n').trim_end_matches('\r')
            } else {
                raw
            };
            if !options.ignore_whitespace && !options.ignore_case {
                return std::borrow::Cow::Borrowed(value);
            }
            let mut value = value.to_owned();
            if options.ignore_whitespace {
                value.retain(|c| !c.is_whitespace());
            }
            if options.ignore_case {
                value = value.to_lowercase();
            }
            std::borrow::Cow::Owned(value)
        })
        .collect()
}

pub fn compare(left: Lines, right: Lines, options: Options) -> Comparison {
    let mut hunks = Vec::new();
    if left.text != right.text {
        if options == Options::default() {
            hunks = compute_hunks(
                (0..left.len()).map(|n| left.raw(n)),
                (0..right.len()).map(|n| right.raw(n)),
                left.len(),
                right.len(),
            );
        } else {
            let a = tokens(&left, options);
            let b = tokens(&right, options);
            hunks = compute_hunks(
                a.iter().map(|s| s.as_ref()),
                b.iter().map(|s| s.as_ref()),
                a.len(),
                b.len(),
            );
        }
    }
    let mut result = Comparison {
        left,
        right,
        hunks,
        segments: Vec::new(),
        hunk_rows: Vec::new(),
        overview: [false; 256],
        rows: 0,
    };
    let (mut a, mut b) = (0, 0);
    for index in 0..result.hunks.len() {
        let hunk = result.hunks[index].clone();
        result.push_segment(a..hunk.left.start, b..hunk.right.start, None);
        result.push_segment(hunk.left.clone(), hunk.right.clone(), Some(index));
        a = hunk.left.end;
        b = hunk.right.end;
    }
    result.push_segment(a..result.left.len(), b..result.right.len(), None);
    for segment in &result.segments {
        if segment.hunk.is_some() {
            let start = segment.row * 256 / result.rows.max(1);
            let end = (segment.row + segment.count - 1) * 256 / result.rows.max(1);
            result.overview[start..=end.min(255)].fill(true);
        }
    }
    result
}

fn compute_hunks<'a>(
    left: impl Iterator<Item = &'a str> + Clone,
    right: impl Iterator<Item = &'a str> + Clone,
    left_len: usize,
    right_len: usize,
) -> Vec<Hunk> {
    let step = (left_len.min(right_len) / 128).max(1);
    let mut sampled = 0;
    let mut matching = 0;
    for (a, b) in left
        .clone()
        .step_by(step)
        .zip(right.clone().step_by(step))
        .take(128)
    {
        sampled += 1;
        matching += usize::from(a == b);
    }
    let capacity = if sampled > 0 && matching * 4 >= sampled * 3 {
        left_len.max(right_len)
    } else {
        left_len + right_len
    };
    let mut input = InternedInput {
        before: Vec::with_capacity(left_len),
        after: Vec::with_capacity(right_len),
        interner: imara_diff::Interner::new(capacity),
    };
    input.update_before(left);
    input.update_after(right);
    // Sampling selects an algorithm, never skips token comparison. The interner
    // grows automatically for unrelated files instead of overallocating every diff.
    let samples = input.before.len().min(input.after.len()).min(256);
    let matches = (0..samples)
        .filter(|&n| {
            let index = n * input.before.len().min(input.after.len()) / samples;
            input.before[index] == input.after[index]
        })
        .count();
    let algorithm = if samples > 0 && matches * 4 >= samples * 3 {
        Algorithm::Myers
    } else {
        Algorithm::Histogram
    };
    let result = imara_diff::Diff::compute(algorithm, &input);
    result
        .hunks()
        .map(|hunk| Hunk {
            left: hunk.before.start as usize..hunk.before.end as usize,
            right: hunk.after.start as usize..hunk.after.end as usize,
        })
        .collect()
}

impl Comparison {
    fn push_segment(&mut self, left: Range<usize>, right: Range<usize>, hunk: Option<usize>) {
        let count = left.len().max(right.len());
        if count == 0 {
            return;
        }
        if hunk.is_some() {
            self.hunk_rows.push(self.rows);
        }
        self.segments.push(Segment {
            row: self.rows,
            count,
            left,
            right,
            hunk,
        });
        self.rows += count;
    }
    /// O(log(changes)), without allocating one entry per line.
    pub fn row(&self, row: usize) -> Option<Row> {
        if row >= self.rows {
            return None;
        }
        let segment = &self.segments[self.segments.partition_point(|s| s.row <= row) - 1];
        let offset = row - segment.row;
        debug_assert!(offset < segment.count);
        Some(Row {
            left: (offset < segment.left.len()).then_some(segment.left.start + offset),
            right: (offset < segment.right.len()).then_some(segment.right.start + offset),
            hunk: segment.hunk,
        })
    }
    pub fn hunk_row(&self, hunk: usize) -> Option<usize> {
        self.hunk_rows.get(hunk).copied()
    }
    pub fn line_row(&self, side: usize, line: usize) -> Option<usize> {
        let index = self.segments.partition_point(|segment| {
            (if side == 0 {
                segment.left.end
            } else {
                segment.right.end
            }) <= line
        });
        let segment = self.segments.get(index)?;
        let range = if side == 0 {
            &segment.left
        } else {
            &segment.right
        };
        range
            .contains(&line)
            .then_some(segment.row + line - range.start)
    }
}

/// Single changed span, computed only for visible lines. All boundaries are UTF-8 safe.
pub fn changed_spans(a: &str, b: &str) -> (Range<usize>, Range<usize>) {
    let prefix = a
        .chars()
        .zip(b.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = a[prefix..]
        .chars()
        .rev()
        .zip(b[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    (prefix..a.len() - suffix, prefix..b.len() - suffix)
}
