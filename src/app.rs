//! The desktop window.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

use crate::config::Config;
use crate::game;
use crate::import::{ImportReport, import_zip};
use crate::merge::{self, InstallReport};
use crate::scan::{self, DeletePlan, Scan, Stage};
use crate::thumbs;
use crate::ue::texture::Image;
use crate::update::{self, Release};

const THUMB_SIZE: egui::Vec2 = egui::vec2(96.0, 54.0);
const THUMB_BG: Color32 = Color32::from_rgb(20, 32, 46);

enum Outcome {
    Scanned(anyhow::Result<Scan>),
    Imported(PathBuf, anyhow::Result<ImportReport>),
    UpdateDownloaded(anyhow::Result<PathBuf>),
}

struct Job {
    label: String,
    progress: Arc<Mutex<Option<(u64, u64)>>>,
    rx: Receiver<Outcome>,
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Info,
    Ok,
    Error,
}

struct PendingDelete {
    plan: DeletePlan,
}

/// A stage installed again under the same rally and stage name: the newest copy may replace the older ones.
struct PendingOverride {
    /// Keys of the group, sorted and joined by `|` (remembered when the user keeps both).
    id: String,
    rally: String,
    name: String,
    /// Description of the newest copy, then of each older one.
    newest: String,
    older: Vec<String>,
    /// Deleting the older copies (their files, and registries left unused).
    plan: DeletePlan,
    /// The older copies share files with the newest one: deleting them would delete it too.
    shares_files: bool,
}

pub struct App {
    config: Config,
    scan: Option<Scan>,
    scan_error: Option<String>,
    job: Option<Job>,
    zip_queue: VecDeque<PathBuf>,
    log: Vec<(Level, String)>,
    pending_delete: Option<PendingDelete>,
    pending_override: Option<PendingOverride>,
    /// Rallies (location row names) whose stages are shown.
    expanded: HashSet<String>,
    /// Rebuild the registry as soon as the next scan finishes (after a deletion).
    install_after_scan: bool,
    logo: egui::TextureHandle,
    /// Stage pictures by texture package.
    thumbs: HashMap<String, egui::TextureHandle>,
    thumb_rx: Option<Receiver<(String, anyhow::Result<Image>)>>,
    /// Background update check; `manual` says whether the user asked for it (report "up to date" then).
    update_rx: Option<(Receiver<anyhow::Result<Release>>, bool)>,
    /// A newer release to offer, until installed, skipped or dismissed.
    update: Option<Release>,
}

fn human_size(bytes: u64) -> String {
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 { format!("{gb:.1} GB") } else { format!("{:.0} MB", bytes as f64 / (1024.0 * 1024.0)) }
}

/// The containers holding a stage's level, with their total size.
fn stage_files(scan: &Scan, stage: &Stage) -> String {
    let files: Vec<&str> = stage.containers.iter().map(|&i| scan.mods[i].stem.as_str()).collect();
    let size: u64 = stage.containers.iter().map(|&i| scan.mods[i].size).sum();
    format!("{} ({})", files.join(", "), human_size(size))
}

/// A picture cell; hovering shows it at full size.
fn thumbnail(ui: &mut egui::Ui, texture: Option<&egui::TextureHandle>) {
    let (rect, resp) = ui.allocate_exact_size(THUMB_SIZE, egui::Sense::hover());
    ui.painter().rect_filled(rect, 4.0, THUMB_BG);
    let Some(texture) = texture else { return };
    let size = texture.resolution_vec2();
    let scale = (THUMB_SIZE.x / size.x).min(THUMB_SIZE.y / size.y);
    let fitted = egui::Rect::from_center_size(rect.center(), size * scale);
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    ui.painter().image(texture.id(), fitted, uv, Color32::WHITE);
    resp.on_hover_ui(|ui| {
        egui::Frame::new().fill(THUMB_BG).corner_radius(6.0).inner_margin(6.0).show(ui, |ui| {
            ui.add(egui::Image::new(texture).fit_to_exact_size(size));
        });
    });
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        let mut config = Config::load();
        if config.game_dir.as_deref().is_none_or(|d| !game::is_game_dir(d)) {
            config.game_dir = game::detect();
        }
        ctx.set_theme(if config.dark_mode { egui::Theme::Dark } else { egui::Theme::Light });
        let icon = crate::icon();
        let logo = ctx.load_texture(
            "logo",
            egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba),
            egui::TextureOptions::LINEAR,
        );
        let mut app = Self {
            config,
            scan: None,
            scan_error: None,
            job: None,
            zip_queue: VecDeque::new(),
            log: Vec::new(),
            pending_delete: None,
            pending_override: None,
            expanded: HashSet::new(),
            install_after_scan: false,
            logo,
            thumbs: HashMap::new(),
            thumb_rx: None,
            update_rx: None,
            update: None,
        };
        app.save_config();
        if app.config.check_updates {
            app.check_updates(ctx, false);
        }
        app
    }

    fn check_updates(&mut self, ctx: &egui::Context, manual: bool) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::latest());
            ctx.request_repaint();
        });
        self.update_rx = Some((rx, manual));
    }

    fn poll_update(&mut self) {
        let Some((rx, manual)) = &self.update_rx else { return };
        let manual = *manual;
        let Ok(result) = rx.try_recv() else { return };
        self.update_rx = None;
        match result {
            Ok(release) if update::is_newer(&release.version, update::CURRENT_VERSION) => {
                if manual || self.config.skipped_version.as_deref() != Some(&release.version) {
                    self.update = Some(release);
                }
            }
            Ok(_) if manual => self.push(Level::Ok, format!("You have the latest version ({}).", update::CURRENT_VERSION)),
            Ok(_) => {}
            Err(e) => self.push(if manual { Level::Error } else { Level::Info }, format!("Update check failed: {e:#}")),
        }
    }

    fn start_update_download(&mut self, ctx: &egui::Context, release: Release) {
        let (tx, rx) = channel();
        let progress: Arc<Mutex<Option<(u64, u64)>>> = Arc::default();
        let p = progress.clone();
        let ctx = ctx.clone();
        let label = format!("Downloading version {}…", release.version);
        std::thread::spawn(move || {
            let c = ctx.clone();
            let result = update::download_setup(&release, &|done, total| {
                *p.lock().unwrap() = Some((done, total));
                c.request_repaint();
            });
            let _ = tx.send(Outcome::UpdateDownloaded(result));
            ctx.request_repaint();
        });
        self.job = Some(Job { label, progress, rx });
    }

    fn update_banner(&mut self, ui: &mut egui::Ui) {
        let Some(release) = self.update.clone() else { return };
        let busy = self.job.is_some();
        egui::Frame::new().fill(Color32::from_rgb(245, 130, 31)).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                let text = format!("Version {} is available (you have {}).", release.version, update::CURRENT_VERSION);
                ui.label(RichText::new(text).color(Color32::from_rgb(15, 39, 71)).strong());
                if update::is_installed()
                    && release.setup_url.is_some()
                    && ui.add_enabled(!busy, egui::Button::new("Install update")).clicked()
                {
                    self.update = None;
                    self.start_update_download(ui.ctx(), release.clone());
                }
                if ui.button("Release page").clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&release.page_url));
                }
                if ui.button("Skip this version").clicked() {
                    self.config.skipped_version = Some(release.version.clone());
                    self.update = None;
                    self.save_config();
                }
                if ui.button("Later").clicked() {
                    self.update = None;
                }
            });
        });
    }

    fn save_config(&mut self) {
        if let Err(e) = self.config.save() {
            self.push(Level::Error, format!("Could not save settings: {e:#}"));
        }
    }

    fn push(&mut self, level: Level, msg: String) {
        self.log.push((level, msg));
    }

    fn enabled(&self, key: &str) -> bool {
        !self.config.disabled.contains(key)
    }

    fn fingerprint(&self) -> Option<String> {
        let scan = self.scan.as_ref()?;
        let mut h = blake3::Hasher::new();
        let mut mods: Vec<String> = scan.mods.iter().map(|m| format!("{}:{}", m.stem, m.size)).collect();
        mods.sort();
        let mut kept: Vec<String> = scan.stages.iter().filter(|s| self.enabled(&s.key())).map(|s| s.key()).collect();
        kept.sort();
        h.update(mods.join(";").as_bytes());
        h.update(b"|");
        h.update(kept.join(";").as_bytes());
        h.update(env!("CARGO_PKG_VERSION").as_bytes());
        Some(h.finalize().to_hex().to_string())
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.config.game_dir.clone() else { return };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Outcome::Scanned(scan::scan(&dir)));
            ctx.request_repaint();
        });
        self.job = Some(Job { label: "Scanning installed mods…".into(), progress: Arc::default(), rx });
    }

    /// Decodes the pictures not loaded yet, in the background.
    fn start_thumbnails(&mut self, ctx: &egui::Context) {
        let Some(scan) = &self.scan else { return };
        let jobs: Vec<(String, PathBuf)> = scan
            .stages
            .iter()
            .filter_map(|s| s.image.clone())
            .filter(|(_, package)| !self.thumbs.contains_key(package))
            .map(|(i, package)| (package, scan.mods[i].dir.join(format!("{}.utoc", scan.mods[i].stem))))
            .collect();
        if jobs.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for (package, utoc) in jobs {
                let image = thumbs::load(&utoc, &package);
                if tx.send((package, image)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        self.thumb_rx = Some(rx);
    }

    fn poll_thumbnails(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.thumb_rx else { return };
        let mut failures = Vec::new();
        while let Ok((package, image)) = rx.try_recv() {
            match image {
                Ok(img) => {
                    let color = egui::ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                    let texture = ctx.load_texture(&package, color, egui::TextureOptions::LINEAR);
                    self.thumbs.insert(package, texture);
                }
                Err(e) => failures.push(format!("No picture: {e:#}")),
            }
        }
        for f in failures {
            self.push(Level::Info, f);
        }
    }

    fn start_import(&mut self, ctx: &egui::Context, zip: PathBuf) {
        let Some(dir) = self.config.game_dir.clone() else { return };
        if game::is_running() {
            self.push(Level::Error, "Assetto Corsa Rally is running: close the game before installing mods.".into());
            self.zip_queue.clear();
            return;
        }
        let (tx, rx) = channel();
        let progress: Arc<Mutex<Option<(u64, u64)>>> = Arc::default();
        let p = progress.clone();
        let ctx = ctx.clone();
        let name = zip.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        std::thread::spawn(move || {
            let c = ctx.clone();
            let result = import_zip(&zip, &dir, &|done, total| {
                *p.lock().unwrap() = Some((done, total));
                c.request_repaint();
            });
            let _ = tx.send(Outcome::Imported(zip, result));
            ctx.request_repaint();
        });
        self.job = Some(Job { label: format!("Installing {name}…"), progress, rx });
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else {
            if let Some(zip) = self.zip_queue.pop_front() {
                self.start_import(ctx, zip);
            }
            return;
        };
        let Ok(outcome) = job.rx.try_recv() else { return };
        self.job = None;
        match outcome {
            Outcome::Scanned(Ok(scan)) => {
                for w in &scan.warnings {
                    self.log.push((Level::Info, w.clone()));
                }
                self.scan = Some(scan);
                self.scan_error = None;
                self.start_thumbnails(ctx);
                if std::mem::take(&mut self.install_after_scan) {
                    self.install(ctx);
                }
                // Ask once the files are settled (no rebuild or install still running).
                if self.job.is_none() && self.zip_queue.is_empty() {
                    self.find_duplicate();
                }
            }
            Outcome::Scanned(Err(e)) => {
                self.scan = None;
                self.scan_error = Some(format!("{e:#}"));
                self.install_after_scan = false;
            }
            Outcome::Imported(zip, result) => {
                let name = zip.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match result {
                    Ok(r) => {
                        self.push(Level::Ok, format!("{name}: installed {}", r.installed.join(", ")));
                        for s in r.skipped {
                            self.push(Level::Info, format!("{name}: skipped {s}"));
                        }
                    }
                    Err(e) => self.push(Level::Error, format!("{name}: {e:#}")),
                }
                if self.zip_queue.is_empty() {
                    self.start_scan(ctx);
                }
            }
            Outcome::UpdateDownloaded(Ok(setup)) => match std::process::Command::new(&setup).spawn() {
                // The installer replaces this exe: close so it is not locked.
                Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => self.push(Level::Error, format!("Could not start {}: {e}", setup.display())),
            },
            Outcome::UpdateDownloaded(Err(e)) => self.push(Level::Error, format!("Update download failed: {e:#}")),
        }
    }

    fn install(&mut self, ctx: &egui::Context) {
        let Some(scan) = &self.scan else { return };
        if game::is_running() {
            self.push(Level::Error, "Assetto Corsa Rally is running: close the game before installing.".into());
            return;
        }
        let disabled = self.config.disabled.clone();
        let result: anyhow::Result<InstallReport> = merge::install(scan, &|k| !disabled.contains(k));
        match result {
            Ok(r) => {
                match &r.stem {
                    Some(stem) => {
                        let tables: Vec<String> = r.tables.iter().map(|(k, n)| format!("{} ({n} rows)", k.file_name())).collect();
                        self.push(Level::Ok, format!("Registry {stem} written: {}", tables.join(", ")));
                    }
                    None => self.push(Level::Ok, "No conflicting menu tables: no registry needed.".into()),
                }
                self.config.installed_fingerprint = self.fingerprint();
                self.save_config();
            }
            Err(e) => self.push(Level::Error, format!("Install failed: {e:#}")),
        }
        self.start_scan(ctx);
    }

    fn delete(&mut self, ctx: &egui::Context, plan: DeletePlan) {
        if game::is_running() {
            self.push(Level::Error, "Assetto Corsa Rally is running: close the game before deleting.".into());
            return;
        }
        match merge::remove_files(plan.files.iter()) {
            Ok(()) => self.push(Level::Ok, format!("Deleted {}", plan.stages.join(", "))),
            Err(e) => self.push(Level::Error, format!("Delete failed: {e:#}")),
        }
        // The installed registry still lists the deleted stages: rebuild it.
        self.install_after_scan = self.scan.as_ref().is_some_and(|s| !s.registry_files.is_empty());
        self.start_scan(ctx);
    }

    /// Offers to replace the older copies of the first stage installed twice that the user has not kept.
    fn find_duplicate(&mut self) {
        let Some(scan) = &self.scan else { return };
        self.pending_override = scan.duplicates().into_iter().find_map(|group| {
            let mut keys: Vec<String> = group.iter().map(|&i| scan.stages[i].key()).collect();
            let older = keys.split_off(1);
            let mut sorted: Vec<&String> = keys.iter().chain(&older).collect();
            sorted.sort();
            let id = sorted.iter().map(|k| k.as_str()).collect::<Vec<_>>().join("|");
            if self.config.kept_duplicates.contains(&id) {
                return None;
            }
            let describe = |i: usize| {
                let s = &scan.stages[i];
                format!("{} — {}", s.key(), stage_files(scan, s))
            };
            let newest = &scan.stages[group[0]];
            let plan = scan::plan_delete(scan, &older);
            let shares_files =
                newest.containers.iter().flat_map(|&c| &scan.mods[c].files).any(|f| plan.files.contains(f));
            Some(PendingOverride {
                id,
                rally: newest.rally.clone(),
                name: newest.name.clone(),
                newest: describe(group[0]),
                older: group[1..].iter().map(|&i| describe(i)).collect(),
                plan,
                shares_files,
            })
        });
    }

    fn override_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_override else { return };
        let busy = self.job.is_some();
        let mut replace = false;
        let mut keep = false;
        let resp = egui::Modal::new(egui::Id::unique("override")).show(ctx, |ui| {
            ui.set_max_width(620.0);
            ui.heading("Stage already installed");
            ui.add_space(6.0);
            ui.label(format!("“{}” ({}) is installed more than once.", pending.name, pending.rally));
            ui.add_space(6.0);
            ui.label(RichText::new("Newest:").strong());
            ui.label(format!("  {}", pending.newest));
            ui.label(RichText::new("Installed before:").strong());
            for o in &pending.older {
                ui.label(format!("  {o}"));
            }
            ui.add_space(6.0);
            if pending.shares_files {
                ui.colored_label(
                    Color32::from_rgb(230, 170, 40),
                    "These copies share files, so the older one cannot be removed alone. Use Delete on the stage to keep instead.",
                );
            } else {
                ui.label("Replace the older copy with the newest one? These files will be deleted:");
                for f in &pending.plan.files {
                    ui.label(RichText::new(format!("  {}", f.display())).weak().small());
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let button = egui::Button::new(RichText::new("Replace").color(Color32::from_rgb(230, 80, 80)));
                replace = ui.add_enabled(!busy && !pending.shares_files, button).clicked();
                keep = ui.button("Keep both").clicked();
            });
        });
        if replace {
            let plan = self.pending_override.take().unwrap().plan;
            self.delete(ctx, plan);
        } else if keep {
            let id = self.pending_override.take().unwrap().id;
            self.config.kept_duplicates.insert(id);
            self.save_config();
            self.find_duplicate();
        } else if resp.should_close() {
            self.pending_override = None;
        }
    }

    fn status(&self) -> (Color32, String) {
        let Some(scan) = &self.scan else { return (Color32::GRAY, String::new()) };
        let contested = scan.mods.iter().any(|m| !m.tables.is_empty());
        if scan.registry_files.is_empty() {
            if contested {
                (Color32::from_rgb(230, 170, 40), "Registry not installed: click Install to make every checked stage available.".into())
            } else {
                (Color32::GRAY, "No stage mod overrides the menu tables: nothing to merge.".into())
            }
        } else if self.config.installed_fingerprint == self.fingerprint() {
            (Color32::from_rgb(90, 190, 90), "Registry up to date.".into())
        } else {
            (Color32::from_rgb(230, 170, 40), "Changes pending: click Install to rebuild the registry.".into())
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(28.0, 28.0)));
            ui.heading("ACR Mods Manager");
            ui.separator();
            let label = self.config.game_dir.as_ref().map_or("Game folder not found".to_string(), |d| d.display().to_string());
            ui.label(RichText::new(label).weak());
            let busy = self.job.is_some();
            if ui.add_enabled(!busy, egui::Button::new("Change…")).clicked() {
                if let Some(dir) = rfd::FileDialog::new().set_title("Select the Assetto Corsa Rally folder").pick_folder() {
                    if game::is_game_dir(&dir) {
                        self.config.game_dir = Some(dir);
                        self.save_config();
                        self.start_scan(ui.ctx());
                    } else {
                        self.push(Level::Error, format!("{} is not an Assetto Corsa Rally folder", dir.display()));
                    }
                }
            }
            if ui.add_enabled(!busy && self.config.game_dir.is_some(), egui::Button::new("Rescan")).clicked() {
                self.start_scan(ui.ctx());
            }
            if let Some(dir) = &self.config.game_dir {
                if ui.button("Open ~mods").clicked() {
                    let mods = game::mods_dir(dir);
                    let _ = std::fs::create_dir_all(&mods);
                    let _ = std::process::Command::new("explorer").arg(mods).spawn();
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (icon, tip) = if self.config.dark_mode { ("☀", "Switch to light mode") } else { ("🌙", "Switch to dark mode") };
                if ui.button(icon).on_hover_text(tip).clicked() {
                    self.config.dark_mode = !self.config.dark_mode;
                    ui.ctx().set_theme(if self.config.dark_mode { egui::Theme::Dark } else { egui::Theme::Light });
                    self.save_config();
                }
                ui.menu_button("⚙", |ui| {
                    ui.label(RichText::new(format!("ACR Mods Manager {}", update::CURRENT_VERSION)).weak());
                    if ui.checkbox(&mut self.config.check_updates, "Check for updates at startup").changed() {
                        self.save_config();
                    }
                    if ui.add_enabled(self.update_rx.is_none(), egui::Button::new("Check for updates now")).clicked() {
                        self.check_updates(ui.ctx(), true);
                        ui.close();
                    }
                });
            });
        });
    }

    fn bottom_bar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        if let Some(job) = &self.job {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&job.label);
                if let Some((done, total)) = *job.progress.lock().unwrap() {
                    let frac = if total == 0 { 1.0 } else { done as f32 / total as f32 };
                    ui.add(egui::ProgressBar::new(frac).show_percentage().desired_width(240.0));
                    ui.label(format!("{} / {}", human_size(done), human_size(total)));
                }
            });
        }
        let (color, text) = self.status();
        ui.horizontal(|ui| {
            let busy = self.job.is_some();
            let can_install = !busy && self.scan.is_some();
            if ui.add_enabled(can_install, egui::Button::new(RichText::new("Install / rebuild registry").strong())).clicked() {
                self.install(ui.ctx());
            }
            if ui.add_enabled(!busy && self.config.game_dir.is_some(), egui::Button::new("Install from zip…")).clicked() {
                if let Some(files) = rfd::FileDialog::new().add_filter("Zip archive", &["zip"]).pick_files() {
                    self.zip_queue.extend(files);
                }
            }
            ui.label(RichText::new(text).color(color));
        });
        egui::CollapsingHeader::new(format!("Log ({})", self.log.len())).id_salt("log").show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(140.0).stick_to_bottom(true).show(ui, |ui| {
                for (level, msg) in &self.log {
                    let color = match level {
                        Level::Info => ui.visuals().weak_text_color(),
                        Level::Ok => Color32::from_rgb(90, 190, 90),
                        Level::Error => Color32::from_rgb(230, 80, 80),
                    };
                    ui.label(RichText::new(msg).color(color));
                }
            });
        });
        ui.add_space(4.0);
    }

    fn stage_table(&mut self, ui: &mut egui::Ui) {
        let Some(scan) = &self.scan else {
            match (&self.scan_error, &self.config.game_dir) {
                (Some(e), _) => ui.colored_label(Color32::from_rgb(230, 80, 80), format!("Scan failed: {e}")),
                (None, None) => ui.label("Assetto Corsa Rally was not found. Use “Change…” to select the game folder."),
                (None, Some(_)) => ui.label(""),
            };
            return;
        };
        if scan.stages.is_empty() {
            ui.label("No stage mod found in the Paks folders. Drop a .zip here to install one.");
            return;
        }
        let mut toggles: Vec<(String, bool)> = Vec::new();
        let mut delete = None;
        let mut flip_rally = None;
        let busy = self.job.is_some();
        let rallies = scan.rallies();
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(24.0))
            .column(Column::exact(THUMB_SIZE.x + 8.0))
            .column(Column::initial(160.0).at_least(80.0))
            .column(Column::initial(230.0).at_least(80.0))
            .column(Column::initial(70.0))
            .column(Column::initial(110.0))
            .column(Column::initial(90.0))
            .column(Column::remainder().at_least(120.0).clip(true))
            .column(Column::exact(70.0))
            .header(22.0, |mut h| {
                for title in ["", "", "Rally", "Stage", "Variants", "Length", "Country", "Files", ""] {
                    h.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|mut body| {
                let thumb = |s: &Stage| s.image.as_ref().and_then(|(_, p)| self.thumbs.get(p));
                for range in rallies {
                    let stages = &scan.stages[range];
                    let first = &stages[0];
                    let location = first.location.display();
                    let open = self.expanded.contains(&location);
                    body.row(THUMB_SIZE.y + 8.0, |mut row| {
                        row.col(|ui| {
                            let on_count = stages.iter().filter(|s| self.enabled(&s.key())).count();
                            let mut on = on_count == stages.len();
                            let mixed = on_count > 0 && !on;
                            let checkbox = egui::Checkbox::without_text(&mut on).indeterminate(mixed);
                            if ui.add_enabled(!busy, checkbox).on_hover_text("Every stage of this rally").changed() {
                                toggles.extend(stages.iter().map(|s| (s.key(), on)));
                            }
                        });
                        row.col(|ui| thumbnail(ui, stages.iter().find_map(thumb)));
                        row.col(|ui| {
                            let tip = if open { "Hide its stages" } else { "Show its stages" };
                            let (_, icon) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::click());
                            egui::collapsing_header::paint_default_icon(ui, if open { 1.0 } else { 0.0 }, &icon);
                            let label = egui::Button::new(RichText::new(&first.rally).strong()).frame(false);
                            if (icon | ui.add(label)).on_hover_text(tip).clicked() {
                                flip_rally = Some(location.clone());
                            }
                        });
                        row.col(|ui| {
                            let n = stages.len();
                            ui.label(RichText::new(format!("{n} stage{}", if n == 1 { "" } else { "s" })).weak());
                        });
                        row.col(|ui| {
                            ui.label(stages.iter().map(|s| s.variants.len()).sum::<usize>().to_string());
                        });
                        row.col(|_| {});
                        row.col(|ui| {
                            ui.label(&first.country);
                        });
                        row.col(|ui| {
                            let mut containers: Vec<usize> = stages.iter().flat_map(|s| s.containers.iter().copied()).collect();
                            containers.sort_unstable();
                            containers.dedup();
                            let size: u64 = containers.iter().map(|&i| scan.mods[i].size).sum();
                            ui.label(RichText::new(human_size(size)).weak());
                        });
                        row.col(|_| {});
                    });
                    if !open {
                        continue;
                    }
                    for stage in stages {
                        let key = stage.key();
                        body.row(THUMB_SIZE.y + 8.0, |mut row| {
                            row.col(|ui| {
                                let mut on = self.enabled(&key);
                                if ui.add_enabled(!busy, egui::Checkbox::without_text(&mut on)).changed() {
                                    toggles.push((key.clone(), on));
                                }
                            });
                            row.col(|ui| thumbnail(ui, thumb(stage)));
                            row.col(|_| {});
                            row.col(|ui| {
                                ui.label(RichText::new(&stage.name).strong()).on_hover_text(format!("Row: {key}"));
                            });
                            row.col(|ui| {
                                let tip: Vec<String> = stage.variants.iter().map(|v| format!("{}  —  {:.2} km", v.name, v.length_km)).collect();
                                ui.label(stage.variants.len().to_string()).on_hover_text(tip.join("\n"));
                            });
                            row.col(|ui| {
                                ui.label(match stage.length_range() {
                                    Some((a, b)) if (b - a).abs() < 0.05 => format!("{a:.2} km"),
                                    Some((a, b)) => format!("{a:.1} – {b:.1} km"),
                                    None => "–".into(),
                                });
                            });
                            row.col(|ui| {
                                ui.label(&stage.country);
                            });
                            row.col(|ui| {
                                ui.label(RichText::new(stage_files(scan, stage)).weak())
                                    .on_hover_text(format!("Menu data from {}", scan.mods[stage.source].stem));
                            });
                            row.col(|ui| {
                                if ui.add_enabled(!busy, egui::Button::new("Delete")).clicked() {
                                    delete = Some(key.clone());
                                }
                            });
                        });
                    }
                }
            });
        if let Some(location) = flip_rally {
            if !self.expanded.remove(&location) {
                self.expanded.insert(location);
            }
        }
        if !toggles.is_empty() {
            for (key, on) in toggles {
                if on {
                    self.config.disabled.remove(&key);
                } else {
                    self.config.disabled.insert(key);
                }
            }
            self.save_config();
        }
        if let Some(key) = delete {
            let plan = scan::plan_delete(self.scan.as_ref().unwrap(), &[key]);
            self.pending_delete = Some(PendingDelete { plan });
        }
    }

    fn delete_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.pending_delete else { return };
        let mut confirm = false;
        let mut cancel = false;
        let resp = egui::Modal::new(egui::Id::unique("delete")).show(ctx, |ui| {
            ui.set_max_width(560.0);
            ui.heading("Delete from disk?");
            ui.add_space(6.0);
            ui.label("These stages will be removed:");
            for s in &pending.plan.stages {
                ui.label(format!("  • {s}"));
            }
            ui.add_space(6.0);
            ui.label("Files to delete:");
            for f in &pending.plan.files {
                ui.label(RichText::new(format!("  {}", f.display())).weak().small());
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                confirm = ui.button(RichText::new("Delete").color(Color32::from_rgb(230, 80, 80))).clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if cancel || resp.should_close() {
            self.pending_delete = None;
        } else if confirm {
            let plan = self.pending_delete.take().unwrap().plan;
            self.delete(ctx, plan);
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for path in dropped {
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                self.zip_queue.push_back(path);
            } else {
                self.push(Level::Error, format!("{} is not a .zip archive", path.display()));
            }
        }
        if self.config.game_dir.is_none() {
            self.zip_queue.clear();
        }
    }

    fn drop_overlay(&self, ctx: &egui::Context) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
        let rect = ctx.content_rect();
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(180));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Drop .zip files to install the mods they contain",
            egui::FontId::proportional(22.0),
            Color32::WHITE,
        );
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.scan.is_none() && self.scan_error.is_none() && self.job.is_none() && self.config.game_dir.is_some() {
            self.start_scan(&ctx);
        }
        self.handle_drops(&ctx);
        self.poll_job(&ctx);
        self.poll_update();
        self.poll_thumbnails(&ctx);

        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            if self.update.is_some() {
                ui.add_space(4.0);
                self.update_banner(ui);
            }
            ui.add_space(4.0);
        });
        egui::Panel::bottom("bottom").show(ui, |ui| self.bottom_bar(ui));
        egui::CentralPanel::default().show(ui, |ui| self.stage_table(ui));
        self.delete_dialog(&ctx);
        self.override_dialog(&ctx);
        self.drop_overlay(&ctx);
        if self.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}
