//! Opt-in project monitoring, rolling trace ingest and structural mapping.
use crate::studio::Choice as _;
use crate::{
    activity::{self, Workflow},
    mapping::Mode,
    project,
    scene::Scene,
    structure::Profile,
};
use eframe::egui::{self, Ui};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Live {
    pub dependencies: bool,
    pub heat: Heat,
    pub focus: Option<usize>,
    pub travel: bool,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub enum Heat {
    #[default]
    Off,
    Frequency,
    Duration,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub enum Outcome {
    #[default]
    Normal,
    Error,
    Retry,
    Recovered,
}
impl Outcome {
    pub fn read(row: &serde_json::Value) -> Self {
        let status = row["status"]
            .as_str()
            .or_else(|| row["args"]["status"].as_str())
            .unwrap_or_default();
        match status.to_ascii_lowercase().as_str() {
            "failed" | "failure" | "error" => Self::Error,
            "retry" | "retrying" => Self::Retry,
            "recovered" | "recovery" => Self::Recovered,
            _ if row["args"]["error"].as_bool() == Some(true) => Self::Error,
            _ => Self::Normal,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "",
            Self::Error => "Failed · ",
            Self::Retry => "Retry · ",
            Self::Recovered => "Recovered · ",
        }
    }
}

// Compact local graph summaries. No commit identifiers, file paths or function names are saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Epoch {
    pub(crate) phase: f32,
    modules: usize,
    functions: usize,
    shape: [[f32; 3]; 12],
}
impl Epoch {
    pub fn valid(&self) -> bool {
        (0.0..1.0).contains(&self.phase)
            && self
                .shape
                .iter()
                .flatten()
                .all(|v| (-1.0..=1.0).contains(v))
    }
    pub fn new(p: &Profile, phase: f32) -> Self {
        let mut bins = [[0f32; 3]; 12];
        let slot = |i: usize| i * 12 / p.modules.len().max(1);
        for (i, m) in p.modules.iter().enumerate() {
            let b = &mut bins[slot(i)];
            b[0] += 1. + m.functions as f32 + 0.1 * (m.bytes as f32).ln_1p();
            b[1] += m.branches as f32;
            b[2] += m.parallel as f32 + m.recursive as f32;
        }
        for e in &p.edges {
            let k = slot(e.from);
            let angle = (slot(e.to) as f32 - k as f32) * std::f32::consts::TAU / 12.;
            let weight = (e.calls as f32 + e.imports as f32).ln_1p();
            bins[k][1] += weight * angle.sin();
            bins[k][2] += weight * angle.cos();
        }
        for b in &mut bins {
            for v in b {
                *v = ((*v * 0.25).asinh() * 0.36).tanh();
            }
        }
        Self {
            phase,
            modules: p.modules.len(),
            functions: p.functions.len(),
            shape: bins,
        }
    }
    pub fn apply(&self, s: &mut Scene, next: &Self, u: f32) {
        let mix = u.clamp(0., 1.).powi(2) * (3. - 2. * u.clamp(0., 1.));
        for (i, b) in self.shape.iter().enumerate() {
            let [size, y, z] = std::array::from_fn(|j| b[j] + mix * (next.shape[i][j] - b[j]));
            s.radii[i] *= 0.75 + 0.7 * size;
            s.knots[i][0] *= 0.92 + 0.18 * size;
            s.knots[i][1] *= 0.95 + 0.12 * y;
            s.knots[i][2] += 118. * y;
            s.knots[i][3] += 136. * z;
        }
    }
}
pub fn shape(s: &mut Scene, p: &Profile, phase: f32) {
    if s.live.travel && s.mode == Mode::Evolution && p.epochs.len() > 1 {
        let e = &p.epochs;
        let t = phase.rem_euclid(1.);
        let j = e.partition_point(|k| k.phase <= t);
        let a = &e[(j + e.len() - 1) % e.len()];
        let b = &e[j % e.len()];
        let u = (t - a.phase).rem_euclid(1.) / (b.phase - a.phase).rem_euclid(1.).max(0.000001);
        a.apply(s, b, u);
    } else if s.live.dependencies {
        let shape = p.local.dependency_shape.get_or_init(|| Epoch::new(p, 0.));
        shape.apply(s, shape, 0.);
    }
}

pub fn heatmap(p: &Profile, mode: Heat) -> Vec<f32> {
    if mode == Heat::Off || (mode == Heat::Duration && p.trace.is_empty()) {
        return vec![];
    }
    let mut score = vec![0f32; p.modules.len()];
    if p.trace.is_empty() {
        for (v, m) in score.iter_mut().zip(&p.modules) {
            *v = m.incoming as f32;
        }
    } else {
        for pulse in &p.trace {
            score[pulse.to] += if mode == Heat::Frequency {
                1.
            } else {
                pulse.duration
            };
        }
    }
    let max = score.iter().copied().fold(0., f32::max).max(f32::EPSILON);
    for value in &mut score {
        *value = (*value / max).sqrt();
    }
    score
}

pub fn function(p: &Profile, strand: usize, count: usize, focus: Option<usize>) -> usize {
    let len = p.functions.len().max(1);
    if len <= count {
        return strand % len;
    }
    // Give an unsampled symbol a deterministic slot in the reduced route buffer.
    if let Some(id) = focus.filter(|id| *id < len)
        && strand == id * count / len
        && (id * count).div_ceil(len) * len / count != id
    {
        return id;
    }
    strand * len / count
}

#[derive(Clone)]
enum Source {
    Folder(PathBuf),
    Stream(PathBuf),
    History,
}
impl Source {
    fn name(&self) -> String {
        match self {
            Self::Folder(p) | Self::Stream(p) => p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
            Self::History => "Git time travel".to_string(),
        }
    }
    fn interval(&self) -> Duration {
        match self {
            Self::Stream(_) => Duration::from_millis(400),
            _ => Duration::from_secs(3),
        }
    }
}

// Re-read a bounded tail to handle rotation, truncation and writes spanning frames.
// A producer flushes one newline-terminated Chrome Trace record per event.
#[cfg(test)]
fn tail(path: &Path, cancel: impl Fn() -> bool) -> Result<Workflow, String> {
    let (data, prefix) = tail_bytes(path)?;
    parse_tail(path, &data, prefix, cancel)
}
fn tail_bytes(path: &Path) -> Result<(Vec<u8>, bool), String> {
    use std::io::{Read, Seek, SeekFrom};
    const LIMIT: u64 = 8 * 1024 * 1024;
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut data = vec![];
    // Read one extra byte to distinguish an exact line boundary from
    // a partial record at the start of the rolling window.
    file.seek(SeekFrom::Start(len.saturating_sub(LIMIT + 1)))
        .map_err(|e| e.to_string())?;
    file.take(LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    Ok((data, len > LIMIT))
}
fn parse_tail(
    path: &Path,
    data: &[u8],
    has_prefix: bool,
    cancel: impl Fn() -> bool,
) -> Result<Workflow, String> {
    let mut lines = data.split(|b| *b == b'\n');
    if has_prefix {
        lines.next();
    }
    lines.next_back(); // Discard the incomplete last line or trailing empty slice.
    let mut rows = Vec::new();
    for line in lines
        .rev()
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        .take(4096)
    {
        if cancel() {
            return Err("Cancelled".into());
        }
        let row: serde_json::Value =
            serde_json::from_slice(line).map_err(|e| format!("Invalid JSONL record · {e}"))?;
        if !row.is_object() || row["ts"].as_f64().is_none() {
            return Err("Expected one trace event per line with numeric ts.".into());
        }
        rows.push(row);
    }
    if rows.is_empty() {
        return Err("Waiting for a complete JSON line.".into());
    }
    rows.reverse();
    project::trace_rows(path, &rows, cancel)
}
fn stream_stamp(path: &Path) -> Result<u64, String> {
    use std::hash::{Hash, Hasher};
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Trace file unavailable.".into());
    }
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    meta.len().hash(&mut hash);
    meta.modified().ok().hash(&mut hash);
    Ok(hash.finish())
}

// Stamp only successful reads. A malformed/incomplete trace should be
// parsed again on a new write, not on every timer tick. Retry I/O errors.
type Update = Result<Option<(u64, Result<Workflow, String>)>, String>;
struct Worker {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Update>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
struct Feed {
    prior: Option<Workflow>,
    source: Source,
    original: Arc<Profile>,
    stamp: Option<u64>,
    next: Instant,
    job: Option<Worker>,
    preview: Option<Workflow>,
    active: bool,
    source_weights: Option<([f32; 12], [f32; 4])>,
}
#[derive(Default)]
pub struct Monitor {
    feed: Option<Feed>,
    status: String,
    query: String,
    search: String,
    basis: std::sync::Weak<Profile>,
    matches: Vec<usize>,
    follow: bool,
    seek_latest: bool,
}
impl Monitor {
    pub fn revision_defaults(&self, current: &Workflow) -> Workflow {
        let mut raw = current.clone();
        if let Some((weights, lanes)) = self.feed.as_ref().and_then(|f| f.source_weights) {
            raw.weights = weights;
            raw.lanes = lanes;
        }
        raw
    }
    pub fn follow_frame(&mut self, s: &Scene) -> Option<u32> {
        if !std::mem::take(&mut self.seek_latest) || s.mode != Mode::Execution || !self.follow {
            return None;
        }
        let feed = self.feed.as_ref()?;
        if !feed.active
            || !matches!(feed.source, Source::Stream(_))
            || !Arc::ptr_eq(&feed.original, &s.workflow.profile)
        {
            return None;
        }
        s.workflow
            .profile
            .trace
            .last()
            .map(|p| crate::mapping::locate(p, s))
    }
    fn open(&mut self, source: Source, s: &Scene) {
        self.seek_latest = false;
        self.status = "Reading source…".into();
        self.feed = Some(Feed {
            prior: None,
            source,
            original: s.workflow.profile.clone(),
            stamp: None,
            next: Instant::now(),
            job: None,
            preview: None,
            active: false,
            source_weights: None,
        });
    }
    pub fn tick(&mut self, ctx: &egui::Context, s: &mut Scene) -> bool {
        let Some(feed) = &mut self.feed else {
            return false;
        };
        if !Arc::ptr_eq(&s.workflow.profile, &feed.original) {
            self.feed = None;
            self.status = "Source changed. Live updates stopped.".into();
            return false;
        }
        if feed.preview.is_some() {
            return false;
        }
        let mut changed = false;
        if let Some(job) = &feed.job {
            let result = match job.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Disconnected) => Err("The source reader stopped.".into()),
                Err(mpsc::TryRecvError::Empty) => return false,
            };
            feed.job = None;
            feed.next = Instant::now() + feed.source.interval();
            match result {
                Ok(Some((stamp, Err(message)))) => {
                    self.status = message;
                    feed.stamp = Some(stamp);
                }
                Ok(Some((stamp, Ok(mut w)))) => {
                    feed.stamp = Some(stamp);
                    if feed.active {
                        preserve_overrides(feed, &s.workflow, &mut w);
                        self.status = "Live · monitoring changes".into();
                        if w != s.workflow
                            || w.profile.local.included != s.workflow.profile.local.included
                            || w.profile.local.empty_sources
                                != s.workflow.profile.local.empty_sources
                            || w.profile.local.repositories != s.workflow.profile.local.repositories
                            || w.profile.local.module_repository
                                != s.workflow.profile.local.module_repository
                            || w.profile.local.paths != s.workflow.profile.local.paths
                            || w.profile.local.symbols != s.workflow.profile.local.symbols
                            || w.profile.local.excluded != s.workflow.profile.local.excluded
                            || w.profile.local.skip_reasons != s.workflow.profile.local.skip_reasons
                            || w.profile.local.trace != s.workflow.profile.local.trace
                            || w.profile.local.revisions != s.workflow.profile.local.revisions
                        {
                            feed.prior = Some(s.workflow.clone());
                            feed.original = w.profile.clone();
                            let prev = s.finish.labels.pins.len();
                            refresh(s, w);
                            if prev > s.finish.labels.pins.len() {
                                self.status = "Live · review unmatched points in Labels".into();
                            }
                            self.seek_latest = true;
                            changed = true;
                        }
                    } else {
                        self.status = "Review the source before applying.".into();
                        feed.preview = Some(w);
                    }
                }
                Ok(None) => (),
                Err(e) => {
                    self.status = e;
                    feed.stamp = None;
                    if matches!(feed.source, Source::History) {
                        self.feed = None;
                        return false;
                    }
                }
            }
        }
        if feed.preview.is_some() {
            return changed;
        }
        if Instant::now() < feed.next {
            ctx.request_repaint_after(feed.next.saturating_duration_since(Instant::now()));
            return changed;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let source = feed.source.clone();
        let old = feed.stamp;
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        let history = matches!(source, Source::History).then(|| s.workflow.clone());
        std::thread::spawn(move || {
            let halted = || stop.load(Ordering::Relaxed);
            let read = || {
                if let Source::Folder(path) = &source {
                    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
                    if !meta.is_dir() || meta.is_symlink() {
                        return Err("Select a real folder.".into());
                    }
                    return activity::changed_folder(path, old, &halted)
                        .map(|r| r.map(|(mark, w)| (mark, Ok(w))));
                }
                let mark = if let Source::Stream(path) = &source {
                    stream_stamp(path)?
                } else {
                    0
                };
                if old == Some(mark) {
                    return Ok(None);
                }
                if let Source::Stream(path) = source {
                    let (data, prefix) = tail_bytes(&path)?;
                    return Ok(Some((mark, parse_tail(&path, &data, prefix, halted))));
                }
                let w = project::time_travel(history.ok_or("No repository")?, halted)?;
                Ok(Some((mark, Ok(w))))
            };
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
                .unwrap_or_else(|_| {
                    Err("Could not read source. Previous activity retained.".into())
                });
            let _ = tx.send(answer);
            ctx.request_repaint();
        });
        feed.job = Some(Worker { cancel, rx });
        changed
    }

    pub fn panel(&mut self, ui: &mut Ui, s: &mut Scene) {
        if self.feed.as_ref().is_some_and(|f|f.prior.is_some() && f.active && Arc::ptr_eq(&f.original,&s.workflow.profile))
            && ui.button("Restore previous source").on_hover_text("Stop following and restore the preceding source revision while keeping your current visual settings.").clicked()
            && let Some(w)=self.feed.as_mut().and_then(|f|f.prior.take()) {
            self.feed=None;
            self.seek_latest=false;
            refresh(s,w);
            self.status="Previous source restored. Live updates stopped.".into();
        }
        ui.collapsing(
            (
                crate::studio::icons::Icon::Activity.atom(),
                "Live sources and history",
            ),
            |ui| self.sources(ui, s),
        )
        .header_response
        .on_hover_text("Watch a folder, follow trace events or explore Git history.");
        if s.mode != Mode::Obsidian && !s.fixed_weave {
            ui.collapsing(
                (
                    crate::studio::icons::Icon::Nodes.atom(),
                    "Dependency geometry and heatmaps",
                ),
                |ui| self.mapping(ui, s),
            )
            .header_response
            .on_hover_text("View activity on the weave by function, dependency or revision.");
        }
    }
    fn sources(&mut self, ui: &mut Ui, s: &mut Scene) {
        if self
            .feed
            .as_ref()
            .is_some_and(|feed| !Arc::ptr_eq(&s.workflow.profile, &feed.original))
        {
            self.feed = None;
            self.status = "Source changed. Live updates stopped.".into();
        }
        if self.feed.is_none() {
            ui.small("Follow a folder every 3 seconds with .gitignore enabled, or replay a rolling trace from an instrumented app. Updates stop when you change sources.");
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Watch folder…")
                    .on_hover_text("Monitor a folder for changes and preview the updated analysis.")
                    .clicked()
                    && let Some(p) = rfd::FileDialog::new().pick_folder()
                {
                    self.open(Source::Folder(p), s);
                }
                if ui
                    .button("Follow JSONL…")
                    .on_hover_text("Follow execution events appended to a local JSON Lines file.")
                    .clicked()
                    && let Some(p) = rfd::FileDialog::new()
                        .add_filter("Trace events", &["jsonl", "ndjson"])
                        .pick_file()
                {
                    self.open(Source::Stream(p), s);
                }
            });
            let p = &s.workflow.profile;
            let ready = p.local.folder.is_some() && p.local.revisions.len() >= 2;
            if ui
                .add_enabled(ready, egui::Button::new("Build Git time travel"))
                .on_hover_text("Build a timeline of project changes from Git history.")
                .on_disabled_hover_text("Build a timeline of project changes from Git history.")
                .on_disabled_hover_text(
                    "Import a single local Git folder with at least two matched commits.",
                )
                .clicked()
            {
                self.open(Source::History, s);
            }
            ui.small("Time travel reads up to 16 matched revisions from a local Git folder and interpolates structural changes. Your checkout stays unchanged.");
            ui.collapsing((crate::studio::icons::Icon::Code.atom(),"Trace format"),|ui|{
                    ui.small("Append one UTF-8 Chrome Trace event followed by a newline. Times are microseconds. Optional status values are error, retry and recovered.");
                    ui.monospace(r#"{"name":"fetch","ts":200,"dur":12,"tid":1,"status":"retry"}"#);
                    ui.small("The loop uses up to 4,096 complete lines from the last 8 MiB. It refreshes when the file changes. Names stay local.");
                }).header_response.on_hover_text("Show the expected event fields and example trace format.");
        }
        if !self.status.is_empty() {
            ui.label(&self.status);
        }
        let mut stop = false;
        if let Some(feed) = &mut self.feed {
            ui.strong(feed.source.name());
            if matches!(feed.source, Source::Stream(_)) && ui.checkbox(&mut self.follow,"Follow newest event")
                .on_hover_text("Seek to the latest recorded pulse with each update. Playback still follows the transport controls.").changed(){
                self.seek_latest=true;
            }
            if let Some(w) = &feed.preview {
                let p = &w.profile;
                match &feed.source {
                    Source::Stream(_) => {
                        ui.label(format!(
                            "{} recorded events · {} operations · {} threads",
                            p.recorded,
                            p.modules.len(),
                            p.threads
                        ));
                    }
                    Source::Folder(_) => {
                        ui.label(format!(
                            "{} files · {} excluded · {} functions · {} commits",
                            w.files,
                            p.local.excluded.len(),
                            p.functions.len(),
                            p.commits.len()
                        ));
                    }
                    Source::History => {
                        ui.label(format!(
                            "{} snapshots from {} matched commits",
                            p.epochs.len(),
                            p.commits.len()
                        ));
                    }
                }
                if !matches!(feed.source, Source::History) {
                    ui.small("This replaces the current activity. Further changes will apply automatically until stopped.");
                }
                let history = matches!(feed.source, Source::History);
                if ui
                    .button(if history {
                        "Use historical geometry"
                    } else {
                        "Apply and follow"
                    })
                    .on_hover_text("Use this source for the scene and apply its updates.")
                    .clicked()
                {
                    let w = feed.preview.take().unwrap();
                    feed.original = w.profile.clone();
                    if history {
                        apply_history(s, w);
                        self.status = "Historical geometry ready".into();
                        stop = true;
                    } else {
                        feed.source_weights = Some((w.weights, w.lanes));
                        apply(s, w);
                        feed.active = true;
                        self.seek_latest = true;
                        self.status = "Live · monitoring changes".into();
                    }
                    ui.ctx().request_repaint();
                }
            }
            if !stop
                && ui
                    .button(if feed.active {
                        "Stop following"
                    } else {
                        "Cancel source"
                    })
                    .on_hover_text("Stop receiving updates from this source.")
                    .clicked()
            {
                self.status.clear();
                stop = true;
            }
        }
        if stop {
            self.feed = None;
        }
        if self.feed.as_ref().is_some_and(|f| {
            !f.active && f.job.is_none() && f.preview.is_none() && f.next <= Instant::now()
        }) {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
    }
    fn mapping(&mut self, ui: &mut Ui, s: &mut Scene) {
        let p = &s.workflow.profile;
        if s.mode == Mode::Evolution && p.epochs.len() >= 2 {
            ui.checkbox(&mut s.live.travel, "Git time travel")
                .on_hover_text("Animate the scene using changes from the imported Git history.");
            if s.live.travel {
                ui.small(format!("{} snapshots · shape follows history and returns to the beginning. Pulses use matched commits.",p.epochs.len()));
                for (i, e) in p.epochs.iter().enumerate() {
                    ui.small(format!(
                        "{} · {:.1}% · {} modules · {} functions",
                        i + 1,
                        e.phase * 100.,
                        e.modules,
                        e.functions
                    ));
                }
            }
        }
        if !s.live.travel || s.mode != Mode::Evolution || p.epochs.is_empty() {
            ui.checkbox(
                &mut s.live.dependencies,
                "Shape folds from dependency edges",
            )
            .on_hover_text("Call and import directions change depth and branch size.");
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Heatmap");
            ui.choice(&mut s.live.heat, Heat::Off, "Off")
                .on_hover_text("Turn off the activity heatmap.");
            ui.choice(
                &mut s.live.heat,
                Heat::Frequency,
                if p.trace.is_empty() {
                    "Incoming links"
                } else {
                    "Frequency"
                },
            )
            .on_hover_text("Highlight functions by inbound links or recorded event count.");
            if !p.trace.is_empty() {
                ui.choice(&mut s.live.heat, Heat::Duration, "Total time")
                    .on_hover_text("Highlight functions by accumulated recorded duration.");
            }
        });
        if s.live.heat != Heat::Off {
            if p.trace.is_empty() && s.live.heat == Heat::Duration {
                ui.small("Duration needs a recorded trace.");
            } else {
                ui.small("Palette slots 4 to 7 · relative to the busiest module or operation. Trace durations include nested calls.");
                if s.live.focus.is_some() {
                    ui.small("Choose All functions to reveal the heatmap.");
                }
            }
        }
        if !p.outcomes.is_empty() {
            ui.small(
                "Failed events flash backwards. Retries are wider and recoveries flash forwards.",
            );
        }
        if p.functions.is_empty() {
            return;
        }
        ui.separator();
        ui.strong("Function spotlight");
        ui.small("Select a function to isolate its strand group. Large projects use representative routes. Names stay local.");
        ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Find function or file"))
            .on_hover_text("Filter the focus list by function or file name.");
        let count = s.counts().1.clamp(4, 1024) as usize;
        let all = ui.selectable_label(s.live.focus.is_none(), "All functions");
        if crate::studio::mark_selected(ui, all, s.live.focus.is_none())
            .on_hover_text("Clear the function focus and show the full project.")
            .clicked()
        {
            s.live.focus = None;
        }
        let query = self.query.trim().to_lowercase();
        let label = |i: usize| {
            let module = p.functions[i].module;
            let name = p
                .local
                .symbols
                .get(i)
                .cloned()
                .unwrap_or_else(|| format!("Function {}", i + 1));
            let path = p
                .local
                .paths
                .get(module)
                .cloned()
                .unwrap_or_else(|| format!("Module {}", module + 1));
            format!("{name} · {path}")
        };
        if let Some(id) = s.live.focus.filter(|&id| id < p.functions.len()) {
            let strands = (0..count)
                .filter(|&i| function(p, i, count, Some(id)) == id)
                .collect::<Vec<_>>();
            ui.label(format!(
                "{} · first strand {} of {} · {} assigned",
                label(id),
                strands[0] + 1,
                count,
                strands.len()
            ));
        }
        if query != self.search || self.basis.as_ptr() != Arc::as_ptr(p) {
            self.search = query;
            self.basis = Arc::downgrade(p);
            self.matches.clear();
            if !self.search.is_empty() {
                self.matches.extend(
                    (0..p.functions.len())
                        .filter(|i| label(*i).to_lowercase().contains(&self.search)),
                );
            }
        }
        let rows = if self.search.is_empty() {
            p.functions.len()
        } else {
            self.matches.len()
        };
        if rows == 0 {
            ui.label("No matches");
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt(("functions", &self.search))
            .max_height(140.)
            .show_rows(ui, ui.spacing().interact_size.y, rows, |ui, range| {
                for row in range {
                    let i = if self.search.is_empty() {
                        row
                    } else {
                        self.matches[row]
                    };
                    let name = label(i);
                    let entry =
                        ui.add(egui::Button::selectable(s.live.focus == Some(i), &name).truncate());
                    if crate::studio::mark_selected(ui, entry, s.live.focus == Some(i))
                        .on_hover_text(name)
                        .clicked()
                    {
                        s.live.focus = Some(i);
                    }
                }
            });
    }
}
fn apply_history(s: &mut Scene, preview: Workflow) {
    // Only the profile gained epochs. The user may have edited the workflow since then.
    s.workflow.profile = preview.profile;
    s.mode = Mode::Evolution;
    s.fixed_weave = false;
    s.live.travel = true;
}
// Retain edits made while following a source. Unedited parameters
// still track the analyser's updated defaults after each save.
fn preserve_overrides(feed: &mut Feed, current: &Workflow, next: &mut Workflow) {
    let mut edited = current.clone();
    if let Some((weights, lanes)) = feed.source_weights.replace((next.weights, next.lanes)) {
        edited.remember_defaults(&weights, &lanes);
    }
    next.copy_edits(&edited);
}
// Keep a spotlight only when its local symbol and module still match uniquely.
// Never let insertion of an earlier function silently move a highlight.
pub(crate) fn refresh(s: &mut Scene, w: Workflow) {
    let old = &s.workflow.profile;
    let new = &w.profile;
    let focus = s.live.focus.and_then(|id| {
        let name = old.local.symbols.get(id)?;
        let path = old.local.paths.get(old.functions.get(id)?.module)?;
        let unique_match = |p: &Profile| {
            let mut matches = p.local.symbols.iter().enumerate().filter(|(i, n)| {
                *n == name && p.local.paths.get(p.functions[*i].module) == Some(path)
            });
            let (index, _) = matches.next()?;
            matches.next().is_none().then_some(index)
        };
        unique_match(old)?;
        unique_match(new)
    });
    let keep_mode = s.mode.reason(new).is_none().then_some(s.mode);
    map_workflow(s, w);
    s.live.focus = focus;
    if let Some(mode) = keep_mode {
        s.mode = mode;
    }
}
pub(crate) fn import_source(scene: &mut Scene, w: crate::activity::Workflow, is_refresh: bool) {
    use crate::mapping::Mode;
    let old = scene.mode;
    let keep = is_refresh && old.reason(&w.profile).is_none();
    let prose = w.profile.recorded == 0
        && w.profile.parsed == 0
        && w.files <= 1
        && w.profile.local.roots.is_empty();
    if scene.mode == Mode::Obsidian && (scene.sections, scene.filaments) != (12, 164) {
        scene.auto_detail = false;
    }
    if is_refresh {
        let previous = &scene.workflow.profile.local;
        let next = &w.profile.local;
        if previous.editor_document != next.editor_document || previous.folder != next.folder {
            scene.live.focus = None;
        }
        refresh(scene, w);
    } else {
        crate::live::apply(scene, w);
    }
    if !keep && prose {
        scene.mode = Mode::Obsidian;
    }
}
pub(crate) fn apply(s: &mut Scene, w: Workflow) {
    if w.profile.recorded == 0 && !w.profile.local.roots.is_empty() {
        s.live.dependencies = true;
        if !s.fixed_weave && !s.visual.framing_edited {
            s.visual.auto_frame = true;
        }
    }
    if s.finish.labels.retained() > 0
        && (s.finish.labels.source != w.fingerprint
            || (!s.workflow.profile.local.paths.is_empty()
                && s.workflow.profile.local.paths != w.profile.local.paths))
    {
        s.finish.labels.clear();
    }
    map_workflow(s, w);
}
// Refresh only the data, preserving manual framing and dependency controls.
pub(crate) fn map_workflow(s: &mut Scene, mut w: Workflow) {
    if w.files > 0 {
        w.copy_edits(&s.workflow);
    }
    s.finish.labels.refresh(&s.workflow, &w);
    s.mode = if w.profile.recorded > 0 {
        Mode::Execution
    } else if s.mode == Mode::Evolution && !w.profile.commits.is_empty() {
        Mode::Evolution
    } else {
        Mode::Architectural
    };
    s.live.focus = None;
    s.live.travel = false;
    if w.profile.trace.is_empty() && s.live.heat == Heat::Duration {
        s.live.heat = Heat::Off;
    }
    s.workflow = w;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn history_keeps_edits_made_after_snapshot() {
        let mut s = Scene::default();
        let mut preview = s.workflow.clone();
        let epoch = Epoch::new(&preview.profile, 0.);
        Arc::make_mut(&mut preview.profile).epochs.push(epoch);
        s.workflow.stage_labels[0] = "Review".into();
        s.workflow.weights[0] = 2.;
        s.workflow.edited_weights = 1;
        apply_history(&mut s, preview);
        assert_eq!(s.workflow.profile.epochs.len(), 1);
        assert_eq!(s.workflow.stage_labels[0], "Review");
        assert_eq!(s.workflow.weights[0], 2.);
        assert_eq!(s.workflow.edited_weights, 1);
    }
    #[test]
    fn refresh_clears_spotlight_when_original_symbol_was_ambiguous() {
        let buffer = |text: &str| activity::from_buffer(text, "source.rs").unwrap();
        let mut s = Scene {
            workflow: buffer("impl A { fn run() {} } impl B { fn run() {} }"),
            ..Default::default()
        };
        let symbols = &s.workflow.profile.local.symbols;
        assert_eq!(symbols[0], symbols[1]);
        s.live.focus = Some(0);
        import_source(&mut s, buffer("impl B { fn run() {} }"), true);
        assert_eq!(s.live.focus, None);
    }
    #[test]
    fn editor_refresh_remaps_spotlight_only_in_same_document() {
        let buffer = |text: &str, document: &str| {
            let mut w = activity::from_buffer(text, "source.rs").unwrap();
            Arc::make_mut(&mut w.profile).local.editor_document = Some(document.into());
            w
        };
        let mut s = Scene {
            workflow: buffer("fn target(){}", "first"),
            mode: Mode::Architectural,
            ..Default::default()
        };
        s.live.focus = Some(0);
        let updated = "fn added(){} fn target(){}";
        import_source(&mut s, buffer(updated, "first"), true);
        assert_eq!(s.live.focus, Some(1));
        import_source(&mut s, buffer(updated, "second"), true);
        assert_eq!(s.live.focus, None);
    }
    #[test]
    fn follow_updates_after_review_and_keeps_last_good_on_error() {
        let ctx = egui::Context::default();
        let mut s = Scene::default();
        let mut m = Monitor {
            follow: true,
            ..Default::default()
        };
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let line = r#"{"ts":0,"dur":2,"tid":1,"name":"start"}"#;
        writeln!(file, "{line}").unwrap();
        m.open(Source::Stream(file.path().to_owned()), &s);
        let poll = |m: &mut Monitor, s: &mut Scene| {
            m.feed.as_mut().unwrap().next = Instant::now();
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                let changed = m.tick(&ctx, s);
                if m.feed.as_ref().unwrap().job.is_none() {
                    return changed;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("Source worker timed out");
        };
        assert!(!poll(&mut m, &mut s));
        assert!(s.workflow.profile.trace.is_empty());
        let feed = m.feed.as_mut().unwrap();
        let w = feed.preview.take().unwrap();
        feed.original = w.profile.clone();
        feed.active = true;
        apply(&mut s, w);
        let pair = r#"{"ts":10,"ph":"B","tid":1,"name":"retry","status":"retry"}
{"ts":20,"ph":"E","tid":1}"#;
        writeln!(file, "{pair}").unwrap();
        assert!(poll(&mut m, &mut s));
        assert_eq!(
            s.workflow.profile.outcomes,
            [Outcome::Normal, Outcome::Retry]
        );
        let frame = m.follow_frame(&s).unwrap();
        assert!(
            s.traffic(s.phase(frame) as f32)
                .iter()
                .any(|e| e.status == "Retry")
        );
        assert!(m.follow_frame(&s).is_none());
        writeln!(file, "bad").unwrap();
        assert!(!poll(&mut m, &mut s));
        assert_eq!(s.workflow.profile.recorded, 2);
        assert!(m.feed.as_ref().unwrap().stamp.is_some());
        let last = m.status.clone();
        assert!(!poll(&mut m, &mut s));
        assert_eq!(m.status, last);
        fs::write(file.path(), format!("{line}\n")).unwrap();
        assert!(poll(&mut m, &mut s));
        assert_eq!(s.workflow.profile.recorded, 1);
    }
    #[test]
    fn ramp_keeps_event_visible_at_located_frame() {
        let workflow = project::trace_rows(
            Path::new("fixture.json"),
            &[
                serde_json::json!({"ts":0,"dur":2}),
                serde_json::json!({"ts":805,"dur":0}),
                serde_json::json!({"ts":8000,"dur":0}),
            ],
            || false,
        )
        .unwrap();
        let mut s = Scene {
            workflow,
            mode: Mode::Execution,
            ..Default::default()
        };
        for ramp in [-0.95, 0.95] {
            for reverse in [true, false] {
                s.reverse = reverse;
                s.animation.ramp = ramp;
                let frame = crate::mapping::locate(&s.workflow.profile.trace[1], &s);
                assert!(
                    s.traffic(s.phase(frame) as f32)
                        .iter()
                        .any(|e| e.source == 1)
                );
            }
        }
    }
    #[test]
    fn rolling_window_includes_exact_boundary_and_preserves_overrides() {
        let line = br#"
{"ts":1,"name":"origin"}
{"ts":2,"name":"return"}
"#;
        let mut w = parse_tail(Path::new("test.jsonl"), line, true, || false).unwrap();
        assert_eq!(w.profile.recorded, 2);
        let mut monitor = Monitor::default();
        monitor.open(Source::History, &Scene::default());
        let feed = monitor.feed.as_mut().unwrap();
        feed.source_weights = Some((w.weights, w.lanes));
        let mut edited = w.clone();
        edited.weights[1] = 3.;
        edited.lanes[1] = 2.;
        w.weights[0] = 0.25;
        w.lanes[0] = 0.5;
        preserve_overrides(feed, &edited, &mut w);
        assert_eq!(&w.weights[..2], &[0.25, 3.]);
        assert_eq!(&w.lanes[..2], &[0.5, 2.]);
    }
    #[test]
    fn tail_accepts_only_complete_records_and_maps_outcomes() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let values = [
            r#"{"ph":"X","name":"raw-secret","ts":0,"dur":5,"status":"error"}"#,
            r#"{"ph":"X","name":"raw-secret","ts":5,"dur":3,"args":{"status":"retry"}}"#,
            r#"{"ph":"X","name":"done","ts":10,"dur":40,"status":"recovered"}"#,
        ];
        for row in &values[..2] {
            writeln!(file, "{row}").unwrap();
        }
        write!(file, "{}", values[2]).unwrap();
        assert_eq!(tail(file.path(), || false).unwrap().profile.recorded, 2);
        writeln!(file).unwrap();
        let workflow = tail(file.path(), || false).unwrap();
        let s = Scene {
            workflow,
            mode: Mode::Execution,
            ..Default::default()
        };
        let p = &s.workflow.profile;
        assert_eq!(
            p.outcomes,
            [Outcome::Error, Outcome::Retry, Outcome::Recovered]
        );
        assert_eq!(p.trace.len(), 3);
        assert_eq!(heatmap(p, Heat::Duration)[1], 1.);
        assert_eq!(heatmap(p, Heat::Frequency)[0], 1.);
        assert!(!serde_json::to_string(p).unwrap().contains("raw-secret"));
        let e = s.traffic(0.05);
        assert_eq!(e[0].status, "Failed");
        assert!(e[0].reverse);
        let e = s.traffic(0.14);
        assert_eq!(e[0].status, "Retry");
        let e = s.traffic(0.55);
        assert_eq!(e[0].status, "Recovered");
        writeln!(file, "broken").unwrap();
        assert!(tail(file.path(), || false).is_err());
    }
    #[test]
    fn watcher_refreshes_renamed_empty_sources() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.py"), "def main(): pass").unwrap();
        fs::write(dir.path().join("before.py"), "").unwrap();
        let (stamp, workflow) = activity::changed_folder(dir.path(), None, &|| false)
            .unwrap()
            .unwrap();
        let mut s = Scene {
            workflow,
            ..Default::default()
        };
        let mut monitor = Monitor::default();
        monitor.open(Source::Folder(dir.path().to_owned()), &s);
        let feed = monitor.feed.as_mut().unwrap();
        feed.stamp = Some(stamp);
        feed.active = true;
        fs::rename(dir.path().join("before.py"), dir.path().join("after.py")).unwrap();
        let ctx = egui::Context::default();
        let start = Instant::now();
        while !monitor.tick(&ctx, &mut s) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "{}",
                monitor.status
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            s.workflow
                .profile
                .local
                .included
                .iter()
                .any(|v| v == "after.py")
        );
    }
    #[test]
    fn watcher_skips_ignored_and_invalidates_old_results() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".gitignore"), "skip/\n").unwrap();
        let stamp = || activity::folder_stamp(dir.path(), &|| false).unwrap();
        let before = stamp();
        fs::create_dir(dir.path().join("skip")).unwrap();
        assert_ne!(before, stamp());
        let before = stamp();
        fs::write(dir.path().join("skip/x.rs"), "fn secret(){}").unwrap();
        assert_eq!(before, stamp());
        fs::write(dir.path().join("notes.txt"), "notes").unwrap();
        assert_ne!(before, stamp());
        let before = stamp();
        fs::write(dir.path().join(".gitignore"), "skip/\nnotes.txt\n").unwrap();
        assert_ne!(before, stamp());
        let before = stamp();
        fs::write(dir.path().join("main.rs"), "fn main(){}").unwrap();
        assert_ne!(before, stamp());
        let mut s = Scene::default();
        let mut monitor = Monitor::default();
        monitor.open(Source::Folder(dir.path().to_owned()), &s);
        s.workflow = activity::from_text("other").unwrap();
        assert!(!monitor.tick(&egui::Context::default(), &mut s));
        assert!(monitor.feed.is_none());
    }
    #[test]
    fn structural_focus_selects_unsampled_functions() {
        let workflow = activity::from_buffer(
            "fn a(){b()} fn b(){} fn c(){} fn d(){} fn private_name(){}",
            "source.rs",
        )
        .unwrap();
        let mut s = Scene {
            workflow,
            mode: Mode::Architectural,
            filaments: 4,
            auto_detail: false,
            ..Default::default()
        };
        let names = &s.workflow.profile.local.symbols;
        assert!(names.iter().any(|x| x.contains("private_name")));
        assert!(!serde_json::to_string(&s).unwrap().contains("private_name"));
        assert_eq!(s.strands().len(), 4);
        s.live.focus = Some(4);
        let strands = s.strands();
        assert_eq!(strands[3][2], 7.);
        assert_eq!(strands[0][2], 0.05);
        let before = s.layout(0.);
        s.live.dependencies = true;
        assert_ne!(before.knots, s.layout(0.).knots);
        s.fixed_weave = true;
        assert_eq!(s.layout(0.).knots, s.knots);
    }
    #[test]
    fn historical_geometry_uses_committed_revisions_and_closes() {
        let root = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            assert!(
                crate::child_job::fixture_command("git")
                    .current_dir(root.path())
                    .args([
                        "-c",
                        "user.name=Test",
                        "-c",
                        "user.email=test@example.invalid",
                        "-c",
                        "commit.gpgSign=false",
                        "-c",
                        "core.hooksPath=NUL",
                        "-c",
                        "core.autocrlf=false"
                    ])
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        git(&["init", "-q"]);
        let src = root.path().join("test.rs");
        for code in ["fn a(){}", "fn a(){b()} fn b(){}"] {
            fs::write(&src, code).unwrap();
            git(&["add", "test.rs"]);
            let before = activity::folder_stamp(root.path(), &|| false).unwrap();
            git(&["commit", "-q", "-m", "fixture"]);
            assert_ne!(
                before,
                activity::folder_stamp(root.path(), &|| false).unwrap()
            );
        }
        fs::write(&src, "fn unsaved_change(){}").unwrap();
        let workflow = activity::scan(root.path()).unwrap();
        assert!(project::time_travel(workflow.clone(), || true).is_err());
        let workflow = project::time_travel(workflow, || false).unwrap();
        let mut s = Scene {
            workflow,
            mode: Mode::Evolution,
            ..Default::default()
        };
        let p = &s.workflow.profile;
        assert_eq!(p.epochs.len(), 2);
        assert_eq!(p.epochs[1].functions, 2);
        assert_eq!(p.epochs[0].functions, 1);
        assert_eq!(fs::read_to_string(&src).unwrap(), "fn unsaved_change(){}");
        s.live.travel = true;
        assert_eq!(s.layout(0.).knots, s.layout(1.).knots);
        assert_ne!(s.layout(0.).radii, s.layout(0.5).radii);
        assert!(
            !serde_json::to_string(p)
                .unwrap()
                .contains(&p.local.revisions[0])
        );
    }
}
