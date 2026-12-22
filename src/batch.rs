//! Opt-in queue. The worker never depends on repainting or an open inspector.
//! Each job lives in its own folder. Recovery only writes fixed filenames
//! under the directory chosen by the user, never paths read from a manifest.
pub(crate) mod precision;
mod worker;
use crate::studio::NumericUi;
use crate::studio::icons::Icon;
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
    fn summary(self, s: &Scene) -> String {
        let alpha = s.background == crate::Background::Transparent;
        let format = match self.format {
            Format::Movie if alpha => "ProRes 4444 MOV",
            Format::Movie => "H.264 MP4",
            other => other.name(),
        };
        let range = match self.frame {
            Some(frame) => format!("Frame {frame} only"),
            None => format!(
                "{} fps · {:.3} s total · {} {} · {} frames",
                s.rate_name(),
                s.period() * f64::from(s.repeats),
                s.repeats,
                if s.repeats == 1 { "loop" } else { "loops" },
                s.total()
            ),
        };
        format!(
            "{} · {} × {} · {format} · {}\n{range}",
            s.workflow.title(),
            s.width,
            s.height,
            if alpha { "alpha" } else { "opaque" }
        )
    }
    fn label(self, s: &Scene) -> String {
        format!(
            "{} · {:.1} MiB raw · {} saved points",
            self.summary(s),
            self.raw_mib(s),
            s.finish.labels.retained()
        )
    }
}

pub(crate) fn delivery_summary(s: &Scene) -> String {
    Plan {
        format: Format::Movie,
        frame: None,
    }
    .summary(s)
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
    requeue: bool,
    movie: Option<PathBuf>,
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
    finished: AtomicBool,
}
// Publish inactivity before requesting the final frame. The UI can receive
// this wakeup before JoinHandle::is_finished becomes true.
struct Completion(Arc<State>, egui::Context);
impl Drop for Completion {
    fn drop(&mut self) {
        self.0.finished.store(true, Ordering::Release);
        self.1.request_repaint();
    }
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
    preparing: bool,
    checking: bool,
    settings: Settings,
    format: Format,
    still: bool,
    note: String,
    diagnostics: bool,
    folder: Option<PathBuf>,
    discovered: Vec<SavedJob>,
    scan_folder: Option<PathBuf>,
    refresh_saved: bool,
    scanning: Option<std::sync::mpsc::Receiver<Result<Vec<SavedJob>, String>>>,
}
impl State {
    fn insert(&self, job: Job) -> Result<(), String> {
        let path = job.path.clone();
        {
            let mut queue = self.queue.lock().unwrap();
            if queue.iter().any(|j| j.path == path) {
                return Err("This checkpoint is already queued.".into());
            }
            queue.push_back(job);
        }
        self.status.lock().unwrap().folder = path;
        Ok(())
    }
}
impl Drop for Batch {
    fn drop(&mut self) {
        self.cancel()
    }
}
impl Batch {
    pub fn active(&self) -> bool {
        self.worker.is_some() && !self.state.finished.load(Ordering::Acquire)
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
    #[cfg(test)]
    fn enqueue(&mut self, s: &Scene, folder: &Path, frame: u32) -> Result<(), String> {
        self.add(s, folder, self.plan(frame))
    }
    #[cfg(test)]
    fn add(&mut self, s: &Scene, folder: &Path, plan: Plan) -> Result<(), String> {
        self.check_capacity()?;
        self.state.insert(worker::prepare(folder, s, plan)?)
    }

    pub fn enqueue_async(
        &mut self,
        ctx: &egui::Context,
        s: &Scene,
        folder: &Path,
        frame: u32,
    ) -> Result<(), String> {
        self.check_capacity()?;
        let (scene, path, plan) = (s.clone(), folder.to_owned(), self.plan(frame));
        self.background(ctx, "Saving scene snapshot…", move |state| {
            state.insert(worker::prepare_checked(&path, &scene, plan, &state.cancel)?)?;
            Ok("Added to queue.".into())
        })
    }
    fn restore_async(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        fresh: bool,
    ) -> Result<(), String> {
        self.check_capacity()?;
        self.background(ctx, "Reading saved job…", move |state| {
            state.insert(worker::recover_checked(path, fresh, &state.cancel)?)?;
            Ok(if fresh {
                "New job saved in a separate folder."
            } else {
                "Added saved job to queue."
            }
            .into())
        })
    }
    fn background(
        &mut self,
        ctx: &egui::Context,
        label: &str,
        task: impl FnOnce(&State) -> Result<String, String> + Send + 'static,
    ) -> Result<(), String> {
        if self.active() {
            return Err("Wait for the current operation to finish.".into());
        }
        let state = self.state.clone();
        let ctx = ctx.clone();
        state.cancel.store(false, Ordering::Release);
        state.finished.store(false, Ordering::Release);
        self.worker = None;
        *state.status.lock().unwrap() = Status {
            message: label.into(),
            ..Default::default()
        };
        self.worker = Some(
            std::thread::Builder::new()
                .name("CodeThread job preparation".into())
                .spawn(move || {
                    let _completion = Completion(state.clone(), ctx);
                    let result = task(&state);
                    state.status.lock().unwrap().message =
                        result.unwrap_or_else(|e| format!("Queue · {e}"));
                })
                .map_err(|e| e.to_string())?,
        );
        self.preparing = true;
        self.checking = false;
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
    #[cfg(test)]
    fn recover(&self, path: PathBuf) -> Result<(), String> {
        self.check_capacity()?;
        self.state.insert(worker::recover_job(path, false)?)
    }
    fn start(&mut self, ctx: &egui::Context) {
        if self.active() {
            return;
        }
        let ctx = ctx.clone();
        self.preparing = false;
        self.checking = false;
        let state = self.state.clone();
        state.paused.store(false, Ordering::Release);
        state.cancel.store(false, Ordering::Release);
        state.finished.store(false, Ordering::Release);
        self.worker = None;
        *state.status.lock().unwrap() = Status::default();
        let settings = self.settings;
        self.settings.repair = false;
        self.note.clear();
        match std::thread::Builder::new()
            .name("CodeThread queue".into())
            .spawn(move || {
                let _completion = Completion(state.clone(), ctx);
                let started = std::time::Instant::now();
                let result = worker::run(&state, settings);
                let mut status = state.status.lock().unwrap();
                status.elapsed = started.elapsed();
                status.message = match result {
                    Ok(()) => format!("Queue finished · {} jobs", status.completed),
                    Err(e) => format!("Stopped · {e}"),
                };
            }) {
            Ok(handle) => {
                self.worker = Some(handle);
                self.refresh_saved = self.scan_folder.is_some();
            }
            Err(e) => self.note = e.to_string(),
        }
    }
    fn scan_saved(&mut self, ctx: &egui::Context, folder: PathBuf) {
        self.scan_folder = Some(folder.clone());
        self.discovered.clear();
        let (tx, rx) = std::sync::mpsc::channel();
        self.scanning = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(worker::discover(&folder));
            ctx.request_repaint();
        });
    }
    fn refresh_if_needed(&mut self, ctx: &egui::Context) {
        if !self.active()
            && std::mem::take(&mut self.refresh_saved)
            && let Some(folder) = self.scan_folder.clone()
        {
            self.scan_saved(ctx, folder);
        }
    }
    fn recovery(&mut self, ui: &mut egui::Ui) {
        self.refresh_if_needed(ui.ctx());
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
                            if list.is_empty() {
                                self.scan_folder = None;
                            }
                            self.discovered = list;
                        }
                        Err(e) => {
                            self.scan_folder = None;
                            self.note = e;
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.scanning = None;
                    self.scan_folder = None;
                    self.note = "Job scan stopped.".into();
                }
                Err(_) => {
                    ui.label("Checking saved jobs…");
                    return;
                }
            }
        }
        if ui
            .add(Icon::Search.action("Find saved jobs…"))
            .on_hover_text("Choose a trusted output folder containing CodeThread job folders.")
            .clicked()
            && let Some(folder) = rfd::FileDialog::new().pick_folder()
        {
            self.scan_saved(ui.ctx(), folder);
        }
        if self.discovered.is_empty() {
            return;
        }
        if ui
            .small_button("Close saved jobs")
            .on_hover_text("Return to the queue without adding any saved jobs.")
            .clicked()
        {
            self.discovered.clear();
            self.scan_folder = None;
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
                        } else if job.resumable
                            && ui
                                .small_button("Add to queue")
                                .on_hover_text(
                                    "Resume this saved snapshot. Frames are checked when the queue starts.",
                                )
                                .clicked()
                        {
                            request = Some((job.path.clone(),false));
                        }
                        if let Some(movie)=&job.movie {
                            #[cfg(windows)]
                            if ui.small_button("Open movie").on_hover_text("Play the existing movie in your default Windows player.").clicked(){
                                self.note=match movie.symlink_metadata(){
                                    Ok(meta) if meta.is_file()=>std::process::Command::new("explorer.exe").arg(movie).spawn().err().map(|e|e.to_string()).unwrap_or_default(),
                                    _=>"Movie missing or no longer a regular file. Scan again.".into(),
                                };
                            }
                            #[cfg(not(windows))]
                            ui.small(movie.display().to_string());
                        }
                        if job.requeue && ui.small_button("Requeue as new").on_hover_text("Save a fresh copy beside the old job and render from scratch. Original files stay untouched.").clicked(){
                            request=Some((job.path.clone(),true));
                        }
                        ui.separator();
                    });
                }
            });
        if let Some((path, fresh)) = request {
            self.note = self
                .restore_async(ui.ctx(), path, fresh)
                .err()
                .unwrap_or_default();
        }
    }
    fn invalidate_preflight(&mut self) {
        if self.checking && !self.active() {
            self.state.status.lock().unwrap().message.clear();
            self.checking = false;
        }
    }

    fn options(&mut self, ui: &mut egui::Ui, s: &Scene, frame: Option<u32>) {
        ui.strong("New job destination");
        if ui
            .add(
                Icon::Folder.action(
                    self.folder
                        .as_ref()
                        .map_or("Choose output folder…", |_| "Change output folder…"),
                ),
            )
            .on_hover_text(
                "Choose where new jobs store their scenes, frames and completed exports.",
            )
            .clicked()
            && let Some(path) = rfd::FileDialog::new().pick_folder()
        {
            self.folder = Some(path)
        }
        if let Some(path) = &self.folder {
            ui.label(path.display().to_string());
        }
        ui.horizontal_wrapped(|ui| {
            for f in [Format::Movie, Format::Png, Format::Png16, Format::Exr] {
                ui.radio_value(&mut self.format, f, f.name())
                    .on_hover_text(match f {
                        Format::Movie => "Encode the rendered frames as a video file.",
                        Format::Png => "Save 8-bit PNG files for general viewing.",
                        Format::Png16 => "Save 16-bit PNG files for finer colour gradients.",
                        Format::Exr => "Preserve high dynamic range in EXR files for compositing.",
                    });
            }
        });
        if self.format != Format::Movie {
            ui.checkbox(
                &mut self.still,
                frame.map_or_else(
                    || "Displayed frame only · waiting for preview".to_owned(),
                    |f| format!("Displayed frame only ({f})"),
                ),
            ).on_hover_text("Export only the frame currently visible in the preview instead of a complete sequence.");
        }
        let plan = self.plan(frame.unwrap_or_default());
        let waiting = plan.frame.is_some() && frame.is_none();
        if !waiting {
            ui.label(plan.summary(s));
        }
        ui.small("Choose a private folder. Queueing saves the scene, labels and any embedded image now. Later edits leave the snapshot unchanged. Removing the job keeps its files.");
        let problem = if self.folder.is_none() {
            Some("Choose an output folder first.".to_owned())
        } else if waiting {
            Some("Wait for the preview or clear Displayed frame only.".to_owned())
        } else {
            plan.validate(s).err()
        };
        if self.folder.is_some()
            && let Some(message) = &problem
        {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
        if ui
            .add_enabled(problem.is_none(), Icon::Add.action("Queue current scene"))
            .on_hover_text("Save the current scene and output settings in a new job folder.")
            .on_disabled_hover_text(
                problem
                    .as_deref()
                    .unwrap_or("Finish the current edit first."),
            )
            .clicked()
            && let Some(path) = self.folder.clone()
        {
            self.note = self
                .enqueue_async(ui.ctx(), s, &path, frame.unwrap_or_default())
                .err()
                .unwrap_or_default();
        }
        let raw = plan.raw_mib(s);
        if self.format == Format::Movie {
            ui.small("Movie jobs keep PNG checkpoints for recovery.");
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
        let recovery=egui::CollapsingHeader::new((crate::studio::icons::Icon::Refresh.atom(),"Recover saved jobs")).open((crate::studio::target(ui)==Some("Recovery and checksums")).then_some(true)).show(ui, |ui| {
            self.recovery(ui);
            if ui.add(Icon::Folder.action("Recover job folder…")).on_hover_text("Choose a trusted CodeThread job folder containing scene.json and job.json. Existing frames are reused. Encoding restarts from the saved frames.").clicked()
                && let Some(path)=rfd::FileDialog::new().pick_folder(){
                self.note=self.restore_async(ui.ctx(),path,false).err().unwrap_or_default();
            }
            if ui.add(Icon::Copy.action("Requeue as new…")).on_hover_text("Choose a trusted job folder. Save a new scene and render plan next to it without reusing its frames.").clicked()
                && let Some(path)=rfd::FileDialog::new().pick_folder(){
                self.note=self.restore_async(ui.ctx(),path,true).err().unwrap_or_default();
            }
        }).header_response.on_hover_text("Find, resume or copy a saved job from a trusted folder.");
        crate::studio::reveal(&recovery, "Recovery and checksums");
        ui.collapsing((crate::studio::icons::Icon::Settings.atom(),"Queue settings · resources and encoding"),|ui|{
            ui.checkbox(&mut self.settings.repair,"Rebuild damaged checkpoints")
                .on_hover_text("Preserve unverified frames and checksums in a separate folder, then render those frames again. Applies to the next queue run.");
            ui.small("Applies to all queued jobs on start. Transparent movies always use ProRes 4444 MOV.");
            ui.number(egui::Slider::new(&mut self.settings.duty,10..=100).suffix("%").text("Render duty")).on_hover_text("Adds idle time between frames. Approximate, not a driver-level GPU cap.");
            ui.number(egui::Slider::new(&mut self.settings.threads,1..=16).text("FFmpeg threads")).on_hover_text("Limit how many CPU threads FFmpeg can use when encoding.");
            ui.label("Opaque movies · H.264 MP4");
            ui.horizontal_wrapped(|ui|{
                for (id,label) in [("libx264","CPU"),("h264_nvenc","NVIDIA"),("h264_amf","AMD"),("h264_qsv","Intel")]{
                    ui.radio_value(&mut self.settings.codec,id,label).on_hover_text("Select the processor and encoder used to compress the movie.");
                }
            });
            if self.settings.codec!="libx264"{
                ui.number(egui::Slider::new(&mut self.settings.mbps,1..=500).text("Mbps")).on_hover_text("Set the target video bitrate. Higher values usually produce larger files.");
                ui.small(format!("Target {:.1} MiB for current movie. Needs compatible FFmpeg and drivers. If encoding fails, choose CPU and restart the queue.",self.settings.mbps as f64*1e6*s.total() as f64/s.rate()/8./1048576.));
            }else{ui.small("CPU encoding uses each scene’s CRF.");}
        }).header_response.on_hover_text("Adjust the encoder and processing limits for future jobs.");
    }
    pub fn panel(&mut self, ui: &mut egui::Ui, s: &Scene, frame: Option<u32>) {
        let active = self.active();
        if !active
            && self.worker.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(handle) = self.worker.take()
            && handle.join().is_err()
        {
            self.note = "Worker failed. Recover saved job folders to continue.".into();
        }
        let n = self.state.queue.lock().unwrap().len();
        egui::CollapsingHeader::new((crate::studio::icons::Icon::Queue.atom(),format!("Render queue · {n}")))
            .id_salt("batch-v1")
            .default_open(true)
            .show(ui, |ui| {
                if active && self.preparing {
                    ui.spinner();
                    if self.checking && ui.button("Stop check").on_hover_text("Stop the queue inspection and leave saved jobs unchanged.").clicked(){self.cancel();}
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                } else if active {
                    let cancelled = self.state.cancel.load(Ordering::Acquire);
                    ui.add_enabled_ui(!cancelled, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let paused = self.state.paused.load(Ordering::Acquire);
                            if ui.button(if paused { "Resume" } else { "Pause" }).on_hover_text("Pause processing at a safe point or continue the paused job.").clicked() {
                                self.state.paused.store(!paused, Ordering::Release);
                                if let Some(w) = &self.worker {
                                    w.thread().unpark()
                                }
                            }
                            if ui.button("Stop and keep frames").on_hover_text("Stop the queue and retain completed frames so you can resume later.").clicked() {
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
                    if n>0 && ui.add(Icon::Check.action("Queue preflight")).on_hover_text("Check saved snapshots, free disk space and advertised encoders without rendering. Drivers are tested at render time.").clicked(){
                        let codec=self.settings.codec;
                        self.note=self.background(ui.ctx(),"Checking queued snapshots…",move|state|worker::preflight(state,codec)).err().unwrap_or_default();
                        self.checking=self.note.is_empty();
                    }
                    let previous_codec=self.settings.codec;
                    self.options(ui, s, frame);
                    if self.settings.codec!=previous_codec {
                        self.invalidate_preflight();
                    }
                    if n > 0 && ui
                        .add(Icon::Play.action("Start queue")).on_hover_text("Begin processing waiting jobs in order.")
                        .clicked()
                    {
                        self.start(ui.ctx())
                    }
                }
                if !self.note.is_empty() {
                    ui.label(&self.note);
                }
                ui.checkbox(&mut self.diagnostics,"Performance diagnostics").on_hover_text("Show current editor estimates and queue timing. Use Queue preflight to check saved jobs.");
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
                if active && !self.preparing {
                    ui.add(egui::ProgressBar::new(state.progress).show_percentage());
                }
                if !state.message.is_empty() {
                    if self.checking && !active {
                        egui::ScrollArea::vertical().id_salt("queue-preflight").max_height(260.).show(ui,|ui|{ui.label(&state.message);});
                    }else{ ui.label(&state.message); }
                }
                if !state.folder.as_os_str().is_empty() {
                    ui.small(state.folder.display().to_string());
                    #[cfg(windows)]
                    if ui.add(Icon::Folder.action("Open job folder")).on_hover_text("Open the folder containing this job’s scene and rendered files.").clicked() && let Err(e)=std::process::Command::new("explorer.exe").arg(&state.folder).spawn(){self.note=e.to_string();}
                    if ui.add(Icon::Copy.action("Copy job path")).on_hover_text("Copy the full path of this job’s folder to the clipboard.").clicked() {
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
                                if !active && !self.active() && ui.small_button("Remove").on_hover_text("Remove this entry from the queue. Its files stay on disk.").clicked() {
                                    remove = Some(i)
                                }
                                ui.label(format!("{}. {}", i + 1, job.label))
                                    .on_hover_text(job.path.display().to_string());
                            });
                            ui.small(job.path.display().to_string());
                        });
                    }
                    if let Some(i) = remove {
                        queue.remove(i);
                        drop(queue);
                        self.invalidate_preflight();
                    }
                }
            }).header_response.on_hover_text("Show queued scenes, progress and controls for starting or stopping a render.");
    }
}

#[test]
fn delivery_summary_uses_rounded_frames_and_actual_plan() {
    let mut scene = Scene {
        seconds: 1,
        speed: 2.,
        repeats: 2,
        background: crate::Background::Solid,
        ..Default::default()
    };
    scene.set_rate("30000/1001").unwrap();
    let movie = delivery_summary(&scene);
    assert!(movie.contains(scene.workflow.title()));
    assert!(movie.contains("1920 × 1080"));
    assert!(movie.contains("H.264 MP4 · opaque"));
    assert!(movie.contains("30000/1001 fps · 1.001 s total · 2 loops · 30 frames"));
    scene.background = crate::Background::Transparent;
    assert!(delivery_summary(&scene).contains("ProRes 4444 MOV · alpha"));
    let still = Plan {
        format: Format::Exr,
        frame: Some(4),
    }
    .summary(&scene);
    assert!(still.contains("HDR EXR · alpha"));
    assert!(still.contains("Frame 4 only"));
    assert!(!still.contains("loops"));
}

#[test]
fn saved_job_search_forgets_empty_failed_and_disconnected_scans() {
    for result in [Some(Ok(Vec::new())), Some(Err("Unavailable".into())), None] {
        let (tx, rx) = std::sync::mpsc::channel();
        if let Some(result) = result {
            assert!(tx.send(result).is_ok());
        }
        drop(tx);
        let mut queue = Batch::default();
        queue.scan_folder = Some(PathBuf::from("unused"));
        queue.scanning = Some(rx);
        let _ = egui::Context::default().run_ui(Default::default(), |ui| queue.recovery(ui));
        assert!(queue.scan_folder.is_none() && queue.scanning.is_none());
    }
}
