use crate::{
    pane::{self, Pane},
    theme::{self, CONTROL_HEIGHT, Palette},
};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, RichText, Sense, Vec2};
use flydiff::{
    diff::{Comparison, Options},
    document::Document,
    folder::{self, Mode, Status},
    merge::{Choice, Merge, Part},
    recovery::{self, Recovery},
    watcher::Watcher,
    worker::{Data, Event, Job, Worker},
};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Launch {
    pub paths: Vec<PathBuf>,
    pub folder: bool,
    pub merge: bool,
    pub output: Option<PathBuf>,
    pub smoke: Option<PathBuf>,
    pub frames: usize,
    pub idle: bool,
    pub light: bool,
    pub edit: bool,
}
#[derive(Default, Serialize, Deserialize)]
struct Settings {
    #[serde(default)]
    recent: Vec<[String; 2]>,
    #[serde(default)]
    light: bool,
    #[serde(default)]
    font_size: Option<f32>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Files,
    Folders,
    Merge,
}
#[derive(Clone, Copy)]
enum Action {
    LoadFiles,
    NewText,
    LoadMerge,
    Quit,
}
struct Smoke {
    path: PathBuf,
    frames: usize,
    samples: Vec<f64>,
    first_frame_ms: Option<f64>,
    ready_frames: usize,
    start: Instant,
    max_visible: usize,
    idle: bool,
    idle_at: Option<Instant>,
    edit: bool,
    edit_steps: usize,
    edit_samples: Vec<f64>,
    expected_bytes: Option<[usize; 2]>,
}

pub struct App {
    worker: Worker,
    active: u64,
    busy: bool,
    saving: Option<usize>,
    status: String,
    error: Option<String>,
    tab: Tab,
    paths: [String; 2],
    folder_paths: [String; 2],
    scanned_paths: [String; 2],
    merge_paths: [String; 3],
    output_path: String,
    docs: [Document; 2],
    comparison: Option<Comparison>,
    stale: bool,
    debounce: Option<Instant>,
    options: Options,
    selected: Option<usize>,
    selected_row: usize,
    side: usize,
    scroll_to: Option<usize>,
    horizontal: f32,
    panes: [Pane; 2],
    output_pane: Pane,
    text_mode: bool,
    comparing: bool,
    search: String,
    search_from: usize,
    folders: Vec<folder::Entry>,
    folder_visible: Vec<usize>,
    folder_filter: String,
    hide_equal: bool,
    verified: bool,
    merge: Option<Merge>,
    merge_output: Option<Document>,
    merge_dirty: bool,
    watcher: Watcher,
    disk_changed: Option<String>,
    recovery: Option<Recovery>,
    recovery_due: Option<Instant>,
    recovery_available: Vec<PathBuf>,
    merge_conflicts: Vec<usize>,
    merge_unresolved: usize,
    output_manual: bool,
    merge_encoding: flydiff::document::Encoding,
    confirm: Option<Action>,
    allow_quit: bool,
    settings: Settings,
    font_size: f32,
    smoke: Option<Smoke>,
    launched: Instant,
    last_job_ms: f64,
    visible_rows: usize,
    logo: egui::TextureHandle,
    selector: SelectorLayout,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, launch: Launch, launched: Instant) -> Self {
        Self::with_context(&cc.egui_ctx, launch, launched)
    }
    fn with_context(context: &egui::Context, launch: Launch, launched: Instant) -> Self {
        let mut settings: Settings = if launch.smoke.is_none() {
            load_settings(&settings_path(), &legacy_settings_paths())
        } else {
            Settings::default()
        };
        settings.light |= launch.light;
        style(context, settings.light);
        let ctx = context.clone();
        let worker = Worker::new(Arc::new(move || ctx.request_repaint()));
        let ctx = context.clone();
        let watcher = Watcher::new(Arc::new(move || ctx.request_repaint()));
        let recovery_available = if launch.smoke.is_none() && launch.paths.is_empty() {
            let mut snapshots = recovery::discover(settings_path().parent().unwrap());
            for legacy in legacy_settings_paths() {
                snapshots.extend(recovery::discover(legacy.parent().unwrap()));
            }
            snapshots
        } else {
            Vec::new()
        };
        let mut app = Self {
            worker,
            active: 0,
            busy: false,
            saving: None,
            status: "Ready · Everything stays on your device".into(),
            error: None,
            tab: Tab::Files,
            paths: Default::default(),
            folder_paths: Default::default(),
            scanned_paths: Default::default(),
            merge_paths: Default::default(),
            output_path: launch
                .output
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            docs: [Document::new(""), Document::new("")],
            comparison: None,
            stale: false,
            debounce: None,
            options: Options::default(),
            selected: None,
            selected_row: 0,
            side: 1,
            scroll_to: None,
            horizontal: 0.0,
            panes: Default::default(),
            output_pane: Default::default(),
            text_mode: launch.paths.is_empty(),
            comparing: false,
            search: String::new(),
            search_from: 0,
            folders: Vec::new(),
            folder_visible: Vec::new(),
            folder_filter: String::new(),
            hide_equal: true,
            verified: true,
            merge: None,
            merge_output: None,
            merge_dirty: false,
            watcher,
            disk_changed: None,
            recovery: None,
            recovery_due: None,
            recovery_available,
            merge_conflicts: Vec::new(),
            merge_unresolved: 0,
            output_manual: false,
            merge_encoding: flydiff::document::Encoding::Utf8,
            confirm: None,
            allow_quit: false,
            font_size: settings.font_size.unwrap_or(13.0),
            settings,
            smoke: launch.smoke.map(|path| Smoke {
                path,
                frames: launch.frames.max(30),
                samples: Vec::new(),
                first_frame_ms: None,
                ready_frames: 0,
                start: Instant::now(),
                max_visible: 0,
                idle: launch.idle,
                idle_at: None,
                edit: launch.edit,
                edit_steps: 0,
                edit_samples: Vec::new(),
                expected_bytes: None,
            }),
            launched,
            last_job_ms: 0.0,
            visible_rows: 0,
            logo: crate::brand::texture(context),
            selector: SelectorLayout::default(),
        };
        if launch.merge && launch.paths.len() == 3 {
            for (dest, src) in app.merge_paths.iter_mut().zip(launch.paths) {
                *dest = src.display().to_string();
            }
            app.tab = Tab::Merge;
            app.load_merge();
        } else if launch.paths.len() == 2 {
            let paths = [
                launch.paths[0].display().to_string(),
                launch.paths[1].display().to_string(),
            ];
            if launch.folder || launch.paths.iter().all(|p| p.is_dir()) {
                app.folder_paths = paths;
                app.tab = Tab::Folders;
                app.scan_folders();
            } else {
                app.paths = paths;
                app.load_files();
            }
        }
        app
    }
    fn start(&mut self, job: Job, message: &str) {
        self.comparing = matches!(&job, Job::Compare(..));
        self.active = self.worker.submit(job);
        self.busy = true;
        self.status = message.into();
        self.error = None;
    }
    fn dirty(&self) -> bool {
        self.docs.iter().any(Document::dirty)
            || self.merge_dirty
            || self.merge_output.as_ref().is_some_and(Document::dirty)
    }
    fn request(&mut self, action: Action) {
        if self.dirty() {
            self.confirm = Some(action);
        } else {
            self.perform(action);
        }
    }
    fn perform(&mut self, action: Action) {
        match action {
            Action::LoadFiles => self.load_files(),
            Action::NewText => {
                self.active = self.worker.invalidate();
                self.busy = false;
                self.comparing = false;
                self.docs = [Document::new(""), Document::new("")];
                self.panes = Default::default();
                self.paths = Default::default();
                self.comparison = None;
                self.stale = false;
                self.text_mode = true;
                self.debounce = None;
                self.selected = None;
                self.scroll_to = Some(0);
                self.horizontal = 0.0;
                self.disk_changed = None;
                self.watcher.watch(Vec::new());
                self.recovery_due = Some(Instant::now());
                self.status = "Click either pane and paste or type your text.".into();
            }
            Action::LoadMerge => self.load_merge(),
            Action::Quit => {
                if let Some(recovery) = &self.recovery {
                    recovery.update(Vec::new());
                }
                self.allow_quit = true;
            }
        }
    }
    fn load_files(&mut self) {
        if self.paths.iter().any(|p| p.trim().is_empty()) {
            self.error = Some("Choose a file on each side first.".into());
            return;
        }
        self.debounce = None;
        self.stale = true;
        self.panes = Default::default();
        self.selected = None;
        self.start(
            Job::Load(
                self.paths[0].clone().into(),
                self.paths[1].clone().into(),
                self.options,
            ),
            "Reading and comparing files…",
        );
    }
    fn load_merge(&mut self) {
        if self.merge_paths.iter().any(|p| p.trim().is_empty()) {
            self.error = Some("Choose base, local, and remote files first.".into());
            return;
        }
        self.debounce = None;
        self.start(
            Job::Merge(
                self.merge_paths[0].clone().into(),
                self.merge_paths[1].clone().into(),
                self.merge_paths[2].clone().into(),
            ),
            "Computing three-way merge…",
        );
    }
    fn scan_folders(&mut self) {
        if self.folder_paths.iter().any(|p| p.trim().is_empty()) {
            self.error = Some("Choose both folders first.".into());
            return;
        }
        self.scanned_paths = self.folder_paths.clone();
        self.start(
            Job::Folder(
                self.folder_paths[0].clone().into(),
                self.folder_paths[1].clone().into(),
                if self.verified {
                    Mode::Verified
                } else {
                    Mode::Quick
                },
            ),
            "Scanning folders…",
        );
    }
    fn edited(&mut self, ctx: &egui::Context) {
        self.active = self.worker.invalidate();
        self.busy = false;
        self.comparing = false;
        self.stale = true;
        self.search_from = 0;
        self.debounce = Some(Instant::now());
        self.recovery_due = Some(Instant::now());
        ctx.request_repaint_after(Duration::from_millis(150));
    }
    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.worker.events.try_recv() {
            match event {
                Event::Progress(id, n) if id == self.active => {
                    self.status = format!("Scanning… {n} entries processed")
                }
                Event::Done(id, elapsed, result) if id == self.active => {
                    self.busy = false;
                    self.comparing = false;
                    self.last_job_ms = elapsed.as_secs_f64() * 1000.0;
                    match result {
                        Ok(Data::Loaded(a, b, comparison)) => {
                            self.docs = [*a, *b];
                            self.panes = Default::default();
                            self.text_mode = false;
                            self.comparison = Some(*comparison);
                            self.stale = false;
                            self.selected = None;
                            self.scroll_to = Some(0);
                            self.search_from = 0;
                            self.disk_changed = None;
                            self.watcher
                                .watch(self.docs.iter().filter_map(|d| d.path.clone()).collect());
                            self.recovery_due = Some(Instant::now());
                            self.settings.recent.retain(|pair| pair != &self.paths);
                            self.settings.recent.insert(0, self.paths.clone());
                            self.settings.recent.truncate(8);
                            self.status = format!("Compared in {:.1} ms", self.last_job_ms);
                        }
                        Ok(Data::Compared(comparison)) => {
                            self.comparison = Some(*comparison);
                            self.stale = false;
                            self.selected = None;
                            self.status = format!("Updated in {:.1} ms", self.last_job_ms);
                        }
                        Ok(Data::Folder(entries)) => {
                            self.folders = entries;
                            self.filter_folders();
                            self.status = format!("Scanned in {:.1} ms", self.last_job_ms);
                        }
                        Ok(Data::Merged(merge, encoding)) => {
                            self.merge_encoding = encoding;
                            self.merge_unresolved = merge.unresolved();
                            self.merge_conflicts = merge
                                .parts
                                .iter()
                                .enumerate()
                                .filter_map(|(n, p)| {
                                    matches!(p, Part::Conflict { .. }).then_some(n)
                                })
                                .collect();
                            self.status = format!("Merge ready in {:.1} ms", self.last_job_ms);
                            self.merge = Some(merge);
                            self.merge_output = None;
                            self.output_manual = false;
                            self.merge_dirty = false;
                        }
                        Ok(Data::Search(found)) => {
                            if let Some(byte) = found {
                                self.search_from = byte + self.search.len();
                                if let Some(diff) = &self.comparison {
                                    let lines = if self.side == 0 {
                                        &diff.left
                                    } else {
                                        &diff.right
                                    };
                                    let line =
                                        lines.text[..byte].bytes().filter(|b| *b == b'\n').count();
                                    // Binary search the monotonic aligned line positions, treating gaps as the next line.
                                    let mut low = 0;
                                    let mut high = diff.rows;
                                    while low < high {
                                        let mid = (low + high) / 2;
                                        let mut probe = mid;
                                        let n = loop {
                                            if probe >= diff.rows {
                                                break usize::MAX;
                                            }
                                            let row = diff.row(probe).unwrap();
                                            if let Some(n) =
                                                if self.side == 0 { row.left } else { row.right }
                                            {
                                                break n;
                                            }
                                            probe += 1;
                                        };
                                        if n < line {
                                            low = mid + 1;
                                        } else {
                                            high = mid;
                                        }
                                    }
                                    self.selected_row = low;
                                    self.scroll_to = Some(low);
                                }
                                self.status = format!("Match at byte {byte}");
                            } else {
                                self.status = "No matches".into();
                                self.search_from = 0;
                            }
                        }
                        Ok(Data::Saved(document)) => {
                            if let Some(side) = self.saving.take() {
                                if side < 2 {
                                    self.paths[side] = document
                                        .path
                                        .as_ref()
                                        .map(|p| p.display().to_string())
                                        .unwrap_or_default();
                                    self.docs[side] = *document;
                                } else {
                                    self.merge_output = Some(*document);
                                    self.merge_dirty = false;
                                }
                            }
                            self.status = "Saved successfully".into();
                            if self.stale {
                                self.debounce = Some(Instant::now());
                                ctx.request_repaint_after(Duration::from_millis(150));
                            }
                            self.disk_changed = None;
                            self.watcher
                                .watch(self.docs.iter().filter_map(|d| d.path.clone()).collect());
                            self.recovery_due = Some(Instant::now());
                        }
                        Ok(Data::Restored(documents)) => {
                            for (side, document) in documents {
                                if side < 2 {
                                    self.docs[side] = *document;
                                    self.paths[side] = self.docs[side]
                                        .path
                                        .as_ref()
                                        .map(|p| p.display().to_string())
                                        .unwrap_or_default();
                                } else {
                                    self.merge = Some(Merge { parts: Vec::new() });
                                    self.merge_conflicts.clear();
                                    self.merge_unresolved = 0;
                                    self.merge_output = Some(*document);
                                }
                            }
                            self.edited(ctx);
                            self.status = "Snapshot restored. Save to keep it; the original recovery journal is retained.".into();
                        }
                        Err(error) => {
                            self.error = Some(error);
                            self.status = "Operation failed".into();
                            self.saving = None;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    fn filter_folders(&mut self) {
        let query = self.folder_filter.to_lowercase();
        self.folder_visible = self
            .folders
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                (!self.hide_equal || !matches!(entry.status, Status::Equal | Status::Symlink))
                    && (query.is_empty()
                        || entry
                            .relative
                            .to_string_lossy()
                            .to_lowercase()
                            .contains(&query))
            })
            .map(|(index, _)| index)
            .collect();
    }
    fn save(&mut self, side: usize, save_as: bool) {
        if self.saving.is_some() || (self.busy && !self.comparing) {
            return;
        }
        let document = if side < 2 {
            &self.docs[side]
        } else {
            let Some(d) = &self.merge_output else {
                return;
            };
            d
        };
        let path = if save_as || document.path.is_none() {
            let Some(path) = rfd::FileDialog::new()
                .set_title("Save comparison result")
                .save_file()
            else {
                return;
            };
            Some(path)
        } else {
            None
        };
        self.debounce = None;
        self.saving = Some(side);
        self.start(Job::Save(Box::new(document.clone()), path), "Saving…");
    }
    fn navigate(&mut self, forward: bool) {
        if self.stale {
            return;
        }
        let Some(diff) = &self.comparison else {
            return;
        };
        if diff.hunks.is_empty() {
            return;
        }
        let next = match self.selected {
            Some(n) if forward => (n + 1) % diff.hunks.len(),
            Some(n) => (n + diff.hunks.len() - 1) % diff.hunks.len(),
            None if forward => 0,
            None => diff.hunks.len() - 1,
        };
        self.selected = Some(next);
        self.scroll_to = diff.hunk_row(next);
        self.selected_row = self.scroll_to.unwrap_or(0);
        let hunk = &diff.hunks[next];
        let line = if self.side == 0 {
            hunk.left.start
        } else {
            hunk.right.start
        };
        let byte = self.docs[self.side]
            .text
            .line_to_byte(line.min(self.docs[self.side].text.len_lines() - 1));
        self.panes[self.side]
            .editor
            .set_cursor(&self.docs[self.side].text, byte, false);
        self.panes[self.side].reveal = true;
    }
    fn copy_hunk(&mut self, left_to_right: bool, ctx: &egui::Context) {
        if self.stale || self.busy {
            return;
        }
        let (Some(diff), Some(index)) = (&self.comparison, self.selected) else {
            return;
        };
        let Some(hunk) = diff.hunks.get(index) else {
            return;
        };
        let (target, source, range, side) = if left_to_right {
            (&diff.right, &diff.left, hunk.right.clone(), 1)
        } else {
            (&diff.left, &diff.right, hunk.left.clone(), 0)
        };
        let replacement = source
            .slice(if left_to_right {
                hunk.left.clone()
            } else {
                hunk.right.clone()
            })
            .to_owned();
        match self.docs[side].replace_bytes(
            target.offset(range.start)..target.offset(range.end),
            &replacement,
        ) {
            Ok(()) => self.edited(ctx),
            Err(e) => self.error = Some(e),
        }
    }

    fn search_next(&mut self) {
        if self.search.is_empty() || self.stale || self.busy {
            return;
        }
        if let Some(diff) = &self.comparison {
            let text = if self.side == 0 {
                diff.left.text.clone()
            } else {
                diff.right.text.clone()
            };
            self.start(
                Job::Search(text, self.search.clone(), self.search_from),
                "Searching…",
            );
        }
    }
    fn header(&mut self, ctx: &egui::Context) {
        let colors = Palette::new(self.settings.light);
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(if self.settings.light {
                        Color32::WHITE
                    } else {
                        colors.panel
                    })
                    .inner_margin(16.0),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.image((self.logo.id(), Vec2::splat(28.0)));
                    ui.label(RichText::new("FlyDiff").size(25.0).strong());
                    ui.add_space(25.0);
                    ui.selectable_value(&mut self.tab, Tab::Files, "Files");
                    ui.selectable_value(&mut self.tab, Tab::Folders, "Folders");
                    ui.selectable_value(&mut self.tab, Tab::Merge, "Three-way merge");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(if self.settings.light { "Dark" } else { "Light" })
                            .clicked()
                        {
                            self.settings.light = !self.settings.light;
                            style(ctx, self.settings.light);
                        }
                        ui.menu_button("Settings", |ui| {
                            ui.label("Text size");
                            ui.add(
                                egui::Slider::new(&mut self.font_size, 11.0..=19.0).suffix(" px"),
                            );
                            ui.separator();
                            ui.label("F7 / Shift+F7: next / previous change");
                            ui.label("Ctrl+S: save selected pane");
                            ui.label("Ctrl+Z / Ctrl+Shift+Z: undo / redo");
                            ui.label("Click a pane to type or paste; drag to select text");
                        });
                    });
                });
            });
    }
    fn files(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let colors = Palette::new(self.settings.light);
        self.selector = selection_panel(ui, |ui| {
            ui.columns(2, |columns| {
                for (side, column) in columns.iter_mut().enumerate() {
                    if path_input(
                        column,
                        if side == 0 {
                            "Left file or pasted text"
                        } else {
                            "Right file or pasted text"
                        },
                        &mut self.paths[side],
                        SourceKind::Variant,
                    ) {
                        self.text_mode = false;
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Compare").clicked() {
                    if self.text_mode {
                        self.debounce = Some(Instant::now() - Duration::from_secs(1));
                        ctx.request_repaint();
                    } else {
                        self.request(Action::LoadFiles);
                    }
                }
                ui.menu_button("Sources", |ui| {
                    if ui.button("New text comparison").clicked() {
                        self.request(Action::NewText);
                        ui.close();
                    }
                    if ui.button("Load selected files").clicked() {
                        self.request(Action::LoadFiles);
                        ui.close();
                    }
                    ui.menu_button("Recent", |ui| {
                        for pair in self.settings.recent.clone() {
                            if ui
                                .button(format!(
                                    "{} vs {}",
                                    short_name(&pair[0]),
                                    short_name(&pair[1])
                                ))
                                .clicked()
                            {
                                self.paths = pair;
                                self.request(Action::LoadFiles);
                                ui.close();
                            }
                        }
                    });
                });
                ui.add_enabled_ui(!self.stale, |ui| {
                    if ui.button("Previous").clicked() {
                        self.navigate(false);
                    }
                    if ui.button("Next").clicked() {
                        self.navigate(true);
                    }
                });
                ui.add_enabled_ui(!self.stale && self.selected.is_some(), |ui| {
                    if ui
                        .button("< Copy")
                        .on_hover_text("Copy the selected change from right to left")
                        .clicked()
                    {
                        self.copy_hunk(false, ctx);
                    }
                    if ui
                        .button("Copy >")
                        .on_hover_text("Copy the selected change from left to right")
                        .clicked()
                    {
                        self.copy_hunk(true, ctx);
                    }
                });
                let previous = self.options;
                let options = |ui: &mut egui::Ui, options: &mut Options| {
                    ui.checkbox(&mut options.ignore_whitespace, "Ignore whitespace");
                    ui.checkbox(&mut options.ignore_line_endings, "Ignore EOL");
                    ui.checkbox(&mut options.ignore_case, "Ignore case");
                };
                if ui.available_width() > 1000.0 {
                    options(ui, &mut self.options);
                } else {
                    ui.menu_button("Options", |ui| options(ui, &mut self.options));
                }
                if self.options != previous {
                    self.edited(ctx);
                }
                ui.separator();
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
                        .vertical_align(egui::Align::Center)
                        .desired_width(130.0)
                        .hint_text("Find literal text…"),
                );
                if response.changed() {
                    self.search_from = 0;
                }
                if ui.button("Find next").clicked()
                    || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    self.search_next();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button("Document", |ui| {
                        if ui.button("Save").clicked() {
                            self.save(self.side, false);
                            ui.close();
                        }
                        if ui.button("Save as…").clicked() {
                            self.save(self.side, true);
                            ui.close();
                        }
                        if ui.button("Undo").clicked() {
                            self.history(false, ctx);
                            ui.close();
                        }
                        if ui.button("Redo").clicked() {
                            self.history(true, ctx);
                            ui.close();
                        }
                    });
                    egui::ComboBox::from_id_salt("active-pane")
                        .width(90.0)
                        .selected_text(if self.side == 0 {
                            "Left pane"
                        } else {
                            "Right pane"
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.side, 0, "Left pane");
                            ui.selectable_value(&mut self.side, 1, "Right pane");
                        });
                });
            });
        });
        let diff = self.comparison.as_ref().filter(|_| !self.stale);
        let available = ui.available_rect_before_wrap();
        let overview = Rect::from_min_max(
            Pos2::new(available.right() - 9.0, available.top()),
            available.max,
        );
        ui.painter().rect_filled(overview, 2.0, colors.alternate);
        if let Some(diff) = diff {
            for (bin, changed) in diff.overview.iter().enumerate() {
                if *changed {
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            Pos2::new(
                                overview.left(),
                                overview.top() + bin as f32 / 256.0 * overview.height(),
                            ),
                            Vec2::new(9.0, (overview.height() / 256.0).max(2.0)),
                        ),
                        0.0,
                        colors.accent,
                    );
                }
            }
            let response = ui.interact(
                overview,
                ui.id().with("change-overview"),
                Sense::click_and_drag(),
            );
            if (response.clicked() || response.dragged())
                && let Some(pointer) = response.interact_pointer_pos()
            {
                self.scroll_to = Some(
                    (((pointer.y - overview.top()) / overview.height()).clamp(0.0, 1.0)
                        * diff.rows as f32) as usize,
                );
            }
        }
        ui.set_max_width((available.width() - 16.0).max(1.0));
        let auto_scroll = self
            .smoke
            .as_ref()
            .filter(|s| s.ready_frames > 10)
            .and_then(|s| {
                diff.filter(|d| d.rows > 100)
                    .map(|d| (s.ready_frames * 701) % d.rows)
            });
        let output = pane::show(
            ui,
            &mut self.docs,
            &mut self.panes,
            diff,
            pane::Config {
                id: "comparison",
                font_size: self.font_size,
                colors,
                scroll: self.scroll_to.take(),
                auto_scroll,
            },
        );
        self.visible_rows = output.visible_rows;
        if let Some(side) = output.side {
            self.side = side;
        }
        if let Some(row) = output.row {
            self.selected_row = row;
            self.selected = output.hunk;
        }
        if output.changed {
            self.edited(ctx);
        }
        if let Some(error) = output.error {
            self.error = Some(error);
        }
        if let Some(forward) = output.navigate {
            self.navigate(forward);
        }
        if output.save {
            self.save(self.side, false);
        }
    }
    fn folders(&mut self, ui: &mut egui::Ui) {
        let colors = Palette::new(self.settings.light);
        self.selector = selection_panel(ui, |ui| {
            ui.columns(2, |columns| {
                for (side, column) in columns.iter_mut().enumerate() {
                    path_input(
                        column,
                        if side == 0 {
                            "Left folder"
                        } else {
                            "Right folder"
                        },
                        &mut self.folder_paths[side],
                        SourceKind::Folder,
                    );
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Compare folders").clicked() { self.scan_folders(); }
                ui.checkbox(&mut self.verified, "Verify file contents").on_hover_text("When disabled, matching size and time are explicitly marked unverified.");
                let filter = ui.checkbox(&mut self.hide_equal, "Hide identical").changed();
                let query = ui.add(egui::TextEdit::singleline(&mut self.folder_filter)
                    .min_size(Vec2::new(0.0, CONTROL_HEIGHT)).vertical_align(egui::Align::Center)
                    .hint_text("Filter paths…").desired_width(240.0)).changed();
                if filter || query { self.filter_folders(); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("Scan info").on_hover_text("Respects .gitignore and .ignore. Does not follow symlinks. Double-click a common text file to compare it.");
                });
            });
        });
        let mut open = None;
        egui::ScrollArea::vertical()
            .id_salt("folders")
            .auto_shrink([false, false])
            .show_rows(ui, 28.0, self.folder_visible.len(), |ui, rows| {
                self.visible_rows = rows.len();
                for index in rows {
                    let entry = &self.folders[self.folder_visible[index]];
                    ui.horizontal(|ui| {
                        let color = match entry.status {
                            Status::Equal | Status::Symlink => colors.accent,
                            Status::Error => colors.error,
                            Status::Modified => colors.warning,
                            _ => colors.muted,
                        };
                        ui.add_sized(
                            [240.0, 26.0],
                            egui::Label::new(RichText::new(entry.status.label()).color(color)),
                        );
                        let response = ui.add_sized(
                            [ui.available_width(), 26.0],
                            egui::Button::new(entry.relative.to_string_lossy()).frame(false),
                        );
                        if response.double_clicked()
                            && matches!(
                                entry.status,
                                Status::Equal | Status::Modified | Status::Unverified
                            )
                        {
                            open = Some(entry.relative.clone());
                        }
                        if !entry.detail.is_empty() {
                            response.on_hover_text(&entry.detail);
                        }
                    });
                }
            });
        if let Some(relative) = open {
            self.paths = [
                PathBuf::from(&self.scanned_paths[0])
                    .join(&relative)
                    .display()
                    .to_string(),
                PathBuf::from(&self.scanned_paths[1])
                    .join(&relative)
                    .display()
                    .to_string(),
            ];
            self.tab = Tab::Files;
            self.request(Action::LoadFiles);
        }
    }
    fn merge_view(&mut self, ui: &mut egui::Ui) {
        let colors = Palette::new(self.settings.light);
        let protect_output =
            self.output_manual && self.merge_output.as_ref().is_some_and(Document::dirty);
        let mut generate = false;
        self.selector = selection_panel(ui, |ui| {
            ui.columns(3, |columns| {
                for (side, column) in columns.iter_mut().enumerate() {
                    path_input(
                        column,
                        ["Base / common ancestor", "Local", "Remote"][side],
                        &mut self.merge_paths[side],
                        SourceKind::File,
                    );
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Compute merge").clicked() {
                    self.request(Action::LoadMerge);
                }
                ui.label("Output");
                let output_width = (ui.available_width() - 320.0).clamp(180.0, 700.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.output_path)
                        .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
                        .vertical_align(egui::Align::Center)
                        .desired_width(output_width)
                        .hint_text("Choose a destination when saving…"),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            self.merge_output.is_some(),
                            egui::Button::new("Save output…"),
                        )
                        .clicked()
                    {
                        self.save_output();
                    }
                    generate = ui
                        .add_enabled(
                            self.merge.is_some() && self.merge_unresolved == 0 && !protect_output,
                            egui::Button::new("Generate output"),
                        )
                        .clicked();
                });
            });
        });
        let Some(merge) = &mut self.merge else {
            ui.add_space(40.0);
            ui.label("Independent changes merge automatically. Resolve overlapping changes below.");
            return;
        };
        let mut changed = false;
        let mut resolved_delta: isize = 0;
        egui::ScrollArea::vertical()
            .id_salt("merge-conflicts")
            .max_height(ui.available_height() * 0.65)
            .show_rows(ui, 180.0, self.merge_conflicts.len(), |ui, rows| {
                self.visible_rows = rows.len();
                for number in rows {
                    let part = &mut merge.parts[self.merge_conflicts[number]];
                    if let Part::Conflict {
                        base,
                        local,
                        remote,
                        choice,
                    } = part
                    {
                        let previous = *choice;
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 180.0),
                            Sense::hover(),
                        );
                        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                            ui.label(
                                RichText::new(format!("Conflict {} · {choice:?}", number + 1))
                                    .strong(),
                            );
                            ui.horizontal(|ui| {
                                for (label, value) in [
                                    ("Keep local", Choice::Local),
                                    ("Keep remote", Choice::Remote),
                                    ("Keep both", Choice::Both),
                                    ("Keep base", Choice::Base),
                                    ("Unresolve", Choice::Unresolved),
                                ] {
                                    ui.add_enabled_ui(!protect_output, |ui| {
                                        changed |=
                                            ui.selectable_value(choice, value, label).changed();
                                    });
                                }
                            });
                            ui.columns(3, |columns| {
                                for (column, (label, text)) in columns.iter_mut().zip([
                                    ("BASE", base.as_str()),
                                    ("LOCAL", local.as_str()),
                                    ("REMOTE", remote.as_str()),
                                ]) {
                                    column.label(RichText::new(label).small().color(colors.muted));
                                    column.label(
                                        RichText::new(
                                            text.lines()
                                                .take(5)
                                                .map(|line| {
                                                    line.chars().take(100).collect::<String>()
                                                })
                                                .collect::<Vec<_>>()
                                                .join("\n"),
                                        )
                                        .monospace(),
                                    );
                                    if text.lines().take(6).count() > 5
                                        || text.chars().take(501).count() > 500
                                    {
                                        column.small(
                                            "Preview truncated; output retains all content.",
                                        );
                                    }
                                }
                            });
                        });
                        if previous == Choice::Unresolved && *choice != Choice::Unresolved {
                            resolved_delta -= 1;
                        }
                        if previous != Choice::Unresolved && *choice == Choice::Unresolved {
                            resolved_delta += 1;
                        }
                    }
                }
            });
        if changed {
            self.merge_unresolved = self
                .merge_unresolved
                .checked_add_signed(resolved_delta)
                .expect("conflict count");
            self.merge_output = None;
            self.merge_dirty = true;
        }
        if generate {
            self.output_manual = false;
            self.output_pane = Pane::default();
            self.merge_output = Some(Document::new(&merge.output()));
            // Mark generated output unsaved without mutating its content.
            if let Some(output) = &mut self.merge_output {
                output.mark_unsaved();
                output.encoding = self.merge_encoding;
            }
            self.recovery_due = Some(Instant::now());
        }
        if self.merge_output.is_some() {
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Output · edit directly below");
                if protect_output {
                    ui.label("Save output edits before changing conflict choices.");
                }
            });
            let ctx = ui.ctx().clone();
            let output = pane::show(
                ui,
                std::slice::from_mut(self.merge_output.as_mut().unwrap()),
                std::slice::from_mut(&mut self.output_pane),
                None,
                pane::Config {
                    id: "merge-output",
                    font_size: self.font_size,
                    colors: Palette::new(self.settings.light),
                    scroll: None,
                    auto_scroll: None,
                },
            );
            if output.changed {
                self.output_manual = true;
                self.recovery_due = Some(Instant::now());
                ctx.request_repaint_after(Duration::from_millis(750));
            }
            if let Some(error) = output.error {
                self.error = Some(error);
            }
            if output.save {
                self.save_output();
            }
        }
    }
    fn save_output(&mut self) {
        if self.output_path.trim().is_empty() {
            self.save(2, false);
        } else {
            let path = PathBuf::from(&self.output_path);
            if self.merge_output.as_ref().and_then(|d| d.path.as_ref()) == Some(&path) {
                self.save(2, false);
            } else if (!path.exists()
                || rfd::MessageDialog::new()
                    .set_title("Replace merge output?")
                    .set_description(format!(
                        "Replace {} with the resolved merge?",
                        path.display()
                    ))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show()
                    == rfd::MessageDialogResult::Yes)
                && let Some(document) = &self.merge_output
            {
                let document = document.clone();
                self.saving = Some(2);
                self.start(
                    Job::Save(Box::new(document), Some(path)),
                    "Saving merged output…",
                );
            }
        }
    }

    fn history(&mut self, redo: bool, ctx: &egui::Context) {
        if self.tab == Tab::Merge {
            if let Some(output) = &mut self.merge_output
                && self.output_pane.editor.undo(output, redo)
            {
                self.output_pane.reveal = true;
                self.output_manual = true;
                self.recovery_due = Some(Instant::now());
                ctx.request_repaint_after(Duration::from_millis(750));
            }
        } else if self.tab == Tab::Files
            && self.panes[self.side]
                .editor
                .undo(&mut self.docs[self.side], redo)
        {
            self.panes[self.side].reveal = true;
            self.edited(ctx);
        }
    }
    fn confirmation(&mut self, ctx: &egui::Context) {
        let Some(action) = self.confirm else {
            return;
        };
        egui::Window::new("Unsaved changes")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("You have unsaved edits. Save them before continuing, or discard them.");
                ui.horizontal(|ui| {
                    if ui.button("Keep editing").clicked() {
                        self.confirm = None;
                    }
                    if ui.button("Discard and continue").clicked() {
                        self.confirm = None;
                        self.perform(action);
                    }
                });
            });
    }
    fn summary(&self) -> String {
        match self.tab {
            Tab::Files if self.stale => "Updating differences…".into(),
            Tab::Files => self
                .comparison
                .as_ref()
                .map(|d| format!("{} changes", d.hunks.len()))
                .unwrap_or_else(|| {
                    "Type or paste in either pane · Ctrl+A selects that variant".into()
                }),
            Tab::Folders => format!(
                "{} shown / {} entries",
                self.folder_visible.len(),
                self.folders.len()
            ),
            Tab::Merge => format!("{} unresolved conflicts", self.merge_unresolved),
        }
    }
    fn horizontal_control(&mut self, ui: &mut egui::Ui) {
        ui.label("Horizontal");
        let max = self
            .comparison
            .as_ref()
            .filter(|_| !self.stale)
            .map(|d| d.left.max_line_bytes.max(d.right.max_line_bytes))
            .unwrap_or_else(|| {
                self.docs
                    .iter()
                    .map(|d| d.text.len_bytes())
                    .max()
                    .unwrap_or(1)
            })
            .max(1) as f32;
        ui.spacing_mut().slider_width = 100.0;
        if ui
            .add(egui::Slider::new(&mut self.horizontal, 0.0..=max).show_value(false))
            .on_hover_text("Scroll the comparison panes horizontally")
            .changed()
        {
            for pane in &mut self.panes {
                pane.horizontal = self.horizontal as usize;
            }
        }
    }
    fn smoke_tick(&mut self, ctx: &egui::Context, elapsed: Duration) {
        let Some(smoke) = &mut self.smoke else {
            return;
        };
        if smoke.first_frame_ms.is_none() {
            smoke.first_frame_ms = Some(self.launched.elapsed().as_secs_f64() * 1000.0);
        }
        smoke.max_visible = smoke.max_visible.max(self.visible_rows);
        if smoke.edit && smoke.edit_samples.len() < smoke.edit_steps {
            smoke.edit_samples.push(elapsed.as_secs_f64() * 1000.0);
            let lengths = [self.docs[0].text.len_bytes(), self.docs[1].text.len_bytes()];
            if smoke.expected_bytes != Some(lengths) {
                self.error =
                    Some("Inline editing smoke did not apply input to the expected pane.".into());
            }
        }
        if smoke.idle && smoke.ready_frames >= 12 {
            let idle_at = smoke.idle_at.get_or_insert_with(Instant::now);
            let ready_path = smoke.path.with_extension("ready");
            if !ready_path.exists() {
                let _ = std::fs::write(ready_path, b"ready");
            }
            if idle_at.elapsed() < Duration::from_secs(15) {
                ctx.request_repaint_after(
                    Duration::from_secs(15).saturating_sub(idle_at.elapsed()),
                );
                return;
            }
        }
        if !self.busy && self.debounce.is_none() {
            smoke.ready_frames += 1;
            if smoke.ready_frames > 10 {
                smoke.samples.push(elapsed.as_secs_f64() * 1000.0);
                smoke.max_visible = smoke.max_visible.max(self.visible_rows);
            }
        }
        if smoke.samples.len() >= smoke.frames
            || smoke.start.elapsed().as_secs() > 90
            || smoke
                .idle_at
                .is_some_and(|at| at.elapsed() >= Duration::from_secs(15))
        {
            let mut samples = smoke.samples.clone();
            samples.sort_by(f64::total_cmp);
            let percentile = |p: f64| {
                samples
                    .get(((samples.len().saturating_sub(1)) as f64 * p) as usize)
                    .copied()
                    .unwrap_or(0.0)
            };
            let mut edit_samples = smoke.edit_samples.clone();
            let paste_samples = edit_samples.iter().take(2).copied().collect::<Vec<_>>();
            edit_samples.sort_by(f64::total_cmp);
            let edit_p95 = edit_samples
                .get((edit_samples.len().saturating_sub(1) as f64 * 0.95) as usize)
                .copied();
            let verified = smoke.edit_steps == 240
                && !self.stale
                && self.comparison.as_ref().is_some_and(|d| {
                    d.left.text.len() == self.docs[0].text.len_bytes()
                        && d.right.text.len() == self.docs[1].text.len_bytes()
                })
                && self.docs.iter().enumerate().all(|(side, d)| {
                    let tail = d.text.len_chars().saturating_sub(119);
                    d.text
                        .slice(tail..)
                        .chars()
                        .all(|c| c == if side == 0 { 'x' } else { 'y' })
                });
            let report = serde_json::json!({"schema":1,"selector_height":self.selector.rect.height(),"selector_bottom":self.selector.rect.bottom(),"selector_overflow":self.selector.used.bottom()>self.selector.rect.bottom()+0.5 || self.selector.used.right()>self.selector.rect.right()+0.5,"first_frame_ms":smoke.first_frame_ms,"frame_p50_ms":percentile(0.50),"frame_p95_ms":percentile(0.95),"frame_max_ms":percentile(1.0),"frames":samples.len(),"last_job_ms":self.last_job_ms,"rows":self.comparison.as_ref().map(|d| d.rows).unwrap_or(0),"max_visible_rows":smoke.max_visible,"error":self.error,"timed_out":!smoke.idle && smoke.samples.len()<smoke.frames,"renderer":"glow","version":env!("CARGO_PKG_VERSION"),"view":match self.tab { Tab::Files=>"files",Tab::Folders=>"folders",Tab::Merge=>"merge" },"conflicts":self.merge_conflicts.len(),"light":self.settings.light,"edit_events":smoke.edit_steps,"edit_verified":verified,"edit_frame_p95_ms":edit_p95,"edit_frame_max_ms":edit_samples.last(),"paste_frame_ms":paste_samples});
            if let Some(parent) = smoke.path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(bytes) = serde_json::to_vec_pretty(&report) {
                let _ = std::fs::write(&smoke.path, bytes);
            }
            self.allow_quit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.request_repaint();
        }
    }
}

impl App {
    fn render(&mut self, ctx: &egui::Context) {
        let colors = Palette::new(self.settings.light);
        let frame_start = Instant::now();
        self.poll(ctx);
        if self
            .smoke
            .as_ref()
            .is_some_and(|s| s.edit && s.edit_steps == 120)
        {
            self.start(
                Job::Compare(
                    self.docs[0].text.clone(),
                    self.docs[1].text.clone(),
                    self.options,
                ),
                "Testing edits during comparison…",
            );
        }
        if let Some(smoke) = &mut self.smoke
            && smoke.edit
            && smoke.edit_steps < 240
            && (!self.busy || self.comparing)
        {
            let side = smoke.edit_steps % 2;
            let event = if smoke.edit_steps < 2 {
                let text = if self.docs[side].text.len_bytes() == 0 {
                    format!(
                        "// Pasted {} variant\n{}",
                        if side == 0 { "left" } else { "right" },
                        "let value = 42; // compare and edit directly in this pane\n"
                            .repeat(18_000)
                    )
                } else {
                    "\n// Pasted directly into the comparison pane\n".into()
                };
                egui::Event::Paste(text)
            } else {
                egui::Event::Text(if side == 0 { "x" } else { "y" }.into())
            };
            let length = match &event {
                egui::Event::Paste(s) | egui::Event::Text(s) => s.len(),
                _ => unreachable!(),
            };
            let expected = smoke
                .expected_bytes
                .get_or_insert([self.docs[0].text.len_bytes(), self.docs[1].text.len_bytes()]);
            expected[side] += length;
            let end = self.docs[side].text.len_bytes();
            self.panes[side]
                .editor
                .set_cursor(&self.docs[side].text, end, false);
            self.panes[side].reveal = true;
            self.panes[side].focus = true;
            ctx.input_mut(|i| i.events.push(event));
            smoke.edit_steps += 1;
        }
        if let Some(recovery) = &self.recovery {
            while let Ok(error) = recovery.errors.try_recv() {
                self.error = Some(format!(
                    "Recovery snapshot could not be saved: {error}. Save your edits to a file."
                ));
            }
        }
        while let Ok(path) = self.watcher.events.try_recv() {
            self.disk_changed = Some(format!(
                "Changed on disk: {}. Compare again to reload; unsaved edits are protected.",
                path.display()
            ));
        }
        if let Some(due) = self.recovery_due {
            if due.elapsed() >= Duration::from_millis(750) {
                self.recovery_due = None;
                if self.smoke.is_none() {
                    let mut snapshots = self
                        .docs
                        .iter()
                        .enumerate()
                        .filter(|(_, d)| d.dirty())
                        .map(|(n, d)| (n, d.recovery()))
                        .collect::<Vec<_>>();
                    if let Some(output) = &self.merge_output
                        && output.dirty()
                    {
                        snapshots.push((2, output.recovery()));
                    }
                    if self.recovery.is_none() && !snapshots.is_empty() {
                        let wake_ctx = ctx.clone();
                        self.recovery = Some(Recovery::with_wake(
                            settings_path()
                                .with_file_name(format!("recovery-{}.json", std::process::id())),
                            Arc::new(move || wake_ctx.request_repaint()),
                        ));
                    }
                    if let Some(recovery) = &self.recovery {
                        recovery.update(snapshots);
                    }
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(750).saturating_sub(due.elapsed()));
            }
        }
        if let Some(smoke) = &self.smoke {
            for event in ctx.input(|i| i.events.clone()) {
                if let egui::Event::Screenshot { image, .. } = event {
                    let path = smoke.path.with_extension("png");
                    let _ = (|| -> Result<(), Box<dyn std::error::Error>> {
                        let file = std::fs::File::create(path)?;
                        let mut encoder = png::Encoder::new(
                            std::io::BufWriter::new(file),
                            image.size[0] as u32,
                            image.size[1] as u32,
                        );
                        encoder.set_color(png::ColorType::Rgba);
                        encoder.set_depth(png::BitDepth::Eight);
                        let mut writer = encoder.write_header()?;
                        let bytes: Vec<u8> =
                            image.pixels.iter().flat_map(|p| p.to_array()).collect();
                        writer.write_image_data(&bytes)?;
                        Ok(())
                    })();
                }
            }
            if smoke.ready_frames == 8 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
        }
        if self.allow_quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if ctx.input(|i| i.viewport().close_requested())
            && (self.saving.is_some() || (self.dirty() && !self.allow_quit))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.saving.is_none() {
                self.confirm = Some(Action::Quit);
            }
        }
        if self
            .debounce
            .is_some_and(|time| time.elapsed() >= Duration::from_millis(140))
            && !self.busy
        {
            self.debounce = None;
            self.start(
                Job::Compare(
                    self.docs[0].text.clone(),
                    self.docs[1].text.clone(),
                    self.options,
                ),
                "Updating comparison…",
            );
        }
        if !ctx.wants_keyboard_input() && self.saving.is_none() && self.confirm.is_none() {
            if ctx.input(|i| i.key_pressed(egui::Key::F7)) {
                self.navigate(!ctx.input(|i| i.modifiers.shift));
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
                self.save(if self.tab == Tab::Merge { 2 } else { self.side }, false);
            }
            if ctx.input_mut(|i| {
                i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                )
            }) {
                self.history(true, ctx);
            } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
                self.history(false, ctx);
            }
        }
        if self.saving.is_none() && self.confirm.is_none() {
            let dropped = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            });
            if dropped.len() == 2 {
                self.paths = [
                    dropped[0].display().to_string(),
                    dropped[1].display().to_string(),
                ];
                self.tab = Tab::Files;
                self.request(Action::LoadFiles);
            }
        }
        self.header(ctx);
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(if self.settings.light {
                        Color32::WHITE
                    } else {
                        colors.panel
                    })
                    .inner_margin(10.0),
            )
            .show(ctx, |ui| {
                if let Some(message) = &self.disk_changed {
                    ui.colored_label(colors.warning, message);
                    ui.separator();
                }
                if !self.recovery_available.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label("Unsaved document snapshots are available from another session.");
                        if ui
                            .add_enabled(
                                !self.dirty() && !self.busy,
                                egui::Button::new("Restore snapshot"),
                            )
                            .clicked()
                            && let Some(path) = self.recovery_available.pop()
                        {
                            self.start(Job::Restore(path), "Restoring unsaved documents…");
                        }
                        if ui.button("Dismiss").clicked() {
                            self.recovery_available.clear();
                        }
                    });
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    ui.set_min_height(CONTROL_HEIGHT);
                    if self.busy {
                        ui.spinner();
                    }
                    ui.label(RichText::new(self.summary()).small().color(colors.accent));
                    if self.tab == Tab::Files && self.docs[self.side].dirty() {
                        ui.label(RichText::new("Unsaved").small().color(colors.accent));
                    }
                    let status_width = (ui.available_width() - 460.0).max(80.0);
                    ui.add_sized(
                        [status_width, CONTROL_HEIGHT],
                        egui::Label::new(RichText::new(&self.status).small().color(colors.muted))
                            .truncate(),
                    )
                    .on_hover_text(&self.status);
                    if self.busy && self.saving.is_none() && ui.small_button("Cancel").clicked() {
                        self.active = self.worker.invalidate();
                        self.busy = false;
                        self.comparing = false;
                        self.status = "Cancelled".into();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.tab == Tab::Files {
                            ui.label(
                                RichText::new(self.docs[self.side].encoding.label())
                                    .small()
                                    .color(colors.muted),
                            );
                            self.horizontal_control(ui);
                        }
                    });
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Palette::new(self.settings.light).background)
                    .inner_margin(18.0),
            )
            .show(ctx, |ui| {
                if let Some(error) = &self.error.clone() {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(colors.error, error);
                        if ui.small_button("Dismiss").clicked() {
                            self.error = None;
                        }
                    });
                    ui.separator();
                }
                ui.add_enabled_ui(
                    (!self.busy || self.comparing)
                        && self.saving.is_none()
                        && self.confirm.is_none(),
                    |ui| match self.tab {
                        Tab::Files => self.files(ui, ctx),
                        Tab::Folders => self.folders(ui),
                        Tab::Merge => self.merge_view(ui),
                    },
                );
            });
        self.confirmation(ctx);
        self.smoke_tick(ctx, frame_start.elapsed());
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render(ctx);
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.smoke.is_some() {
            return;
        }
        if !self.dirty()
            && let Some(recovery) = &self.recovery
        {
            recovery.update(Vec::new());
        }
        self.settings.font_size = Some(self.font_size);
        let path = settings_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.settings) {
            let _ = std::fs::write(path, bytes);
        }
    }
}

fn settings_path() -> PathBuf {
    if let Some(path) = std::env::var_os("FLYDIFF_CONFIG_DIR") {
        return PathBuf::from(path).join("settings.json");
    }
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(|p| PathBuf::from(p).join(".config"))
                .unwrap_or_else(|| PathBuf::from("."))
        })
        .join("FlyDiff")
        .join("settings.json")
}
fn legacy_settings_paths() -> Vec<PathBuf> {
    if std::env::var_os("FLYDIFF_CONFIG_DIR").is_some() {
        return Vec::new();
    }
    // Read existing settings and recovery journals after the product rename.
    let current = settings_path();
    let Some(root) = current.parent().and_then(|p| p.parent()) else {
        return Vec::new();
    };
    ["Bigyo", "Compat"]
        .into_iter()
        .map(|name| root.join(name).join("settings.json"))
        .collect()
}
fn load_settings(path: &std::path::Path, legacy: &[PathBuf]) -> Settings {
    std::iter::once(path)
        .chain(legacy.iter().map(PathBuf::as_path))
        .find_map(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok())
        .unwrap_or_default()
}
fn style(ctx: &egui::Context, light: bool) {
    theme::apply(ctx, light);
}

fn short_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}
const SELECTOR_HEIGHT: f32 = 88.0;
struct SelectorLayout {
    rect: Rect,
    used: Rect,
}
impl Default for SelectorLayout {
    fn default() -> Self {
        Self {
            rect: Rect::NOTHING,
            used: Rect::NOTHING,
        }
    }
}
fn selection_panel(ui: &mut egui::Ui, build: impl FnOnce(&mut egui::Ui)) -> SelectorLayout {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), SELECTOR_HEIGHT),
        Sense::hover(),
    );
    let used = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                ui.set_clip_rect(rect.intersect(ui.clip_rect()));
                build(ui);
                ui.min_rect()
            },
        )
        .inner;
    ui.separator();
    SelectorLayout { rect, used }
}
enum SourceKind {
    File,
    Folder,
    Variant,
}
fn path_input(ui: &mut egui::Ui, label: &str, value: &mut String, kind: SourceKind) -> bool {
    let colors = Palette::new(!ui.visuals().dark_mode);
    ui.label(RichText::new(label).small().color(colors.muted));
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut changed = false;
            if ui.button("Browse").clicked() {
                let dialog = rfd::FileDialog::new().set_title(label);
                let path = if matches!(kind, SourceKind::Folder) {
                    dialog.pick_folder()
                } else {
                    dialog.pick_file()
                };
                if let Some(path) = path {
                    *value = path.display().to_string();
                    changed = true;
                }
            }
            changed |= ui
                .add(
                    egui::TextEdit::singleline(value)
                        .min_size(Vec2::new(0.0, CONTROL_HEIGHT))
                        .vertical_align(egui::Align::Center)
                        .desired_width(f32::INFINITY)
                        .hint_text(match kind {
                            SourceKind::Folder => "Choose a folder…",
                            SourceKind::File => "Choose a file…",
                            SourceKind::Variant => "Choose a file, or paste in the pane below…",
                        }),
                )
                .changed();
            changed
        })
        .inner
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use flydiff::diff::{self, Lines};
    fn app() -> (App, egui::Context) {
        let ctx = egui::Context::default();
        let mut app = App::with_context(
            &ctx,
            Launch {
                smoke: Some(PathBuf::from("unused.json")),
                ..Default::default()
            },
            Instant::now(),
        );
        app.smoke = None;
        (app, ctx)
    }
    fn frame(app: &mut App, ctx: &egui::Context) {
        let output = input_frame(app, ctx, Vec::new());
        assert!(!output.shapes.is_empty());
    }
    fn input_frame(
        app: &mut App,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1240.0, 800.0))),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| app.render(ctx))
    }
    fn documents(app: &mut App, a: &str, b: &str) {
        app.docs = [Document::new(a), Document::new(b)];
        app.comparison = Some(diff::compare(
            Lines::new(a),
            Lines::new(b),
            Options::default(),
        ));
        app.stale = false;
    }
    #[test]
    fn copy_hunk_undo_and_stale_guard_work_in_app() {
        let (mut app, ctx) = app();
        documents(&mut app, "a\nleft\nc\n", "a\nright\nc\n");
        app.selected = Some(0);
        app.copy_hunk(true, &ctx);
        assert_eq!(app.docs[1].content(), "a\nleft\nc\n");
        assert!(app.stale);
        app.copy_hunk(false, &ctx);
        assert_eq!(app.docs[0].content(), "a\nleft\nc\n");
        assert!(app.docs[1].undo());
        assert_eq!(app.docs[1].content(), "a\nright\nc\n");
    }
    #[test]
    fn copy_buttons_apply_the_selected_change_in_both_directions() {
        for left_to_right in [false, true] {
            let (mut app, ctx) = app();
            documents(&mut app, "a\nleft\nc\n", "a\nright\nc\n");
            app.selected = Some(0);
            frame(&mut app, &ctx);
            let output = input_frame(&mut app, &ctx, vec![]);
            let label = if left_to_right { "Copy >" } else { "< Copy" };
            let position = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .expect("Copy button rendered");
            for pressed in [true, false] {
                input_frame(
                    &mut app,
                    &ctx,
                    vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            let expected = if left_to_right {
                "a\nleft\nc\n"
            } else {
                "a\nright\nc\n"
            };
            assert_eq!(app.docs[0].content(), expected);
            assert_eq!(app.docs[1].content(), expected);
            assert!(app.stale);
        }
    }
    #[test]
    fn dirty_documents_require_explicit_discard() {
        let (mut app, _ctx) = app();
        documents(&mut app, "a", "b");
        app.docs[0].replace_all("changed").unwrap();
        app.request(Action::LoadFiles);
        assert!(app.confirm.is_some());
        assert!(!app.busy);
        assert_eq!(app.docs[0].content(), "changed");
    }

    #[test]
    fn virtual_view_lays_out_only_visible_rows() {
        let (mut app, ctx) = app();
        let text = "unchanged\n".repeat(100_000);
        documents(&mut app, &text, &text);
        for row in [0, 50_000, 99_990] {
            app.scroll_to = Some(row);
            frame(&mut app, &ctx);
            assert!(app.visible_rows > 0 && app.visible_rows < 100);
        }
    }
    #[test]
    fn themes_remain_readable_after_system_theme_input() {
        let (mut app, ctx) = app();
        documents(&mut app, "left", "right");
        for light in [false, true, false, true] {
            app.settings.light = light;
            style(&ctx, light);
            let output = input_frame(&mut app, &ctx, vec![]);
            let palette = Palette::new(light);
            assert_eq!(ctx.style().visuals.dark_mode, !light);
            for color in [palette.background, palette.removed, palette.added] {
                assert!(
                    output
                        .shapes
                        .iter()
                        .any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == color)),
                    "Missing theme surface {color:?}"
                );
            }
            assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == "left" && t.galley.job.sections.iter().all(|s| s.format.color == palette.text))));
        }
    }
    #[test]
    fn app_allows_inline_input_during_background_comparison() {
        let (mut app, ctx) = app();
        documents(&mut app, "left needle", "right needle");
        frame(&mut app, &ctx);
        let output = input_frame(&mut app, &ctx, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == "right needle" => {
                    Some(t.pos + Vec2::new(1.0, 2.0))
                }
                _ => None,
            })
            .expect("Right editor rendered");
        for pressed in [true, false] {
            input_frame(
                &mut app,
                &ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        app.busy = true;
        app.comparing = true;
        let previous = app.active;
        input_frame(&mut app, &ctx, vec![egui::Event::Paste("PASTED\n".into())]);
        assert_eq!(app.docs[1].content(), "PASTED\nright needle");
        assert_eq!(app.docs[0].content(), "left needle");
        assert!(app.active > previous);
        assert!(app.stale && app.debounce.is_some());
        assert!(!app.busy && !app.comparing);
        assert!(app.confirm.is_none());
        assert!(app.error.is_none());
    }
    #[test]
    fn generated_merge_output_is_edited_in_its_single_pane() {
        let (mut app, ctx) = app();
        app.tab = Tab::Merge;
        app.merge = Some(Merge { parts: Vec::new() });
        app.merge_output = Some(Document::new("output needle\n"));
        frame(&mut app, &ctx);
        let output = input_frame(&mut app, &ctx, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == "output needle" => {
                    Some(t.pos + Vec2::new(1.0, 2.0))
                }
                _ => None,
            })
            .expect("Merge output editor rendered");
        for pressed in [true, false] {
            input_frame(
                &mut app,
                &ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        input_frame(&mut app, &ctx, vec![egui::Event::Text("inline ".into())]);
        assert_eq!(
            app.merge_output.as_ref().unwrap().content(),
            "inline output needle\n"
        );
        assert!(app.output_manual && app.recovery_due.is_some());
        assert!(app.merge_output.as_ref().unwrap().dirty());
        assert_eq!(app.docs[0].content(), "");
        assert!(app.confirm.is_none());
        assert!(app.error.is_none());
    }
    #[test]
    fn all_views_render_and_conflicts_are_virtualized() {
        let (mut app, ctx) = app();
        frame(&mut app, &ctx);
        app.tab = Tab::Folders;
        frame(&mut app, &ctx);
        app.tab = Tab::Merge;
        app.merge = Some(Merge {
            parts: (0..1000)
                .map(|_| Part::Conflict {
                    base: "base\n".into(),
                    local: "local\n".into(),
                    remote: "remote\n".into(),
                    choice: Choice::Unresolved,
                })
                .collect(),
        });
        app.merge_conflicts = (0..1000).collect();
        app.merge_unresolved = 1000;
        frame(&mut app, &ctx);
        assert!(app.visible_rows < 10);
    }
    #[test]
    fn every_selector_uses_the_same_two_row_height_at_desktop_widths() {
        let (mut app, ctx) = app();
        documents(&mut app, "same", "same");
        for width in [1100.0, 1240.0, 1366.0, 1920.0] {
            for light in [false, true] {
                app.settings.light = light;
                style(&ctx, light);
                let mut bottom = None;
                for (tab, text_mode) in [
                    (Tab::Files, false),
                    (Tab::Files, true),
                    (Tab::Folders, false),
                    (Tab::Merge, false),
                ] {
                    app.tab = tab;
                    app.text_mode = text_mode;
                    let _ = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(width, 900.0),
                            )),
                            ..Default::default()
                        },
                        |ctx| app.render(ctx),
                    );
                    assert_eq!(app.selector.rect.height(), SELECTOR_HEIGHT);
                    assert!(
                        app.selector.used.bottom() <= app.selector.rect.bottom() + 0.5,
                        "Selector exceeded its height at {width}: {:?} / {:?}",
                        app.selector.used,
                        app.selector.rect
                    );
                    assert!(
                        app.selector.used.right() <= app.selector.rect.right() + 0.5,
                        "Selector exceeded its width at {width}: {:?} / {:?}",
                        app.selector.used,
                        app.selector.rect
                    );
                    let expected = *bottom.get_or_insert(app.selector.rect.bottom());
                    assert_eq!(app.selector.rect.bottom(), expected);
                }
            }
        }
    }
    #[test]
    fn change_counts_use_the_bottom_status_bar() {
        let (mut app, ctx) = app();
        documents(&mut app, "same", "same");
        let output = input_frame(&mut app, &ctx, vec![]);
        let positions: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == "0 changes" => Some(t.pos.y),
                _ => None,
            })
            .collect();
        assert_eq!(positions.len(), 1);
        assert!(positions[0] > 720.0);
    }
    #[test]
    fn renamed_settings_preserve_legacy_preferences_and_prefer_flydiff() {
        let directory = tempfile::tempdir().unwrap();
        let old = directory.path().join("old-settings.json");
        let new = directory.path().join("new-settings.json");
        std::fs::write(&old, br#"{"light":true,"font_size":17.0}"#).unwrap();
        let earlier = directory.path().join("earlier-settings.json");
        std::fs::write(&earlier, br#"{"light":false,"font_size":15.0}"#).unwrap();
        let legacy = [old, earlier];
        assert!(load_settings(&new, &legacy).light);
        assert_eq!(load_settings(&new, &legacy).font_size, Some(17.0));
        std::fs::write(&new, br#"{"light":false,"font_size":13.0}"#).unwrap();
        assert!(!load_settings(&new, &legacy).light);
        assert_eq!(load_settings(&new, &legacy).font_size, Some(13.0));
    }
}
