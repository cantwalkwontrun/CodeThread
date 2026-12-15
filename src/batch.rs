//! Opt-in queue. The worker never depends on repainting or an open inspector.
//! Each job lives in its own folder. Recovery only writes fixed filenames
//! under the directory chosen by the user, never paths read from a manifest.
pub(crate) mod precision;
mod worker;
use crate::{export, gpu::Renderer, scene::Scene};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
enum Format {
    #[default]
    Movie,
    Png,
    Png16,
    Exr,
}
impl Format {
    fn name(self) -> &'static str {
        match self {
            Self::Movie => "Movie",
            Self::Png => "PNG 8",
            Self::Png16 => "PNG 16",
            Self::Exr => "HDR EXR",
        }
    }
    fn suffix(self) -> &'static str {
        if self == Self::Exr { "exr" } else { "png" }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Plan {
    format: Format,
    frame: Option<u32>,
}
impl Plan {
    fn validate(self, s: &Scene) -> Result<(), String> {
        if self.format == Format::Movie {
            s.video_ready()?;
            if self.frame.is_some() {
                return Err("Select PNG or EXR for a single frame.".into());
            }
            if u64::from(s.width) * u64::from(s.height) * 4 > i32::MAX as u64 {
                return Err("Frame too large for FFmpeg. Use a sequence.".into());
            }
        } else {
            s.validate()?;
        }
        if self.frame.is_some_and(|f| f >= s.count()) {
            return Err("Frame outside this scene.".into());
        }
        Ok(())
    }
    fn checkpoint_count(self, s: &Scene) -> u32 {
        if self.format == Format::Movie {
            s.count()
        } else {
            self.count(s)
        }
    }
    fn count(self, s: &Scene) -> u32 {
        if self.frame.is_some() { 1 } else { s.total() }
    }
    fn raw_mib(self, s: &Scene) -> f64 {
        s.width as f64
            * s.height as f64
            * self.checkpoint_count(s) as f64
            * (if matches!(self.format, Format::Png16 | Format::Exr) {
                8.
            } else {
                4.
            })
            / 1048576.
    }
    fn label(self, s: &Scene) -> String {
        let range = self
            .frame
            .map_or_else(|| format!("{} frames", s.total()), |f| format!("frame {f}"));
        format!(
            "{} · {} × {} · {range} · {:.1} MiB raw · {} saved points",
            self.format.name(),
            s.width,
            s.height,
            self.raw_mib(s),
            s.finish.labels.retained()
        )
    }
}

#[derive(Clone)]
struct Job {
    identity: u64,
    path: PathBuf,
    label: String,
}

struct SavedJob {
    path: PathBuf,
    label: String,
    resumable: bool,
}
#[derive(Clone, Copy)]
struct Settings {
    repair: bool,
    codec: &'static str,
    threads: u32,
    mbps: u32,
    duty: u32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            repair: false,
            codec: "libx264",
            threads: 2,
            mbps: 32,
            duty: 100,
        }
    }
}
#[derive(Default)]
struct State {
    queue: Mutex<VecDeque<Job>>,
    paused: AtomicBool,
    cancel: AtomicBool,
    status: Mutex<Status>,
}
#[derive(Default)]
struct Status {
    progress: f32,
    message: String,
    folder: PathBuf,
    completed: usize,
    elapsed: Duration,
}

#[derive(Default)]
pub struct Batch {
    state: Arc<State>,
    worker: Option<JoinHandle<()>>,
    settings: Settings,
    format: Format,
    still: bool,
    note: String,
    diagnostics: bool,
    folder: Option<PathBuf>,
    discovered: Vec<SavedJob>,
    scanning: Option<std::sync::mpsc::Receiver<Result<Vec<SavedJob>, String>>>,
}
impl Drop for Batch {
    fn drop(&mut self) {
        self.cancel()
    }
}
impl Batch {
    pub fn active(&self) -> bool {
        self.worker.as_ref().is_some_and(|j| !j.is_finished())
    }
    pub fn cancel(&self) {
        self.state.cancel.store(true, Ordering::Release);
        if let Some(w) = &self.worker {
            w.thread().unpark()
        }
    }
    fn plan(&self, frame: u32) -> Plan {
        Plan {
            format: self.format,
            frame: (self.still && self.format != Format::Movie).then_some(frame),
        }
    }
    pub fn enqueue(&mut self, s: &Scene, folder: &Path, frame: u32) -> Result<(), String> {
        self.add(s, folder, self.plan(frame))
    }
    fn add(&mut self, s: &Scene, folder: &Path, plan: Plan) -> Result<(), String> {
        plan.validate(s)?;
        self.check_capacity()?;
        // Do not acknowledge a queued job until it is recoverable after closing.
        let job = worker::prepare(folder, s, plan)?;
        self.state.status.lock().unwrap().folder = job.path.clone();
        self.state.queue.lock().unwrap().push_back(job);
        Ok(())
    }
    fn check_capacity(&self) -> Result<(), String> {
        if self.active() {
            return Err("Stop the queue before adding jobs.".into());
        }
        if self.state.queue.lock().unwrap().len() >= 128 {
            return Err("Queue limit reached (128 jobs).".into());
        }
        Ok(())
    }
    fn recover(&self, path: PathBuf) -> Result<(), String> {
        self.check_capacity()?;
        let (s, plan, identity) = worker::restore(&path, None)?;
        let mut queue = self.state.queue.lock().unwrap();
        if queue.iter().any(|j| j.path == path) {
            return Err("This checkpoint is already queued.".into());
        }
        queue.push_back(Job {
            identity,
            path,
            label: format!("Recovered · {}", plan.label(&s)),
        });
        Ok(())
    }
    fn start(&mut self) {
        if self.active() {
            return;
        }
        let state = self.state.clone();
        state.paused.store(false, Ordering::Release);
        state.cancel.store(false, Ordering::Release);
        *state.status.lock().unwrap() = Status::default();
        let settings = self.settings;
        self.settings.repair = false;
        self.note.clear();
        match std::thread::Builder::new()
            .name("CodeThread queue".into())
            .spawn(move || {
                let started = std::time::Instant::now();
                let result = worker::run(&state, settings);
                let mut status = state.status.lock().unwrap();
                status.elapsed = started.elapsed();
                status.message = match result {
                    Ok(()) => format!("Queue finished · {} jobs", status.completed),
                    Err(e) => format!("Stopped · {e}"),
                };
            }) {
            Ok(handle) => self.worker = Some(handle),
            Err(e) => self.note = e.to_string(),
        }
    }
    fn recovery(&mut self, ui: &mut egui::Ui) {
        if let Some(scan) = &self.scanning {
            match scan.try_recv() {
                Ok(result) => {
                    self.scanning = None;
                    match result {
                        Ok(list) => {
                            self.note = format!(
                                "Found {} saved jobs. Frames are verified when the queue runs.",
                                list.len()
                            );
                            self.discovered = list;
                        }
                        Err(e) => self.note = e,
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.scanning = None;
                    self.note = "Job scan stopped.".into();
                }
                Err(_) => {
                    ui.label("Checking saved jobs…");
                    return;
                }
            }
        }
        if ui
            .button("Find saved jobs…")
            .on_hover_text("Choose a trusted output folder containing CodeThread job folders.")
            .clicked()
            && let Some(folder) = rfd::FileDialog::new().pick_folder()
        {
            self.discovered.clear();
            let (tx, rx) = std::sync::mpsc::channel();
            self.scanning = Some(rx);
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(worker::discover(&folder));
                ctx.request_repaint();
            });
        }
        if self.discovered.is_empty() {
            return;
        }
        if ui.small_button("Close saved jobs").clicked() {
            self.discovered.clear();
            return;
        }
        let mut request = None;
        egui::ScrollArea::vertical()
            .id_salt("saved render jobs")
            .max_height(220.)
            .show(ui, |ui| {
                for job in &self.discovered {
                    ui.push_id(&job.path, |ui| {
                        ui.label(&job.label);
                        ui.small(job.path.file_name().unwrap_or_default().to_string_lossy());
                        let queued = self
                            .state
                            .queue
                            .lock()
                            .unwrap()
                            .iter()
                            .any(|j| j.path == job.path);
                        if queued {
                            ui.small("Already queued");
                        } else if job.resumable && ui.small_button("Add to queue").clicked() {
                            request = Some(job.path.clone());
                        }
                        ui.separator();
                    });
                }
            });
        if let Some(path) = request {
            self.note = self.recover(path).err().unwrap_or_default();
        }
    }
    fn options(&mut self, ui: &mut egui::Ui, s: &Scene, frame: Option<u32>) {
        ui.horizontal_wrapped(|ui| {
            for f in [Format::Movie, Format::Png, Format::Png16, Format::Exr] {
                ui.selectable_value(&mut self.format, f, f.name());
            }
        });
        if self.format != Format::Movie {
            ui.checkbox(
                &mut self.still,
                frame.map_or_else(
                    || "Displayed frame only · waiting for preview".to_owned(),
                    |f| format!("Displayed frame only ({f})"),
                ),
            );
        }
        let plan = self.plan(frame.unwrap_or_default());
        let raw = plan.raw_mib(s);
        if self.format == Format::Movie {
            ui.small(if s.background == crate::Background::Transparent {
                "Transparent ProRes 4444 MOV + PNG checkpoints"
            } else {
                "H.264 MP4 + PNG checkpoints"
            });
        }
        if self.format == Format::Movie && s.repeats > 1 {
            ui.small(format!(
                "{} frames rendered once, reused for {} loops.",
                s.count(),
                s.repeats
            ));
        }
        if self.format == Format::Exr {
            ui.small("Linear OpenEXR · RGBA half float · premultiplied alpha");
        }
        ui.small(format!(
            "Raw frames · {raw:.1} MiB before compression and movie encoding"
        ));
        ui.small("Queueing saves the scene, labels and any embedded image immediately. Removing a job keeps its folder for recovery. Use a private destination.");
        if ui
            .button(
                self.folder
                    .as_ref()
                    .map_or("Choose output folder…", |_| "Change output folder…"),
            )
            .clicked()
            && let Some(path) = rfd::FileDialog::new().pick_folder()
        {
            self.folder = Some(path)
        }
        if let Some(path) = self.folder.clone() {
            ui.small(path.display().to_string());
            if ui
                .add_enabled(
                    plan.frame.is_none() || frame.is_some(),
                    egui::Button::new("Queue current scene"),
                )
                .clicked()
            {
                self.note = self.add(s, &path, plan).err().unwrap_or_default();
            }
        }
        self.recovery(ui);
        if ui.button("Recover job folder…").on_hover_text("Choose a trusted CodeThread job folder containing scene.json and job.json. Existing frames are reused. Encoding restarts from the saved frames.").clicked()
            && let Some(path)=rfd::FileDialog::new().pick_folder(){
            self.note=self.recover(path).err().unwrap_or_default();
        }
        ui.checkbox(&mut self.settings.repair,"Rebuild damaged checkpoints")
            .on_hover_text("Preserve unverified frames and checksums in a separate folder, then render those frames again. Applies to the next queue run.");
        ui.collapsing("Queue settings · resources and encoding",|ui|{
            ui.small("Applies to all queued jobs on start. Transparent movies always use ProRes 4444 MOV.");
            ui.add(egui::Slider::new(&mut self.settings.duty,10..=100).suffix("%").text("Render duty")).on_hover_text("Adds idle time between frames. Approximate, not a driver-level GPU cap.");
            ui.add(egui::Slider::new(&mut self.settings.threads,1..=16).text("FFmpeg threads"));
            ui.label("Opaque movies · H.264 MP4");
            ui.horizontal_wrapped(|ui|{
                for (id,label) in [("libx264","CPU"),("h264_nvenc","NVIDIA"),("h264_amf","AMD"),("h264_qsv","Intel")]{
                    ui.selectable_value(&mut self.settings.codec,id,label);
                }
            });
            if self.settings.codec!="libx264"{
                ui.add(egui::Slider::new(&mut self.settings.mbps,1..=500).text("Mbps"));
                ui.small(format!("Target {:.1} MiB for current movie. Needs compatible FFmpeg and drivers. If encoding fails, choose CPU and restart the queue.",self.settings.mbps as f64*1e6*s.total() as f64/s.rate()/8./1048576.));
            }else{ui.small("CPU encoding uses each scene’s CRF.");}
        });
    }
    pub fn panel(&mut self, ui: &mut egui::Ui, s: &Scene, frame: Option<u32>) {
        let active = self.active();
        if !active
            && let Some(handle) = self.worker.take()
            && handle.join().is_err()
        {
            self.note = "Worker failed. Recover saved job folders to continue.".into();
        }
        let n = self.state.queue.lock().unwrap().len();
        ui.separator();
        egui::CollapsingHeader::new(format!("Render queue · {n}"))
            .id_salt("batch-v1")
            .default_open(true)
            .show(ui, |ui| {
                if active {
                    let cancelled = self.state.cancel.load(Ordering::Acquire);
                    ui.add_enabled_ui(!cancelled, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let paused = self.state.paused.load(Ordering::Acquire);
                            if ui.button(if paused { "Resume" } else { "Pause" }).clicked() {
                                self.state.paused.store(!paused, Ordering::Release);
                                if let Some(w) = &self.worker {
                                    w.thread().unpark()
                                }
                            }
                            if ui.button("Stop and keep frames").clicked() {
                                self.cancel();
                            }
                        })
                    });
                    if cancelled {
                        ui.small("Stopping…");
                    }
                    if !cancelled && self.state.paused.load(Ordering::Acquire) {
                        ui.small("Pauses at the next frame boundary.");
                    }
                    ui.ctx().request_repaint_after(Duration::from_millis(250));
                } else {
                    self.options(ui, s, frame);
                    if ui
                        .add_enabled(n > 0, egui::Button::new("Start queue"))
                        .clicked()
                    {
                        self.start()
                    }
                }
                if !self.note.is_empty() {
                    ui.label(&self.note);
                }
                ui.checkbox(&mut self.diagnostics,"Performance diagnostics");
                if self.diagnostics {
                    ui.small("Current scene");
                    ui.small(export::estimate(s));
                    ui.small(format!("{} samples per pixel at base optics. {} MiB renderer budget. Tile area up to {2} × {2} pixels.",s.visual.samples(),s.visual.budget,s.visual.tile_limit()));
                    ui.small(format!("Queue encoder {} for opaque movies. {} threads per codec.",self.settings.codec,self.settings.threads));
                    for gpu in crate::gpu::adapters(){ui.small(gpu);}
                }
                let state = self.state.status.lock().unwrap();
                if self.diagnostics && !state.elapsed.is_zero(){
                    ui.small(format!("Last queue run {:.1} s including pauses.", state.elapsed.as_secs_f64()));
                }
                if active {
                    ui.add(egui::ProgressBar::new(state.progress).show_percentage());
                }
                if !state.message.is_empty() {
                    ui.label(&state.message);
                }
                if !state.folder.as_os_str().is_empty() {
                    ui.small(state.folder.display().to_string());
                    #[cfg(windows)]
                    if ui.button("Open job folder").clicked() && let Err(e)=std::process::Command::new("explorer.exe").arg(&state.folder).spawn(){self.note=e.to_string();}
                    if ui.button("Copy job path").clicked() {
                        ui.ctx().copy_text(state.folder.display().to_string());
                    }
                }
                drop(state);
                {
                    let mut queue = self.state.queue.lock().unwrap();
                    let mut remove = None;
                    for (i, job) in queue.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if !active && ui.small_button("Remove").clicked() {
                                    remove = Some(i)
                                }
                                ui.label(format!("{}. {}", i + 1, job.label))
                                    .on_hover_text(job.path.display().to_string());
                            })
                        });
                    }
                    if let Some(i) = remove {
                        queue.remove(i);
                    }
                }
            });
    }
}
