# Detailed usage and Git integration

[Back to README](../README.md)

## Setup

Download the Windows x64 ZIP from [GitHub Releases](https://github.com/tungnath/flydiff/releases/latest), extract the folder, and run `flydiff.exe`. The package includes usage instructions and license notices. It requires an OpenGL-capable graphics driver and the [Microsoft Visual C++ v14 x64 runtime](https://aka.ms/vc14/vc_redist.x64.exe); Rust and build tools are only needed when building from source. The initial release is unsigned and does not include an installer.

## Features and data handling

- **Files:** choose two files, press Compare, then use F7 / Shift+F7 to navigate. Select a change and copy it left or right.
- **Pasted variants:** launch without arguments or choose Sources → New text comparison. Click the left pane and paste one variant, then click the right pane and paste the other. Differences update automatically after 140 ms without edits. File pickers remain visible; file-backed panes also accept pasted text.
- **Edit directly:** click to position the caret, drag or Shift+arrow to select, double-click to select a word, and type in either comparison pane. Enter splits lines; Backspace/Delete joins them. Ctrl+A/C/X/V, Ctrl+Z, Ctrl+Shift+Z / Ctrl+Y, Ctrl+arrows, Home/End, Ctrl+Home/End, Page Up/Down, and Tab are supported. Undo histories are independent. New lines follow the document's first line ending; pasted line endings are preserved exactly. Editing remains available while differences are computed in the background. There is no modal text editor.
- **Save:** select the destination pane and use Ctrl+S or Document → Save as. Files are written through a synced temporary file and replaced only after checking that the original content has not changed. UTF-8, UTF-8 BOM, and BOM-marked UTF-16 are supported without lossy conversion. Unsupported encodings and binary files are rejected for text editing.
- **Search:** literal, case-sensitive search runs on the worker and wraps around.
- **Folders:** verified mode compares file contents using bounded buffers. Quick mode labels matching metadata as unverified. Scans respect `.gitignore` / `.ignore`, skip `.git`, and do not follow symlinks. Double-click a common text file to compare it.
- **Merge:** choose a common ancestor, local, and remote file. Independent changes merge automatically. Resolve conflicts, generate the output, edit it directly in its pane, then save. Unresolved conflicts cannot be saved through the UI. Output uses the local file's encoding. Save manual output edits before changing conflict choices.
- **Settings:** text size, theme, and recent comparisons are saved locally. Light/dark themes cover content, editors, line numbers, diff highlights, and controls. Adjacent text fields and regular buttons share a 28 px height. Set `FLYDIFF_CONFIG_DIR` to choose the settings directory.
- **Branding and existing data:** application, executable, Rust crate, Git tool commands, package, Windows version metadata, and default settings directory use FlyDiff (`flydiff` for commands). Existing settings and recovery journals from earlier product names are still read; new settings are saved under FlyDiff. The repository can be moved or renamed without editing build scripts.
- **External changes:** a sleeping background monitor detects file size/timestamp changes and displays a reload notice. Saving independently verifies the complete content fingerprint.
- **Recovery:** unsaved document edits, pasted variants, and generated merge output are journaled after 750 ms of inactivity. On a later launch without file arguments, use Restore snapshot to recover them. Recovery preserves the original disk fingerprint, so restoring cannot silently overwrite external changes. Journals remain local; review and remove old journals from the settings directory after recovery. Conflict choices before output generation are not journaled.

For Git, put the executable on PATH and configure a merge tool:

```powershell
git config --global merge.tool flydiff
git config --global mergetool.flydiff.cmd 'flydiff --merge "$BASE" "$LOCAL" "$REMOTE" --output "$MERGED"'
git config --global mergetool.flydiff.trustExitCode false
```

Git asks you to confirm whether the merge succeeded. Closing the window does not imply a resolved merge.

## Command line

With `flydiff.exe` on your PATH:

```powershell
flydiff.exe left.txt right.txt
flydiff.exe --folder old-directory new-directory
flydiff.exe --merge base.txt local.txt remote.txt --output resolved.txt
```

For source builds, checks, and performance notes, see [Development and performance](DEVELOPMENT.md).
