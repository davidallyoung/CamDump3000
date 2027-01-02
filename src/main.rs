#![cfg_attr(windows, windows_subsystem = "windows")]

use anyhow::{Context, Result};
use camdump3000::{
    Destination, ImportOptions, Progress, available_space, data_size, default_folder,
    import_with_options,
    meter::Stats,
    usb::{Speed, link_speed},
    volumes::{Snapshot, Volume, discover},
};
use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::Duration,
};

const TEAL: Color32 = Color32::from_rgb(12, 104, 103);
const INK: Color32 = Color32::from_rgb(28, 45, 54);
const MUTED: Color32 = Color32::from_rgb(78, 99, 108);

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([578., 610.])
            .with_min_inner_size([506., 420.]),
        ..Default::default()
    };
    eframe::run_native(
        "CamDump3000 1.5",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            cc.egui_ctx.style_mut(|style| {
                style.spacing.item_spacing = egui::vec2(10., 9.);
                style.spacing.button_padding = egui::vec2(12., 7.);
                style.visuals.selection.bg_fill = TEAL;
                style.visuals.panel_fill = Color32::WHITE;
                style.visuals.extreme_bg_color = Color32::from_rgb(230, 238, 238);
                style.visuals.widgets.inactive.fg_stroke.color = INK;
                style.visuals.widgets.noninteractive.fg_stroke.color = INK;
                style.visuals.widgets.noninteractive.bg_stroke.color =
                    Color32::from_rgb(208, 221, 223);
                style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(228, 237, 238);
            });
            // Poll independently of painting so minimized windows still import.
            let state = Arc::new(Mutex::new(App::new()));
            let monitor = state.clone();
            let ctx = cc.egui_ctx.clone();
            thread::spawn(move || {
                // Probe only when the list changes, outside the UI lock. USB metadata
                // never participates in camera selection or permission to import.
                let mut previous = Vec::new();
                loop {
                    let cameras = monitor.lock().unwrap().current.cameras().to_vec();
                    if cameras != previous {
                        let links = cameras
                            .iter()
                            .map(|v| (v.id.clone(), link_speed(&v.root)))
                            .collect();
                        monitor.lock().unwrap().links = links;
                        previous = cameras;
                        ctx.request_repaint();
                    }
                    thread::sleep(Duration::from_secs(2));
                    let consent_generation = monitor.lock().unwrap().consent_generation;
                    let now = discover();
                    {
                        let mut app = monitor.lock().unwrap();
                        app.finish_job(&ctx);
                        app.refresh_monitor(consent_generation, now);
                    }
                    ctx.request_repaint();
                }
            });
            // A slow destination must not block painting or camera detection.
            let monitor = state.clone();
            let ctx = cc.egui_ctx.clone();
            thread::spawn(move || {
                loop {
                    let destination = monitor.lock().unwrap().settings.destination.clone();
                    let bytes = available_space(destination.as_ref());
                    monitor.lock().unwrap().update_space(&destination, bytes);
                    ctx.request_repaint();
                    thread::sleep(Duration::from_secs(2));
                }
            });
            Ok(Box::new(Window(state)))
        }),
    )
}

#[derive(Serialize, Deserialize)]
struct Settings {
    cameras: BTreeMap<String, String>,
    destination: Option<Destination>,
    automatic: bool,
    #[serde(default)]
    skip_likely: bool,
    workers: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cameras: BTreeMap::new(),
            destination: None,
            automatic: false,
            skip_likely: false,
            workers: 3,
        }
    }
}

impl Settings {
    fn file() -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .context("No settings folder")?
            .join("CamDump3000/settings.json"))
    }

    fn load() -> Result<Self> {
        let path = Self::file()?;
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }

    fn save(&self) -> Result<()> {
        let path = Self::file()?;
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        let temp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&temp, self)?;
        temp.persist(path)?;
        Ok(())
    }

    fn folder(&self) -> PathBuf {
        self.destination
            .as_ref()
            .map(|d| d.path.clone())
            .unwrap_or_else(default_folder)
    }
}

struct Window(Arc<Mutex<App>>);

struct FailedBatch {
    summary: String,
    errors: Vec<String>,
}

#[derive(Default)]
struct App {
    settings: Settings,
    consent_generation: u64,
    current: Snapshot,
    previous: Option<Snapshot>,
    scan_error: Option<String>,
    links: BTreeMap<String, Option<Speed>>,
    space: Space,
    pending: Vec<Volume>,
    job: Option<JoinHandle<Result<()>>>,
    progress: Arc<Mutex<Progress>>,
    batch_sources: String,
    earlier_failures: Vec<FailedBatch>,
    moving: bool,
    completed: bool,
    message: String,
}

#[derive(Default, PartialEq, Eq, Debug)]
enum Space {
    #[default]
    Checking,
    Available(u64),
    Unavailable,
}

impl App {
    fn update_space(&mut self, checked: &Option<Destination>, bytes: Option<u64>) {
        // The user may have switched drives while the background query ran.
        if &self.settings.destination == checked {
            self.space = bytes.map_or(Space::Unavailable, Space::Available);
        }
    }

    fn new() -> Self {
        // The first scan establishes a baseline and never starts a move.
        let mut app = Self::default();
        match Settings::load() {
            Ok(settings) => app.settings = settings,
            Err(e) => app.message = format!("Settings unavailable. Automatic moves are off. {e}"),
        }
        app.refresh(discover());
        app
    }

    fn set_automatic(&mut self, enabled: bool) {
        if enabled != self.settings.automatic {
            self.settings.automatic = enabled;
            self.consent_generation += 1;
            if enabled {
                // A card connected while confirming must count as already present.
                self.previous = None;
            } else {
                self.pending.clear();
            }
        }
    }

    fn refresh_monitor(&mut self, consent_generation: u64, scan: Result<Snapshot>) {
        // Only a fresh snapshot may establish the baseline. Even a stale
        // failure must disarm automation and block active removals.
        if consent_generation == self.consent_generation || scan.is_err() {
            self.refresh(scan);
        }
    }

    fn refresh(&mut self, scan: Result<Snapshot>) {
        let was_automatic = self.settings.automatic;
        self.poll(scan);
        if was_automatic
            && !self.settings.automatic
            && let Err(e) = self.settings.save()
        {
            self.message = format!("Could not save automatic moves as off. {e}");
        }
    }

    fn scan_failed(&mut self, error: anyhow::Error) {
        if self.moving && self.job.is_some() {
            self.progress.lock().unwrap().removal_blocked = true;
        }
        self.current = Snapshot::default();
        self.previous = None;
        self.set_automatic(false);
        self.scan_error = Some(format!(
            "Camera scan failed. Automatic moves are off. {error}"
        ));
    }

    fn selected(&self) -> Vec<Volume> {
        self.current
            .cameras()
            .iter()
            .filter(|v| self.settings.cameras.contains_key(&v.id))
            .cloned()
            .collect()
    }

    fn begin_batch(&mut self, cameras: &[Volume], moving: bool) {
        // A queued import can start before the window paints the previous result.
        if self.completed {
            let mut last = self.progress.lock().unwrap();
            if !last.errors.is_empty() {
                let action = if self.moving { "Move" } else { "Copy" };
                self.earlier_failures.push(FailedBatch {
                    summary: format!(
                        "{action} · {}\nNew {} · Duplicates {} · Skipped {} · Errors {}",
                        self.batch_sources,
                        last.imported,
                        last.duplicates,
                        last.skipped.len(),
                        last.errors.len()
                    ),
                    errors: std::mem::take(&mut last.errors),
                });
            }
        }
        self.batch_sources = cameras
            .iter()
            .map(camera_label)
            .collect::<Vec<_>>()
            .join(", ");
        self.message.clear();
        self.moving = moving;
        self.completed = false;
        self.progress = Arc::default();
    }

    fn start(&mut self, cameras: Vec<Volume>, moving: bool) {
        self.begin_batch(&cameras, moving);
        let progress = self.progress.clone();
        let destination = self.settings.destination.clone();
        let options = ImportOptions {
            moving,
            workers: self.settings.workers,
            skip_likely: self.settings.skip_likely,
        };
        self.job = Some(thread::spawn(move || {
            import_with_options(&cameras, destination, options, &progress)
        }));
    }

    fn finish_job(&mut self, ctx: &egui::Context) {
        if self.job.as_ref().is_some_and(|job| job.is_finished()) {
            let outcome = self
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| anyhow::bail!("Import interrupted"));
            self.completed = true;
            // A worker may have seen a conflict between two monitor polls.
            // Disarm before the monitor can start another queued batch.
            if self.settings.automatic && self.progress.lock().unwrap().removal_blocked {
                self.refresh(Err(anyhow::anyhow!(
                    "Check your camera drives before retrying."
                )));
            }
            let mut batch = self.progress.lock().unwrap();
            if let Err(error) = outcome {
                batch.errors.push(format!("{error:#}"));
            }
            if batch.removal_blocked && batch.errors.is_empty() {
                batch.errors.push("Camera selection became uncertain. Check the drives and originals before retrying.".into());
            }
            if !batch.errors.is_empty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Informational,
                ));
            }
        }
    }

    fn poll(&mut self, scan: Result<Snapshot>) {
        let now = match scan {
            Ok(now) => now,
            Err(e) => return self.scan_failed(e),
        };
        self.scan_error = None;
        // The first successful scan is a baseline. After that, require
        // absence from both prior scans so a single missed poll can't rearm.
        if self.settings.automatic
            && let Some(previous) = &self.previous
        {
            self.pending.retain(|v| now.cameras().contains(v));
            for camera in now.cameras() {
                if self.settings.cameras.contains_key(&camera.id)
                    && !self.current.saw(camera)
                    && !previous.saw(camera)
                {
                    self.pending.push(camera.clone());
                }
            }
        }
        self.previous = Some(std::mem::replace(&mut self.current, now));
        if self.settings.automatic && self.job.is_none() && !self.pending.is_empty() {
            let cameras = std::mem::take(&mut self.pending);
            self.start(cameras, true);
        }
    }

    fn confirmation_text(&self, automatic: bool, selected: &[Volume]) -> String {
        let mut lines = Vec::new();
        if automatic {
            lines.push("Move on future connections only. Nothing moves when you confirm.".into());
        }
        if !selected.is_empty() {
            lines.push(
                if automatic {
                    "\nConnected now"
                } else {
                    "Move now from"
                }
                .into(),
            );
            lines.extend(
                selected
                    .iter()
                    .map(|card| format!("• {}", camera_label(card))),
            );
        }
        let offline = self
            .settings
            .cameras
            .iter()
            .filter(|(id, _)| !selected.iter().any(|card| &card.id == *id))
            .map(|(_, name)| format!("• {name}"))
            .collect::<Vec<_>>();
        if !offline.is_empty() {
            lines.push(
                if automatic {
                    "\nOffline — included when connected"
                } else {
                    "\nOffline — excluded from this move"
                }
                .into(),
            );
            lines.extend(offline);
        }
        lines.push(format!(
            "\nDestination\n{}",
            self.settings.folder().display()
        ));
        lines.push("\nMove scans the entire drive for MP4s, including files outside DCIM.".into());
        if self.settings.skip_likely {
            lines.push("Likely duplicates stay on the camera without full verification.".into());
        }
        lines.push("Move deletes originals after verification, including duplicates.".into());
        lines.join("\n")
    }

    fn confirm(&self, automatic: bool, selected: &[Volume]) -> bool {
        let title = if automatic {
            "Enable automatic moves on future connections?"
        } else {
            "Move videos now?"
        };
        rfd::MessageDialog::new()
            .set_title(title)
            .set_description(self.confirmation_text(automatic, selected))
            .set_level(rfd::MessageLevel::Warning)
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show()
            == rfd::MessageDialogResult::Ok
    }

    fn controls(&mut self, ui: &mut egui::Ui, busy: bool) {
        let mut changed = false;
        ui.strong("Camera volumes");
        let mut choices = self.settings.cameras.clone();
        for v in self.current.cameras() {
            choices.insert(v.id.clone(), v.name.clone());
        }
        if choices.is_empty() {
            ui.colored_label(MUTED, "Connect a camera or SD card in USB storage mode.");
        }
        for (id, name) in choices {
            let online = self.current.cameras().iter().any(|v| v.id == id);
            let mut selected = self.settings.cameras.contains_key(&id);
            let label = if online {
                name.clone()
            } else {
                format!("{name}  (offline)")
            };
            let toggled = ui
                .horizontal(|ui| {
                    let response = ui
                        .add_enabled(!busy, egui::Checkbox::new(&mut selected, label))
                        .on_hover_text(&id);
                    if online {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            show_usb(ui, self.links.get(&id).copied());
                        });
                    }
                    response.changed()
                })
                .inner;
            if toggled {
                if selected
                    && self
                        .settings
                        .destination
                        .as_ref()
                        .is_some_and(|d| d.id == id)
                {
                    self.message =
                        "Choose a different destination before selecting this camera.".into();
                    continue;
                }
                if selected {
                    self.settings.cameras.insert(id, name);
                } else {
                    self.settings.cameras.remove(&id);
                }
                changed = true;
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Destination");
            if ui
                .add_enabled(!busy, egui::Button::new("Choose folder…"))
                .clicked()
                && let Some(path) = rfd::FileDialog::new().pick_folder()
            {
                match Destination::new(path) {
                    Ok(d) if self.settings.cameras.contains_key(&d.id) => {
                        self.message = "Choose a folder outside the camera.".into()
                    }
                    Ok(d) => {
                        self.settings.destination = Some(d);
                        self.space = Space::Checking;
                        changed = true;
                    }
                    Err(e) => self.message = e.to_string(),
                }
            }
            if self.settings.destination.is_some()
                && ui
                    .add_enabled(!busy, egui::Button::new("Use default"))
                    .clicked()
            {
                self.settings.destination = None;
                self.space = Space::Checking;
                changed = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                match self.space {
                    Space::Available(bytes) => {
                        ui.colored_label(TEAL, format!("{} free", data_size(bytes)))
                    }
                    Space::Checking => ui.colored_label(MUTED, "Checking space…"),
                    Space::Unavailable => ui.colored_label(MUTED, "Space unavailable"),
                }
                .on_hover_text(
                    "Space available on the destination drive, refreshed every two seconds.",
                );
            });
        });
        ui.monospace(self.settings.folder().display().to_string());
        if busy {
            ui.disable();
        }
        ui.separator();
        changed |= ui
            .checkbox(&mut self.settings.skip_likely, "Skip likely duplicates and keep them on the camera")
            .on_hover_text("Copy and Move compare size, modification time and up to 288 KiB of samples. Skipped clips are unverified. Turn this off to check every byte.")
            .changed();
        if changed {
            self.set_automatic(false);
        }
        let selected = self.selected();
        ui.horizontal(|ui| {
            let configured = self.scan_error.is_none() && !self.settings.cameras.is_empty();
            let mut automatic = self.settings.automatic;
            if ui
                .add_enabled(
                    configured,
                    egui::Checkbox::new(&mut automatic, "Automatic moves"),
                )
                .changed()
                && (!automatic || self.confirm(true, &selected))
            {
                self.set_automatic(automatic);
                changed = true;
            }
            ui.separator();
            ui.label("Parallel transfers");
            changed |= ui
                .add(egui::DragValue::new(&mut self.settings.workers).range(1..=8))
                .changed();
        });
        if changed && let Err(error) = self.settings.save() {
            self.set_automatic(false);
            self.message = format!("Unable to save settings. {error}");
        }
        if self.settings.automatic {
            ui.colored_label(
                MUTED,
                "Watching for connections. Keep this window open or minimized.",
            );
        } else {
            ui.colored_label(
                MUTED,
                "Automatic moves are off. Copy keeps originals on the camera.",
            );
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !selected.is_empty() && !self.settings.automatic,
                    egui::Button::new(RichText::new("Copy now").color(Color32::WHITE)).fill(TEAL),
                )
                .clicked()
            {
                self.start(selected.clone(), false);
            }
            if ui
                .add_enabled(!selected.is_empty(), egui::Button::new("Move now…"))
                .clicked()
                && self.confirm(false, &selected)
            {
                self.start(selected, true);
            }
        });
    }

    fn earlier_errors(&mut self, ui: &mut egui::Ui) {
        if self.earlier_failures.is_empty() {
            return;
        }
        let title = format!(
            "Earlier imports with errors ({})",
            self.earlier_failures.len()
        );
        egui::CollapsingHeader::new(RichText::new(title).color(Color32::DARK_RED))
            .id_salt("earlier_import_errors")
            .show(ui, |ui| {
                self.earlier_failures.retain(|batch| {
                    ui.strong(&batch.summary);
                    for error in &batch.errors {
                        ui.colored_label(Color32::DARK_RED, error);
                    }
                    let dismiss = ui.button("Dismiss these errors").clicked();
                    ui.separator();
                    !dismiss
                });
            });
    }

    fn status(&self, ui: &mut egui::Ui) {
        let state = self.progress.lock().unwrap();
        let done = state.imported + state.duplicates;
        let busy = self.job.is_some();
        let stats = state.meter.as_ref().map(|meter| meter.stats());
        let checking;
        let title = if busy && stats.is_none() {
            if let Some((current, count)) = state.checking_samples {
                checking = format!("Sampling clips… {current} of {count}");
                &checking
            } else if let Some((current, count)) = state.checking_duplicates {
                checking = format!("Checking for duplicates… {current} of {count}");
                &checking
            } else {
                "Scanning camera…"
            }
        } else if busy && stats.as_ref().is_some_and(|s| s.remaining == 0) {
            "Finishing verification…"
        } else if busy && self.moving {
            "Moving videos"
        } else if busy {
            "Copying videos"
        } else if !state.errors.is_empty() || !self.message.is_empty() || self.scan_error.is_some()
        {
            "Needs attention"
        } else if !state.skipped.is_empty() {
            "Finished with unverified clips"
        } else if done > 0 {
            "Import complete"
        } else if self.completed {
            "No MP4 videos found"
        } else if self.settings.cameras.is_empty() {
            "Select a camera to import videos"
        } else if self.settings.automatic {
            "Watching for cameras"
        } else {
            "Ready to import"
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(20.).color(INK));
            if let Some(s) = &stats {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", s.fraction * 100.))
                            .size(18.)
                            .color(TEAL),
                    );
                });
            }
        });
        ui.add_space(3.);
        ui.columns(5, |cols| {
            let counts = [
                ("Found", state.found),
                (
                    if self.moving { "Moving" } else { "Copying" },
                    state.active.len(),
                ),
                (if self.moving { "Moved" } else { "Copied" }, state.imported),
                ("Duplicates", state.duplicates),
                ("Errors", state.errors.len()),
            ];
            for (col, (label, n)) in cols.iter_mut().zip(counts) {
                let color = if label == "Errors" && n > 0 {
                    Color32::DARK_RED
                } else if label == "Moving" || label == "Copying" {
                    TEAL
                } else {
                    INK
                };
                col.label(RichText::new(n.to_string()).color(color).size(25.));
                col.colored_label(MUTED, label);
            }
        });
        let fraction = stats.as_ref().map_or_else(
            || {
                if !busy && !state.skipped.is_empty() && state.skipped.len() == state.found {
                    1.
                } else {
                    0.
                }
            },
            |s| s.fraction,
        );
        ui.add(
            egui::ProgressBar::new(fraction)
                .fill(Color32::from_rgb(20, 130, 116))
                .desired_height(7.),
        );
        if let Some(s) = &stats {
            show_transfer_stats(ui, s, busy);
        }
        if !state.skipped.is_empty() {
            ui.collapsing(
                format!(
                    "{} skipped without verification · Kept on camera",
                    state.skipped.len()
                ),
                |ui| {
                    for path in &state.skipped {
                        ui.monospace(path.display().to_string());
                    }
                },
            );
            ui.label("Turn off skipping and use Copy now before clearing the card.");
        }
        if state.sampled_bytes > 0 {
            ui.colored_label(
                MUTED,
                format!(
                    "{} read from cameras for sampling",
                    data_size(state.sampled_bytes)
                ),
            );
        }
        for path in &state.active {
            ui.monospace(path.file_name().unwrap().to_string_lossy());
        }
        for error in state
            .errors
            .iter()
            .chain([&self.message])
            .chain(self.scan_error.iter())
            .filter(|s| !s.is_empty())
        {
            ui.colored_label(Color32::from_rgb(172, 46, 30), error);
        }
    }
}

fn camera_label(camera: &Volume) -> String {
    let root = camera.root.display().to_string();
    // Windows discovery already includes the drive letter in the display name.
    let drive = root.trim_end_matches('\\');
    let name = camera
        .name
        .strip_suffix(&format!(" ({drive})"))
        .unwrap_or(&camera.name);
    if name == drive {
        root
    } else {
        format!("{name} — {root}")
    }
}

fn show_usb(ui: &mut egui::Ui, link: Option<Option<Speed>>) {
    let (label, color, hint) = match link {
        None => (
            "Checking USB…",
            MUTED,
            "Reading the device connection speed.",
        ),
        Some(None) => (
            "Speed unavailable",
            MUTED,
            "No USB link speed was reported for this volume.",
        ),
        Some(Some(speed @ (Speed::Full | Speed::High))) => (
            speed.label(),
            Color32::from_rgb(151, 83, 6),
            "For a USB 3 camera, try a 5 Gbps or faster data cable after the import finishes.",
        ),
        Some(Some(speed)) => (
            speed.label(),
            TEAL,
            "Negotiated USB link speed. Actual file transfers are measured separately in MB/s.",
        ),
    };
    ui.colored_label(color, label).on_hover_text(hint);
}

fn time_label(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}h {:02}m {:02}s",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else if seconds >= 60 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

fn show_transfer_stats(ui: &mut egui::Ui, s: &Stats, busy: bool) {
    let speed = format!("{:.1} MB/s", s.mb_per_sec);
    let fields = if busy {
        let eta = if s.remaining == 0 {
            "Verifying…".into()
        } else if let Some(seconds) = s.eta_seconds {
            format!("~{}", time_label(seconds))
        } else {
            "Calculating…".into()
        };
        [
            ("Current speed", speed),
            ("Remaining", data_size(s.remaining)),
            ("Time left", eta),
        ]
    } else {
        let elapsed = if s.elapsed.as_secs() == 0 {
            "<1s".into()
        } else {
            time_label(s.elapsed.as_secs())
        };
        [
            ("Average speed", speed),
            ("Transferred", data_size(s.transferred)),
            ("Elapsed", elapsed),
        ]
    };
    egui::Frame::new()
        .fill(Color32::from_rgb(238, 247, 246))
        .corner_radius(6.)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.columns(3, |cols| {
                for (col, (label, value)) in cols.iter_mut().zip(fields) {
                    col.spacing_mut().item_spacing.y = 4.;
                    col.colored_label(MUTED, label);
                    col.label(RichText::new(value).size(17.).color(TEAL));
                }
            });
        });
}

impl eframe::App for Window {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let mut app = self.0.lock().unwrap();
        app.finish_job(ctx);
        let busy = app.job.is_some();
        if busy && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            app.message = "Wait for verification to finish before closing.".into();
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(&ctx.style()).inner_margin(22))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    app.earlier_errors(ui);
                    app.status(ui);
                    ui.add_space(5.);
                    ui.separator();
                    ui.scope(|ui| app.controls(ui, busy));
                });
            });
        if app.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }
}

#[cfg(test)]
fn snapshot(cameras: Vec<Volume>) -> Result<Snapshot> {
    Snapshot::new(cameras.iter().map(|v| v.root.clone()).collect(), cameras)
}

#[test]
fn all_skipped_summary_shows_unverified_files_without_claiming_a_transfer() {
    let app = App {
        completed: true,
        moving: true,
        progress: Arc::new(Mutex::new(Progress {
            found: 1,
            skipped: vec!["clip.mp4".into()],
            sampled_bytes: 288 * 1024,
            ..Default::default()
        })),
        ..Default::default()
    };
    let output = egui::Context::default().run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(506., 420.),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.status(ui));
        },
    );
    let labels: Vec<_> = output
        .shapes
        .iter()
        .filter_map(|item| match &item.shape {
            egui::Shape::Text(text) => Some(text.galley.text()),
            _ => None,
        })
        .collect();
    assert!(labels.contains(&"Finished with unverified clips"));
    assert!(
        labels
            .iter()
            .any(|label| label.starts_with("1 skipped without verification"))
    );
    assert!(!labels.contains(&"Transferred"));
}

#[test]
fn skipping_is_opt_in_for_new_and_existing_settings() -> Result<()> {
    assert!(!Settings::default().skip_likely);
    let mut settings: Settings =
        serde_json::from_str(r#"{"cameras":{},"destination":null,"workers":3,"automatic":true}"#)?;
    assert!(settings.automatic && !settings.skip_likely);
    settings.skip_likely = true;
    assert!(serde_json::from_slice::<Settings>(&serde_json::to_vec(&settings)?)?.skip_likely);
    Ok(())
}

#[test]
fn only_new_selected_volumes_queue_moves() {
    let mut app = App::default();
    let camera = Volume {
        name: "Card".into(),
        root: "fixture".into(),
        id: "1".into(),
    };
    app.settings
        .cameras
        .insert(camera.id.clone(), camera.name.clone());
    app.poll(snapshot(vec![camera.clone()]));
    assert!(app.job.is_none());
    app.settings.automatic = true;
    let mut renamed = camera.clone();
    renamed.name = "Renamed".into();
    app.poll(snapshot(vec![renamed]));
    assert!(app.job.is_none());
    app.poll(snapshot(vec![]));
    // Model a busy worker so a new connection queues instead of starting a transfer.
    let (tx, rx) = std::sync::mpsc::channel();
    app.job = Some(thread::spawn(move || {
        rx.recv()?;
        Ok(())
    }));
    app.poll(snapshot(vec![Volume {
        id: "unknown".into(),
        root: "other-drive".into(),
        ..camera.clone()
    }]));
    assert!(app.pending.is_empty());
    app.poll(snapshot(vec![camera.clone()]));
    assert_eq!(app.pending, vec![camera]);
    app.poll(Err(anyhow::anyhow!("no permission")));
    assert!(app.pending.is_empty() && !app.settings.automatic);
    tx.send(()).unwrap();
    app.job.take().unwrap().join().unwrap().unwrap();
}

#[test]
fn free_space_updates_follow_the_current_destination() {
    let mut app = App::default();
    let other = Some(Destination {
        path: "other".into(),
        id: "external".into(),
    });
    app.update_space(&None, Some(805_120_000_000));
    app.update_space(&other, Some(1));
    assert_eq!(app.space, Space::Available(805_120_000_000));
    assert_eq!(data_size(805_120_000_000), "805.12 GB");
    app.update_space(&None, Some(0));
    assert_eq!(app.space, Space::Available(0));
    app.update_space(&None, None);
    assert_eq!(app.space, Space::Unavailable);
}

#[cfg(test)]
mod import_feedback {
    use super::*;

    fn finish(app: &mut App, result: Result<()>) -> usize {
        app.job = Some(thread::spawn(move || result));
        while !app.job.as_ref().unwrap().is_finished() {
            thread::yield_now();
        }
        let ctx = egui::Context::default();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            // The monitor and the window can both observe the same completion.
            app.finish_job(ctx);
            app.finish_job(ctx);
        });
        output
            .viewport_output
            .values()
            .flat_map(|v| &v.commands)
            .filter(|c| matches!(c, egui::ViewportCommand::RequestUserAttention(_)))
            .count()
    }

    #[test]
    fn partial_failure_requests_attention_once_and_survives_the_next_batch() {
        let mut app = App::default();
        let card = Volume {
            id: "a".into(),
            name: "Card A".into(),
            root: "mount-a".into(),
        };
        app.begin_batch(&[card], true);
        {
            let mut batch = app.progress.lock().unwrap();
            batch.found = 2;
            batch.imported = 1;
            batch.errors.push("Card A / clip.mp4 failed".into());
        }
        assert_eq!(finish(&mut app, Ok(())), 1);
        // Start the next batch before painting the first result.
        let next = Volume {
            id: "b".into(),
            name: "Card B".into(),
            root: "mount-b".into(),
        };
        app.begin_batch(std::slice::from_ref(&next), true);
        assert_eq!(app.progress.lock().unwrap().imported, 0);
        assert!(app.progress.lock().unwrap().errors.is_empty());
        assert_eq!(app.earlier_failures.len(), 1);
        let first = &app.earlier_failures[0];
        assert!(first.summary.contains("Card A") && first.summary.contains("New 1"));
        assert_eq!(first.errors, ["Card A / clip.mp4 failed"]);

        assert_eq!(finish(&mut app, Err(anyhow::anyhow!("No space"))), 1);
        app.begin_batch(&[next], false);
        assert_eq!(finish(&mut app, Ok(())), 0);
        assert_eq!(app.earlier_failures.len(), 2);
        assert!(app.earlier_failures[1].summary.contains("Card B"));
        assert_eq!(app.earlier_failures[1].errors, ["No space"]);
    }

    #[test]
    fn blocked_removal_requests_attention_even_without_file_errors() {
        let mut app = App {
            moving: true,
            ..Default::default()
        };
        app.progress.lock().unwrap().removal_blocked = true;
        assert_eq!(finish(&mut app, Ok(())), 1);
        assert!(!app.progress.lock().unwrap().errors.is_empty());
    }

    #[test]
    fn successful_and_intentionally_skipped_clips_do_not_raise_alerts() {
        let mut app = App::default();
        app.progress.lock().unwrap().imported = 1;
        assert_eq!(finish(&mut app, Ok(())), 0);
        let mut skipped = App::default();
        skipped
            .progress
            .lock()
            .unwrap()
            .skipped
            .push("clip.mp4".into());
        assert_eq!(finish(&mut skipped, Ok(())), 0);
    }

    #[test]
    fn automatic_confirmation_includes_offline_cards_without_a_live_selection() {
        let mut app = App::default();
        app.settings.destination = Some(Destination {
            path: "Archive".into(),
            id: "library".into(),
        });
        app.settings
            .cameras
            .insert("offline".into(), "Card (E:)".into());
        let text = app.confirmation_text(true, &app.selected());
        assert!(text.contains("Offline — included when connected\n• Card (E:)"));
        assert!(!text.contains("Connected now"));
        assert!(text.contains("Nothing moves when you confirm"));
        assert!(!app.settings.automatic && app.job.is_none());
    }

    #[test]
    fn move_confirmation_distinguishes_connected_and_offline_selections() {
        let mut app = App::default();
        app.settings.destination = Some(Destination {
            path: "Archive".into(),
            id: "library".into(),
        });
        let cards: Vec<_> = ["A", "B", "C", "D"]
            .into_iter()
            .map(|id| Volume {
                id: id.into(),
                name: "Camera".into(),
                root: format!("mount-{id}").into(),
            })
            .collect();
        for card in &cards[..3] {
            app.settings
                .cameras
                .insert(card.id.clone(), card.name.clone());
        }
        app.settings
            .cameras
            .insert("missing".into(), "Spare".into());
        app.poll(snapshot(cards));
        for skip in [false, true] {
            app.settings.skip_likely = skip;
            for automatic in [false, true] {
                let text = app.confirmation_text(automatic, &app.selected());
                for root in ["mount-A", "mount-B", "mount-C"] {
                    assert!(
                        text.lines()
                            .any(|line| line.contains("Camera") && line.contains(root))
                    );
                }
                assert!(!text.contains("mount-D"));
                assert!(text.contains("Spare"));
                assert!(text.contains("Archive") && text.contains("outside DCIM"));
                assert!(
                    text.contains("deletes originals after verification, including duplicates")
                );
                assert_eq!(text.contains("Likely duplicates"), skip);
                assert_eq!(text.contains("excluded"), !automatic);
                assert_eq!(text.contains("future connections"), automatic);
            }
        }
    }
}

#[cfg(test)]
mod connection_safety {
    use super::*;

    fn card(root: &str) -> Volume {
        Volume {
            id: "shared".into(),
            name: root.into(),
            root: root.into(),
        }
    }

    fn watching() -> App {
        let mut app = App::default();
        app.settings.cameras.insert("shared".into(), "Card".into());
        app.settings.automatic = true;
        // Keep automatic moves in the queue. No test may launch a real import.
        app.job = Some(thread::spawn(|| Ok(())));
        app
    }

    #[test]
    fn a_pre_consent_scan_cannot_establish_the_baseline() {
        let mut app = watching();
        app.poll(snapshot(vec![]));
        app.poll(snapshot(vec![]));
        let generation = app.consent_generation;
        app.set_automatic(false);
        app.set_automatic(true);
        let fresh = app.consent_generation;

        app.refresh_monitor(generation, snapshot(vec![]));
        assert!(app.previous.is_none());
        app.refresh_monitor(fresh, snapshot(vec![card("a")]));
        assert!(app.pending.is_empty());

        app.refresh_monitor(fresh, snapshot(vec![]));
        app.refresh_monitor(fresh, snapshot(vec![]));
        app.refresh_monitor(fresh, snapshot(vec![card("a")]));
        app.refresh_monitor(fresh, snapshot(vec![card("a")]));
        assert_eq!(app.pending, [card("a")]);
    }

    #[test]
    fn a_stale_ambiguous_scan_still_blocks_active_removals() {
        let mut app = watching();
        let generation = app.consent_generation;
        app.set_automatic(false);
        app.moving = true;
        app.refresh_monitor(generation, snapshot(vec![card("a"), card("b")]));
        assert!(app.progress.lock().unwrap().removal_blocked);
        assert!(app.scan_error.is_some());
    }

    #[test]
    fn a_single_missing_scan_cannot_rearm_a_move() {
        let mut app = watching();
        app.poll(snapshot(vec![card("a")]));
        assert!(app.pending.is_empty());
        app.poll(snapshot(vec![]));
        app.poll(snapshot(vec![card("a")]));
        assert!(app.pending.is_empty());
        app.poll(snapshot(vec![]));
        app.poll(snapshot(vec![]));
        app.poll(snapshot(vec![card("a")]));
        app.poll(snapshot(vec![card("a")]));
        assert_eq!(app.pending, [card("a")]);
    }

    #[test]
    fn an_unreadable_mount_is_not_a_disconnect() {
        let mut app = watching();
        for _ in 0..2 {
            for _ in 0..3 {
                app.poll(Snapshot::new(vec!["a".into()], vec![]));
                assert!(app.selected().is_empty());
            }
            app.poll(snapshot(vec![card("a")]));
            assert!(app.pending.is_empty());
            assert_eq!(app.selected(), [card("a")]);
        }
    }

    #[test]
    fn ambiguous_startup_requires_a_fresh_baseline() {
        let mut app = watching();
        app.poll(snapshot(vec![card("a"), card("b")]));
        assert!(app.scan_error.is_some() && app.previous.is_none());
        assert!(!app.settings.automatic && app.selected().is_empty());
        app.poll(snapshot(vec![card("a")]));
        assert!(app.scan_error.is_none());
        assert!(app.pending.is_empty() && !app.settings.automatic);
    }

    #[test]
    fn ambiguous_ids_disarm_queued_and_manual_imports() {
        let mut app = watching();
        app.poll(snapshot(vec![]));
        app.poll(snapshot(vec![card("a")]));
        assert_eq!(app.pending, [card("a")]);
        app.moving = true;
        app.poll(snapshot(vec![card("a"), card("b")]));
        assert!(app.selected().is_empty());
        assert!(app.pending.is_empty());
        assert!(!app.settings.automatic);
        app.poll(snapshot(vec![card("b")]));
        assert!(app.pending.is_empty());
        assert!(app.progress.lock().unwrap().removal_blocked);
    }
}
