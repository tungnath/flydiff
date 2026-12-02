use flydiff::{
    diff::{self, Lines, Options},
    document::{self, Document, Encoding},
    folder::{self, Mode, Status},
    merge::{self, Choice, Part},
    worker::{Data, Event, Job, Worker},
};
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

fn reconstruct(a: &str, b: &str) {
    let result = diff::compare(Lines::new(a), Lines::new(b), Options::default());
    let mut applied = a.to_owned();
    for h in result.hunks.iter().rev() {
        applied.replace_range(
            result.left.offset(h.left.start)..result.left.offset(h.left.end),
            result.right.slice(h.right.clone()),
        );
    }
    assert_eq!(applied, b, "hunks must reconstruct the exact target");
    let mut left = String::new();
    let mut right = String::new();
    for index in 0..result.rows {
        let row = result.row(index).unwrap();
        if let Some(line) = row.left {
            assert_eq!(result.line_row(0, line), Some(index));
            left.push_str(result.left.raw(line));
        }
        if let Some(line) = row.right {
            assert_eq!(result.line_row(1, line), Some(index));
            right.push_str(result.right.raw(line));
        }
    }
    assert_eq!(left, a);
    assert_eq!(right, b);
    assert!(result.row(result.rows).is_none());
}

#[test]
fn exact_diff_edge_cases() {
    let cases = [
        "",
        "a",
        "\n",
        "a\n",
        "a\r\n",
        "a\n\n",
        "नमस्ते\n🙂\n",
        "x\nx\nx\n",
        "\r",
        "a\r\nb\nlast",
    ];
    for a in cases {
        for b in cases {
            reconstruct(a, b);
        }
    }
}
#[test]
fn deterministic_generated_diffs_reconstruct_and_align() {
    let mut random = 17_u64;
    for _ in 0..1500 {
        let mut generate = || {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            let count = (random >> 32) % 35;
            let mut text = String::new();
            for _ in 0..count {
                random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
                text.push_str(
                    ["a\n", "b\r\n", "\n", "🙂\n", "न\n", "same\n"][(random >> 32) as usize % 6],
                );
            }
            if random.is_multiple_of(2) {
                text.pop();
            }
            text
        };
        let a = generate();
        let b = generate();
        reconstruct(&a, &b);
    }
}
#[test]
fn filters_are_explicit_and_independent() {
    let opts = Options {
        ignore_line_endings: true,
        ..Default::default()
    };
    assert!(
        diff::compare(Lines::new("a\r\n"), Lines::new("a\n"), opts)
            .hunks
            .is_empty()
    );
    assert!(
        !diff::compare(Lines::new("a\r\n"), Lines::new("a\n"), Options::default())
            .hunks
            .is_empty()
    );
    let opts = Options {
        ignore_case: true,
        ignore_whitespace: true,
        ..Default::default()
    };
    assert!(
        diff::compare(Lines::new("A b\n"), Lines::new("ab\n"), opts)
            .hunks
            .is_empty()
    );
}
#[test]
fn spans_never_split_unicode() {
    for (a, b) in [
        ("a🙂x", "a🙂y"),
        ("नमस्ते", "नमस्कार"),
        ("abc", "abc"),
        ("", "🙂"),
        ("🙂", "🙂🙂"),
    ] {
        let (ar, br) = diff::changed_spans(a, b);
        assert!(a.is_char_boundary(ar.start) && a.is_char_boundary(ar.end));
        assert!(b.is_char_boundary(br.start) && b.is_char_boundary(br.end));
        let mut patched = a.to_owned();
        patched.replace_range(ar, &b[br]);
        assert_eq!(patched, b);
    }
}
#[test]
fn encoding_roundtrip_preserves_exact_bytes() {
    for encoding in [
        Encoding::Utf8,
        Encoding::Utf8Bom,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
    ] {
        let text = "hello\r\nनमस्ते 🙂\nlast";
        let bytes = document::encode(text, encoding);
        let (decoded, detected) = document::decode(&bytes).unwrap();
        assert_eq!(text, decoded);
        assert_eq!(encoding, detected);
        assert_eq!(document::encode(&decoded, detected), bytes);
    }
    assert!(document::decode(b"\xff\xfe\x00").is_err());
    assert!(document::decode(b"\xff\xfe\x00\xd8").is_err());
    assert!(document::decode(b"\xffbad").is_err());
    assert!(document::decode(b"a\x00b").is_err());
}
#[test]
fn edits_undo_redo_and_saved_state() {
    let mut doc = Document::new("a🙂b\r\n");
    assert!(doc.replace_bytes(2..3, "x").is_err());
    doc.replace_bytes(1..5, "न").unwrap();
    assert_eq!(doc.content(), "aनb\r\n");
    assert!(doc.dirty());
    assert!(doc.undo());
    assert_eq!(doc.content(), "a🙂b\r\n");
    assert!(!doc.dirty());
    assert!(doc.redo());
    assert_eq!(doc.content(), "aनb\r\n");
    assert!(doc.undo());
    doc.replace_bytes(0..1, "z").unwrap();
    assert!(!doc.redo());
}
#[test]
fn checked_save_preserves_encoding_and_rejects_external_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    let original = document::encode("a\r\n🙂", Encoding::Utf16Be);
    fs::write(&path, &original).unwrap();
    let mut doc = Document::load(&path).unwrap();
    doc.replace_bytes(0..1, "b").unwrap();
    doc.save().unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        document::encode("b\r\n🙂", Encoding::Utf16Be)
    );
    assert!(!doc.dirty());
    doc.replace_bytes(0..1, "c").unwrap();
    fs::write(&path, b"external").unwrap();
    assert!(doc.save().is_err());
    assert_eq!(fs::read(&path).unwrap(), b"external");
    assert!(doc.dirty());
    let output = dir.path().join("new.txt");
    doc.save_as(&output).unwrap();
    assert!(!doc.dirty());
}
#[test]
fn deleted_file_is_not_silently_recreated_by_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    fs::write(&path, "old").unwrap();
    let mut doc = Document::load(&path).unwrap();
    fs::remove_file(&path).unwrap();
    doc.replace_all("new").unwrap();
    assert!(doc.save().is_err());
    assert!(!path.exists());
}
fn merged(base: &str, local: &str, remote: &str) -> merge::Merge {
    merge::merge(Arc::from(base), Arc::from(local), Arc::from(remote))
}
#[test]
fn three_way_merge_independent_changes_and_conflicts() {
    let result = merged("a\nb\nc\n", "A\nb\nc\n", "a\nb\nC\n");
    assert_eq!(result.unresolved(), 0);
    assert_eq!(result.output(), "A\nb\nC\n");
    let mut result = merged("a\nb\nc\n", "a\nLOCAL\nc\n", "a\nREMOTE\nc\n");
    assert_eq!(result.unresolved(), 1);
    for part in &mut result.parts {
        if let Part::Conflict { choice, .. } = part {
            *choice = Choice::Remote;
        }
    }
    assert_eq!(result.output(), "a\nREMOTE\nc\n");
    assert_eq!(merged("a", "", "a").output(), "");
    assert_eq!(merged("a", "b", "b").output(), "b");
    assert_eq!(merged("", "a\n", "b\n").unresolved(), 1);
}
#[test]
fn choosing_each_side_of_every_merge_reconstructs_that_side() {
    // Every conflict chosen as local reproduces local when remote only changes conflicted regions.
    let cases = [
        ("a\nb\nc\n", "X\nc\n", "Y\nb\nc\n"),
        ("a\nb\n", "a\nx\nb\n", "a\ny\nb\n"),
        ("a\nb\nc\n", "X\n", "Y\nc\n"),
    ];
    for (base, local, remote) in cases {
        for (choice, expected) in [
            (Choice::Local, local),
            (Choice::Remote, remote),
            (Choice::Base, base),
        ] {
            let mut result = merged(base, local, remote);
            for part in &mut result.parts {
                if let Part::Conflict { choice: value, .. } = part {
                    *value = choice;
                }
            }
            assert_eq!(
                result.output(),
                expected,
                "{choice:?}: {base:?} / {local:?} / {remote:?}"
            );
        }
    }
}
#[test]
fn merge_identity_properties_generated() {
    for index in 0..250 {
        let base = format!("a\n{index}\n🙂\n");
        let changed = format!("{index}\nnew\n");
        assert_eq!(merged(&base, &base, &changed).output(), changed);
        assert_eq!(merged(&base, &changed, &base).output(), changed);
        assert_eq!(merged(&base, &changed, &changed).output(), changed);
    }
}
#[test]
fn folder_verified_compares_bytes_and_respects_ignores() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    for root in [a.path(), b.path()] {
        fs::write(root.join("same"), "identical").unwrap();
        fs::write(root.join(".gitignore"), "ignored\n").unwrap();
        fs::write(root.join("ignored"), "ignored").unwrap();
        fs::create_dir(root.join("nested")).unwrap();
    }
    fs::write(a.path().join("nested/diff"), "aa").unwrap();
    fs::write(b.path().join("nested/diff"), "bb").unwrap();
    fs::write(a.path().join("left"), "left").unwrap();
    fs::write(b.path().join("right"), "right").unwrap();
    let entries = folder::scan(
        a.path(),
        b.path(),
        Mode::Verified,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let status = |name: &str| {
        entries
            .iter()
            .find(|e| e.relative == std::path::Path::new(name))
            .map(|e| e.status)
    };
    assert_eq!(status("same"), Some(Status::Equal));
    assert_eq!(status("nested/diff"), Some(Status::Modified));
    assert_eq!(status("left"), Some(Status::LeftOnly));
    assert_eq!(status("right"), Some(Status::RightOnly));
    assert_eq!(status("ignored"), None);
    let quick = folder::scan(
        a.path(),
        b.path(),
        Mode::Quick,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert!(quick.iter().all(|e| e.status != Status::Equal));
}
#[test]
fn folder_cancellation_is_observed() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        folder::scan(
            dir.path(),
            dir.path(),
            Mode::Verified,
            &AtomicBool::new(true),
            |_| {}
        )
        .unwrap_err(),
        "Cancelled"
    );
}
#[test]
fn worker_latest_result_wins_after_burst() {
    let mut worker = Worker::default();
    for n in 0..100 {
        worker.submit(Job::Compare(
            ropey::Rope::from_str("a\n"),
            ropey::Rope::from_str(&format!("{n}\n")),
            Options::default(),
        ));
    }
    let final_id = worker.submit(Job::Compare(
        ropey::Rope::from_str("a\n"),
        ropey::Rope::from_str("final\n"),
        Options::default(),
    ));
    loop {
        if let Event::Done(id, _, Ok(Data::Compared(result))) =
            worker.events.recv_timeout(Duration::from_secs(10)).unwrap()
            && id == final_id
        {
            assert_eq!(&*result.right.text, "final\n");
            break;
        }
    }
}
#[test]
fn scan_callback_can_cancel_work() {
    let dir = tempfile::tempdir().unwrap();
    for n in 0..600 {
        fs::write(dir.path().join(n.to_string()), "x").unwrap();
    }
    let cancelled = AtomicBool::new(false);
    let result = folder::scan(dir.path(), dir.path(), Mode::Verified, &cancelled, |_| {
        cancelled.store(true, Ordering::Relaxed)
    });
    assert!(result.is_err());
}

#[test]
fn randomized_unicode_edit_sequences_match_string_and_undo() {
    let mut doc = Document::new("🙂start\r\nनमस्ते\n");
    let mut reference = doc.content();
    let mut states = Vec::new();
    let mut random = 91_u64;
    for _ in 0..200 {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        let boundaries = reference
            .char_indices()
            .map(|(n, _)| n)
            .chain(std::iter::once(reference.len()))
            .collect::<Vec<_>>();
        let a = (random >> 32) as usize % boundaries.len();
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        let b = (random >> 32) as usize % boundaries.len();
        let range = boundaries[a.min(b)]..boundaries[a.max(b)];
        let inserted = ["🙂", "\r\n", "न", "", "abc"][(random >> 32) as usize % 5];
        if &reference[range.clone()] != inserted {
            states.push(reference.clone());
        }
        doc.replace_bytes(range.clone(), inserted).unwrap();
        reference.replace_range(range, inserted);
        assert_eq!(doc.content(), reference);
    }
    for expected in states.iter().rev() {
        assert!(doc.undo());
        assert_eq!(&doc.content(), expected);
    }
    assert!(!doc.undo());
    assert!(!doc.dirty());
}

#[test]
fn generated_single_change_merges_match_overlap_oracle() {
    let base: String = (0..12).map(|n| format!("line-{n}\n")).collect();
    let lines = Lines::new(base.clone());
    for ls in 0..12 {
        for rs in 0..12 {
            let le = (ls + 2).min(12);
            let re = (rs + 2).min(12);
            let mut local = base.clone();
            local.replace_range(lines.offset(ls)..lines.offset(le), "LOCAL\n");
            let mut remote = base.clone();
            remote.replace_range(lines.offset(rs)..lines.offset(re), "REMOTE\n");
            let result = merged(&base, &local, &remote);
            if ls < re && rs < le {
                assert_eq!(result.unresolved(), 1);
                for (choice, expected) in [
                    (Choice::Local, &local),
                    (Choice::Remote, &remote),
                    (Choice::Base, &base),
                ] {
                    let mut chosen = result.clone();
                    for part in &mut chosen.parts {
                        if let Part::Conflict { choice: value, .. } = part {
                            *value = choice;
                        }
                    }
                    assert_eq!(&chosen.output(), expected);
                }
            } else {
                assert_eq!(result.unresolved(), 0);
                let mut expected = base.clone();
                let mut operations = vec![(ls, le, "LOCAL\n"), (rs, re, "REMOTE\n")];
                operations.sort_by_key(|op| std::cmp::Reverse(op.0));
                for (start, end, text) in operations {
                    expected.replace_range(lines.offset(start)..lines.offset(end), text);
                }
                assert_eq!(result.output(), expected);
            }
        }
    }
}

#[test]
fn recovery_journal_roundtrip_keeps_disk_conflict_protection() {
    let directory = tempfile::tempdir().unwrap();
    let original = directory.path().join("file.txt");
    let journal = directory.path().join("recovery-test.json");
    fs::write(&original, "original\r\n").unwrap();
    let mut document = Document::load(&original).unwrap();
    document.replace_all("edited🙂\r\n").unwrap();
    {
        let recovery = flydiff::recovery::Recovery::new(journal.clone());
        recovery.update(vec![(0, document.recovery())]);
    } // Drop flushes the latest journal before returning.
    let records = flydiff::recovery::read(&journal).unwrap();
    let (_, record) = records.documents.into_iter().next().unwrap();
    let mut restored = Document::restore(record);
    assert_eq!(restored.content(), document.content());
    assert!(restored.dirty());
    fs::write(&original, "external").unwrap();
    assert!(restored.save().is_err());
    assert_eq!(fs::read_to_string(&original).unwrap(), "external");
    {
        let recovery = flydiff::recovery::Recovery::new(journal.clone());
        recovery.update(Vec::new());
    }
    assert!(!journal.exists());
}

#[test]
fn watcher_reports_changes_without_reading_on_ui_thread() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("file.txt");
    fs::write(&path, "one").unwrap();
    let watcher = flydiff::watcher::Watcher::new(Arc::new(|| {}));
    watcher.watch(vec![path.clone()]);
    // Allow the monitoring thread to establish its initial metadata snapshot.
    std::thread::sleep(Duration::from_millis(100));
    fs::write(&path, "a longer changed file").unwrap();
    assert_eq!(
        watcher.events.recv_timeout(Duration::from_secs(5)).unwrap(),
        path
    );
}

#[test]
fn oversized_text_is_rejected_before_allocating_it() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("oversized.txt");
    let file = fs::File::create(&path).unwrap();
    file.set_len(256 * 1024 * 1024 + 1).unwrap();
    assert!(Document::load(&path).err().unwrap().contains("256 MiB"));
}

#[test]
fn failed_recovery_writes_are_reported_to_the_application() {
    let directory = tempfile::tempdir().unwrap();
    let obstruction = directory.path().join("not-a-directory");
    fs::write(&obstruction, "file").unwrap();
    let recovery = flydiff::recovery::Recovery::new(obstruction.join("recovery.json"));
    recovery.update(vec![(0, Document::new("unsaved").recovery())]);
    assert!(
        !recovery
            .errors
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .is_empty()
    );
}
