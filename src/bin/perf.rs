//! Deterministic release benchmarks with absolute budgets and optional baseline regression gates.
use flydiff::{
    diff::{self, Lines, Options},
    document::Document,
    editor::Editor,
    folder, merge,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    hint::black_box,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

#[derive(Serialize, Deserialize)]
struct Metric {
    p50_ms: f64,
    p95_ms: f64,
    budget_ms: f64,
    samples: usize,
    #[serde(default)]
    samples_ms: Vec<f64>,
}
#[derive(Serialize, Deserialize)]
struct Report {
    schema: u32,
    profile: String,
    platform: String,
    processor: String,
    metrics: BTreeMap<String, Metric>,
}
fn measure(repeats: usize, budget: f64, mut operation: impl FnMut()) -> Metric {
    operation(); // Warm caches and allocator before collecting repeated samples.
    let mut values = Vec::new();
    for _ in 0..repeats {
        let start = Instant::now();
        operation();
        values.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    values.sort_by(f64::total_cmp);
    Metric {
        p50_ms: values[values.len() / 2],
        p95_ms: values[((values.len() - 1) as f64 * 0.95).ceil() as usize],
        budget_ms: budget,
        samples: repeats,
        samples_ms: values,
    }
}
fn source(lines: usize, changed: bool) -> String {
    let mut text = String::with_capacity(lines * 38);
    for n in 0..lines {
        writeln!(
            &mut text,
            "let value_{n:07} = {}; // source",
            if changed && n % 997 == 0 { n + 1 } else { n }
        )
        .unwrap();
    }
    text
}
fn main() {
    if cfg!(debug_assertions) {
        eprintln!("Run performance checks with cargo run --release --bin perf");
        std::process::exit(2);
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    let argument = |name: &str| args.windows(2).find(|v| v[0] == name).map(|v| v[1].clone());
    let repeats = argument("--repeats")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(21)
        .max(3);
    let output = PathBuf::from(argument("--out").unwrap_or("artifacts/perf-current.json".into()));
    let baseline = argument("--baseline");
    let update = argument("--update-baseline");
    let mut report = Report {
        schema: 1,
        profile: "release".into(),
        platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        processor: std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default(),
        metrics: BTreeMap::new(),
    };
    let mut run = |name: &str, budget: f64, operation: &mut dyn FnMut()| {
        let metric = measure(repeats, budget, operation);
        println!(
            "{name:30} p50 {:9.3} ms   p95 {:9.3} ms   budget {:8.1} ms",
            metric.p50_ms, metric.p95_ms, budget
        );
        report.metrics.insert(name.into(), metric);
    };
    let a: Arc<str> = source(24_000, false).into();
    let b: Arc<str> = source(24_000, true).into();
    run("diff_1mb", 100.0, &mut || {
        black_box(diff::compare(
            Lines::new(a.clone()),
            Lines::new(b.clone()),
            Options::default(),
        ));
    });
    let large_a: Arc<str> = source(1_000_000, false).into();
    let large_b: Arc<str> = source(1_000_000, true).into();
    run("index_million_lines", 150.0, &mut || {
        black_box(Lines::new(large_a.clone()));
    });
    run("diff_million_lines", 2500.0, &mut || {
        black_box(diff::compare(
            Lines::new(large_a.clone()),
            Lines::new(large_b.clone()),
            Options::default(),
        ));
    });
    let alignment = diff::compare(
        Lines::new(large_a.clone()),
        Lines::new(large_b.clone()),
        Options::default(),
    );
    run("viewport_200k_row_lookups", 100.0, &mut || {
        for n in 0..200_000 {
            black_box(alignment.row((n * 701) % alignment.rows));
        }
    });
    let same: Arc<str> = "same\n".repeat(100_000).into();
    let different: Arc<str> = "DIFFERENT\n".repeat(100_000).into();
    run("repetitive_100k_lines", 400.0, &mut || {
        black_box(diff::compare(
            Lines::new(same.clone()),
            Lines::new(different.clone()),
            Options::default(),
        ));
    });
    let completely_different: Arc<str> = (0..100_000)
        .map(|n| format!("unrelated_{n}\n"))
        .collect::<String>()
        .into();
    let original: Arc<str> = source(100_000, false).into();
    run("unrelated_100k_lines", 600.0, &mut || {
        black_box(diff::compare(
            Lines::new(original.clone()),
            Lines::new(completely_different.clone()),
            Options::default(),
        ));
    });
    let long_a: Arc<str> = "🙂".repeat(256_000).into();
    let long_b: Arc<str> = format!("{}x", long_a).into();
    run("single_megabyte_line", 150.0, &mut || {
        black_box(diff::compare(
            Lines::new(long_a.clone()),
            Lines::new(long_b.clone()),
            Options::default(),
        ));
    });
    let mut doc = Document::new(&large_a);
    let mut editor = Editor::default();
    run("edit_and_undo_million_lines", 10.0, &mut || {
        editor.set_cursor(&doc.text, 4, false);
        editor.insert(&mut doc, "🙂").unwrap();
        assert!(editor.undo(&mut doc, false));
        black_box(doc.text.clone());
    });
    let base: Arc<str> = source(10_000, false).into();
    let local: Arc<str> = source(10_000, true).into();
    let remote: Arc<str> = format!("header\n{base}").into();
    run("three_way_10k_lines", 150.0, &mut || {
        black_box(merge::merge(base.clone(), local.clone(), remote.clone()));
    });
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    for n in 0..1000 {
        let name = format!("{n:04}.txt");
        std::fs::write(a.path().join(&name), "same content\n").unwrap();
        std::fs::write(
            b.path().join(&name),
            if n % 100 == 0 {
                "changed text\n"
            } else {
                "same content\n"
            },
        )
        .unwrap();
    }
    run("folder_1000_verified", 5000.0, &mut || {
        black_box(
            folder::scan(
                a.path(),
                b.path(),
                folder::Mode::Verified,
                &AtomicBool::new(false),
                |_| {},
            )
            .unwrap(),
        );
    });
    let mut failures = Vec::new();
    for (name, m) in &report.metrics {
        if m.p95_ms > m.budget_ms {
            failures.push(format!(
                "{name}: p95 {:.2} ms exceeds {:.2} ms budget",
                m.p95_ms, m.budget_ms
            ));
        }
    }
    if let Some(path) = baseline {
        let old: Report = serde_json::from_slice(&std::fs::read(&path).expect("read baseline"))
            .expect("parse baseline");
        if old.schema != report.schema
            || old.platform != report.platform
            || old.processor != report.processor
        {
            failures.push("Baseline environment differs; use a baseline from this machine".into());
        }
        for (name, m) in &report.metrics {
            if let Some(previous) = old.metrics.get(name) {
                if m.p50_ms > previous.p50_ms * 1.25 + 2.0 {
                    failures.push(format!(
                        "{name}: median regression ({:.2} → {:.2} ms)",
                        previous.p50_ms, m.p50_ms
                    ));
                }
                if m.p95_ms > previous.p95_ms * 1.50 + 5.0 {
                    failures.push(format!(
                        "{name}: p95 regression ({:.2} → {:.2} ms)",
                        previous.p95_ms, m.p95_ms
                    ));
                }
            } else {
                failures.push(format!("Missing baseline scenario: {name}"));
            }
        }
    }
    let bytes = serde_json::to_vec_pretty(&report).unwrap();
    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&output, &bytes).unwrap();
    if !failures.is_empty() {
        for failure in failures {
            eprintln!("FAIL: {failure}");
        }
        std::process::exit(1);
    }
    if let Some(path) = update {
        if let Some(parent) = std::path::Path::new(&path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, &bytes).unwrap();
    }
    println!("All performance gates passed. Report: {}", output.display());
}
