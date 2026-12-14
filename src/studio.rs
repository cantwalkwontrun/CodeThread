use crate::{
    activity::{self, Workflow},
    export,
    gpu::Renderer,
    scene::Scene,
};
use crate::{mapping::Mode, project};
use eframe::egui::{self, *};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const INK: Color32 = Color32::from_rgb(8, 13, 19);
const PANEL: Color32 = Color32::from_rgb(16, 23, 31);
const MINT: Color32 = Color32::from_rgb(86, 228, 193);
const MUTED: Color32 = Color32::from_rgb(151, 169, 185);
const AMBER: Color32 = Color32::from_rgb(250, 203, 137);
fn theme(ctx: &Context) {
    ctx.set_visuals(Visuals::dark());
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(9., 7.);
        s.spacing.button_padding = vec2(11., 7.);
        s.spacing.interact_size = vec2(42., 25.);
        s.spacing.slider_width = 145.;
        s.visuals.panel_fill = PANEL;
        s.visuals.window_fill = PANEL;
        s.visuals.extreme_bg_color = INK;
        s.visuals.selection.bg_fill = Color32::from_rgb(26, 77, 72);
        s.visuals.selection.stroke.color = MINT;
        s.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(31, 43, 55);
        s.visuals.widgets.inactive.bg_fill = Color32::from_rgb(45, 59, 73);
        s.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(38, 65, 74);
        s.visuals.widgets.hovered.bg_fill = Color32::from_rgb(57, 100, 107);
        s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(211, 222, 232);
        s.visuals.widgets.noninteractive.bg_stroke.color = Color32::from_rgb(37, 50, 62);
        s.visuals.hyperlink_color = MINT;
    });
}
pub fn run(input: Option<(Result<PathBuf, String>, bool)>) -> Result<(), String> {
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1320., 810.])
            .with_min_inner_size([920., 595.])
            .with_icon(crate::brand::window_icon()?),
        ..Default::default()
    };
    eframe::run_native(
        "CodeThread",
        opts,
        Box::new(move |cc| {
            theme(&cc.egui_ctx);
            let mut studio = Studio::new()?;
            #[cfg(windows)]
            match crate::brand::tray::Tray::new(&cc.egui_ctx) {
                Ok(tray) => studio.tray = Some(tray),
                Err(e) => studio.note(Err(format!("Tray icon unavailable. {e}"))),
            }
            if let Some((path, buffer)) = input {
                studio.page = 2;
                let path = match path {
                    Ok(path) => path,
                    Err(e) => {
                        studio.note(Err(e));
                        return Ok(Box::new(studio));
                    }
                };
                if buffer {
                    studio.start(&cc.egui_ctx, "Reading source", 0, move |_, stop| {
                        let data =
                            crate::bridge::read(std::io::stdin(), stop, Duration::from_secs(15))?;
                        activity::from_buffer(
                            &data,
                            &path.file_name().unwrap_or_default().to_string_lossy(),
                        )
                        .map(|mut w| {
                            w.name = String::from("Editor buffer");
                            ResultKind::Scanned(w)
                        })
                    });
                } else {
                    studio.scan(&cc.egui_ctx, path);
                }
            }
            Ok(Box::new(studio))
        }),
    )
    .map_err(|e| e.to_string())
}
enum ResultKind {
    Scanned(Workflow),
    Preview(Workflow),
    Refresh(Workflow),
    Check(String),
    Picture(crate::Picture),
    Saved(PathBuf),
}
struct Job {
    rx: mpsc::Receiver<Result<ResultKind, String>>,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    total: u32,
    label: &'static str,
}
struct PreviewWorker {
    tx: mpsc::Sender<(Scene, u32, Context)>,
    rx: mpsc::Receiver<Result<ColorImage, String>>,
    busy: bool,
}
impl PreviewWorker {
    fn new() -> Self {
        let (tx, req) = mpsc::channel::<(Scene, u32, Context)>();
        let (reply, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut renderer = Renderer::new();
            while let Ok((scene, frame, ctx)) = req.recv() {
                let result = match &mut renderer {
                    Ok(r) => r.draw(&scene, frame).map(|data| {
                        ColorImage::from_rgba_unmultiplied(
                            [scene.width as usize, scene.height as usize],
                            &data,
                        )
                    }),
                    Err(e) => Err(e.clone()),
                };
                if reply.send(result).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            tx,
            rx,
            busy: false,
        }
    }
    fn poll(&mut self) -> Option<Result<ColorImage, String>> {
        if !self.busy {
            return None;
        }
        #[cfg(test)]
        let response = self
            .rx
            .recv_timeout(Duration::from_secs(20))
            .map_err(|_| "Preview timeout".into())
            .and_then(|r| r);
        #[cfg(not(test))]
        let response = match self.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err("Preview worker stopped".into()),
        };
        self.busy = false;
        Some(response)
    }
}
struct Studio {
    #[cfg(windows)]
    tray: Option<crate::brand::tray::Tray>,
    logo: Option<TextureHandle>,
    scene: Scene,
    preview_worker: PreviewWorker,
    texture: Option<TextureHandle>,
    cache: Option<(Scene, u32)>,
    page: usize,
    knot: usize,
    time: f64,
    last: Option<Instant>,
    hidden: bool,
    take: Option<Vec<crate::camera::Key>>,
    playing: bool,
    cinema: bool,
    job: Option<Job>,
    closing: bool,
    text: String,
    text_language: usize,
    url: String,
    auth: bool,
    source_tab: usize,
    palettes: crate::palettes::PalettePanel,
    editors: crate::ides::Editors,
    note: String,
    opt: project::Options,
    receiver: Option<crate::bridge::Receiver>,
    pending: Option<Workflow>,
    looping: bool,
    rate: String,
    preflight: String,
    inspect: bool,
    selected_event: usize,
    filter: String,
    error: bool,
}
fn title(ui: &mut Ui, t: &str) {
    ui.add_space(6.);
    ui.label(RichText::new(t).color(MINT).size(12.).strong());
}
fn value<T: egui::emath::Numeric>(
    ui: &mut Ui,
    name: &str,
    v: &mut T,
    range: std::ops::RangeInclusive<T>,
) {
    ui.horizontal(|ui| {
        let caption = ui
            .allocate_ui_with_layout(
                vec2(108., 25.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(108.);
                    ui.label(name)
                },
            )
            .inner;
        ui.spacing_mut().slider_width = 136.;
        ui.add(Slider::new(v, range).clamping(SliderClamping::Edits))
            .labelled_by(caption.id);
    });
}
#[derive(Clone, Copy)]
enum Transport {
    Restart,
    Play,
    Pause,
    Stop,
}

impl Transport {
    fn clicked(self, ui: &mut Ui) -> bool {
        let (label, tip) = match self {
            Self::Play => ("Play", "Play · Space"),
            Self::Pause => ("Pause", "Pause · Space"),
            Self::Restart => ("Restart", "Return to the start without changing playback"),
            Self::Stop => ("Stop", "Stop and return to the first frame"),
        };
        let response = ui.allocate_response(vec2(42., 32.), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
        let style = ui.style().interact(&response);
        let primary = matches!(self, Self::Play | Self::Pause);
        let bg = if primary {
            if response.hovered() {
                Color32::from_rgb(129, 250, 221)
            } else {
                MINT
            }
        } else {
            style.weak_bg_fill
        };
        let fg = if primary { INK } else { style.fg_stroke.color };
        let p = ui.painter();
        p.rect_filled(response.rect, 6., bg);
        if response.has_focus() {
            p.rect_stroke(
                response.rect.expand(2.),
                7.,
                Stroke::new(1., MINT),
                StrokeKind::Outside,
            );
        }
        let center = response.rect.center();
        let bar = |x: f32, w: f32, h: f32| {
            p.rect_filled(
                Rect::from_center_size(center + vec2(x, 0.), vec2(w, h)),
                1.,
                fg,
            );
        };
        let triangle = |left: f32, right: f32| {
            p.add(Shape::convex_polygon(
                vec![
                    center + vec2(left, -7.),
                    center + vec2(right, 0.),
                    center + vec2(left, 7.),
                ],
                fg,
                Stroke::NONE,
            ));
        };
        match self {
            Self::Play => triangle(-5., 7.),
            Self::Pause => {
                bar(-4., 4., 14.);
                bar(4., 4., 14.);
            }
            Self::Stop => bar(0., 12., 12.),
            Self::Restart => {
                bar(-6., 2., 14.);
                triangle(7., -4.);
            }
        }
        response.on_hover_text(tip).clicked()
    }
}

fn save_dialog(suffix: &str, filename: &str) -> Option<PathBuf> {
    let mut out = rfd::FileDialog::new()
        .add_filter(suffix, &[suffix])
        .set_file_name(filename)
        .save_file()?;
    if out.extension().is_none() {
        out.set_extension(suffix);
    }
    Some(out)
}
impl Studio {
    fn new() -> Result<Self, String> {
        Ok(Self {
            #[cfg(windows)]
            tray: None,
            logo: None,
            scene: Scene::default(),
            preview_worker: PreviewWorker::new(),
            texture: None,
            cache: None,
            page: 0,
            knot: 0,
            time: 0.,
            last: None,
            hidden: false,
            take: None,
            playing: true,
            cinema: false,
            job: None,
            closing: false,
            text: String::new(),
            text_language: 0,
            url: String::new(),
            auth: false,
            source_tab: 0,
            palettes: crate::palettes::PalettePanel::new(),
            editors: crate::ides::Editors::new(),
            opt: Default::default(),
            receiver: None,
            pending: None,
            looping: true,
            rate: "30".into(),
            preflight: String::new(),
            inspect: false,
            selected_event: 0,
            filter: String::new(),
            note: "Drop a folder, workspace, ZIP or source file. Open Activity for Git and traces."
                .into(),
            error: false,
        })
    }
    fn note(&mut self, res: Result<String, String>) {
        self.error = res.is_err();
        self.note = res.unwrap_or_else(|e| e);
    }
    fn frame(&self) -> u32 {
        ((self.time * self.scene.rate() + 0.00001) as u32) % self.scene.count()
    }
    fn start(
        &mut self,
        ctx: &Context,
        label: &'static str,
        total: u32,
        f: impl FnOnce(&AtomicU32, &AtomicBool) -> Result<ResultKind, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(Job {
            rx,
            progress: progress.clone(),
            cancel: cancel.clone(),
            total,
            label,
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&progress, &cancel)))
                    .unwrap_or_else(|_| Err("Worker stopped unexpectedly".into()));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    fn scan(&mut self, ctx: &Context, path: PathBuf) {
        self.scan_local(ctx, path, false);
    }
    fn scan_local(&mut self, ctx: &Context, path: PathBuf, preview: bool) {
        let opt = self.opt.clone();
        self.start(ctx, "Reading source", 0, move |_, c| {
            let w = activity::scan_options(&path, &opt, || c.load(Ordering::Relaxed))?;
            Ok(if preview {
                ResultKind::Preview(w)
            } else {
                ResultKind::Scanned(w)
            })
        });
    }
    fn apply_workflow(&mut self, w: Workflow) {
        self.pending = None;
        self.selected_event = 0;
        self.note(Ok(if w.profile.recorded > 0 {
            format!(
                "{} recorded events, {} retained",
                w.profile.recorded,
                w.profile.trace.len()
            )
        } else {
            format!(
                "{} files   /   {} tokens   /   {} skipped",
                w.files, w.tokens, w.skipped
            )
        }));
        self.scene.mode = if w.profile.recorded > 0 {
            Mode::Execution
        } else if self.scene.mode == Mode::Evolution && !w.profile.commits.is_empty() {
            Mode::Evolution
        } else if w.profile.parsed > 0 || w.files > 1 {
            Mode::Architectural
        } else {
            Mode::Obsidian
        };
        self.scene.workflow = w;
        self.time = 0.;
        self.page = 2;
    }
    fn poll(&mut self) {
        if let Some(j) = &self.job {
            let result = j.rx.try_recv();
            if j.cancel.load(Ordering::Acquire)
                && !matches!(&result, Ok(Ok(ResultKind::Saved(_))) | Err(_))
                && !matches!(&result, Ok(Err(msg)) if msg.starts_with("Sequence stopped.") || msg.starts_with("Worker stopped"))
            {
                self.job = None;
                self.note(Ok("Cancelled".into()));
                return;
            }
            match result {
                Ok(Ok(ResultKind::Scanned(w))) => {
                    self.apply_workflow(w);
                }
                Ok(Ok(ResultKind::Check(msg))) => {
                    self.preflight = msg.clone();
                    self.note(Ok(msg));
                }
                Ok(Ok(ResultKind::Picture(pic))) => {
                    self.scene.picture = Some(pic);
                    self.scene.background = crate::Background::Picture;
                    self.note(Ok("Picture loaded. Scene saves include the picture.".into()));
                }
                Ok(Ok(ResultKind::Preview(w))) => {
                    self.pending = Some(w);
                    self.note(Ok("Review the import in Activity.".into()));
                }
                Ok(Ok(ResultKind::Refresh(w))) => {
                    let mode = self.scene.mode;
                    if mode.reason(&w.profile).is_some() {
                        self.scene.mode = Mode::Architectural;
                    }
                    self.scene.workflow = w;
                    self.note(Ok("Refreshed from the connected editor.".into()));
                }
                Ok(Ok(ResultKind::Saved(p))) => self.note(Ok(format!("Saved {}", p.display()))),
                Ok(Err(e)) => self.note(Err(e)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.note(Err("Worker stopped unexpectedly".into()))
                }
                _ => return,
            }
            self.job = None;
        }
    }
    fn render(&mut self, ctx: &Context, movie: bool) {
        if let Err(e) = self.scene.validate() {
            self.note(Err(e));
            return;
        }
        let s = self.scene.clone();
        let frame = self.frame();
        if movie {
            let alpha = s.background == crate::Background::Transparent;
            if let Some(p) = if alpha {
                save_dialog("mov", "CodeThread.mov")
            } else {
                save_dialog("mp4", "CodeThread.mp4")
            } {
                self.start(ctx, "Rendering film", s.total(), move |progress, cancel| {
                    export::movie(
                        &p,
                        &s,
                        &mut Renderer::new()?,
                        |i| {
                            progress.store(i, Ordering::Relaxed);
                            !cancel.load(Ordering::Relaxed)
                        },
                        cancel,
                    )?;
                    Ok(ResultKind::Saved(p))
                });
            }
        } else if let Some(p) = save_dialog("png", "CodeThread.png") {
            self.start(ctx, "Saving frame", 0, move |_, c| {
                export::still(&p, &s, &mut Renderer::new()?, frame, c)?;
                Ok(ResultKind::Saved(p))
            });
        }
    }
    fn toggle(&mut self, ctx: &Context) {
        if self.take.is_some() {
            return;
        }
        self.cinema = !self.cinema;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.cinema));
        ctx.send_viewport_cmd(ViewportCommand::CursorVisible(!self.cinema));
    }
    fn top(&mut self, ui: &mut Ui) {
        if self.take.is_some() {
            ui.label("Recording a camera pass from the start of the loop");
            return;
        }
        ui.horizontal_centered(|ui| {
            let logo = self
                .logo
                .get_or_insert_with(|| crate::brand::logo(ui.ctx()));
            ui.add(Image::new((logo.id(), vec2(159.125, 38.))).alt_text("CodeThread"));
            ui.separator();
            ui.add_enabled_ui(self.job.is_none(), |ui| {
                if ui.button("Open scene").clicked()
                    && let Some(p) = rfd::FileDialog::new()
                        .add_filter("Scene", &["json"])
                        .pick_file()
                {
                    match export::load(&p) {
                        Ok(s) => {
                            self.palettes.loaded(&s.palette);
                            self.scene = s;
                            self.time = 0.;
                            self.rate = self.scene.rate_name();
                            self.pending = None;
                            self.note(Ok("Scene loaded".into()));
                        }
                        Err(e) => self.note(Err(e)),
                    }
                }
                if ui.button("Save as").clicked()
                    && let Some(p) = save_dialog("json", "Weave.json")
                {
                    self.note(export::save(&p, &self.scene).map(|_| "Scene saved".into()));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.job.is_none(), |ui| {
                    if ui
                        .add(
                            Button::new(
                                RichText::new(
                                    if self.scene.background == crate::Background::Transparent {
                                        "Export MOV"
                                    } else {
                                        "Export MP4"
                                    },
                                )
                                .strong()
                                .color(INK),
                            )
                            .fill(MINT),
                        )
                        .clicked()
                    {
                        self.render(ui.ctx(), true);
                    }
                    if ui.button("Save PNG").clicked() {
                        self.render(ui.ctx(), false);
                    }
                });
                if ui
                    .button("Cinema   F11")
                    .on_hover_text("Esc to return to the editor")
                    .clicked()
                {
                    self.toggle(ui.ctx());
                }
            });
        });
    }
    fn begin_take(&mut self) {
        let camera = &mut self.scene.camera;
        camera.replay = false;
        self.take = Some(vec![crate::camera::Key {
            phase: 0.,
            view: camera.view,
        }]);
        self.playing = true;
        self.time = 0.;
        self.last = None;
    }
    fn record_view(&mut self, stop: bool) {
        let phase = self.scene.phase(self.frame());
        let period = self.scene.period();
        let Some(keys) = &mut self.take else {
            return;
        };
        let camera = &mut self.scene.camera;
        // Keep the live path bounded, reserving a short smooth return to the first view.
        if self.time < period * 0.92
            && phase < 0.92
            && let Some(last) = keys.last_mut()
        {
            if phase == last.phase {
                last.view = camera.view;
            } else if phase - last.phase >= (1. / (60. * period)).max(1. / 4096.) * 0.99999 || stop
            {
                keys.push(crate::camera::Key {
                    phase,
                    view: camera.view,
                });
            }
        }
        if stop || self.time >= period * 0.92 {
            camera.path = Arc::new(self.take.take().unwrap());
            camera.replay = true;
            self.note(Ok(
                "Camera take ready. Save the scene to keep it or export the video.".into(),
            ));
        }
    }
    fn view_sliders(ui: &mut Ui, view: &mut [f32; 3]) {
        value(ui, "View angle", &mut view[0], -360.0..=360.);
        value(ui, "Tilt", &mut view[1], -180.0..=180.);
        value(ui, "Zoom ×", &mut view[2], 0.1..=5.);
    }
    fn camera_panel(&mut self, ui: &mut Ui) {
        let c = &mut self.scene.camera;
        if !c.path.is_empty() {
            ui.checkbox(&mut c.replay, "Play recorded camera");
        }
        if !c.replay {
            Self::view_sliders(ui, &mut c.view);
        }
        ui.checkbox(&mut c.automate, "Automate camera");
        if c.automate {
            value(ui, "Sweep °", &mut c.sweep, -360.0..=360.);
            value(ui, "Tilt range °", &mut c.lift, -180.0..=180.);
            value(ui, "Zoom travel", &mut c.push, 0.0..=0.8);
            value(ui, "Sweep cycles", &mut c.cycles, 1..=32);
            value(ui, "Full turns", &mut c.turns, -32..=32);
            ui.small("Adds a looping move to your manual or recorded view.");
        }
        let has_path = !c.path.is_empty();
        let can_record = self.scene.count() >= 4;
        if ui
            .add_enabled(
                can_record,
                Button::new(if has_path {
                    "Replace recording"
                } else {
                    "Record camera"
                }),
            )
            .clicked()
        {
            self.begin_take();
        }
        if can_record {
            ui.small("Move the sliders during one pass. The final 8% returns to the first view. Save as keeps your take.");
        } else {
            ui.small("Recording requires at least four frames.");
        }
        if ui.button("Reset camera").clicked() {
            self.scene.camera = Default::default();
            self.take = None;
        }
    }
    fn shape(&mut self, ui: &mut Ui) {
        ui.collapsing("Camera view", |ui| self.camera_panel(ui));
        if self.take.is_some() {
            return;
        }
        let s = &mut self.scene;
        title(ui, "WEAVE");
        if s.mode != Mode::Obsidian && !s.fixed_weave {
            ui.checkbox(&mut s.auto_detail, "Size weave from project");
        }
        if s.auto_detail && !s.fixed_weave && s.mode != Mode::Obsidian {
            let (sections, strands) = s.counts();
            ui.label(format!("{strands} filaments   /   {sections} sections"));
        } else {
            value(ui, "Filaments", &mut s.filaments, 4..=1024);
            value(ui, "Sections", &mut s.sections, 3..=48);
        }
        value(ui, "Samples", &mut s.samples, 24..=256);
        ui.small(format!(
            "{} / 4,000,000 points",
            s.counts().0 * s.counts().1 * s.samples
        ));
        ui.horizontal(|ui| {
            for (label, straight, square, profile) in [
                ("Rounded", 0., 0., 0.),
                ("Straight", 1., 0., 0.),
                ("Angular", 0.6, 0.4, 0.8),
                ("Square", 1., 1., 1.),
            ] {
                if ui
                    .selectable_label(
                        (s.straight, s.square, s.profile_square) == (straight, square, profile),
                        label,
                    )
                    .clicked()
                {
                    s.straight = straight;
                    s.square = square;
                    s.profile_square = profile;
                }
            }
        });
        value(ui, "Straightness", &mut s.straight, 0.0..=1.);
        value(ui, "Squareness", &mut s.square, 0.0..=1.);
        value(ui, "Square bundle", &mut s.profile_square, 0.0..=1.);
        value(ui, "Scale", &mut s.scale, 0.3..=1.5);
        value(ui, "Volume", &mut s.volume, 0.1..=2.5);
        value(ui, "Faceting", &mut s.facets, 0.0..=1.);
        value(ui, "Twist", &mut s.twist, -64..=64);
        value(ui, "Stream split", &mut s.split, 0.0..=2.);
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(108., 25.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(108.);
                    ui.label("Random seed");
                },
            );
            ui.add(DragValue::new(&mut s.seed).range(0..=u32::MAX));
        });
        ui.separator();
        title(ui, "4D MOTION");
        for (i, plane) in ["XW degrees", "YZ degrees", "ZW degrees"]
            .iter()
            .enumerate()
        {
            value(ui, plane, &mut s.rotation[i], -720.0..=720.);
        }
        value(ui, "Drift", &mut s.motion, 0.0..=8.);
        let mut auto = s.auto_motion > 0.;
        if ui.checkbox(&mut auto, "Automate motion").changed() {
            s.auto_motion = if auto { 1. } else { 0. };
        }
        if auto {
            value(ui, "Strength", &mut s.auto_motion, 0.05..=4.);
            value(ui, "Cycles", &mut s.auto_cycles, 1..=16);
            ui.small("Varies plane angles, drift and spin smoothly around your settings. The seed sets the rhythm.");
        }
        ui.collapsing("Movement and turns", |ui| {
            value(ui, "Speed ×", &mut s.speed, 0.125..=32.);
            value(ui, "Spin", &mut s.spin, -128..=128);
            ui.small("Signed turns and swings per loop. Negative values reverse direction.");
            for (i, plane) in ["XW", "YZ", "ZW"].iter().enumerate() {
                value(ui, &format!("{plane} turns"), &mut s.orbits[i], -128..=128);
                value(ui, &format!("{plane} swings"), &mut s.swings[i], -128..=128);
            }
            ui.small(format!("One loop in {:.3} seconds", s.period()));
        });
        ui.collapsing("Edit control points", |ui| {
            value(ui, "Point", &mut self.knot, 0..=11);
            for (i, axis) in ["X", "Y", "Z", "W"].iter().enumerate() {
                value(ui, axis, &mut s.knots[self.knot][i], -900.0..=900.);
            }
            value(ui, "Radius", &mut s.radii[self.knot], 1.0..=240.);
        });
    }
    fn light(&mut self, ui: &mut Ui) {
        let s = &mut self.scene;
        self.palettes.show(ui, &mut s.palette);
        ui.separator();
        let pick = Self::background_controls(ui, s);
        ui.separator();
        title(ui, "MATERIAL");
        value(ui, "Thread width", &mut s.thread, 0.2..=3.);
        value(ui, "Exposure", &mut s.exposure, 0.1..=3.);
        value(ui, "Bloom", &mut s.bloom, 0.0..=3.);
        value(ui, "Pulse energy", &mut s.energy, 0.0..=4.);
        if pick
            && let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    "Image",
                    &["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff"],
                )
                .pick_file()
        {
            self.start(ui.ctx(), "Loading picture", 0, move |_, _| {
                crate::Picture::load(&path).map(ResultKind::Picture)
            });
        }
    }
    fn flow(&mut self, ui: &mut Ui) {
        title(ui, "SOURCE");
        ui.horizontal(|ui| {
            for (i, label) in ["Local", "Git", "Text", "Trace", "IDEs"].iter().enumerate() {
                ui.selectable_value(&mut self.source_tab, i, *label);
            }
        });
        if self.source_tab <= 1 {
            self.git_controls(ui);
        }
        match self.source_tab {
            0 => {
                ui.horizontal(|ui| {
                    if ui.button("Folder").clicked()
                        && let Some(p) = rfd::FileDialog::new().pick_folder()
                    {
                        self.scan_local(ui.ctx(), p, true);
                    }
                    if ui.button("File or ZIP").clicked()
                        && let Some(p) = rfd::FileDialog::new().pick_file()
                    {
                        self.scan_local(ui.ctx(), p, true);
                    }
                    if ui.button("IDE project").clicked()
                        && let Some(p) = rfd::FileDialog::new()
                            .add_filter(
                                "IDE projects",
                                &[
                                    "code-workspace",
                                    "sublime-project",
                                    "sln",
                                    "slnx",
                                    "csproj",
                                    "fsproj",
                                    "vbproj",
                                    "vcxproj",
                                    "iml",
                                    "uproject",
                                    "project",
                                    "cbp",
                                    "pro",
                                    "toml",
                                    "xml",
                                    "json",
                                    "gradle",
                                    "kts",
                                    "mod",
                                    "txt",
                                ],
                            )
                            .pick_file()
                    {
                        self.scan_local(ui.ctx(), p, true);
                    }
                });
                ui.small("Use a trusted workspace, solution or project folder. Workspace files may reference several folders.");
            }
            1 => {
                ui.add(
                    TextEdit::singleline(&mut self.url)
                        .desired_width(f32::INFINITY)
                        .hint_text("https://github.com/owner/project"),
                );
                ui.checkbox(&mut self.auth, "Use Git sign-in for private access");
                if ui.button("Import repository").clicked() {
                    let url = self.url.trim().to_owned();
                    let auth = self.auth;
                    let opt = self.opt.clone();
                    self.start(ui.ctx(), "Reading source", 0, move |_, c| {
                        project::remote(&url, auth, &opt, || c.load(Ordering::Relaxed))
                            .map(ResultKind::Preview)
                    });
                }
                ui.small("HTTPS clone URLs for GitHub, GitLab and Bitbucket. Use Git Credential Manager for sign-in. Never paste tokens.");
            }
            2 => {
                ui.add(
                    TextEdit::multiline(&mut self.text)
                        .desired_width(f32::INFINITY)
                        .desired_rows(4)
                        .hint_text("Paste text, Markdown or code..."),
                );
                const LANGS: [(&str, &str); 13] = [
                    ("Auto", ""),
                    ("Text / Markdown", "txt"),
                    ("Lua", "lua"),
                    ("Rust", "rs"),
                    ("C", "c"),
                    ("C++", "cpp"),
                    ("C#", "cs"),
                    ("Go", "go"),
                    ("Python", "py"),
                    ("Java", "java"),
                    ("JavaScript", "js"),
                    ("TypeScript", "ts"),
                    ("TSX", "tsx"),
                ];
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("text-language")
                        .selected_text(LANGS[self.text_language].0)
                        .width(154.)
                        .show_ui(ui, |ui| {
                            for (i, (label, _)) in LANGS.iter().enumerate() {
                                ui.selectable_value(&mut self.text_language, i, *label);
                            }
                        });
                    if ui.button("Analyse text").clicked() {
                        let text = self.text.clone();
                        let ext = LANGS[self.text_language].1;
                        self.start(ui.ctx(), "Reading source", 0, move |_, _| {
                            if ext.is_empty() {
                                activity::from_text(&text)
                            } else {
                                activity::from_buffer(&text, &format!("selection.{ext}"))
                            }
                            .map(ResultKind::Scanned)
                        });
                    }
                });
            }
            4 => {
                self.connect_ui(ui);
                if let Some(path) = self.editors.panel(ui) {
                    self.scan_local(ui.ctx(), path, true);
                }
            }
            _ => {
                if ui.button("Open execution trace").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Chrome Trace Event", &["json"])
                        .pick_file()
                {
                    self.start(ui.ctx(), "Reading source", 0, move |_, c| {
                        project::trace(&path, || c.load(Ordering::Relaxed)).map(ResultKind::Scanned)
                    });
                }
                ui.small("Chrome Trace Event JSON with complete, paired or instant events.");
            }
        }
        ui.separator();
        self.import_panel(ui);
        if self.pending.is_some() {
            return;
        }
        if ui.button("Event inspector").clicked() {
            self.inspect = true;
            self.playing = false;
        }
        let w = &self.scene.workflow;
        ui.add(Label::new(RichText::new(&w.name).size(17.)).truncate());
        let p = &w.profile;
        if w.files > 0 {
            if p.recorded > 0 {
                ui.label(format!(
                    "{} events across {} threads",
                    p.recorded, p.threads
                ));
            } else {
                ui.label(format!(
                    "{} files   /   {} parsed   /   {} skipped",
                    w.files, p.parsed, w.skipped
                ));
            }
            ui.collapsing("Analysis details", |ui| {
                if p.recorded>0 {
                    ui.label(format!("{} distinct operations, {} sampled events",p.modules.len(),p.trace.len()));
                    ui.small("Thread activity is grouped into four streams. Event times are scaled to one loop.");
                    return;
                }
                let sum =
                    |f: fn(&crate::structure::Module) -> u32| p.modules.iter().map(f).sum::<u32>();
                ui.label(format!(
                    "{} tokens, {} functions, {} classes or types",
                    w.tokens,
                    p.functions.len(),
                    sum(|m| m.classes)
                ));
                ui.label(format!(
                    "{} imports, {} call sites, {} resolved",
                    sum(|m| m.imports),
                    sum(|m| m.calls),
                    sum(|m| m.incoming)
                ));
                ui.label(format!(
                    "{} branches, {} entry points",
                    sum(|m| m.branches),
                    sum(|m| m.entries)
                ));
                ui.label(format!(
                    "{} recursive functions, {} async markers",
                    sum(|m| m.recursive),
                    sum(|m| m.parallel)
                ));
                ui.label(format!(
                    "{} commits, {} partial parses",
                    p.commits.len(),
                    p.partial
                ));
                if !p.history_note.is_empty() {
                    ui.label(&p.history_note);
                }
                for (lang, count) in &p.languages {
                    ui.label(format!("{lang}   {count}"));
                }
            });
        }
        if w.files > 0 {
            ui.collapsing("Files, links and coverage", |ui| {
                Self::details(ui, w, &mut self.filter);
            });
        }
        title(ui, "VISUALISATION");
        let mode = &mut self.scene.mode;
        Grid::new("modes").num_columns(2).show(ui, |ui| {
            for (i, m) in Mode::ALL.into_iter().enumerate() {
                let reason = m.reason(p);
                ui.add_enabled_ui(reason.is_none(), |ui| {
                    ui.selectable_value(mode, m, m.label());
                })
                .response
                .on_disabled_hover_text(reason.unwrap_or(""));
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });
        ui.small(match mode {
            Mode::Obsidian => "Original weave with simulated activity.",
            Mode::Architectural => "Structure, connections and complexity shape the weave.",
            Mode::Execution => "Recorded timing and duration drive each pulse.",
            Mode::Evolution => "Commits play from oldest to newest. Deletions flow backwards.",
        });
        if self.scene.mode != Mode::Obsidian {
            ui.checkbox(&mut self.scene.fixed_weave, "Keep the Obsidian geometry");
        }
        if ui.button("Reset to simulation").clicked() {
            self.scene.workflow = Workflow::default();
            self.scene.mode = Mode::Obsidian;
            self.note(Ok("Simulation restored".into()));
        }
        if matches!(self.scene.mode, Mode::Execution | Mode::Evolution) {
            return;
        }
        ui.separator();
        value(ui, "Cycles", &mut self.scene.cycles, 1..=16);
        if self.scene.mode != Mode::Obsidian {
            return;
        }
        title(ui, "PARALLEL STREAMS");
        for (i, name) in activity::LANES.iter().enumerate() {
            value(ui, name, &mut self.scene.workflow.lanes[i], 0.1..=4.);
        }
        ui.collapsing("Stage timing weights", |ui| {
            for (i, name) in activity::STAGES.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add(
                        DragValue::new(&mut self.scene.workflow.weights[i])
                            .range(0.1..=4.)
                            .speed(0.01),
                    );
                    ui.label(*name);
                });
            }
        });
    }
    fn side(&mut self, ui: &mut Ui) {
        if self.take.is_some() {
            title(ui, "RECORDING CAMERA");
            ui.small("Move the view sliders. The recorded path is included in video exports.");
            Self::view_sliders(ui, &mut self.scene.camera.view);
            ui.add(
                ProgressBar::new((self.time / (self.scene.period() * 0.92)) as f32)
                    .show_percentage(),
            );
            let stop = ui.button("Stop and keep").clicked();
            self.record_view(stop);
            return;
        }
        ui.horizontal(|ui| {
            for (id, name) in ["Shape", "Light", "Activity", "Output"].iter().enumerate() {
                if ui.selectable_label(self.page == id, *name).clicked() {
                    self.page = id;
                }
            }
        });
        ui.separator();
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            ScrollArea::vertical()
                .id_salt(self.page)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    match self.page {
                        0 => self.shape(ui),
                        1 => self.light(ui),
                        2 => self.flow(ui),
                        _ => self.output(ui),
                    }
                    ui.add_space(12.);
                    ui.separator();
                    if ui
                        .button("Reset shape and light")
                        .on_hover_text(
                            "Restore original controls. Keep the current activity mode, source and export settings.",
                        )
                        .clicked()
                    {
                        let s = &self.scene;
                        self.scene = Scene {
                            mode: s.mode,
                            auto_detail: s.auto_detail,
                            workflow: s.workflow.clone(),
                            cycles: s.cycles,
                            width: s.width,
                            height: s.height,
                            fps: s.fps,fps_den:s.fps_den,repeats:s.repeats,speed:s.speed,fixed_weave:s.fixed_weave,
                            seconds: s.seconds,
                            crf: s.crf,
                            ..Scene::default()
                        };
                        self.palettes.loaded(&self.scene.palette);
                    }
                });
        });
    }
    fn toggle_playback(&mut self) {
        if !self.playing && !self.looping && self.frame() + 1 >= self.scene.count() {
            self.time = 0.;
        }
        self.playing = !self.playing;
        self.last = None;
    }
    fn transport(&mut self, ui: &mut Ui) {
        if self.take.is_some() {
            ui.label(format!(
                "Recording   {:.2} / {:.2} seconds",
                self.time,
                self.scene.period() * 0.92
            ));
            return;
        }
        ui.horizontal(|ui| {
            if Transport::Restart.clicked(ui) {
                self.time = 0.;
            }
            if (if self.playing {
                Transport::Pause
            } else {
                Transport::Play
            })
            .clicked(ui)
            {
                self.toggle_playback();
            }
            if Transport::Stop.clicked(ui) {
                self.playing = false;
                self.time = 0.;
                self.last = None;
            }
            ui.checkbox(&mut self.looping, "Loop");
            let mut f = self.frame();
            ui.spacing_mut().slider_width = (ui.available_width() - 178.).max(80.);
            if ui
                .add(Slider::new(&mut f, 0..=self.scene.count() - 1).show_value(false))
                .changed()
            {
                self.playing = false;
                self.time = f as f64 / self.scene.rate();
            }
            ui.monospace(format!(
                "{:06.2} / {} s",
                self.time,
                format_args!("{:.2}", self.scene.period())
            ));
        });
        if let Some(j) = &self.job {
            ui.horizontal(|ui| {
                ui.label(j.label);
                if j.total > 0 {
                    let done = j.progress.load(Ordering::Relaxed);
                    ui.add(
                        ProgressBar::new(done as f32 / j.total as f32)
                            .desired_width((ui.available_width() - 96.).max(75.))
                            .text(format!("{} / {}", done, j.total)),
                    );
                }
                if (j.total > 0 || j.label == "Reading source") && ui.button("Cancel").clicked() {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            });
        } else {
            let res = self.scene.validate();
            let err = res.is_err() || self.error;
            let msg = res.err().unwrap_or_else(|| self.note.clone());
            ui.add(
                Label::new(RichText::new(&msg).color(if err { AMBER } else { MUTED })).truncate(),
            )
            .on_hover_text(&msg);
        }
    }
    fn preview(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let mut s = self.scene.clone();
        if s.validate().is_err() {
            return;
        }
        let limit = if self.cinema { 1920. } else { 1280. };
        let factor = (limit / s.width.max(s.height) as f32).min(1.);
        let rounded = |v: u32| ((v as f32 * factor / 2.).round() as u32 * 2).max(64);
        let size = vec2(s.width as f32, s.height as f32);
        s.width = rounded(s.width);
        s.height = rounded(s.height);
        let frame = self.frame();
        let result = self.preview_worker.poll();
        if !self.preview_worker.busy
            && self
                .cache
                .as_ref()
                .is_none_or(|(old, i)| old != &s || frame != *i)
        {
            if self
                .preview_worker
                .tx
                .send((s.clone(), frame, ui.ctx().clone()))
                .is_ok()
            {
                self.preview_worker.busy = true;
                self.cache = Some((s, frame));
            } else {
                self.note(Err("GPU preview unavailable".into()));
                self.playing = false;
            }
        }
        #[cfg(test)]
        let result = result.or_else(|| self.preview_worker.poll());
        if let Some(reply) = result {
            match reply {
                Ok(image) => {
                    if let Some(t) = &mut self.texture {
                        t.set(image, TextureOptions::LINEAR);
                    } else {
                        self.texture = Some(ui.ctx().load_texture(
                            "Weave",
                            image,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
                Err(e) => {
                    self.note(Err(e));
                    self.playing = false;
                }
            }
        }
        if let Some(tex) = &self.texture {
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            let dst = Rect::from_center_size(rect.center(), size * scale);
            ui.painter().image(
                tex.id(),
                dst,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            if ui
                .interact(dst, ui.scope_id().with("cinema"), Sense::click())
                .double_clicked()
            {
                self.toggle(ui.ctx());
            }
        }
    }
    fn lifecycle(&mut self, ctx: &Context) {
        self.poll();
        if self.closing && self.job.is_none() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if self.job.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            self.closing = true;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if let Some(j) = &self.job {
                j.cancel.store(true, Ordering::Relaxed);
            }
        }
    }
    fn paint(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.hidden || ctx.input(|i| i.viewport().minimized == Some(true)) {
            self.last = None;
            return;
        }
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if self.take.is_none()
            && ctx.input(|i| i.key_pressed(Key::F11) || (self.cinema && i.key_pressed(Key::Escape)))
        {
            self.toggle(&ctx);
        }
        if self.take.is_none()
            && !ctx.egui_wants_keyboard_input()
            && ctx.input(|i| i.key_pressed(Key::Space))
        {
            self.toggle_playback();
        }
        if self.take.is_none()
            && self.job.is_none()
            && let Some(p) =
                ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()))
        {
            if p.is_file()
                && matches!(
                    project::extension(&p).as_str(),
                    "png" | "jpeg" | "jpg" | "bmp" | "tiff" | "tif" | "gif" | "webp"
                )
            {
                self.page = 1;
                self.start(&ctx, "Loading picture", 0, move |_, _| {
                    crate::Picture::load(&p).map(ResultKind::Picture)
                });
            } else {
                self.page = 2;
                self.scan_local(&ctx, p, true);
            }
        }
        let now = Instant::now();
        let dt = self
            .last
            .replace(now)
            .map_or(0., |prev| (now - prev).as_secs_f64().min(0.25));
        if self.playing && self.job.is_none() {
            self.time += dt;
            ctx.request_repaint_after(Duration::from_secs_f64(0.8 / self.scene.rate().min(60.)));
        }
        if self.take.is_some() && self.time >= self.scene.period() * 0.92 {
            self.record_view(true);
        }
        if self.time >= self.scene.period() {
            if self.looping {
                self.time %= self.scene.period();
            } else {
                self.time = (self.scene.count() - 1) as f64 / self.scene.rate();
                self.playing = false;
            }
        }
        if self.take.is_none() && !self.cinema && self.inspect {
            self.inspector(&ctx);
        }
        if self.take.is_none()
            && self.job.is_none()
            && !self.closing
            && let Some(item) = self.receiver.as_ref().and_then(|r| r.take())
        {
            let opt = project::Options {
                ignore: self.opt.ignore,
                ..Default::default()
            };
            self.start(&ctx, "Reading source", 0, move |_, c| {
                let w = if let Some(data) = item.data {
                    activity::from_buffer(&data, &item.path)?
                } else {
                    activity::scan_options(std::path::Path::new(&item.path), &opt, || {
                        c.load(Ordering::Relaxed)
                    })?
                };
                Ok(ResultKind::Refresh(w))
            });
        }
        if !self.cinema {
            Panel::top("header")
                .exact_size(62.)
                .frame(
                    Frame::new()
                        .fill(PANEL)
                        .inner_margin(Margin::symmetric(18, 12)),
                )
                .show(ui, |ui| self.top(ui));
            Panel::right("settings")
                .exact_size(364.)
                .resizable(false)
                .frame(Frame::new().fill(PANEL).inner_margin(16))
                .show(ui, |ui| self.side(ui));
            Panel::bottom("transport")
                .exact_size(94.)
                .frame(
                    Frame::new()
                        .fill(PANEL)
                        .inner_margin(Margin::symmetric(18, 13)),
                )
                .show(ui, |ui| self.transport(ui));
        }
        CentralPanel::default()
            .frame(Frame::new().fill(if self.cinema { Color32::BLACK } else { INK }))
            .show(ui, |ui| self.preview(ui));
    }
}
include!("controls.rs");
impl eframe::App for Studio {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        if minimized || self.hidden {
            self.last = None;
        }
        #[cfg(windows)]
        if let Some(tray) = &self.tray {
            if tray.dispatch(ctx) {
                self.hidden = false;
            } else if minimized && !self.hidden {
                self.hidden = true;
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            }
        }
        self.lifecycle(ctx);
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.paint(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    #[test]
    fn committed_export_survives_late_cancel() {
        let mut studio = Studio::new().unwrap();
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(ResultKind::Saved("done.mp4".into()))).unwrap();
        studio.job = Some(Job {
            rx,
            progress: Arc::new(AtomicU32::new(1)),
            cancel: Arc::new(AtomicBool::new(true)),
            total: 1,
            label: "Test",
        });
        studio.poll();
        assert_eq!(studio.note, "Saved done.mp4");
    }
    #[test]
    fn record_camera_and_replay() {
        let mut studio = Studio::new().unwrap();
        studio.begin_take();
        studio.time = 9.;
        studio.scene.camera.view = [60., -10., 1.4];
        studio.record_view(false);
        studio.time = 34.;
        studio.record_view(false);
        assert!(studio.take.is_none());
        assert!(studio.scene.camera.replay);
        let saved = serde_json::to_vec(&studio.scene).unwrap();
        let s: Scene = serde_json::from_slice(&saved).unwrap();
        s.validate().unwrap();
        assert_eq!(s.camera.recorded(0.25), [60., -10., 1.4]);
        let mut r = Renderer::new().unwrap();
        let frame = r.draw(&s, 270).unwrap();
        assert!(frame == r.draw(&s, 270 + s.count()).unwrap());
        assert!(frame != r.draw(&Scene::default(), 270).unwrap());
    }
    #[test]
    fn editor() {
        let mut studio = Studio::new().unwrap();
        studio.playing = false;
        let mut h = Harness::builder()
            .with_size(vec2(1320., 810.))
            .with_theme(Theme::Dark)
            .with_context_setup(theme)
            .with_accessibility_check(false)
            .wgpu()
            .build_ui_state(|ui, app: &mut Studio| app.paint(ui), studio);
        h.state_mut().time = 5.;
        h.get_by_label("Play").click();
        h.step();
        h.step();
        assert!(h.state().playing);
        h.get_by_label("Pause").click();
        h.run();
        let held = h.state().frame();
        assert!(held >= 150);
        h.step();
        assert_eq!(h.state().frame(), held);
        h.get_by_label("Play").click();
        h.step();
        h.step();
        h.get_by_label("Stop").click();
        h.run();
        assert!(!h.state().playing);
        assert_eq!(h.state().frame(), 0);
        h.state_mut().time = 5.;
        h.get_by_label("Restart").click();
        h.run();
        assert_eq!(h.state().frame(), 0);
        for (i, name) in ["Shape", "Light", "Activity", "Output"].iter().enumerate() {
            h.get_by_label(name).click();
            h.run();
            assert_eq!(h.state().page, i);
            let im = h.render().unwrap();
            assert_eq!(im.dimensions(), (1320, 810));
            if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
                let mut png = png::Encoder::new(
                    std::fs::File::create(PathBuf::from(dir).join(format!("tab{i}.png"))).unwrap(),
                    1320,
                    810,
                );
                png.set_color(png::ColorType::Rgba);
                png.write_header().unwrap().write_image_data(&im).unwrap();
            }
        }
        h.get_by_label("Light").click();
        h.run();
        h.get_by_label("Violet Mint").click();
        h.run();
        let violet = crate::palettes::builtins()[1].colours;
        assert_eq!(h.state().scene.palette, violet);
        for (button, expect) in [
            ("Undo", Scene::default().palette),
            ("Redo", violet),
            ("Next", crate::palettes::builtins()[2].colours),
            ("Prev", violet),
        ] {
            h.get_by_label(button).click();
            h.run();
            assert_eq!(h.state().scene.palette, expect);
        }
        for image in ["sets", "edit"] {
            if image == "edit" {
                h.get_by_label("Edit colours").click();
                h.run();
            }
            if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
                let mut png = png::Encoder::new(
                    std::fs::File::create(PathBuf::from(dir).join(format!("{image}.png"))).unwrap(),
                    1320,
                    810,
                );
                png.set_color(png::ColorType::Rgba);
                png.write_header()
                    .unwrap()
                    .write_image_data(&h.render().unwrap())
                    .unwrap();
            }
        }
        h.query_all_by_value("#AB87FF").next().unwrap().click();
        h.run();
        h.input_mut()
            .events
            .push(egui::Event::Text("#DEFC9A".into()));
        h.run();
        h.key_press(Key::Enter);
        h.run();
        assert_eq!(h.state().scene.palette[1], [222, 252, 154]);
        h.get_by_label("Undo").click();
        h.run();
        assert_eq!(h.state().scene.palette, violet);
        h.get_by_label("Restore colours").click();
        h.run();
        assert_eq!(h.state().scene.palette, Scene::default().palette);
        h.get_by_label("Activity").click();
        h.run();
        h.get_by_label("IDEs").click();
        h.run();
        h.get_by_label("Copy Neovim setup");
        h.get_by_label("Add IDE").click();
        h.run();
        h.get_by_label("Buffer via stdin").click();
        h.run();
        h.get_by_label("Cancel").click();
        h.run();
        for pane in ["Git", "Text", "Trace", "Local"] {
            h.get_by_label(pane).click();
            h.run();
        }
        h.state_mut().scene.workflow = crate::activity::scan(std::path::Path::new("src")).unwrap();
        h.step();
        h.get_by_label("Architectural").click();
        h.run();
        assert_eq!(h.state().scene.mode, Mode::Architectural);
        h.get_by_label("Analysis details").click();
        h.run();
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join("project.png")).unwrap(),
                1320,
                810,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header()
                .unwrap()
                .write_image_data(&h.render().unwrap())
                .unwrap();
        }
        h.get_by_label("Light").click();
        h.run();
        h.get_by_label("Colour sets").click();
        h.run();
        h.get_by_label("Violet Mint").click();
        h.run();
        assert_eq!(h.state().scene.palette, violet);
        h.get_by_label("Reset shape and light").click();
        h.run();
        assert_eq!(h.state().scene.mode, Mode::Architectural);
        assert_eq!(h.state().scene.palette, Scene::default().palette);
        h.get_by_label("Shape").click();
        h.run();
        h.get_by_label("Camera view").click();
        h.run();
        h.get_by_label("Automate camera").click();
        h.run();
        assert!(h.state().scene.camera.automate);
        h.get_by_label("Record camera").click();
        h.step();
        h.step();
        assert!(h.state().take.is_some());
        h.get_by_label("Stop and keep").click();
        h.step();
        h.state_mut().playing = false;
        h.run();
        assert!(h.state().scene.camera.replay);
        h.get_by_label("Reset camera").click();
        h.run();
        assert_eq!(h.state().scene.camera, crate::camera::Camera::default());
        h.get_by_label("Camera view").click();
        h.run();
        h.get_by_label("Angular").click();
        h.run();
        assert_eq!(h.state().scene.square, 0.4);
        h.get_by_label("Light").click();
        h.run();
        h.get_by_label("Transparent").click();
        h.run();
        assert_eq!(h.state().scene.background, crate::Background::Transparent);
        h.get_by_label("Export MOV");
        h.get_by_label("Solid").click();
        h.run();
        h.get_by_label("Export MP4");
        h.get_by_label("Output").click();
        h.run();
        h.get_by_label("16K").click();
        h.run();
        assert_eq!(h.state().scene.width, 15360);
        h.get_by_label("1080p").click();
        h.run();
        h.get_by_label("Loop").click();
        h.run();
        assert!(!h.state().looping);
        h.get_by_label("Activity").click();
        h.run();
        let trace =
            project::trace(std::path::Path::new("examples/sample-trace.json"), || false).unwrap();
        h.state_mut().pending = Some(trace);
        h.run();
        h.get_by_label("Use project").click();
        h.run();
        assert_eq!(h.state().scene.mode, Mode::Execution);
        h.get_by_label("Event inspector").click();
        h.run();
        assert!(h.state().inspect);
        h.get_by_label("Next").click();
        h.run();
        assert_eq!(h.state().selected_event, 1);
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join("inspector.png")).unwrap(),
                1320,
                810,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header()
                .unwrap()
                .write_image_data(&h.render().unwrap())
                .unwrap();
        }
        h.state_mut().cinema = true;
        h.step();
        assert!(h.query_by_label("Export MP4").is_none());
    }
}
