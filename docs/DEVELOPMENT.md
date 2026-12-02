# Development and performance

[Back to README](../README.md) · [Detailed usage](USAGE.md)

## Architecture and layout

A native Rust desktop app for comparing files and folders and resolving three-way merges. The UI uses egui/eframe with OpenGL; the comparison engine runs on a background worker. No web runtime or service is required.

FlyDiff opens maximized. Files (including pasted variants), Folders, and Three-way merge share the same 88 px, two-row selector area: sources above, actions below. Change/entry/conflict counts and horizontal scrolling use the bottom status bar. Secondary file actions are in Sources and Document; comparison filters move into Options on narrower screens.

## Build and run from source

1. Install [Git](https://git-scm.com/install/windows), [Rust 1.88 or later](https://rustup.rs/) with the x64 MSVC toolchain, and [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with **Desktop development with C++**, including MSVC x64/x86 tools and a Windows SDK.
2. In PowerShell, clone the repository and build:

   ```powershell
   git clone https://github.com/tungnath/flydiff.git
   cd flydiff
   $env:CARGO_HOME = Join-Path $pwd '.cargo-home'
   cargo fetch --locked
   cargo build --locked --offline --release --bin flydiff
   ```

3. Start the executable:

   ```powershell
   .\target\release\flydiff.exe
   ```

The executable is `target/release/flydiff.exe`. Running it requires an OpenGL-capable graphics driver and the [Microsoft Visual C++ v14 x64 runtime](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist) ([download](https://aka.ms/vc14/vc_redist.x64.exe)). Install the runtime on PCs that need it; it is separate from the build tools.

To make a portable ZIP after building, run `.\scripts\package.ps1 -SkipBuild`. The output is `artifacts/flydiff-windows-x86_64.zip`.

Open comparisons directly from the repository root:

```powershell
.\target\release\flydiff.exe left.txt right.txt
.\target\release\flydiff.exe --folder old-directory new-directory
.\target\release\flydiff.exe --merge base.txt local.txt remote.txt --output resolved.txt
```

`Cargo.lock` fixes the dependency graph. Windows is the validated platform; Linux and macOS builds have not been validated here.

## Verification and performance regressions

```powershell
./scripts/check.ps1
./scripts/check.ps1 -Baseline perf/local-baseline.json -UpdateBaseline
./scripts/check.ps1 -Baseline perf/local-baseline.json
./scripts/check.ps1 -Baseline perf/baseline-windows-x86_64.json -UiBaseline perf/ui-baseline-windows-x86_64.json
./scripts/package.ps1
```

The script checks formatting, strict Clippy, correctness tests, optimized binaries, repeated engine benchmarks, and native GUI smoke tests. Shared selector geometry is checked across file/text/folder/merge modes, both themes, and desktop widths from 1100 to 1920 px; native tests reject overflowing selectors and inconsistent heights. Use `-SkipGui` on hosts without a desktop. Fetch dependencies before running; checks use offline mode.

The green `fd` mark is in `assets/flydiff.svg`; `assets/flydiff.ico` contains seven native icon sizes. The header, Windows executable resource, and window/taskbar icon use this mark. Regenerate PNG/ICO assets with `./scripts/create-icon.ps1` after changing the SVG; building does not require a graphics tool or regenerate assets. Windows MSVC builds use the resource compiler from the installed Windows SDK.

Subtitles, source labels, input hints, line numbers, and status text use the green-black palette. Light mode uses dark forest text (`#2e4d3a`) for subtitles; dark mode uses contrasting sage text. Small labels are 11 px. Subtitle and weak-text colors are checked for at least 7:1 contrast against the content surfaces in both themes.

Engine benchmarks warm up each case and report median and p95 latency. Absolute budgets cover ~1 MB diffs, million-line indexing and comparisons, virtual row lookup, repetitive/unrelated input, a megabyte-long Unicode line, rope edits, merging, and verified folder scans. An optional baseline adds median and p95 regression gates with small absolute noise allowances. Baselines must match the platform and CPU. Baselines are updated only explicitly and only after absolute budgets pass.

Native GUI tests record first UI frame latency, UI CPU time, peak process private memory, and working set. They render and capture file/folder/merge views in both themes, scroll million-line files, and assert that fewer than 100 rows are laid out per frame. Editing scenarios paste two ~1 MB variants or edit million-line files, route 240 input events between the panes, interrupt a background comparison with typing, and verify the resulting buffers and refreshed comparison. Editing frame p95 must stay below 16.67 ms; each paste frame must stay below 100 ms. These inputs exercise the editor event path; they do not automate the operating system clipboard. A separate idle test uses an offscreen window that does not take focus, disables continuous repainting, and measures process CPU over ten seconds after settling, enforcing less than 0.5% of one logical core and less than 60 MiB private memory. The longer sample accommodates Windows CPU counter quantization. The offscreen idle viewport follows the normal visible-window event loop, avoiding the [known eframe 0.33 Windows invisible-window busy loop](https://github.com/emilk/egui/issues/7776). UI CPU timing excludes GPU presentation and is not an end-to-end FPS or key-to-photon measurement. First-frame timing starts inside `main`; repeated launches are warm-cache measurements, not a controlled cold-boot benchmark. Process memory excludes dedicated GPU allocations. Reports and screenshots are written to `artifacts/`.

`-UiBaseline` additionally gates startup median, shared scenarios' frame p95, and idle memory against measurements saved before the inline editor changes. The supplied UI baseline uses a 25% + 50 ms startup allowance, 50% + 1 ms frame p95 allowance, and 10 MiB idle memory allowance. It is specific to the recorded CPU. New editing scenarios currently have absolute budgets; retain their reports to compare future changes. The engine baseline is unchanged.

Measured locally on Windows x86_64 for the FlyDiff branding/contrast update (44 correctness tests; strict lint, engine, and native UI regression gates passed):

| Measurement | Previous build | FlyDiff |
| --- | ---: | ---: |
| Warm startup median, five launches | 222.9 ms | 194.7 ms |
| Million-line scrolling, UI CPU p95 | 1.10 ms | 0.67 ms |
| Million-line inline editing, UI CPU p95 | 0.70 ms | 0.46 ms |
| ~1 MB paste, two pane input frames | 4.09 / 4.99 ms | 3.91 / 6.99 ms |
| Idle private memory | 44.07 MiB | 43.70 MiB |

The stored regression gates passed. These local process measurements vary with OS/cache state; the results do not imply universal speedups. The icon is decoded once and cached. Large-file editing temporarily peaked at 376 MiB private memory, versus 269 MiB for viewing the same million-line pair: comparison snapshots and undo data require additional memory during updates. Paste time grows with input size. Raw measurements are in `artifacts/perf-current.json`, `artifacts/ui-summary.json`, and `artifacts/idle-process.json` after running the checks.

The editor changes rope buffers and shapes only visible rows, capped at 256 characters per line window. Theme and control geometry changes add negligible work. Typing adds cursor/selection handling; large pastes still take time proportional to the pasted text and retain undo data. Diff work is debounced and runs on the worker; idle repainting is demand-driven. Syntax highlighting, soft wrapping, drag selection auto-scroll beyond the viewport, directory synchronization, and a signed installer are not implemented. IME preedit/commit routing is tested with synthetic events; physical IMEs have not been manually validated. Cancellation prevents stale diff results from being published; the current comparison calculation finishes before the single worker starts the next job. Text files and pasted documents are limited to 256 MiB each to bound memory use; folder verification streams larger files.
