use super::*;
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub locks: crate::locks::Locks,
    pub paused: bool,
    pub autosave: bool,
    pub history: bool,
    pub channels: Vec<usize>,
    pub favourites: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub keys: super::keys::Keys,
    pub contrast: bool,
    pub reduced: bool,
    large: bool,
    pub restore: bool,
    pub last: Option<PathBuf>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            locks: Default::default(),
            paused: true,
            autosave: false,
            history: false,
            channels: Vec::new(),
            favourites: Vec::new(),
            recent: Vec::new(),
            keys: Default::default(),
            contrast: false,
            reduced: false,
            large: false,
            restore: false,
            last: None,
        }
    }
}
impl Preferences {
    pub fn autoplay(&self) -> bool {
        !self.paused && !self.reduced
    }
    fn path() -> Option<PathBuf> {
        crate::data_path("preferences.json")
    }
    pub fn read() -> Self {
        Self::path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub(super) fn write(&self) -> Result<(), String> {
        let path = Self::path().ok_or("Preferences directory unavailable")?;
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(path, serde_json::to_vec(self).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())
    }
    pub fn apply(&self, ctx: &Context) {
        ctx.global_style_mut(|s| {
            s.visuals.override_text_color = self.contrast.then_some(Color32::WHITE);
            s.animation_time = if self.reduced { 0. } else { 0.12 };
            s.text_styles.insert(
                TextStyle::Small,
                FontId::proportional(if self.large { 14. } else { 12. }),
            );
        });
    }
}
pub(super) enum Action {
    Open(PathBuf),
    Exit,
}
#[derive(PartialEq)]
pub(super) struct Stamp(usize, project::Options, String, bool, usize, u64);
impl Studio {
    pub(super) fn import_options(&self) -> project::Options {
        match self.source_tab {
            0 | 1 => self.opt.clone(),
            4 => project::Options {
                ignore: self.opt.ignore,
                ..Default::default()
            },
            _ => Default::default(),
        }
    }
    pub(super) fn stamp(&self) -> Stamp {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        if self.source_tab == 1 {
            self.git_selection().hash(&mut hash);
        }
        if self.source_tab == 2 {
            self.text.hash(&mut hash);
        }
        Stamp(
            self.source_tab,
            self.import_options(),
            if self.source_tab == 1 {
                self.url.clone()
            } else {
                String::new()
            },
            self.source_tab == 1 && self.auth,
            if self.source_tab == 2 {
                self.text_language
            } else {
                0
            },
            hash.finish(),
        )
    }
    pub(super) fn import(
        &mut self,
        ctx: &Context,
        f: impl FnOnce(&AtomicU32, &AtomicBool) -> Result<ResultKind, String> + Send + 'static,
    ) {
        self.pending = None;
        self.stamp = Some(self.stamp());
        self.refresh = false;
        self.start(ctx, "Reading source", 0, f);
    }
    pub(super) fn preferences(&mut self, ui: &mut Ui) {
        ui.menu_button("Options",|ui|{
            let mut change=ui.checkbox(&mut self.prefs.paused,"Start paused").on_hover_text("Open on frame zero. Turn off to play on launch. Reduced motion always starts paused.").changed();
            change|=ui.checkbox(&mut self.prefs.large,"Larger guidance text").changed();
            change|=ui.checkbox(&mut self.prefs.restore,"Reopen last saved scene").changed();
            ui.set_max_width(270.);
 change|=ui.checkbox(&mut self.prefs.history,"Remember recent scenes").changed();
 if !self.prefs.history{self.prefs.recent.clear();}
 change|=ui.checkbox(&mut self.prefs.autosave,"Auto-recover every 45 seconds").changed();
 ui.small("Keeps eight recent local snapshots with project and picture data in Library.");
 change|=ui.checkbox(&mut self.prefs.contrast,"High contrast text").changed();
 if ui.checkbox(&mut self.prefs.reduced,"Reduced motion").changed(){change=true;if self.prefs.reduced{self.playing=false;}}
 if ui.button("Check releases on GitHub").clicked()&&let Err(e)=std::process::Command::new("explorer.exe").arg("https://github.com/cantwalkwontrun/CodeThread/releases/latest").spawn(){self.note(Err(e.to_string()));}
 if ui.button("Keyboard shortcuts…").clicked(){self.page=9;ui.close();}
            ui.small("Reopening stores the scene path on this PC. Scenes may contain project data and images.");
            if change{
                self.prefs.apply(ui.ctx());
                self.prefs.last=if self.prefs.restore {self.current_path.clone()}else{None};
                if let Err(e)=self.prefs.write(){ self.note(Err(e)); }
            }
            ui.separator();
            ui.checkbox(&mut self.lock_seconds,"Keep elapsed time when retiming");
            ui.small("Use Tab and Shift+Tab to navigate. Right-click a slider to reset it.");
        });
    }
    pub(super) fn remember(&mut self, p: PathBuf) {
        self.current_path = Some(p.clone());
        if self.prefs.history {
            self.prefs.recent.retain(|x| x != &p);
            self.prefs.recent.insert(0, p.clone());
            self.prefs.recent.truncate(10);
            if let Err(e) = self.prefs.write() {
                self.note(Err(e));
            }
        }
        if self.prefs.restore {
            self.prefs.last = Some(p);
            if let Err(e) = self.prefs.write() {
                self.note(Err(e));
            }
        }
    }
    pub(super) fn loaded(&mut self, s: Scene, p: PathBuf) {
        self.desk.clear();
        self.palettes.loaded(&s.palette);
        self.rate = s.rate_name();
        self.scene = s;
        self.baseline = self.scene.clone();
        self.rate_error = None;
        self.filter.clear();
        self.saved = None;
        self.pending = None;
        self.time = 0.;
        self.selected_event = 0;
        self.key_index = 0;
        self.camera_undo = None;
        self.inspect = false;
        self.ends = None;
        self.checks = [None, None];
        self.trace_offer = None;
        self.note(Ok("Scene loaded".into()));
        self.recovered = super::desk::recovery_dir()
            .as_deref()
            .is_some_and(|dir| Some(dir) == p.parent());
        if self.recovered {
            self.current_path = None;
            self.note(Ok(
                "Recovered an unsaved copy. Use Save as to keep it.".into()
            ));
        } else {
            self.remember(p);
        }
    }
    pub(super) fn open(&mut self, ctx: &Context, path: PathBuf) {
        self.loading = Some(path.clone());
        self.trace_offer = None;
        self.start(ctx, "Opening scene", 0, move |_, _| {
            Ok(ResultKind::Loaded(Box::new(export::load(&path)?), path))
        });
        self.job.as_mut().unwrap().cancellable = false;
    }
    pub(super) fn save_scene(&mut self, ctx: &Context, action: Option<Action>) {
        if self.rate_error.is_some() {
            self.confirm = action;
            self.page = 3;
            return;
        }
        if let Some(path) = save_dialog("json", "Weave.json") {
            if action.is_none() {
                self.edit_import();
            }
            self.resume = action;
            self.confirm = None;
            let scene = self.scene.clone();
            self.start(ctx, "Saving scene", 0, move |_, _| {
                export::save(&path, &scene)?;
                Ok(ResultKind::SceneSaved(path, Box::new(scene)))
            });
            self.job.as_mut().unwrap().cancellable = false;
        } else {
            self.confirm = action;
        }
    }
    pub(super) fn dirty(&self) -> bool {
        self.recovered
            || self.scene != self.baseline
            || self.take.is_some()
            || self.rate_error.is_some()
    }
    pub(super) fn request(&mut self, ctx: &Context, action: Action) {
        if self.dirty() {
            if self.cinema {
                self.toggle(ctx);
            }
            self.hidden = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            self.confirm = Some(action);
        } else {
            self.proceed(ctx, action);
        }
    }
    pub(super) fn proceed(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Open(path) => self.open(ctx, path),
            Action::Exit => {
                self.committed_exit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
    pub(super) fn dialogs(&mut self, ctx: &Context) {
        if self.confirm.is_some() {
            let m = Modal::new(Id::unique("unsaved")).show(ctx, |ui| {
                ui.heading("Unsaved changes");
                if self.take.is_some() {
                    ui.label("Cancel to finish or discard your camera take before saving.");
                } else if self.rate_error.is_some() {
                    ui.colored_label(
                        AMBER,
                        "Cancel and correct the frame rate in Output before saving.",
                    );
                } else {
                    ui.label("Save your scene before continuing?");
                }
                ui.horizontal(|ui| {
                    if self.take.is_none()
                        && ui
                            .add_enabled(self.rate_error.is_none(), Button::new("Save as…"))
                            .clicked()
                    {
                        let a = self.confirm.take();
                        self.save_scene(ctx, a);
                    }
                    if ui.button("Discard changes").clicked()
                        && let Some(a) = self.confirm.take()
                    {
                        self.proceed(ctx, a);
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm = None;
                    }
                });
            });
            if m.should_close() {
                self.confirm = None;
            }
            self.last = None;
        }
        if let Some(path) = self.trace_offer.clone() {
            let m = Modal::new(Id::unique("trace-offer")).show(ctx, |ui| {
                ui.heading("Execution trace detected");
                ui.label("Review this trace in Activity? Your scene will stay open.");
                if ui.button("Import trace").clicked() {
                    self.trace_offer = None;
                    self.page = 2;
                    self.source_tab = 3;
                    self.import(ctx, move |_, c| {
                        project::trace(&path, || c.load(Ordering::Relaxed)).map(ResultKind::Preview)
                    });
                }
                if ui.button("Cancel").clicked() {
                    self.trace_offer = None;
                }
            });
            if m.should_close() {
                self.trace_offer = None;
            }
        }
        if self.details_open && !self.cinema {
            Window::new("Status details")
                .open(&mut self.details_open)
                .default_width(420.)
                .vscroll(true)
                .show(ctx, |ui| {
                    ui.label(&self.note);
                    if let Err(e) = self.scene.video_ready() {
                        ui.colored_label(AMBER, e);
                    }
                    if let Some(e) = &self.preview_error {
                        ui.colored_label(AMBER, e);
                    }
                    if let Some(p) = &self.saved {
                        ui.label(p.display().to_string());
                    }
                });
        }
    }
    pub(super) fn reset_panel(&mut self, ui: &mut Ui) {
        let tip = match self.page {
            0 => "Reset shape and geometry",
            1 => "Reset light and colours, keeping the background type and picture",
            2 => "Reset activity to simulation and stop following the current source",
            3 => "Reset output size, frame rate, timing and compression",
            4 if self.motion_tab == 1 => "Reset camera settings and recorded path",
            4 => "Reset movement and automation, keeping the camera",
            _ => "Select Shape, Motion, Light, Activity or Output to reset a section",
        };
        if !ui
            .add_enabled(self.page <= 4, Button::new("Reset"))
            .on_hover_text(tip)
            .on_disabled_hover_text(tip)
            .clicked()
        {
            return;
        }
        let src = Scene::default();
        let page = self.page;
        let s = &mut self.scene;
        macro_rules! copy{($($f:ident),*)=>{$(s.$f=src.$f;)*}}
        if page == 0 {
            s.visual.family = src.visual.family;
            s.visual.winding = src.visual.winding;
            s.visual.frequency = src.visual.frequency;
            s.visual.offset = src.visual.offset;
            s.visual.harmonic = src.visual.harmonic;
            s.visual.amplitude = src.visual.amplitude;
            copy!(
                filaments,
                samples,
                sections,
                straight,
                square,
                profile_square,
                scale,
                volume,
                facets,
                twist,
                split,
                seed,
                knots,
                radii,
                auto_detail
            );
        } else if page == 2 {
            self.live_ui = Default::default();
            self.refresh = false;
            self.apply_workflow(Workflow::default());
            self.time = 0.;
            self.scene.cycles = src.cycles;
            self.note(Ok("Simulation restored".into()));
        } else if page == 3 {
            copy!(width, height, fps, fps_den, seconds, repeats, crf);
            self.rate = s.rate_name();
            self.rate_error = None;
        } else if page == 4 && self.motion_tab == 1 {
            self.camera_undo = Some(std::mem::take(&mut s.camera));
            self.key_index = 0;
        } else if page == 4 {
            copy!(
                rotation,
                orbits,
                swings,
                spin,
                motion,
                auto_motion,
                mute_motion,
                auto_cycles,
                speed,
                reverse
            );
        } else {
            s.visual.taper = src.visual.taper;
            s.visual.grade = src.visual.grade;
            s.visual.contrast = src.visual.contrast;
            copy!(palette, thread, exposure, bloom, energy);
            self.palettes.loaded(&s.palette);
        }
    }
    pub(super) fn retime(&mut self, old: f64) {
        let new = self.scene.period();
        if new != old {
            self.time = if self.lock_seconds {
                self.time
                    .min((self.scene.count() - 1) as f64 / self.scene.rate())
            } else {
                self.time / old * new
            };
            self.last = None;
        }
    }
    pub(super) fn seek_frame(&mut self, f: u32) {
        self.playing = false;
        self.time = f.min(self.scene.count() - 1) as f64 / self.scene.rate();
        self.last = None;
    }
}

impl Stamp {
    pub(super) fn matches_origin(&self, app: &Studio) -> bool {
        self.0 == app.source_tab
            && match self.0 {
                0 => app.local_path.is_some(),
                1 => self.2 == app.url && self.3 == app.auth && self.5 == app.stamp().5,
                _ => false,
            }
    }
    pub fn tab(&self) -> usize {
        self.0
    }
    pub fn summary(&self) -> String {
        let source = ["Local", "Git", "Text", "Trace", "IDE"][self.0];
        if self.0 > 1 {
            return source.into();
        }
        format!(
            "{} {} · {} · {}",
            source,
            self.2,
            if self.1.branch.is_empty() {
                "Current / default"
            } else {
                &self.1.branch
            },
            if self.1.range.is_empty() {
                "Latest"
            } else {
                &self.1.range
            }
        )
    }
}
