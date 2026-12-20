use super::*;
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    // Snapshot this window actually observed. Kept out of both preference files.
    #[serde(skip)]
    observed: Option<serde_json::Value>,
    pub locks: crate::locks::Locks,
    pub lock_seconds: bool,
    pub paused: bool,
    pub daily_updates: bool,
    last_daily: u64,
    pub autosave: bool,
    pub history: bool,
    pub channels: Vec<usize>,
    pub favourites: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub keys: super::keys::Keys,
    pub sidebar_width: f32,
    pub contrast: bool,
    pub reduced: bool,
    large: bool,
    pub random_start: bool,
    pub restore: bool,
    pub last: Option<PathBuf>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            observed: None,
            locks: Default::default(),
            lock_seconds: false,
            paused: true,
            daily_updates: false,
            last_daily: 0,
            autosave: false,
            history: false,
            channels: Vec::new(),
            favourites: Vec::new(),
            recent: Vec::new(),
            keys: Default::default(),
            sidebar_width: 0.,
            contrast: false,
            reduced: false,
            large: false,
            random_start: true,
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
    pub fn read() -> (Self, Option<String>) {
        let Some(path) = Self::path() else {
            return (
                Self::default(),
                Some("Preferences directory unavailable.".into()),
            );
        };
        Self::load_at(&path)
    }
    fn load_at(path: &std::path::Path) -> (Self, Option<String>) {
        let (mut prefs, note) = Self::read_file(path);
        prefs.observed = serde_json::to_value(&prefs).ok();
        (prefs, note)
    }
    fn read_file(path: &std::path::Path) -> (Self, Option<String>) {
        let error = match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(value) => return (value, None),
                Err(e) => e.to_string(),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => e.to_string(),
        };
        let backup = path.with_extension("previous.json");
        if let Some(value) = std::fs::read(&backup)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
        {
            (
                value,
                Some(format!(
                    "Previous preferences recovered. The damaged copy may contain old paths ({error})."
                )),
            )
        } else {
            (
                Self::default(),
                Some(format!(
                    "Preferences could not be read ({error}). Using defaults."
                )),
            )
        }
    }
    pub(super) fn write(&mut self) -> Result<(), String> {
        let path = Self::path().ok_or("Preferences directory unavailable")?;
        self.save_at(&path)
            .map_err(|e| format!("Could not save preferences. {e}"))
    }
    // Claim a daily slot under the same lock as preference writes. Multiple
    // windows share one request, and a stale window respects a later opt-out.
    pub(super) fn claim_daily(&mut self, now: u64) -> std::io::Result<Option<u64>> {
        let path = Self::path().ok_or_else(|| std::io::Error::other("No preferences directory"))?;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut saved: Self = serde_json::from_slice(&std::fs::read(&path)?)?;
        if !saved.daily_updates {
            self.daily_updates = false;
            return Ok(None);
        }
        const DAY: u64 = 24 * 60 * 60;
        if let Some(elapsed) = now.checked_sub(saved.last_daily)
            && elapsed < DAY
        {
            return Ok(Some(DAY - elapsed));
        }
        saved.last_daily = now;
        saved.persist(&path)?;
        Ok(Some(0))
    }
    fn save_at(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| std::io::Error::other("No preferences directory"))?;
        std::fs::create_dir_all(parent)?;
        // Lock a stable sibling: the JSON file itself is replaced atomically.
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut data = serde_json::to_value(&*self)?;
        if let Some(base) = &self.observed {
            let latest = Self::read_file(path).0;
            let current = serde_json::to_value(&latest)?;
            for (name, value) in data.as_object_mut().unwrap() {
                if base.get(name) == Some(value) {
                    *value = current[name].clone();
                } else if name == "locks" {
                    let mut locks = self.locks.clone();
                    locks
                        .merge_changes(&serde_json::from_value(base[name].clone())?, &latest.locks);
                    *value = serde_json::to_value(locks)?;
                } else if name == "keys" {
                    let bindings = value.as_object_mut().unwrap();
                    for (action, key) in bindings.iter_mut() {
                        if key == &base[name][action] {
                            *key = current[name][action].clone();
                        }
                    }
                    let mut used = std::collections::HashSet::new();
                    for key in bindings
                        .values()
                        .filter_map(|k| k.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        if !used.insert(key) {
                            self.keys = latest.keys.clone();
                            if let Some(observed) = self.observed.as_mut() {
                                observed["keys"] = current["keys"].clone();
                            }
                            return Err(std::io::Error::other(format!(
                                "Shortcut {key} is already assigned in another window. Choose a different binding."
                            )));
                        }
                    }
                } else if matches!(name.as_str(), "favourites" | "recent" | "channels") {
                    // Retain other windows' additions, without resurrecting removals.
                    let prior = base[name].as_array().unwrap();
                    let remote = current[name].as_array().unwrap();
                    let list = value.as_array_mut().unwrap();
                    list.retain(|item| !prior.contains(item) || remote.contains(item));
                    for item in remote {
                        if !prior.contains(item) && !list.contains(item) {
                            list.push(item.clone());
                        }
                    }
                    if name == "recent" {
                        list.truncate(10);
                    }
                }
            }
        }
        let mut merged: Self = serde_json::from_value(data)?;
        if !merged.history {
            merged.recent.clear();
        }
        if !merged.restore {
            merged.last = None;
        }
        merged.persist(path)?;
        merged.observed = Some(serde_json::to_value(&merged)?);
        *self = merged;
        Ok(())
    }
    fn persist(&self, path: &std::path::Path) -> std::io::Result<()> {
        use std::io::Write;
        let parent = path.parent().unwrap();
        std::fs::create_dir_all(parent)?;
        let replace = |dest: &std::path::Path, data: &[u8]| -> std::io::Result<()> {
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            temp.write_all(data)?;
            temp.as_file().sync_all()?;
            temp.persist(dest)?;
            Ok(())
        };
        let data = serde_json::to_vec(self)?;
        serde_json::from_slice::<Self>(&data)?;
        match std::fs::read(path) {
            Ok(previous) if previous == data => return Ok(()),
            Ok(previous) => {
                if let Ok(mut backup) = serde_json::from_slice::<Self>(&previous) {
                    // Recovery must respect a later decision to stop storing scene paths.
                    backup.autosave &= self.autosave;
                    backup.daily_updates &= self.daily_updates;
                    backup.favourites.retain(|p| self.favourites.contains(p));
                    backup.recent.retain(|p| self.recent.contains(p));
                    if !self.history {
                        backup.history = false;
                        backup.recent.clear();
                    }
                    if !self.restore || self.last.is_none() {
                        backup.restore = self.restore;
                        backup.last = None;
                    }
                    replace(
                        &path.with_extension("previous.json"),
                        &serde_json::to_vec(&backup)?,
                    )?;
                } else {
                    // A malformed primary cannot be the next recovery point. Refresh
                    // the fallback too, so an older opt-in cannot return on a second failure.
                    replace(&path.with_extension("previous.json"), &data)?;
                    replace(&path.with_extension("invalid.json"), &previous)?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let backup = path.with_extension("previous.json");
                if backup.try_exists()? {
                    replace(&backup, &data)?;
                }
            }
            Err(e) => return Err(e),
        }
        replace(path, &data)
    }
    pub fn apply(&self, ctx: &Context) {
        ctx.global_style_mut(|s| {
            s.visuals.override_text_color = self.contrast.then_some(Color32::WHITE);
            control_contrast(s, self.contrast);
            let size = if self.large { 15. } else { 13. };
            s.text_styles
                .insert(TextStyle::Body, FontId::proportional(size));
            s.text_styles
                .insert(TextStyle::Button, FontId::proportional(size));
            s.text_styles
                .insert(TextStyle::Monospace, FontId::monospace(size));
            s.spacing.interact_size.y = if self.large { 29. } else { 25. };
            s.animation_time = if self.reduced { 0. } else { 0.12 };
            s.text_styles.insert(
                TextStyle::Small,
                FontId::proportional(if self.large { 14. } else { 12. }),
            );
        });
    }
}
pub(super) enum Action {
    Install(github::Installer),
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
                include_vendor: self.opt.include_vendor,
                ..Default::default()
            },
            _ => Default::default(),
        }
    }
    pub(super) fn stamp(&self) -> Stamp {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        if self.source_tab == 0 {
            self.local_path.hash(&mut hash);
        }
        if self.source_tab == 1 {
            self.git_stamp().hash(&mut hash);
        }
        if self.source_tab == 2 {
            self.text_stamp
                .get_or_init(|| {
                    let mut contents = DefaultHasher::new();
                    self.text.hash(&mut contents);
                    contents.finish()
                })
                .hash(&mut hash);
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
        if self.review_key() {
            return;
        }
        self.loading_stamp = Some(self.stamp());
        self.loading_refresh = false;
        self.start(ctx, "Reading source", 0, f);
    }
    pub(super) fn preferences(&mut self, ui: &mut Ui) {
        ui.menu_button("Options",|ui|{
            ui.set_width(300.);
            ScrollArea::vertical().max_height((ui.ctx().content_rect().height()-96.).max(100.)).show(ui,|ui|{
            ui.spacing_mut().item_spacing.y=10.;
            let mut change=ui.checkbox(&mut self.prefs.paused,"Start paused").on_hover_text("Open on frame zero. Turn off to play on launch. Reduced motion always starts paused.").changed();
            change|=ui.checkbox(&mut self.prefs.large,"Larger interface text").on_hover_text("Increase the editor’s text size without changing the exported labels.").changed();
            change|=ui.checkbox(&mut self.prefs.random_start,"Random shape on startup").on_hover_text("Uses unlocked shape controls. Reopening a saved scene takes priority.").changed();
            change|=ui.checkbox(&mut self.prefs.restore,"Reopen last saved scene").on_hover_text("Load the last saved scene on startup when available.").changed();

 change|=ui.checkbox(&mut self.prefs.history,"Remember recent scenes").on_hover_text("Keep a local list of recently opened scenes.").changed();
 if !self.prefs.history{self.prefs.recent.clear();}
 change|=ui.checkbox(&mut self.prefs.autosave,"Auto-recover every 45 seconds").on_hover_text("Save a local recovery copy every 45 seconds when the scene changes.").changed();
 ui.small("Each session keeps up to eight snapshots, including project and picture data. Manage older copies in Library.");
 change|=ui.checkbox(&mut self.prefs.contrast,"High contrast controls and text").on_hover_text("Increase contrast for editor text and controls without affecting the render.").changed();
 if ui.checkbox(&mut self.prefs.reduced,"Reduced motion").on_hover_text("Reduce motion in the editor interface.").changed(){change=true;if self.prefs.reduced{self.playing=false;}}
 let mut daily=self.prefs.daily_updates;
 if ui.checkbox(&mut daily,"Check for updates daily").on_hover_text("While CodeThread is running, check GitHub at most once every 24 hours. Downloads stay manual.").changed(){self.set_daily(daily,ui.ctx());}
 if ui.button("Check for updates").on_hover_text("Check GitHub for a newer version or a replacement build.").clicked(){self.updates.start(ui.ctx());ui.close();}
 if ui.button("Keyboard shortcuts…").on_hover_text("Review, change or clear keyboard shortcuts.").clicked(){self.page=Page::Shortcuts;ui.close();}
            ui.small("Reopening stores the scene path on this PC. Scenes may contain project data and images.");
            change|=ui.checkbox(&mut self.prefs.lock_seconds,"Keep elapsed time when retiming").on_hover_text("Preserve elapsed time when changing timeline timing.").changed();
            if change{
                self.prefs.apply(ui.ctx());
                self.prefs.last=if self.prefs.restore {self.current_path.clone()}else{None};
                if let Err(e)=self.prefs.write(){ self.note(Err(e)); }
            }
            ui.separator();

            ui.small("Use Tab and Shift+Tab to navigate. Right-click a parameter slider or focus it and press Alt+Backspace to reset.");
            });
        }).response.on_hover_text("Change startup, accessibility, recovery and shortcut preferences.");
    }
    pub(super) fn remember(&mut self, p: PathBuf) -> Result<(), String> {
        self.desk.recovery_origin = None;
        self.desk.recovery_lease = None;
        self.current_path = Some(p.clone());
        if self.prefs.history {
            self.prefs.recent.retain(|x| x != &p);
            self.prefs.recent.insert(0, p.clone());
            self.prefs.recent.truncate(10);
        }
        if self.prefs.restore {
            self.prefs.last = Some(p);
        }
        if self.prefs.history || self.prefs.restore {
            self.prefs.write()?;
        }
        Ok(())
    }
    pub(super) fn loaded(&mut self, s: Scene, p: PathBuf, lease: Option<std::fs::File>) {
        self.desk.clear();
        self.palettes.loaded(&s.palette);
        self.rate = s.rate_name();
        self.scene = s;
        self.baseline = self.scene.clone();
        self.rate_error = None;
        self.filter.clear();
        self.saved = None;
        self.pending = None;
        self.resolved.get_mut().take();
        self.time = 0.;
        self.selected_event = 0;
        self.key_index = 0;
        self.camera_undo = None;
        self.inspect = false;
        self.ends = None;
        self.checks = [None, None];
        self.trace_offer = None;
        self.note(Ok("Scene loaded".into()));
        self.recovered = lease.is_some();
        self.desk.recovery_lease = lease;
        if self.recovered {
            // Save As must remain mandatory while cleanup protects the original.
            self.desk.recovery_origin = Some(p);
            self.current_path = None;
            self.note(Ok(
                "Recovered an unsaved copy. Use Save as to keep it.".into()
            ));
        } else {
            if let Err(e) = self.remember(p) {
                self.note(Err(e));
            }
        }
    }
    pub(super) fn forget_missing_last(&mut self, path: &std::path::Path) -> bool {
        if self.prefs.last.as_deref() != Some(path) || !matches!(path.try_exists(), Ok(false)) {
            return false;
        }
        let old = self.prefs.last.take();
        if self.prefs.write().is_err() {
            self.prefs.last = old;
            return false;
        }
        true
    }
    pub(super) fn open(&mut self, ctx: &Context, path: PathBuf) {
        self.loading = Some(path.clone());
        self.trace_offer = None;
        self.start(ctx, "Opening scene", 0, move |_, _| {
            let lease = match super::desk::recovery_dir() {
                Some(dir) => super::desk::open_recovery(&path, &dir).map_err(|e| {
                    format!("Cannot protect the recovery copy while opening it. {e}")
                })?,
                None => None,
            };
            Ok(ResultKind::Loaded(
                Box::new(export::load(&path)?),
                path,
                lease,
            ))
        });
        self.job.as_mut().unwrap().cancellable = false;
    }
    pub(super) fn save_scene(&mut self, ctx: &Context, action: Option<Action>) {
        if !self.require_review() && (action.is_some() || !self.review_key()) {
            self.save_choice(ctx, action, true);
        }
    }
    fn save_choice(&mut self, ctx: &Context, action: Option<Action>, preview: bool) {
        if self.rate_error.is_some() {
            self.confirm = action;
            self.page = Page::Output;
            return;
        }
        if let Some(path) = save_dialog("json", "Weave.json") {
            if preview {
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
            || self.pending.is_some()
            || self.desk.has_draft()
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
            Action::Install(installer) => {
                if self.job.is_some() || self.batch.active() || self.take.is_some() {
                    self.note(Err("Finish the current operation before updating.".into()));
                } else if let Err(e) = self.prepare_update(installer) {
                    self.note(Err(e));
                    self.details_open = true;
                } else {
                    self.proceed(ctx, Action::Exit);
                }
            }
            Action::Exit => {
                self.committed_exit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
    pub(super) fn dialogs(&mut self, ctx: &Context) {
        if self.confirm.is_some() {
            let m = dialogue(ctx, Id::unique("unsaved"), 510., |ui| {
                ui.heading("Unsaved changes");
                let installing = matches!(self.confirm, Some(Action::Install(_)));
                let pending = self.pending.is_some();
                if let Some(w) = &self.pending {
                    ui.label(format!("Preview · {}", w.title()));
                    ui.label(format!("Current · {}", self.scene.workflow.title()));
                    ui.small("Save one scene and continue. Cancel to return and keep both.");
                    if self.stale_import() {
                        ui.colored_label(
                            AMBER,
                            "Source changed. Cancel to reload or discard the preview.",
                        );
                    }
                }
                if self.desk.has_draft() {
                    ui.colored_label(
                        AMBER,
                        "An unset key is excluded from saves. Cancel to apply it.",
                    );
                }
                if self.take.is_some() {
                    ui.label("Cancel to finish or discard your camera take before saving.");
                } else if self.rate_error.is_some() {
                    ui.colored_label(
                        AMBER,
                        "Cancel and correct the frame rate in Output before saving.",
                    );
                } else if !pending {
                    if installing {
                        ui.label("Save your scene to a file, or keep a temporary copy so you can continue editing after the update.");
                    } else {
                        ui.label("Save your scene before continuing?");
                    }
                }
                ui.add_space(5.);
                ui.horizontal_wrapped(|ui| {
                    if pending
                        && self.take.is_none()
                        && ui
                            .add_enabled(self.rate_error.is_none(), Button::new("Save current…"))
                            .on_hover_text("Save the current scene before continuing.")
                            .on_disabled_hover_text("Save the current scene before continuing.")
                            .clicked()
                    {
                        let a = self.confirm.take();
                        self.save_choice(ctx, a, false);
                    }
                    if self.take.is_none()
                        && ui
                            .add_enabled(
                                self.rate_error.is_none() && !self.stale_import(),
                                Button::new(if pending {
                                    "Save preview…"
                                } else {
                                    "Save as…"
                                }),
                            )
                            .on_hover_text("Save the current preview or scene to a chosen file.")
                            .on_disabled_hover_text(
                                "Save the current preview or scene to a chosen file.",
                            )
                            .clicked()
                    {
                        let a = self.confirm.take();
                        self.save_scene(ctx, a);
                    }
                    if ui
                        .button(if installing {
                            "Keep for restart"
                        } else {
                            "Discard changes"
                        })
                        .on_hover_text(if installing {
                            "Restore these unsaved edits without overwriting your original file."
                        } else {
                            "Continue without saving the edits in this window."
                        })
                        .clicked()
                        && let Some(a) = self.confirm.take()
                    {
                        self.proceed(ctx, a);
                    }
                    if ui
                        .button("Cancel")
                        .on_hover_text("Return to editing without discarding your work.")
                        .clicked()
                    {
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
            let m = dialogue(ctx, Id::unique("trace-offer"), 420., |ui| {
                ui.heading("Execution trace detected");
                ui.label("Review this trace in Activity? Your scene will stay open.");
                if ui
                    .button("Import trace")
                    .on_hover_text("Read the suggested execution trace into the scene.")
                    .clicked()
                {
                    self.trace_offer = None;
                    self.page = Page::Activity;
                    self.source_tab = 3;
                    self.import(ctx, move |_, c| {
                        project::trace(&path, || c.load(Ordering::Relaxed)).map(ResultKind::Preview)
                    });
                }
                if ui
                    .button("Cancel")
                    .on_hover_text("Dismiss the trace suggestion.")
                    .clicked()
                {
                    self.trace_offer = None;
                }
            });
            if m.should_close() {
                self.trace_offer = None;
            }
        }
        if self.details_open && !self.cinema {
            let issues = self.status_issues();
            Window::new("Status details")
                .frame(Frame::window(&ctx.global_style()).inner_margin(18))
                .open(&mut self.details_open)
                .default_width(420.)
                .vscroll(true)
                .show(ctx, |ui| {
                    dialogue_spacing(ui);
                    for (category, warning) in
                        issues.into_iter().filter_map(|(c, w)| w.map(|w| (c, w)))
                    {
                        ui.strong(category);
                        ui.colored_label(AMBER, warning);
                    }
                    ui.strong("Latest message");
                    ui.label(&self.note);
                    if let Some(p) = &self.saved {
                        ui.strong("Last saved location");
                        ui.label(p.display().to_string());
                    }
                });
        }
    }
    pub(super) fn reset_panel(&mut self, ui: &mut Ui) {
        let tip = match self.page {
            Page::Effects => "Reset effects and turn them off",
            Page::Labels => "Restore label styles, keeping selected points",
            Page::Shape => "Reset shape and geometry",
            Page::Light => "Reset light and colours, keeping the background type and picture",
            Page::Activity => "Reset activity to simulation and stop following the current source",
            Page::Output => "Reset output size, frame rate, timing and compression",
            Page::Motion if self.motion_tab == 1 => "Reset camera settings and recorded path",
            Page::Motion => "Reset movement and automation, keeping the camera",
            _ => "Select Shape, Motion, Light, Activity or Output to reset a section",
        };
        if !ui
            .add_enabled(
                matches!(
                    self.page,
                    Page::Shape
                        | Page::Light
                        | Page::Activity
                        | Page::Output
                        | Page::Motion
                        | Page::Effects
                        | Page::Labels
                ),
                Button::new("Reset"),
            )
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
        if page == Page::Effects {
            s.finish.fx = Default::default();
        } else if page == Page::Labels {
            let l = &mut s.finish.labels;
            *l = crate::finish::Labels {
                pins: std::mem::take(&mut l.pins),
                unresolved: std::mem::take(&mut l.unresolved),
                enabled: l.enabled,
                source: l.source,
                ..Default::default()
            };
        } else if page == Page::Shape {
            s.visual.auto_frame = s.mode != Mode::Obsidian && !s.fixed_weave;
            s.visual.framing_edited = false;
            let gpu = std::mem::take(&mut s.visual.gpu);
            let budget = s.visual.budget;
            let auto_frame = s.visual.auto_frame;
            let grade = (s.visual.taper, s.visual.contrast, s.visual.grade);
            s.visual = src.visual.clone();
            (s.visual.taper, s.visual.contrast, s.visual.grade) = grade;
            s.visual.gpu = gpu;
            s.visual.budget = budget;
            s.visual.auto_frame = auto_frame;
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
        } else if page == Page::Activity {
            self.live_ui = Default::default();
            self.refresh = false;
            self.apply_workflow(Workflow::default());
            self.time = 0.;
            self.scene.cycles = src.cycles;
            self.note(Ok("Simulation restored".into()));
        } else if page == Page::Output {
            copy!(width, height, fps, fps_den, seconds, repeats, crf);
            self.rate = s.rate_name();
            self.rate_error = None;
        } else if page == Page::Motion && self.motion_tab == 1 {
            self.camera_undo = Some(std::mem::take(&mut s.camera));
            self.key_index = 0;
        } else if page == Page::Motion {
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
            copy!(palette, thread, exposure, bloom, energy);
            (s.visual.taper, s.visual.contrast, s.visual.grade) =
                (src.visual.taper, src.visual.contrast, src.visual.grade);
            self.palettes.loaded(&s.palette);
        }
    }
    pub(super) fn retime(&mut self, old: f64) {
        let new = self.scene.period();
        if new != old {
            self.time = if self.prefs.lock_seconds {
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
                0 => app.local_path.is_some() && self.5 == app.stamp().5,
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

#[cfg(test)]
#[test]
fn recover_interrupted_preferences() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("preferences.json");
    let mut first = Preferences {
        lock_seconds: true,
        ..Default::default()
    };
    first.save_at(&path).unwrap();
    assert!(Preferences::load_at(&path).0.lock_seconds);
    Preferences::default().save_at(&path).unwrap();
    std::fs::write(&path, "{").unwrap();
    let (mut recovered, warning) = Preferences::load_at(&path);
    assert!(warning.is_some() && recovered.lock_seconds);
    recovered.save_at(&path).unwrap();
    assert_eq!(
        std::fs::read_to_string(path.with_extension("invalid.json")).unwrap(),
        "{"
    );
    assert!(Preferences::load_at(&path).1.is_none());
}

#[test]
fn recovery_preserves_opt_out_across_repeated_damage() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("preferences.json");
    let private = PathBuf::from("personal.json");
    let mut prefs = Preferences {
        history: true,
        restore: true,
        recent: vec![private.clone()],
        last: Some(private),
        ..Default::default()
    };
    prefs.save_at(&path).unwrap();
    prefs.lock_seconds = true;
    prefs.save_at(&path).unwrap();
    std::fs::write(&path, "{").unwrap();
    assert!(Preferences::load_at(&path).0.history);
    Preferences::default().save_at(&path).unwrap();
    std::fs::write(&path, "{").unwrap();
    let (recovered, warning) = Preferences::load_at(&path);
    assert!(warning.is_some());
    assert!(!recovered.history && recovered.recent.is_empty());
    assert!(!recovered.restore && recovered.last.is_none());
}

#[test]
fn accessible_layout_matrix() {
    use egui_kittest::{Harness, kittest::Queryable};
    let _adapter = crate::gpu::test_adapter();
    for scale in [1., 1.5, 2.] {
        let mut app = Studio::new().unwrap();
        app.prefs.large = true;
        app.prefs.contrast = true;
        app.preview_rate = 0.25;
        app.prefs.keys =
            serde_json::from_str(r#"{"cinema":"Ctrl+Alt+Shift+PrintScreen"}"#).unwrap();
        let mut h = Harness::builder()
            .with_size(vec2(920., 595.))
            .with_pixels_per_point(scale)
            .with_context_setup(|ctx| {
                theme(ctx);
                Preferences {
                    large: true,
                    contrast: true,
                    ..Default::default()
                }
                .apply(ctx);
            })
            .with_accessibility_check(true)
            .build_ui_state(|ui, app: &mut Studio| app.paint(ui), app);
        for (width, height) in [(920., 595.), (1320., 810.), (1920., 1080.)] {
            h.set_size(vec2(width, height));
            h.run();
            let rect = |name: &str| h.get_by_label(name).rect();
            let cinema = if width == 920. {
                "Cinema"
            } else {
                "Cinema   Ctrl+Alt+Shift+PrintScreen"
            };
            let buttons = [
                "Open scene",
                "Import",
                "Save as",
                "Options",
                cinema,
                "Save PNG",
                "Export MP4",
            ];
            for pair in buttons.windows(2) {
                let (a, b) = (rect(pair[0]), rect(pair[1]));
                assert!(
                    !a.intersects(b) && b.right() <= width,
                    "{width} {scale} {pair:?} {a:?} {b:?}"
                );
            }
            let controls = [
                "Restart",
                "Previous frame",
                "Play",
                "Next frame",
                "Stop",
                "Preview speed · recording and export stay at normal speed",
                "Loop",
            ];
            for pair in controls.windows(2) {
                let (a, b) = (rect(pair[0]), rect(pair[1]));
                assert!(
                    !a.intersects(b) && b.right() <= rect("Shape").left() && b.bottom() <= height,
                    "{width} {scale} {pair:?} {a:?} {b:?}"
                );
            }
            if scale == 1. && width == 920. {
                for order in [&buttons, &controls] {
                    h.get_by_label(order[0]).focus();
                    h.run();
                    for name in &order[1..] {
                        h.key_press(Key::Tab);
                        h.run();
                        assert!(h.get_by_label(name).is_focused(), "Tab should focus {name}");
                    }
                }
            }
        }
    }
}

#[test]
fn independent_windows_preserve_privacy_and_unrelated_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preferences.json");
    let mut first = Preferences {
        history: true,
        restore: true,
        autosave: true,
        recent: vec!["one.json".into()],
        last: Some("one.json".into()),
        favourites: vec!["old.json".into()],
        ..Default::default()
    };
    first.save_at(&path).unwrap();
    let mut other = Preferences::load_at(&path).0;
    first.history = false;
    first.restore = false;
    first.autosave = false;
    first.favourites.clear();
    first.save_at(&path).unwrap();
    let fallback = Preferences::load_at(&path.with_extension("previous.json")).0;
    assert!(!fallback.autosave && fallback.favourites.is_empty());
    other.lock_seconds = true;
    other.last = Some("two.json".into());
    other.recent.push("two.json".into());
    other.favourites.push("new.json".into());
    other.save_at(&path).unwrap();
    let p = Preferences::load_at(&path).0;
    assert!(!p.history && !p.restore && !p.autosave && p.lock_seconds);
    assert!(p.last.is_none() && p.recent.is_empty());
    assert_eq!(p.favourites, vec![PathBuf::from("new.json")]);
    std::fs::write(&path, "{").unwrap();
    let p = Preferences::load_at(&path).0;
    assert!(!p.autosave && p.favourites.is_empty());
}

#[test]
fn merge_collection_edits_and_reject_shortcut_collision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs.json");
    let mut a = Preferences::load_at(&path).0;
    let mut b = Preferences::load_at(&path).0;
    a.channels.push(3);
    b.channels.push(9);
    a.locks.set(Field::Seed, true);
    b.locks.set(Field::Scale, true);
    a.keys = serde_json::from_str(r#"{"play":"F6"}"#).unwrap();
    b.keys = serde_json::from_str(r#"{"stop":"F7"}"#).unwrap();
    a.save_at(&path).unwrap();
    b.save_at(&path).unwrap();
    assert!(b.channels.contains(&3) && b.channels.contains(&9));
    assert!(b.locks.locked(Field::Seed) && b.locks.locked(Field::Scale));
    assert_eq!((b.keys.name(0), b.keys.name(1)), ("F6", "F7"));
    a.keys = serde_json::from_str(r#"{"play":"F7"}"#).unwrap();
    assert!(a.save_at(&path).is_err());
    assert_eq!(a.keys.name(0), "F6");
    a.autosave = true;
    a.save_at(&path).unwrap();
    assert!(Preferences::load_at(&path).0.autosave);
    assert_eq!(Preferences::load_at(&path).0.keys.name(0), "F6");
}

#[test]
fn close_dialogue_spacing_and_status() {
    use egui_kittest::{Harness, kittest::Queryable};
    let _adapter = crate::gpu::test_adapter();
    let mut studio = Studio::new().unwrap();
    studio.confirm = Some(Action::Exit);
    let mut h = Harness::builder()
        .with_size(vec2(640., 360.))
        .with_context_setup(|ctx| {
            theme(ctx);
            Preferences {
                large: true,
                ..Default::default()
            }
            .apply(ctx);
        })
        .with_accessibility_check(true)
        .wgpu()
        .build_ui_state(
            |ui, a: &mut Studio| {
                a.transport(ui);
                a.dialogs(ui.ctx());
            },
            studio,
        );
    h.run();
    let discard = h.get_by_label("Discard changes").rect();
    let cancel = h.get_by_label("Cancel").rect();
    assert!(cancel.right() <= 640. && cancel.bottom() <= 360.);
    assert!(cancel.left() - discard.right() >= 10. || cancel.top() - discard.bottom() >= 10.);
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let mut png = png::Encoder::new(
            std::fs::File::create(PathBuf::from(dir).join("close-dialogue.png")).unwrap(),
            640,
            360,
        );
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&h.render().unwrap())
            .unwrap();
    }
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().confirm.is_none());
    h.state_mut().rate_error = Some("Review pending rate".into());
    h.state_mut().preview_error = Some("Preview unavailable".into());
    h.get_by_label("Status").hover();
    h.run_steps(40);
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let mut png = png::Encoder::new(
            std::fs::File::create(PathBuf::from(dir).join("hover-status.png")).unwrap(),
            640,
            360,
        );
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&h.render().unwrap())
            .unwrap();
    }
    h.get_by_label("Status").click();
    h.run();
    assert!(h.state().details_open);
    assert!(h.query_all_by_label("Frame rate").next().is_some());
    assert!(h.query_all_by_label("Preview unavailable").next().is_some());
}
