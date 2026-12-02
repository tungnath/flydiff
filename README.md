# FlyDiff

Compare files, pasted text, and folders. Resolve three-way merges and edit directly in either pane.

## Download

**[Get the latest release](https://github.com/tungnath/flydiff/releases/latest)** — Windows x64. Extract the ZIP and run `flydiff.exe`.

Prerequisite: [Microsoft Visual C++ v14 Redistributable for x64](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist) ([download](https://aka.ms/vc14/vc_redist.x64.exe)). Install it if missing, including if Windows reports that `VCRUNTIME140.dll` is missing.

## Preview

<table>
  <tr><th>Dark</th><th>Light</th></tr>
  <tr>
    <td><a href="docs/images/flydiff-dark.png"><img src="docs/images/flydiff-dark.png" alt="FlyDiff comparing configuration files in dark mode" width="420"></a></td>
    <td><a href="docs/images/flydiff-light.png"><img src="docs/images/flydiff-light.png" alt="FlyDiff comparing configuration files in light mode" width="420"></a></td>
  </tr>
</table>

## Use

| Task | How / shortcut |
| --- | --- |
| Compare files | **Files** → browse for both files → **Compare**. |
| Compare pasted text | **Files → Sources → New text comparison** → click each pane and paste with **Ctrl+V**. Differences update automatically. |
| Navigate changes | **F7** for next; **Shift+F7** for previous. |
| Copy a change | Select a change → **< Copy** (right to left) or **Copy >** (left to right). |
| Edit text | Click either pane and type. Use **Ctrl+A/C/X/V** to select, copy, cut, or paste. |
| Undo / redo | **Ctrl+Z** / **Ctrl+Shift+Z**; **Ctrl+Y** also redoes while editing a pane. |
| Save | Select a pane → **Ctrl+S**. Use **Document → Save as…** for another destination. |
| Find text | Type in **Find literal text…** → **Enter** or **Find next**. |
| Compare folders | **Folders** → choose both folders → **Compare folders**. Double-click a text file pair to open it. |
| Three-way merge | **Three-way merge** → choose **Base**, **Local**, and **Remote** → **Compute merge** → resolve conflicts → **Generate output** → **Save output…**. |
| Theme / text size | Switch **Light / Dark** at the top right; adjust text size in **Settings**. |

## Build and run from source (Windows x64)

1. Install [Git for Windows](https://git-scm.com/install/windows), [Rust 1.88 or newer](https://rustup.rs/) using the x64 MSVC toolchain, and [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/). In the Build Tools installer, select **Desktop development with C++**, including the MSVC x64/x86 tools and a Windows SDK.
2. Open PowerShell and run:

   ```powershell
   git clone https://github.com/tungnath/flydiff.git
   cd flydiff
   $env:CARGO_HOME = Join-Path $pwd '.cargo-home'
   cargo fetch --locked
   cargo build --locked --offline --release --bin flydiff
   .\target\release\flydiff.exe
   ```

The executable is `target/release/flydiff.exe`. See the [development guide](docs/DEVELOPMENT.md#build-and-run-from-source) for more commands and packaging.

[Detailed usage, setup help, and Git integration](docs/USAGE.md) · [Build, tests, and performance](docs/DEVELOPMENT.md) · [MIT license](LICENSE)
