use super::*;
use crate::animate::{CHANNELS, Track, param};
use std::collections::VecDeque;
#[derive(Default)]
pub(super) struct Desk {
    pub thumbs: std::collections::HashMap<PathBuf, TextureHandle>,
    past: VecDeque<Scene>,
    future: Vec<Scene>,
    merging: bool,
    pub(super) travel: bool,
    pub(super) key_origin: Option<(Page, usize)>,
    reveal_key: bool,
    channel: usize,
    key: usize,
    edit: Option<(usize, f64, f64)>,
    find: String,
    lookup: String,
    focus_lookup: bool,
    pub adaptive: bool,
    pub smooth_playback: bool,
    pub limit: u32,
    mean_ms: Option<f64>,
    fast: u8,
    slow: u8,
    cooldown: u8,
    pub suspend: bool,
    pub focus: bool,
    gallery: Vec<Card>,
    worker: Option<PreviewWorker>,
    cursor: usize,
    stamp: Option<f64>,
    locks: [bool; 5],
    seed: u32,
    pinned: Option<Scene>,
    pub compare: bool,
    animate_cards: bool,
    recovery: Option<Instant>,
    recovery_session: Option<Arc<RecoverySession>>,
    pub(super) recovery_origin: Option<PathBuf>,
    pub(super) recovery_lease: Option<std::fs::File>,
    cleanup: RecoveryCleanup,
    recovery_list: Option<Vec<Recovery>>,

    flush_pending: bool,
    last_saved: Option<Scene>,
    pending: Option<mpsc::Receiver<Result<Scene, String>>>,
}
#[derive(Clone)]
struct Card {
    scene: Scene,
    name: String,
    image: Option<TextureHandle>,
    requested_frame: Option<u32>,
    shown_frame: Option<u32>,
}
impl Card {
    fn completed(&mut self) {
        self.shown_frame = self.requested_frame.take();
    }
    fn new(scene: Scene, name: String) -> Self {
        Self {
            scene,
            name,
            image: None,
            requested_frame: None,
            shown_frame: None,
        }
    }
}
pub(super) fn fresh_seed(previous: u32) -> Result<u32, String> {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).map_err(|e| format!("Could not generate a seed: {e}"))?;
    let next = u32::from_le_bytes(bytes);
    Ok(if next == previous {
        previous.wrapping_add(1)
    } else {
        next
    })
}

// Use the same generator as the variation gallery. Draw every parameter
// in a fixed order so project sizing cannot change the other choices.
fn random_sequence(mut state: u32) -> impl FnMut() -> f32 {
    move || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 8) as f32 / 16777216.
    }
}
pub(super) fn randomise_threads(s: &mut Scene, seed: u32, locks: &Locks) {
    let old = s.clone();
    use crate::visual::Family;
    let mut rand = random_sequence(seed);
    s.seed = seed;
    let strands = 64 + (rand() * 237.) as u32;
    let sections = 6 + (rand() * 17.) as u32;
    if !s.auto_detail || s.fixed_weave || s.mode == Mode::Obsidian {
        s.filaments = strands;
        s.sections = sections;
    }
    s.samples = 112 + (rand() * 113.) as u32;
    s.straight = rand();
    s.square = rand();
    s.profile_square = rand();
    s.scale = 0.72 + rand() * 0.28;
    s.volume = 0.5 + rand() * 1.05;
    s.facets = rand();
    s.twist = (rand() * 25.) as i32 - 12;
    s.split = 0.25 + rand() * 1.65;
    for (knot, base) in s.knots.iter_mut().zip(&ORIGINAL.knots) {
        *knot = std::array::from_fn(|i| base[i] + (rand() - 0.5) * 105.);
    }
    s.radii = ORIGINAL
        .radii
        .map(|r| (r * (0.65 + rand() * 0.7)).clamp(1., 240.));
    let v = &mut s.visual;
    v.family = Family::ALL[(rand() * Family::ALL.len() as f32) as usize];
    v.auto_frame = true;
    let knots = [[2, 3], [3, 4], [2, 5], [3, 5], [4, 5], [3, 7], [5, 7]];
    v.winding = knots[(rand() * knots.len() as f32) as usize];
    v.frequency = std::array::from_fn(|_| 1 + (rand() * 7.) as i32);
    v.amplitude = std::array::from_fn(|_| 180. + rand() * 310.);
    v.offset = std::array::from_fn(|_| rand() * 360.);
    v.harmonic = std::array::from_fn(|_| rand() * 240. - 120.);
    v.taper = rand() * 0.8;
    v.contrast = 0.85 + rand() * 0.4;
    v.grade = (rand() * 5.) as u32;
    let sets = crate::palettes::builtins();
    let palette = sets[(rand() * sets.len() as f32) as usize].colours;
    s.palette[1..].copy_from_slice(&palette[1..]);
    s.thread = 0.45 + rand() * 1.05;
    s.exposure = (0.75 + rand() * 0.65) * (164. / s.counts().1 as f32).sqrt().clamp(0.7, 1.5);
    s.bloom = 0.3 + rand() * 1.45;
    s.energy = 0.65 + rand() * 1.75;
    s.rotation = std::array::from_fn(|_| rand() * 150. - 75.);
    s.orbits = std::array::from_fn(|_| (rand() * 3.) as i32 - 1);
    s.swings = std::array::from_fn(|_| 1 + (rand() * 3.) as i32);
    s.motion = 0.45 + rand() * 1.9;
    s.spin = (rand() * 7.) as i32 - 3;
    s.auto_motion = 0.15 + rand() * 1.85;
    s.auto_cycles = 1 + (rand() * 4.) as u32;
    s.mute_motion = false;
    locks.restore(s, &old);
    if s.visual.family == Family::Torus {
        let a = locks.locked(Field::Winding(0));
        let b = locks.locked(Field::Winding(1));
        if a != b {
            let i = usize::from(a);
            let other = s.visual.winding[1 - i];
            if !coprime(s.visual.winding[i], other) {
                s.visual.winding[i] = roll_winding(old.visual.winding[i], other, seed);
            }
        }
    }
    if s.finish.fx.enabled {
        roll_effects(&mut s.finish.fx, locks, seed, None);
    }
}
fn coprime(v: i32, other: i32) -> bool {
    !(2..=v.min(other)).any(|d| v % d == 0 && other % d == 0)
}
fn roll_winding(current: i32, other: i32, seed: u32) -> i32 {
    let choices: Vec<_> = (1..=12)
        .filter(|&v| v != current && coprime(v, other))
        .collect();
    choices[seed as usize % choices.len()]
}
fn roll_effects(f: &mut crate::finish::Effects, locks: &Locks, seed: u32, one: Option<Field>) {
    use Field::*;
    let mut rand = random_sequence(seed ^ 0x6d92_536f);
    let roll = |field| one.map_or_else(|| !locks.locked(field), |target| target == field);
    if let Some(FxLevel(i)) = one {
        f.set_level(i, 0.08 + rand() * 0.92);
        return;
    }
    if roll(FxMix) {
        f.mix = 0.55 + rand() * 0.45;
    }
    if roll(FxHold) {
        let next = 1 + (rand() * 8.) as u32;
        f.grain_hold = if one.is_some() && next == f.grain_hold {
            next % 8 + 1
        } else {
            next
        };
    }
    let mut weights = f.stack();
    let mut changed = false;
    for (i, w) in weights.iter_mut().enumerate() {
        if *w > 0. && roll(FxLook(i)) && f.look_can_roll(i, locks, one.is_none()) {
            *w = 0.22 + rand() * 0.78;
            changed = true;
        }
    }
    let mut levels = f.levels;
    if f.dormant() {
        levels.fill(0.);
    }
    for i in 0..f.levels.len() {
        if roll(FxLevel(i)) {
            // Favour restrained effects with a few stronger accents.
            f.foundation[i] = 0.015 + 0.78 * rand().powi(3);
            f.overrides &= !(1 << i);
            changed = true;
        }
    }
    if !changed {
        return;
    }
    // Keep custom levels from older scenes when rolling a subset.
    f.weights = weights;
    f.rebuild();
    for (i, old) in levels.into_iter().enumerate() {
        let unrelated = matches!(one,Some(FxLook(k)) if crate::finish::LOOKS[k].1[i]==0.);
        if !roll(FxLevel(i))
            && (unrelated || one.is_none() || locks.locked(FxLevel(i)))
            && old != f.levels[i]
        {
            f.levels[i] = old;
            // Preserve the displayed value for this roll only. A manual
            // change to the stack must still recompute this channel.
        }
    }
    f.enabled = true;
}
// A single roll is a direct edit. Never mutate the user's lock preferences.
pub(super) fn roll_one(scene: &mut Scene, target: crate::locks::Roll, locks: &Locks, seed: u32) {
    use crate::locks::{Field::*, Roll};
    let mut mask = Locks::default();
    mask.set_all(true);
    let mut rand = random_sequence(seed);
    // Pick a different integer from a bounded range without rejection.
    let mut different = |old: u32, min: u32, max: u32| {
        let count = max - min + 1;
        if count == 1 {
            return min;
        }
        let skip = (min..=max).contains(&old);
        let pick = min + (rand() * (count - u32::from(skip)) as f32) as u32;
        pick + u32::from(skip && pick >= old)
    };
    match target {
        Roll::Section(crate::locks::Section::Effects) => {
            return roll_effects(&mut scene.finish.fx, locks, seed, None);
        }
        Roll::One(key) if key.section() == crate::locks::Section::Effects => {
            return roll_effects(&mut scene.finish.fx, locks, seed, Some(key));
        }
        Roll::Section(section) => mask = locks.scoped(section),
        Roll::Palette => {
            for i in 1..9 {
                mask.set(Colour(i), locks.locked(Colour(i)));
            }
            if mask.all_locked() {
                return;
            }
        }
        Roll::One(key) => {
            let (sections, filaments) = scene.counts();
            match key {
                Seed => {
                    scene.seed = seed;
                    return;
                }
                Filaments | Sections
                    if scene.auto_detail && !scene.fixed_weave && scene.mode != Mode::Obsidian =>
                {
                    return;
                }
                Filaments => {
                    scene.filaments = different(
                        scene.filaments,
                        4,
                        (4_000_000 / (sections * scene.samples)).min(300),
                    );
                    return;
                }
                Sections => {
                    scene.sections = different(
                        scene.sections,
                        3,
                        (4_000_000 / (filaments * scene.samples)).min(22),
                    );
                    return;
                }
                Samples => {
                    scene.samples = different(
                        scene.samples,
                        24,
                        (4_000_000 / (sections * filaments)).min(224),
                    );
                    return;
                }
                Fit => {
                    scene.visual.auto_frame = !scene.visual.auto_frame;
                    scene.visual.framing_edited = true;
                    return;
                }
                Automate => {
                    let active = !scene.mute_motion && scene.auto_motion > 0.;
                    scene.mute_motion = active;
                    if scene.auto_motion == 0. {
                        scene.auto_motion = 1.;
                    }
                    return;
                }
                Frequency(i) => {
                    scene.visual.frequency[i] =
                        different(scene.visual.frequency[i] as u32, 1, 7) as i32;
                    return;
                }
                Winding(i) => {
                    let other = scene.visual.winding[1 - i];
                    scene.visual.winding[i] = roll_winding(scene.visual.winding[i], other, seed);
                    return;
                }
                _ => mask.set(key, false),
            }
        }
    }
    // Use the same curated ranges and palettes as Randomise all.
    for i in 0..64u32 {
        let mut next = scene.clone();
        randomise_threads(
            &mut next,
            seed.wrapping_add(i.wrapping_mul(0x9e37_79b9)),
            &mask,
        );
        if next != *scene {
            *scene = next;
            return;
        }
    }
}
fn vary(s: &Scene, locks: [bool; 5], seed: u32) -> Scene {
    let mut t = s.clone();
    let mut rand = random_sequence(seed);
    if !locks[0] {
        t.volume = 0.55 + rand();
        t.square = rand();
        t.straight = rand();
        t.twist = (rand() * 16.).round() as i32 - 8;
        t.profile_square = rand();
    }
    if !locks[1] {
        let sets = crate::palettes::builtins();
        t.palette = sets[(rand() * sets.len() as f32) as usize].colours;
    }
    if !locks[2] {
        t.camera.automate = true;
        t.camera.sweep = rand() * 160. - 80.;
        t.camera.lift = rand() * 50. - 25.;
        t.camera.push = rand() * 0.26;
        t.camera.cycles = 1 + (rand() * 3.) as u32;
    }
    if !locks[3] {
        t.auto_cycles = 1 + (rand() * 3.) as u32;
        t.auto_motion = 0.3 + rand() * 1.9;
        t.mute_motion = false;
        t.rotation = std::array::from_fn(|_| rand() * 140. - 70.);
    }
    if !locks[4] {
        t.cycles = 1 + (rand() * 8.) as u32;
        t.energy = 0.6 + rand() * 1.6;
    }
    t
}
impl Desk {
    pub(super) fn current_channel(&self) -> usize {
        self.channel
    }
    pub fn new() -> Self {
        Self {
            seed: 7389,
            locks: [true, true, false, false, true],
            limit: 1280,
            animate_cards: true,
            ..Default::default()
        }
    }
    pub(super) fn observe_preview(&mut self, elapsed: Duration) {
        // Only worker time contributes. An isolated spike cannot change resolution.
        let ms = elapsed.as_secs_f64() * 1000.;
        let mean = self.mean_ms.map_or(ms, |v| v * 0.8 + ms * 0.2);
        self.mean_ms = Some(mean);
        self.cooldown = self.cooldown.saturating_sub(1);
        self.slow = if mean > 70. && ms > 50. {
            self.slow.saturating_add(1)
        } else {
            0
        };
        self.fast = if mean < 18. && ms < 25. && self.cooldown == 0 {
            self.fast.saturating_add(1)
        } else {
            0
        };
        if self.slow >= 3 || self.fast >= 18 {
            if self.slow >= 3 {
                self.limit = self.limit.saturating_sub(160).max(480);
                self.cooldown = 90;
            } else {
                self.limit = (self.limit + 160).min(1280);
            }
            self.mean_ms = None;
            self.fast = 0;
            self.slow = 0;
        }
    }
    pub fn clear(&mut self) {
        self.key_origin = None;
        self.reveal_key = false;
        self.gallery.clear();
        self.compare = false;
        self.cursor = 0;
        self.pinned = None;
        self.worker = None;
        self.last_saved = None;
        self.recovery = None;
        self.recovery_session = None;
        self.recovery_origin = None;
        self.recovery_lease = None;
        self.cleanup = RecoveryCleanup::default();
        self.pending = None;
        self.recovery_list = None;
        self.flush_pending = false;
        self.past.clear();
        self.future.clear();
        self.merging = false;
        self.travel = true;
        self.edit = None;
    }
    pub(super) fn flush_pending(&self) -> bool {
        self.flush_pending
    }
    pub(super) fn rebase_source(&mut self, previous: &Scene, updated: &Workflow) {
        // Undo should revert the user's edits without rolling back a monitored file.
        for entry in self.past.iter_mut().chain(&mut self.future) {
            if Arc::ptr_eq(&entry.workflow.profile, &previous.workflow.profile) {
                let mut w = updated.clone();
                w.copy_edits(&entry.workflow);
                crate::live::refresh(entry, w);
            }
        }
        self.labels_changed();
    }
    pub(super) fn labels_changed(&mut self) {
        self.leave_gallery();
        self.compare = false;
        self.gallery.clear();
    }
    pub(super) fn source_changed(&mut self) {
        self.labels_changed();
        self.edit = None;
        self.key = 0;
    }
    pub(super) fn with_draft(&self, mut scene: Scene) -> Scene {
        let Some((channel, value, phase)) = self.edit else {
            return scene;
        };
        if channel != self.channel || channel >= CHANNELS {
            return scene;
        }
        let tracks = &scene.animation.tracks;
        let update = tracks
            .iter()
            .find(|t| t.channel == channel)
            .is_some_and(|t| t.keys.iter().any(|k| (k[0] - phase).abs() < 1e-9));
        if !update && tracks.iter().map(|t| t.keys.len()).sum::<usize>() >= 65536 {
            return scene;
        }
        let tracks = Arc::make_mut(&mut scene.animation.tracks);
        if let Some(track) = tracks.iter_mut().find(|t| t.channel == channel) {
            track.put(phase, value);
        } else {
            let mut track = Track {
                channel,
                ease: Default::default(),
                keys: vec![],
            };
            track.put(phase, value);
            tracks.push(track);
        }
        scene
    }
    pub(super) fn has_draft(&self) -> bool {
        self.edit.is_some()
    }
    pub(super) fn expire_draft(&mut self, phase: f64) -> bool {
        if self
            .edit
            .is_some_and(|(ch, _, t)| ch != self.channel || (t - phase).abs() > 1e-9)
        {
            self.edit = None;
            return true;
        }
        false
    }
    pub fn leave_gallery(&mut self) {
        self.worker = None;
        self.cursor = 0;
        self.stamp = None;
    }
    pub fn log(&mut self, prev: Scene, scene: &Scene, drag: bool) {
        if !self.travel && scene != &prev {
            if !self.merging {
                if self.past.len() >= 48 {
                    self.past.pop_front();
                }
                self.past.push_back(prev);
            }
            self.future.clear();
            self.merging = drag;
        }
        if !drag {
            self.merging = false
        }
        self.travel = false;
    }
}
fn can_set_key(tracks: &[Track], active: Option<&Track>, phase: f64) -> bool {
    active.is_some_and(|tr| tr.keys.iter().any(|k| (k[0] - phase).abs() < 1e-9))
        || (active.is_none_or(|tr| tr.keys.len() < 4096)
            && tracks.iter().map(|t| t.keys.len()).sum::<usize>() < 65536)
}

fn smooth(path: &mut Arc<Vec<crate::camera::Key>>) {
    let old = path.clone();
    let n = old.len();
    for (i, k) in Arc::make_mut(path).iter_mut().enumerate() {
        for j in 0..3 {
            k.view[j] =
                0.5 * k.view[j] + 0.25 * (old[(i + n - 1) % n].view[j] + old[(i + 1) % n].view[j]);
        }
    }
}
impl Studio {
    pub(super) fn install_edit(&mut self, s: Scene) {
        self.zoom_motion = None;
        self.desk.edit = None;
        self.desk.compare = false;
        self.desk.worker = None;
        self.palettes.loaded(&s.palette);
        self.rate = s.rate_name();
        self.rate_error = None;
        self.scene = s;
        self.selected_event = 0;
        self.key_index = 0;
        self.camera_undo = None;

        self.last = None;
        self.inspect = false;
    }
    pub(super) fn history(&mut self, redo: bool) {
        if self.rate_error.is_some() {
            if !redo {
                self.rate = self.scene.rate_name();
                self.rate_error = None;
            }
            return;
        }
        if self.pending.is_some() {
            if !redo {
                self.discard_import();
            }
            return;
        }
        if self.desk.has_draft() {
            if !redo {
                self.desk.edit = None;
            }
            return;
        }
        let d = &mut self.desk;
        let next = if redo {
            d.future
                .pop()
                .inspect(|_| d.past.push_back(self.scene.clone()))
        } else {
            d.past
                .pop_back()
                .inspect(|_| d.future.push(self.scene.clone()))
        };
        if let Some(s) = next {
            d.travel = true;
            d.merging = false;
            d.edit = None;
            self.install_edit(s);
        }
    }
    pub(super) fn slider_history(&self) -> (bool, bool) {
        let enabled = self.take.is_none()
            && self.job.is_none()
            && self.rate_error.is_none()
            && self.pending.is_none()
            && !self.desk.has_draft();
        (
            enabled && !self.desk.past.is_empty(),
            enabled && !self.desk.future.is_empty(),
        )
    }
    pub(super) fn history_actions(&mut self, ui: &mut Ui, menu: bool) {
        ui.add_enabled_ui(self.job.is_none(), |ui| {
            if !menu {
                ui.spacing_mut().item_spacing.x = 2.;
                ui.spacing_mut().interact_size = vec2(28., 28.);
            }
            let command = |ui: &mut Ui, enabled: bool, icon: Icon, label: &str, key: &str| {
                if menu {
                    ui.add_enabled(enabled, icon.action(label).shortcut_text(key.to_owned()))
                } else {
                    ui.add_enabled(enabled, icon.compact(label))
                }
            };
            let undo = if self.rate_error.is_some() {
                "Undo invalid frame rate"
            } else if self.pending.is_some() {
                "Undo import preview"
            } else if self.desk.has_draft() {
                "Undo draft key"
            } else {
                "Undo"
            };
            if command(
                ui,
                self.rate_error.is_some()
                    || self.pending.is_some()
                    || self.desk.has_draft()
                    || !self.desk.past.is_empty(),
                Icon::Undo,
                undo,
                self.prefs.keys.name(5),
            )
            .on_hover_text(if undo == "Undo" {
                "Undo the last edit"
            } else {
                undo
            })
            .on_disabled_hover_text("Undo the last edit or discard a pending preview.")
            .clicked()
            {
                if menu {
                    ui.close();
                }
                self.history(false)
            }
            if command(
                ui,
                self.pending.is_none()
                    && self.rate_error.is_none()
                    && !self.desk.has_draft()
                    && !self.desk.future.is_empty(),
                Icon::Redo,
                "Redo",
                self.prefs.keys.name(6),
            )
            .on_hover_text("Reapply the last edit you undid.")
            .on_disabled_hover_text("Reapply the last edit you undid.")
            .clicked()
            {
                if menu {
                    ui.close();
                }
                self.history(true)
            }
            if !menu {
                self.reset_panel(ui);
            }
        });
    }
    pub(super) fn open_curve(&mut self, ch: usize) {
        if !self.desk.has_draft() {
            self.desk.channel = ch;
            self.desk.key = 0;
            self.desk.find.clear();
            self.desk.key_origin = None;
            self.desk.reveal_key = true;
        }
        self.navigate(Page::Animate);
    }
    pub(super) fn key_slider(&mut self, ch: usize) {
        if self.desk.has_draft() {
            self.note(Err(
                "Apply or cancel the draft in Animate before setting a key.".into(),
            ));
            return;
        }
        let phase = self.scene.phase(self.frame());
        let (name, min, max, value) = param(&self.scene, ch);
        let tracks = &self.scene.animation.tracks;
        let active = tracks.iter().find(|t| t.channel == ch);
        if !can_set_key(tracks, active, phase) {
            self.note(Err("Key limit reached. Remove a key to add another.".into()));
            return;
        }
        let tracks = Arc::make_mut(&mut self.scene.animation.tracks);
        let index = tracks
            .iter()
            .position(|t| t.channel == ch)
            .unwrap_or_else(|| {
                tracks.push(Track {
                    channel: ch,
                    ease: Default::default(),
                    keys: vec![],
                });
                tracks.len() - 1
            });
        let track = &mut tracks[index];
        track.put(phase, value.clamp(min, max));
        self.playing = false;
        self.desk.key = track.keys.partition_point(|k| k[0] < phase - 1e-9);
        self.desk.channel = ch;
        self.desk.find.clear();
        self.desk.key_origin = Some((self.page, ch));
        self.desk.reveal_key = true;
        self.navigate(Page::Animate);
        self.note(Ok(format!("{name} key set at {:.2}%", phase * 100.)));
    }

    pub(super) fn key_back(&mut self, ui: &mut Ui) {
        if let Some((page, ch)) = self.desk.key_origin {
            let back = ui
                .button(format!("Back to {} (Esc)", page.title()))
                .on_hover_text("Return to the slider that opened this track.")
                .clicked();
            if back
                || (ui.memory(|m| m.is_above_modal_layer(ui.layer_id()))
                    && !Popup::is_any_open(ui.ctx())
                    && !ui.ctx().text_edit_focused()
                    && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)))
            {
                self.navigate(page);
                self.desk.key_origin = None;
                self.desk.reveal_key = false;
                ui.data_mut(|d| d.insert_temp(Id::unique("return-slider"), ch));
                ui.ctx().request_repaint();
            }
        }
    }

    pub(super) fn timeline(&mut self, ui: &mut Ui) {
        ui.small(
            "Animate changes settings over time. Right-click a supported slider to set a keyframe.",
        );
        title(ui, "Motion director");
        let phase = self.scene.phase(self.frame());
        if self.desk.expire_draft(phase) {
            self.note(Ok("Unset key cleared after moving the playhead.".into()));
        }
        let s = &mut self.scene;
        value_reset(ui, "Autopilot", &mut s.animation.pilot, 0.0..=1., 0.);
        value_reset(ui, "Follow pulses", &mut s.animation.react, 0.0..=1., 0.);
        value_reset(ui, "Speed ramp", &mut s.animation.ramp, -0.95..=0.95, 0.);
        ui.small(
            "Positive ramps slow down at the seam. Autopilot drives the camera, drift and volume.",
        );
        ui.horizontal_wrapped(|ui|{
 if ui.add_enabled(s.camera.path.len()>2,Button::new("Smooth take")).on_hover_text("Reduce sudden changes between recorded camera positions.").on_disabled_hover_text("Reduce sudden changes between recorded camera positions.").clicked(){self.camera_undo=Some(s.camera.clone());smooth(&mut s.camera.path);}
 if ui.button("Soften seam").on_hover_text("Reduce speed at both ends and blend neighbouring camera keys. Check the result in Output.").clicked(){s.animation.ramp=0.9;if s.camera.path.len()>2{smooth(&mut s.camera.path);}s.camera.ease=crate::camera::Ease::Smooth;}
 });
        ui.separator();
        title(ui, "Parameter timeline");
        let d = &mut self.desk;
        let label = ui.label("Filter channels");
        ui.add(TextEdit::singleline(&mut d.find).hint_text("Try scale or zoom"))
            .labelled_by(label.id)
            .on_hover_text("Filter by parameter name");
        let has_draft = d.has_draft();
        ui.add_enabled_ui(!has_draft, |ui| {
            ui.horizontal_wrapped(|ui| {
                for &i in &self.prefs.channels {
                    if i < CHANNELS
                        && ui
                            .choice(&mut d.channel, i, format!("★ {}", param(s, i).0))
                            .on_hover_text("Edit this pinned animation channel.")
                            .changed()
                    {
                        d.key = 0;
                        d.edit = None;
                    }
                }
            });
            let (name, _, _, _) = param(s, d.channel);
            ComboBox::from_label("Channel")
                .width(270.)
                .selected_text(&name)
                .show_ui(ui, |ui| {
                    for i in 0..CHANNELS {
                        let label = param(s, i).0;
                        if label.to_lowercase().contains(&d.find.to_lowercase())
                            && ui
                                .choice(&mut d.channel, i, label)
                                .on_hover_text("Choose this setting for keyframe editing.")
                                .changed()
                        {
                            d.edit = None;
                            d.key = 0;
                        }
                    }
                })
                .response
                .on_hover_text("Select which setting to animate over the loop.");
            ui.horizontal_wrapped(|ui| {
                for tr in s.animation.tracks.iter() {
                    if ui
                        .choice(&mut d.channel, tr.channel, param(s, tr.channel).0)
                        .on_hover_text("Select this existing animation track.")
                        .changed()
                    {
                        d.edit = None;
                        d.key = 0;
                    }
                }
            });
        });
        let ch = d.channel;
        if std::mem::take(&mut d.reveal_key) {
            ui.scroll_to_cursor(Some(Align::Center));
        }
        let (name, min, max, mut base) = param(s, ch);
        if (20..=22).contains(&ch) && s.camera.replay {
            base = f64::from(s.camera.recorded(phase)[ch - 20]);
        }
        if (23..=25).contains(&ch) && s.animation.pilot > 0. {
            base = f64::from(crate::animate::pilot_camera(s.animation.pilot)[ch - 23]);
        }
        if ch >= 144 && !s.finish.fx.enabled {
            ui.small(format!(
                "Effects are bypassed. Toggle with {}.",
                self.prefs.keys.effects_hint()
            ));
        }
        let active = s.animation.tracks.iter().find(|t| t.channel == ch);
        let sample = active.map_or(base, |t| t.sample(phase));
        let mut v = d.edit.filter(|e| e.0 == ch).map_or(sample, |e| e.1);
        if ui
            .scope_builder(
                UiBuilder::new().scope_id(Id::unique("timeline-value").with(ch)),
                |ui| slider_value(ui, &name, &mut v, min..=max, base, None),
            )
            .inner
        {
            d.edit = Some((ch, v, phase));
            self.playing = false;
        }
        if d.has_draft() {
            ui.colored_label(
                AMBER,
                format!(
                    "Draft at {:.2}% · Apply or cancel before switching channels or exporting.",
                    phase * 100.
                ),
            );
            if ui
                .button("Cancel key edit")
                .on_hover_text("Discard the uncommitted keyframe change.")
                .clicked()
            {
                d.edit = None;
                return;
            }
        }
        let allowed = can_set_key(&s.animation.tracks, active, phase);
        if !allowed {
            ui.colored_label(AMBER, "Key limit reached. Remove a key to add another.");
        }
        let add = ui
            .add_enabled(
                allowed,
                Button::new(if d.has_draft() {
                    "Apply key".to_owned()
                } else {
                    format!("Set key at {:.2}% of source", phase * 100.)
                }),
            )
            .on_hover_text("Store the selected value at the current time on this track.")
            .on_disabled_hover_text("Store the selected value at the current time on this track.")
            .clicked();
        if ch == 4 {
            ui.small("Animated twist winds back along the return path to keep each strand closed.");
        }
        ui.horizontal_wrapped(|ui| {
            let pinned = self.prefs.channels.contains(&ch);
            if ui
                .small_button(if pinned {
                    "Unpin channel"
                } else {
                    "Pin channel"
                })
                .on_hover_text("Add or remove this channel from the quick access list.")
                .clicked()
            {
                if pinned {
                    self.prefs.channels.retain(|x| *x != ch);
                } else {
                    self.prefs.channels.push(ch);
                }
                if let Err(e) = self.prefs.write() {
                    self.note = e;
                    self.error = true;
                }
            }
        });
        ui.small("Set two keys at different times. Drag points to change timing and value. Tracks override base values.");
        if active.is_none() && !add {
            return;
        }
        let mut edited = active.cloned().unwrap_or_else(|| Track {
            channel: ch,
            ease: Default::default(),
            keys: vec![],
        });
        let tr = &mut edited;
        if add {
            tr.put(phase, v);
            d.edit = None;
            d.key = tr.keys.partition_point(|k| k[0] < phase - 2e-9);
        }
        d.key = d.key.min(tr.keys.len() - 1);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 138.), Sense::click_and_drag());
        let response = response
            .on_hover_text("Select a key on the graph and drag to change its time and value.");
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6., INK);
        let box_ = rect.shrink(8.);
        let at = |t: f64, x: f64| {
            pos2(
                box_.left() + box_.width() * t as f32,
                box_.bottom() - box_.height() * ((x - min) / (max - min)) as f32,
            )
        };
        for j in 0..=4 {
            let t = j as f64 / 4.;
            painter.line_segment([at(t, min), at(t, max)], Stroke::new(1., PANEL));
        }
        painter.add(Shape::line(
            (0..=180)
                .map(|j| {
                    let p = j as f64 / 180.;
                    at(p, tr.sample(p))
                })
                .collect(),
            Stroke::new(1.5, MINT),
        ));
        painter.line_segment([at(phase, min), at(phase, max)], Stroke::new(1., AMBER));
        for (i, &[p, x]) in tr.keys.iter().enumerate() {
            painter.circle_filled(at(p, x), 4., if d.key == i { AMBER } else { MINT });
        }
        if d.edit.is_none()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let t = ((pos.x - box_.left()) / box_.width()).clamp(0., 0.999999) as f64;
            if response.drag_started() || response.clicked() {
                let pos = response
                    .ctx
                    .input(|i| i.pointer.press_origin())
                    .unwrap_or(pos);
                d.key = tr
                    .keys
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, k)| at(k[0], k[1]).distance(pos) as u32)
                    .unwrap()
                    .0;
            }
            if response.dragged() {
                let lo = if d.key == 0 {
                    0.
                } else {
                    tr.keys[d.key - 1][0] + 2e-9
                };
                let hi = tr.keys.get(d.key + 1).map_or(0.999999999, |k| k[0] - 2e-9);
                if lo <= hi {
                    tr.keys[d.key] = [
                        t.clamp(lo, hi),
                        min + (max - min)
                            * ((box_.bottom() - pos.y) / box_.height()).clamp(0., 1.) as f64,
                    ];
                }
            }
        }
        use crate::camera::Ease;
        ui.horizontal(|ui| {
            ui.choice(&mut tr.ease, Ease::Linear, "Linear")
                .on_hover_text("Change at a constant rate between keys.");
            ui.choice(&mut tr.ease, Ease::Smooth, "Smooth")
                .on_hover_text("Blend the curve smoothly through neighbouring keys.");
            ui.choice(&mut tr.ease, Ease::InOut, "Ease in/out")
                .on_hover_text("Slow down as each key approaches and accelerate away from it.");
        });
        ui.horizontal_wrapped(|ui| {
            let mut k = d.key + 1;
            let l = ui.label("Key");
            ui.dial(&mut k, 1..=tr.keys.len(), 1.)
                .on_hover_text("Choose a keyframe by its position in the track.")
                .labelled_by(l.id);
            d.key = k - 1;
            let ready = !d.has_draft();
            let resolve = "Apply or cancel the pending key edit first.";
            if ui
                .add_enabled(ready, Button::new("Seek"))
                .on_hover_text("Move the playhead to the selected key.")
                .on_disabled_hover_text(resolve)
                .clicked()
            {
                let (_, frame) = s
                    .animation
                    .key_frames(tr.keys[d.key][0], s.count(), s.reverse);
                self.time = frame as f64 / s.rate();
                self.playing = false;
            }
            if ui
                .add_enabled(ready, Icon::Trash.action("Delete key"))
                .on_hover_text("Remove only the selected keyframe.")
                .on_disabled_hover_text(resolve)
                .clicked()
            {
                tr.keys.remove(d.key);
            }
            if ui
                .button("Clear track")
                .on_hover_text("Remove every keyframe on this channel.")
                .clicked()
            {
                d.edit = None;
                tr.keys.clear();
            }
        });
        if !tr.keys.is_empty() {
            d.key = d.key.min(tr.keys.len() - 1);
            let lo = if d.key == 0 {
                0.
            } else {
                tr.keys[d.key - 1][0] + 1e-8
            };
            let hi = tr.keys.get(d.key + 1).map_or(0.99999999, |k| k[0] - 1e-8);
            if lo < hi {
                ui.slide(&mut tr.keys[d.key][0], lo..=hi, |slider| {
                    slider.text("Key time").max_decimals(8)
                })
                .on_hover_text("Move the selected key in time without crossing neighbouring keys.");
            }
            let (source, output) = s
                .animation
                .key_frames(tr.keys[d.key][0], s.count(), s.reverse);
            ui.small(format!("Source frame {source} · Output frame {output}"));
            ui.slide(&mut tr.keys[d.key][1], min..=max, |slider| {
                slider.text("Key value")
            })
            .on_hover_text("Set the value of this channel at the selected key.");
        }
        if active != Some(&edited) {
            let tracks = Arc::make_mut(&mut s.animation.tracks);
            if let Some(i) = tracks.iter().position(|t| t.channel == ch) {
                if edited.keys.is_empty() {
                    tracks.remove(i);
                } else {
                    tracks[i] = edited;
                }
            } else {
                tracks.push(edited);
            }
        }
    }

    pub(super) fn library(&mut self, ui: &mut Ui) {
        if self.pending.is_some() {
            ui.label("Browsing saved scenes won't apply the imported preview.");
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(Icon::Check.action("Use project"))
                    .on_hover_text("Apply this import before comparing or creating variations.")
                    .clicked()
                {
                    self.edit_import();
                }
                if ui
                    .add(Icon::Close.action("Discard preview"))
                    .on_hover_text("Return to the previous scene.")
                    .clicked()
                {
                    self.discard_import();
                }
            });
        }
        title(ui, "Presets");
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            if ui
                .button("Obsidian Weave   ·   Original")
                .on_hover_text(
                    "Built-in v0.4 master. Restores the entire scene. Undo returns to your edit.",
                )
                .clicked()
            {
                self.install_edit(original());
                self.time = 0.;
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(Icon::Save.action("Save scene as…"))
                    .on_hover_text("Save a full scene, including source mapping and label text. Reopen it to reuse this setup.")
                    .clicked()
                {
                    self.save_scene(ui.ctx(), None);
                }
                if ui
                    .add(Icon::Pin.action("Pin A"))
                    .on_hover_text("Keep a temporary copy for comparison until this session ends. Use Queue to schedule a render.")
                    .clicked()
                {
                    self.desk.pinned = Some(self.scene.clone());
                }
                if ui
                    .add_enabled(self.desk.pinned.is_some(), Button::new("Compare A / B"))
                    .on_hover_text("Switch between the pinned snapshot and your current edits.")
                    .on_disabled_hover_text(
                        "Switch between the pinned snapshot and your current edits.",
                    )
                    .clicked()
                {
                    self.desk.gallery = vec![
                        Card::new(
                            self.desk.pinned.clone().unwrap(),
                            format!(
                                "A · {}",
                                self.desk.pinned.as_ref().unwrap().workflow.title()
                            ),
                        ),
                        Card::new(
                            self.scene.clone(),
                            format!("B · {}", self.scene.workflow.title()),
                        ),
                    ];
                    self.desk.cursor = 0;
                    self.desk.worker = None;
                    self.desk.compare = true;
                }
            });
            if self
                .desk
                .pinned
                .as_ref()
                .is_some_and(|pin| pin.finish.labels.retained() > 0)
            {
                ui.colored_label(
                    AMBER,
                    "Pinned A retains its source labels, even if hidden. Check before queueing.",
                );
                if ui
                    .button("Unpin A")
                    .on_hover_text("Remove the temporary comparison snapshot.")
                    .clicked()
                {
                    self.desk.pinned = None;
                    self.desk.labels_changed();
                }
            }
            if let Some(p) = self.current_path.clone() {
                let fav = self.prefs.favourites.contains(&p);
                if ui
                    .button(if fav {
                        "Unpin saved preset"
                    } else {
                        "Pin saved preset"
                    })
                    .on_hover_text("Add or remove this saved preset from your favourites.")
                    .clicked()
                {
                    if fav {
                        self.prefs.favourites.retain(|a| a != &p);
                    } else {
                        self.prefs.favourites.push(p);
                    }
                    if let Err(e) = self.prefs.write() {
                        self.note(Err(e));
                    }
                }
            }
        });
        ui.collapsing(
            (
                crate::studio::icons::Icon::Pin.atom(),
                "Pinned presets and recent scenes",
            ),
            |ui| {
                ui.small(
                    "Enable recent scenes in Edit > Preferences. Only saved files appear here.",
                );
                let mut seen = std::collections::HashSet::new();
                for (f, p) in self
                    .prefs
                    .favourites
                    .clone()
                    .into_iter()
                    .map(|p| (true, p))
                    .chain(self.prefs.recent.clone().into_iter().map(|p| (false, p)))
                {
                    if !seen.insert(p.clone()) {
                        continue;
                    }
                    let name = p.file_stem().unwrap_or_default().to_string_lossy();
                    if f {
                        ui.push_id(&p, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                .small_button(format!("Unpin {name}"))
                                .on_hover_text(
                                    "Remove this path from favourites without deleting the file.",
                                )
                                .clicked()
                            {
                                self.prefs.favourites.retain(|a| a != &p);
                                if let Err(e) = self.prefs.write() {
                                    self.note(Err(e));
                                }
                            } else if ui
                                .small_button(format!("Locate {name}"))
                                .on_hover_text(
                                    "Choose a replacement location for this saved preset.",
                                )
                                .clicked()
                                && let Some(next) = rfd::FileDialog::new()
                                    .add_filter("CodeThread scene", &["json"])
                                    .pick_file()
                            {
                                self.prefs.favourites.retain(|a| a != &p && a != &next);
                                self.prefs.favourites.push(next);
                                self.prefs.recent.retain(|a| a != &p);
                                self.desk.thumbs.remove(&p);
                                if let Err(e) = self.prefs.write() {
                                    self.note(Err(e));
                                }
                            }
                            })
                        });
                    }
                    if let Some(texture) = self.desk.thumbs.get(&p) {
                        ui.add(
                            Image::new((texture.id(), texture.resolution_vec2()))
                                .alt_text(name.to_string()),
                        );
                    } else if ui
                        .small_button(format!("Preview {name}"))
                        .on_hover_text("Preview this saved scene before applying it.")
                        .clicked()
                    {
                        let path = p.clone();
                        let worker = self.preview_worker.tx.clone();
                        let ctx = ui.ctx().clone();
                        self.start(ui.ctx(), "Reading thumbnail", 0, move |_, stop| {
                            let scene = export::load(&path)?.preview(212);
                            if stop.load(Ordering::Relaxed) {
                                return Err("Cancelled".into());
                            }
                            let (tx, rx) = mpsc::channel();
                            let cancel = Arc::new(AtomicBool::new(false));
                            worker
                                .send((scene, 0, ctx, Some((tx, cancel.clone()))))
                                .map_err(|_| "Preview unavailable")?;
                            loop {
                                if stop.load(Ordering::Relaxed) {
                                    cancel.store(true, Ordering::Relaxed);
                                    return Err("Cancelled".into());
                                }
                                match rx.recv_timeout(Duration::from_millis(80)) {
                                    Ok(image) => return Ok(ResultKind::Thumb(path, image?)),
                                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                                    Err(_) => return Err("Preview worker stopped".into()),
                                }
                            }
                        });
                    }

                    if ui
                        .button(format!("{}  {name}", if f { "Pinned" } else { "Recent" }))
                        .on_hover_text(p.display().to_string())
                        .clicked()
                    {
                        self.request(ui.ctx(), Action::Open(p));
                    }
                }
            },
        )
        .header_response
        .on_hover_text("Open pinned presets or revisit recently saved scenes.");
        if let Some(dir) = recovery_dir() {
            let panel=ui.collapsing((crate::studio::icons::Icon::Refresh.atom(),"Recover autosaves"),|ui|{
                ui.small("Recent local recovery copies and the latest for each session. Enable in Edit > Preferences.");
                ui.horizontal_wrapped(|ui|{
                    if ui.add(Icon::Folder.action("Open recovery folder")).on_hover_text("Show recovery files in Windows Explorer.").clicked(){
                        let _=std::fs::create_dir_all(&dir);
                        let _=std::process::Command::new("explorer.exe").arg(&dir).spawn();
                    }
                    if ui.add(Icon::Refresh.action("Refresh list")).on_hover_text("Check for new recovery copies from other windows.").clicked(){self.desk.recovery_list=None;}
                });
                let files=self.desk.recovery_list.get_or_insert_with(||recoveries(&dir));
                let protected=self.desk.recovery_origin.as_deref().or(self.current_path.as_deref());
                if self.desk.cleanup.panel(ui,files,protected){
                    self.desk.recovery_list=None;
                    return;
                }
                if files.is_empty(){ui.label("No recovery copies yet.");}
                let mut open=None;
                for f in files {
                    if ui.push_id(&f.path,|ui|ui.button(&f.label).on_hover_text(f.path.display().to_string())).inner.clicked(){
                        open=Some(f.path.clone());
                    }
                }
                if let Some(path)=open{self.request(ui.ctx(),Action::Open(path));}
            });
            if panel.body_returned.is_none() {
                self.desk.cleanup = RecoveryCleanup::default();
                self.desk.recovery_list = None;
            }
            panel
                .header_response
                .on_hover_text("Browse automatically saved recovery snapshots.");
        }
        ui.separator();
        if self.pending.is_some() {
            return;
        }
        title(ui, "Generate variations");
        ui.small("Lock the parts to keep. Source data is always preserved.");
        let d = &mut self.desk;
        ui.horizontal_wrapped(|ui| {
            for (j, l) in ["Geometry", "Palette", "Camera", "Motion", "Activity"]
                .iter()
                .enumerate()
            {
                ui.checkbox(&mut d.locks[j], *l)
                    .on_hover_text("Keep this group unchanged when generating variations.");
            }
        });
        ui.horizontal(|ui| {
            let l = ui.label("Seed");
            ui.dial(&mut d.seed, 0..=u32::MAX, 1.)
                .on_hover_text("Set the seed used to reproduce this set of variations.")
                .labelled_by(l.id);
            if ui
                .add(Icon::Next.action("Next set"))
                .on_hover_text("Change the seed to explore a new set of variations.")
                .clicked()
            {
                d.seed = d.seed.wrapping_add(12);
            }
        });
        if ui
            .add_enabled(
                d.locks.contains(&false) && self.scene.validate().is_ok(),
                Icon::Library.action("Generate 12 previews"),
            )
            .on_hover_text("Create variations from the current scene using the unlocked groups.")
            .on_disabled_hover_text(
                "Create variations from the current scene using the unlocked groups.",
            )
            .clicked()
        {
            d.worker = None;
            d.cursor = 0;
            d.compare = true;
            d.gallery = (0..12)
                .map(|i| {
                    let seed = d.seed.wrapping_add(i);
                    Card::new(vary(&self.scene, d.locks, seed), format!("Seed {seed}"))
                })
                .collect();
        }
        if !d.gallery.is_empty() {
            ui.small(format!(
                "Toolbar exports the current scene · {}",
                self.scene.workflow.title()
            ));
            ui.checkbox(&mut d.compare, "Show gallery").on_hover_text(
                "Show the comparison or variation cards instead of the main preview.",
            );
            ui.add_enabled(
                !self.prefs.reduced,
                Checkbox::new(&mut d.animate_cards, "Animate thumbnails"),
            )
            .on_hover_text("Update gallery previews during playback. Turn off to keep stills.")
            .on_disabled_hover_text("Reduced motion keeps thumbnails still.");
        }
    }
    pub(super) fn gallery(&mut self, ui: &mut Ui) {
        let ready = self.export_ready();
        let d = &mut self.desk;
        let n = d.gallery.len();
        if n == 0 {
            return;
        }
        let w = d.worker.get_or_insert_with(PreviewWorker::new);
        if let Some((result, _)) = w.poll() {
            match result {
                Ok(image) => {
                    let card = &mut d.gallery[d.cursor];
                    card.completed();
                    if let Some(t) = &mut card.image {
                        t.set(image, TextureOptions::LINEAR);
                    } else {
                        card.image = Some(ui.ctx().load_texture(
                            &card.name,
                            image,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
                Err(e) => {
                    self.note = e;
                    self.error = true;
                    d.compare = false;
                    return;
                }
            }
            d.cursor = (d.cursor + 1) % n;
        }
        if !w.busy
            && (d.cursor != 0
                || (d.animate_cards && !self.prefs.reduced && d.stamp != Some(self.time))
                || d.gallery.iter().any(|c| c.image.is_none()))
        {
            if d.cursor == 0 {
                d.stamp = Some(self.time);
            }
            let card = &mut d.gallery[d.cursor];
            let mut small = card.scene.preview(if n > 2 { 300 } else { 640 });
            small.visual.temporal = 2;
            small.visual.spatial = 1;
            let f = small.frame_at(d.stamp.unwrap_or(self.time));
            w.busy = w.tx.send((small, f, ui.ctx().clone(), None)).is_ok();
            card.requested_frame = w.busy.then_some(f);
        }
        let cols = if n == 2 {
            2
        } else if ui.available_width() < 690. {
            3
        } else {
            4
        };
        let width = (ui.available_width() / cols as f32 - 10.).max(76.);
        let height = (ui.available_height() / n.div_ceil(cols) as f32 - 35.)
            .max(60.)
            .min(width * 0.65);
        let mut pick = None;
        let mut queue = None;
        let mut render_card = None;
        ScrollArea::vertical().show(ui, |ui| {
            for (row, cards) in d.gallery.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    for (j, card) in cards.iter().enumerate() {
                        let i = row * cols + j;
                        ui.push_id(i, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(width, height), Sense::click());let resp=resp.on_hover_text("Apply this variation to the scene. Undo restores the previous settings.");
                                resp.widget_info(||WidgetInfo::labeled(Role::Button,resp.enabled(),format!("Apply {}",card.name)));
                                ui.painter().rect_filled(rect, 4., INK);
                                if let Some(t) = &card.image {
                                    let size = t.resolution_vec2();
                                    let fit = (width / size.x).min(height / size.y);
                                    ui.painter().image(
                                        t.id(),
                                        Rect::from_center_size(rect.center(), size * fit),
                                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                                        Color32::WHITE,
                                    );
                                }
                                if resp.hovered(){ui.painter().rect_filled(rect,4.,Color32::from_white_alpha(12));}
                                if resp.clicked(){pick=Some(i);}
                                ui.add(Label::new(&card.name).truncate()).on_hover_text(&card.name);
                                ui.horizontal_wrapped(|ui|{
                                    let available=ready && card.shown_frame.is_some();
                                    let q=ui.add_enabled(available,Button::new("+ Queue").small()).on_hover_text("Add this variation using the displayed frame and current queue options.");
                                    ui.ctx().accesskit_node_builder(q.id,|n|n.set_label(format!("Queue {}",card.name)));
                                    if q.clicked(){queue=Some(i);}
                                    ui.add_enabled_ui(available,|ui|{
                                        let menu=ui.menu_button("Export",|ui|{
                                            for (movie,label,tip) in [(false,"Save PNG","Save this card’s displayed frame at output resolution."),(true,"Export movie","Render the entire variation without applying it to your scene.")] {
                                                if ui.button(label).on_hover_text(tip).clicked(){
                                                    render_card=Some((i,movie));ui.close();
                                                }
                                            }
                                        }).response.on_hover_text("Save this variation as an image or movie without replacing your scene.");
                                        ui.ctx().accesskit_node_builder(menu.id,|n|n.set_label(format!("Export {}",card.name)));
                                    });
                                });
                            });
                        });
                    }
                });
            }
        });
        if let Some(i) = queue
            && let Some(frame) = d.gallery[i].shown_frame
            && let Some(folder) = rfd::FileDialog::new().pick_folder()
        {
            let result = self
                .batch
                .enqueue_async(ui.ctx(), &d.gallery[i].scene, &folder, frame);
            if result.is_ok() {
                self.navigate(Page::Queue);
            }
            self.note(result.map(|_| "Preparing job in Queue…".into()));
            return;
        }
        if let Some((i, movie)) = render_card {
            let card = &self.desk.gallery[i];
            if let Some(frame) = card.shown_frame {
                self.render_choice(ui.ctx(), card.scene.clone(), movie, frame);
            }
            return;
        }
        if let Some(i) = pick {
            let scene = self.desk.gallery[i].scene.clone();
            self.desk.compare = false;
            self.install_edit(scene);
        }
    }
    pub(super) fn open_find(&mut self) {
        self.navigate(Page::Find);
        self.desk.focus_lookup = true;
    }
    pub(super) fn find_header(&mut self, ui: &mut Ui) -> bool {
        title(ui, "Find a control");
        if ui
            .add(Icon::Keyboard.action("Keyboard shortcuts"))
            .on_hover_text("Review and change the keys assigned to editor commands.")
            .clicked()
        {
            self.navigate(Page::Shortcuts);
        }
        let label = ui.label("Search settings");
        let search = ui
            .add(
                TextEdit::singleline(&mut self.desk.lookup)
                    .desired_width(f32::INFINITY)
                    .hint_text("Try bloom, seed or camera"),
            )
            .on_hover_text(
                "Search settings by name or keyword. Press Enter to open the first result.",
            )
            .labelled_by(label.id);
        if std::mem::take(&mut self.desk.focus_lookup) {
            search.request_focus();
        }
        search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
    }
    pub(super) fn find_settings(&mut self, ui: &mut Ui, enter: bool) {
        let query = self.desk.lookup.trim().to_lowercase();
        let mut count = 0;
        let sections = [
            ("Keyframes and curves", Page::Animate, "Animate"),
            ("Batch and HDR", Page::Queue, "Queue"),
            ("Output detail · 1:1", Page::Output, "Output"),
            ("Pulse markers", Page::Labels, "Labels"),
            ("Recovery and checksums", Page::Queue, "Queue"),
            ("Favourites and variations", Page::Library, "Library"),
            ("Palette and background", Page::Light, "Light"),
            ("CRT monitor and film looks", Page::Effects, "Effects"),
            (
                "Source labels, functions and files",
                Page::Labels,
                "Diagram",
            ),
            (
                "Typeface, font, marker and leader line",
                Page::Labels,
                "Labels",
            ),
            ("Mix", Page::Effects, "Effects"),
            ("Autopilot", Page::Animate, "Animate"),
            ("Follow pulses", Page::Animate, "Animate"),
            ("Speed ramp", Page::Animate, "Animate"),
        ];
        let mut entries = controls_index::ALL
            .iter()
            .copied()
            .chain(
                controls_index::SOURCES
                    .into_iter()
                    .map(|n| (n, Page::Activity, "Activity")),
            )
            .chain(crate::finish::LOOKS.map(|(name, _)| (name, Page::Effects, "Effects")))
            .chain([("Grade", Page::Light, "Light")])
            .chain([("Grain hold (frames)", Page::Effects, "Effects")])
            .chain(crate::finish::CONTROLS.map(|name| (name, Page::Effects, "Effects")))
            .chain(sections)
            .collect::<Vec<_>>();
        entries.sort_by_key(|(_, page, _)| *page as usize);
        let mut last_page = None;
        for (name, page, group) in entries {
            let label = format!("{group} · {name}");
            let aliases = match name {
                "Output detail · 1:1" => "proof crop render pixels scanlines",
                "Recovery and checksums" => "repair restore damaged queue checkpoint",
                "Camera view" => "yaw tilt zoom lens camera recording record keyframes easing",
                "Automate camera" => "sweep turns travel tilt range",
                "Palette and background" => "colours colors picture transparent opacity",
                "Local" => "project folder file zip archive workspace solution",
                "Git" => "repository GitHub profile GitLab Bitbucket",
                "Text" => "paste code markdown",
                "Trace" => "execution Chrome JSON",
                "IDEs" => "connect editor Neovim VS Code",
                "Geometry family" => "knot",
                "Grade" => "grading colour correction",
                "CRT monitor and film looks" => "scan display prism anamorphic soft film preset",
                "Source labels, functions and files" => {
                    "annotations callouts points diagram pins repository code"
                }
                "Pulse markers" => "pulse highlight animation",
                _ if page == Page::Labels => {
                    "typeface font marker pulse highlight colour color opacity backing line weight radius"
                }
                _ => "",
            };
            if !label.to_lowercase().contains(&query) && !aliases.contains(&query) {
                continue;
            }
            if last_page != Some(page) {
                title(ui, &format!("{} controls", page.title()));
                last_page = Some(page);
            }
            let entry = ui.button(if group == page.title() { name } else { &label });
            ui.ctx()
                .accesskit_node_builder(entry.id, |node| node.set_label(label.clone()));
            if entry
                .on_hover_text(format!("Open {} and reveal {name}.", page.title()))
                .clicked()
                || (enter && count == 0)
            {
                self.navigate(page);
                if page == Page::Labels {
                    self.pin_browser.style =
                        name.starts_with("Typeface") || name == "Pulse markers";
                }
                if page == Page::Motion {
                    self.motion_tab = usize::from(name.contains("camera") || name == "Camera view");
                }
                if page == Page::Activity && self.pending.is_none() {
                    self.source_tab = controls_index::SOURCES
                        .iter()
                        .position(|n| *n == name)
                        .unwrap_or_default();
                    self.import_view = if matches!(self.source_tab, 1 | 2 | 4) {
                        ImportView::Form
                    } else {
                        ImportView::Choose
                    };
                }
                if matches!(
                    name,
                    "Pulse markers"
                        | "Recovery and checksums"
                        | "Palette and background"
                        | "Output detail · 1:1"
                        | "Mix"
                        | "Autopilot"
                        | "Follow pulses"
                        | "Speed ramp"
                ) || !sections.iter().any(|entry| entry.0 == name)
                {
                    ui.data_mut(|d| d.insert_temp(Id::unique("settings-target"), name));
                }
                ui.ctx().request_repaint();
                break;
            }
            count += 1;
        }
        if count == 0 && self.page == Page::Find {
            ui.small("No matching controls.");
        }
        ui.separator();
        if ui
            .button("Focus mode   ·   Esc to exit")
            .on_hover_text("Hide the editor controls to view the preview. Press Esc to return.")
            .clicked()
        {
            self.desk.focus = true;
        }
        ui.checkbox(&mut self.desk.smooth_playback,"Supersample playback").on_hover_text("Render at twice the display dimensions when the preview budget allows. Paused frames do this automatically.");
        ui.checkbox(&mut self.desk.adaptive, "Adaptive preview").on_hover_text("Reduce preview resolution when rendering is slow. Exports keep their full resolution.");
        ui.checkbox(&mut self.desk.suspend, "Pause preview when inactive")
            .on_hover_text("Pause preview playback when the window loses focus.");
        if self.desk.adaptive {
            ui.small(format!("Adaptive playback limit   {} px", self.desk.limit));
        }
    }
    pub(super) fn committed_scene(&self) -> Scene {
        let mut s = self.scene.clone();
        if let Some(take) = &self.take {
            s.camera = take.original.clone();
        }
        s
    }
    pub(super) fn autosave(&mut self, ctx: &Context, force: bool) {
        if let Some(rx) = &self.desk.pending {
            match rx.try_recv() {
                Ok(r) => {
                    self.desk.pending = None;
                    match r {
                        Ok(s) => {
                            self.desk.last_saved = Some(s);
                            self.desk.recovery_list = None;
                        }
                        Err(e) => self.note(Err(e)),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.desk.flush_pending |= force;
                    return;
                }
                _ => self.desk.pending = None,
            }
        }
        let force = std::mem::take(&mut self.desk.flush_pending) || force;
        if !self.prefs.autosave {
            return;
        }
        let committed = self.take.as_ref().map(|_| self.committed_scene());
        let scene = committed.as_ref().unwrap_or(&self.scene);
        if self.desk.last_saved.as_ref() == Some(scene)
            || (!self.recovered && scene == &self.baseline)
        {
            return;
        }
        let t = self.desk.recovery.get_or_insert_with(Instant::now);
        let wait = Duration::from_secs(45).saturating_sub(t.elapsed());
        if !force && !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        *t = Instant::now();
        if let Some(dir) = recovery_dir() {
            let session = match &self.desk.recovery_session {
                Some(session) => session.clone(),
                None => match RecoverySession::start(&dir) {
                    Ok(session) => {
                        self.desk.recovery_session = Some(session.clone());
                        session
                    }
                    Err(e) => {
                        self.note(Err(format!("Cannot start recovery session · {e}")));
                        return;
                    }
                },
            };
            let s = scene.clone();
            let (tx, rx) = mpsc::channel();
            self.desk.pending = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                // Recheck consent after an opt-out in another window. export::save
                // validates the committed scene on this worker, once per snapshot.
                if !Preferences::read().0.autosave {
                    drop(tx);
                    ctx.request_repaint();
                    return;
                }
                let _ = tx.send(snapshot(dir, &s, session.id).map(|_| s));
                ctx.request_repaint();
            });
        }
    }
}
fn original() -> Scene {
    serde_json::from_str(include_str!("../Obsidian.json")).expect("bundled Obsidian preset")
}
pub(super) fn recovery_dir() -> Option<PathBuf> {
    crate::data_path("Recovery")
}
struct RecoverySession {
    id: u64,
    _lease: tempfile::NamedTempFile,
}
impl RecoverySession {
    // The editor and any in-flight writer share this lease. After a crash
    // an abandoned marker has no OS lock and can no longer mask old copies.
    fn start(dir: &std::path::Path) -> Result<Arc<Self>, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let id = u64::from_le_bytes(bytes);
        let lease = tempfile::Builder::new()
            .prefix(&format!(".live-{id:016x}"))
            .suffix(".lock")
            .rand_bytes(0)
            .tempfile_in(dir)
            .map_err(|e| e.to_string())?;
        lease.as_file().try_lock().map_err(|e| e.to_string())?;
        Ok(Arc::new(Self { id, _lease: lease }))
    }
}
#[derive(Clone, PartialEq)]
struct Recovery {
    bytes: u64,
    modified: std::time::SystemTime,
    path: PathBuf,
    stamp: u64,
    session: String,
    label: String,
}
fn recovery_entry(path: PathBuf) -> Option<Recovery> {
    let mut parts = path
        .file_name()?
        .to_str()?
        .strip_prefix("Recovery-")?
        .strip_suffix(".json")?
        .splitn(3, '-');
    let stamp = parts.next()?;
    if stamp.len() != 13 || !stamp.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let stamp = stamp.parse::<u64>().ok()?;
    let session = parts.next()?;
    let title = match parts.next() {
        None if session.parse::<u32>().is_ok() => "Earlier session",
        Some(t)
            if session.len() == 16
                && session.bytes().all(|b| b.is_ascii_hexdigit())
                && !t.is_empty()
                && t.chars().all(|c| c.is_alphanumeric() || " _-".contains(c)) =>
        {
            t
        }
        _ => return None,
    };
    let label = format!("{} · {}", title, utc_label(stamp));
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some(Recovery {
        bytes: meta.len(),
        modified: meta.modified().ok()?,
        label,
        stamp,
        session: session.to_owned(),
        path,
    })
}
// A window may recover a snapshot written by a session that has already
// ended. Share a lease on the file itself, independently of writer leases.
pub(super) fn open_recovery(
    path: &std::path::Path,
    dir: &std::path::Path,
) -> std::io::Result<Option<std::fs::File>> {
    let inside = path.parent() == Some(dir)
        || dir.canonicalize().is_ok_and(|root| {
            path.canonicalize()
                .is_ok_and(|p| p.parent() == Some(root.as_path()))
        });
    if !inside {
        return Ok(None);
    }
    let file = std::fs::File::open(path)?;
    file.try_lock_shared()?;
    Ok(Some(file))
}
impl Recovery {
    fn remove_unchanged(&self) -> bool {
        let Ok(file) = std::fs::File::open(&self.path) else {
            return false;
        };
        // Acquire before checking metadata, keep the lock through deletion.
        file.try_lock().is_ok()
            && recovery_entry(self.path.clone()).as_ref() == Some(self)
            && std::fs::remove_file(&self.path).is_ok()
    }
    fn removable(&self, current: Option<&std::path::Path>) -> bool {
        if Some(self.path.as_path()) == current || self.session.len() != 16 {
            return false;
        }
        let marker = self
            .path
            .with_file_name(format!(".live-{}.lock", self.session));
        match std::fs::File::open(marker) {
            Ok(file) => {
                if file.try_lock().is_err() {
                    return false;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return false,
        }
        self.has_snapshot_header()
            && std::fs::File::open(&self.path).is_ok_and(|f| f.try_lock().is_ok())
    }
    fn has_snapshot_header(&self) -> bool {
        use std::io::Read;
        // Only remove files produced by our own snapshot writer.
        const EXPECTED: &[u8] = br#"{
  "format": "CodeThread","#;
        let mut header = [0; EXPECTED.len()];
        std::fs::File::open(&self.path)
            .and_then(|mut f| f.read_exact(&mut header))
            .is_ok()
            && header.as_slice() == EXPECTED
    }
}
struct RecoveryCleanup {
    keep: usize,
    selected: Option<Vec<Recovery>>,
    result: String,
}
impl Default for RecoveryCleanup {
    fn default() -> Self {
        Self {
            keep: 8,
            selected: None,
            result: String::new(),
        }
    }
}
impl RecoveryCleanup {
    fn panel(
        &mut self,
        ui: &mut Ui,
        files: &[Recovery],
        current: Option<&std::path::Path>,
    ) -> bool {
        if files.is_empty() {
            return false;
        }
        let bytes = files
            .iter()
            .fold(0u64, |size, f| size.saturating_add(f.bytes));
        ui.small(format!(
            "{} copies · {:.2} MiB",
            files.len(),
            bytes as f64 / 1048576.
        ));
        if !self.result.is_empty() {
            ui.label(&self.result);
        }
        let mut refresh = false;
        let panel=ui.collapsing((crate::studio::icons::Icon::Folder.atom(),"Manage recovery storage"),|ui|{
            ui.small("One-time cleanup. Active sessions and the open scene are protected. Close older versions before cleaning up.");
            if let Some(selected)=&self.selected{
                let total=selected.iter().fold(0u64,|size,f| size.saturating_add(f.bytes));
                ui.label(format!("Permanently delete {} older copies ({:.2} MiB)?",selected.len(),total as f64/1048576.));
                ScrollArea::vertical().id_salt("review-removal").max_height(130.).show(ui,|ui|{
                    for file in selected {ui.label(format!("{} · session {} · {} bytes",file.label,file.session,file.bytes)).on_hover_text(file.path.display().to_string());}
                });
                let mut cancel=false;
                ui.horizontal_wrapped(|ui|{
                    cancel=ui.button("Cancel").on_hover_text("Keep all recovery copies.").clicked();
                    refresh=ui.button("Delete listed copies").on_hover_text("Permanently remove only these unchanged recovery files. This cannot be undone.").clicked();
                });
                if refresh {
                    let deleted=remove_reviewed(selected,current);
                    self.result=format!("Deleted {deleted} copies · {} skipped",selected.len()-deleted);
                }
                if cancel||refresh{self.selected=None;}
            }else{
                ui.horizontal_wrapped(|ui|{
                    let label=ui.label("Keep newest");
                    ui.dial(&mut self.keep,1..=files.len(),1.).labelled_by(label.id).on_hover_text("Always keep this many recent copies, in addition to protected files.");
                    if ui.button("Review cleanup").on_hover_text("List removable recovery copies without deleting them.").clicked(){
                        let rows=files.iter().skip(self.keep).filter(|r|r.removable(current)).cloned().collect::<Vec<_>>();
                        self.result.clear();
                        if rows.is_empty(){self.result="No eligible recovery copies.".into();}else{self.selected=Some(rows);}
                    }
                });
            }
        });
        if panel.body_returned.is_none() {
            self.selected = None;
        }
        refresh
    }
}
fn remove_reviewed(selected: &[Recovery], current: Option<&std::path::Path>) -> usize {
    selected
        .iter()
        .filter(|&r| r.removable(current) && r.remove_unchanged())
        .count()
}
fn utc_label(stamp: u64) -> String {
    let minutes = stamp / 60000;
    let mut days = minutes / 1440;
    let mut year = 1970;
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    loop {
        let n = if leap(year) { 366 } else { 365 };
        if days < n {
            break;
        }
        year += 1;
        days -= n;
    }
    let lengths = [
        31,
        if leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut m = 0;
    while days >= lengths[m] {
        days -= lengths[m];
        m += 1;
    }
    format!(
        "{year}-{:02}-{:02}  {:02}:{:02}:{:02} UTC",
        m + 1,
        days + 1,
        minutes / 60 % 24,
        minutes % 60,
        stamp / 1000 % 60
    )
}
fn recoveries(dir: &std::path::Path) -> Vec<Recovery> {
    let mut rows: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|f| f.is_file()))
        .filter_map(|e| recovery_entry(e.path()))
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.stamp));
    rows
}
fn rotate_snapshots(dir: &std::path::Path, session: u64) {
    // A writer owns only its own random session. Other sessions can be
    // reviewed explicitly in Library once their leases have expired.
    let owner = format!("{session:016x}");
    for r in recoveries(dir)
        .into_iter()
        .filter(|r| r.session == owner && r.has_snapshot_header())
        .skip(8)
    {
        r.remove_unchanged();
    }
}
fn snapshot(dir: PathBuf, s: &Scene, session: u64) -> Result<(), String> {
    use std::time::SystemTime;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let title: String = s
        .workflow
        .title()
        .chars()
        .take(40)
        .map(|c| {
            if c.is_alphanumeric() || " _-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let title = if title.trim().is_empty() {
        "Untitled"
    } else {
        title.trim()
    };
    let file = dir.join(format!("Recovery-{stamp}-{session:016x}-{title}.json"));
    export::save(&file, s)?;
    rotate_snapshots(&dir, session);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accessible_gallery_keeps_snapshot_when_export_menu_opens() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut a = Studio::new().unwrap();
        let original = a.scene.clone();
        a.desk.compare = true;
        a.desk.animate_cards = false;
        a.desk.stamp = Some(0.);
        for id in 1..=2 {
            let mut s = a.scene.clone();
            s.seed = id;
            let mut card = Card::new(s, format!("Seed {id}"));
            card.shown_frame = Some(42);
            a.desk.gallery.push(card);
        }
        let mut h = Harness::builder()
            .with_size(vec2(720., 480.))
            .with_context_setup(theme)
            .with_accessibility_check(true)
            .build_ui_state(
                |ui, a: &mut Studio| {
                    for card in &mut a.desk.gallery {
                        card.image.get_or_insert_with(|| {
                            ui.ctx().load_texture(
                                "test",
                                egui::ColorImage::filled([8, 8], MINT),
                                TextureOptions::LINEAR,
                            )
                        });
                    }
                    a.gallery(ui);
                },
                a,
            );
        h.run();
        h.get_by_label("Apply Seed 1");
        h.get_by_label("Queue Seed 1");
        h.get_by_label("Export Seed 2").click();
        h.run();
        h.get_by_label("Export movie");
        h.get_by_label("Save PNG");
        assert_eq!(h.state().scene, original);
        assert_eq!(h.state().desk.gallery[1].shown_frame, Some(42));
    }
    #[test]
    fn gallery_keeps_last_displayed_frame_until_next_completion() {
        let mut card = Card::new(Scene::default(), "Sample".to_owned());
        card.requested_frame = Some(37);
        assert_eq!(card.shown_frame, None);
        card.completed();
        card.requested_frame = Some(92);
        assert_eq!(card.shown_frame, Some(37));
        card.completed();
        assert_eq!(card.shown_frame, Some(92));
        assert_eq!(card.requested_frame, None);
    }
    #[test]
    fn camera_readout_includes_draft_and_only_locks_its_axis() {
        let mut app = Studio::new().unwrap();
        app.scene.camera = Default::default();
        app.desk.channel = 22;
        app.desk.edit = Some((22, 2.75, 0.));
        let (evaluated, phase) = app.camera_snapshot();
        let keyed = super::super::motion::keyed_axes(&evaluated);
        let view = evaluated.camera.uniform(phase);
        assert_eq!(keyed, [None, None, Some(2.75)]);
        assert_eq!(view[2], 2.75);
        assert_eq!(app.scene.camera.view[2], 1.);
        app.desk.edit = None;
        let (base, phase) = app.camera_snapshot();
        assert_eq!(base.camera.uniform(phase), [0., 0., 1., 0.]);
    }
    #[test]
    fn draft_preview_is_transient_and_scene_replacement_clears_it() {
        let mut app = Studio::new().unwrap();
        let scene = app.scene.clone();
        app.desk.edit = Some((0, 1.12, 0.25));
        assert!(!app.export_ready());
        let preview = app.desk.with_draft(scene.clone());
        assert_eq!(preview.animation.tracks[0].keys, vec![[0.25, 1.12]]);
        assert!(scene.animation.tracks.is_empty());
        app.desk.edit = Some((0, 1.2, 0.25));
        let edited = app.desk.with_draft(preview);
        assert_eq!(edited.animation.tracks[0].keys, vec![[0.25, 1.2]]);
        app.install_edit(scene);
        assert!(!app.desk.has_draft());
    }
    #[test]
    fn force_during_recovery_waits_for_completion_without_polling() {
        let mut app = Studio::new().unwrap();
        let (tx, rx) = mpsc::channel();
        app.prefs.autosave = true;
        app.desk.pending = Some(rx);
        let ctx = Context::default();
        app.autosave(&ctx, true);
        assert!(app.desk.flush_pending());
        tx.send(Ok(app.scene.clone())).unwrap();
        app.autosave(&ctx, true);
        assert!(!app.desk.flush_pending());
        assert!(app.desk.pending.is_none());
    }
    #[test]
    fn find_routes_controls_and_reveals_lens_settings() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut app = Studio::new().unwrap();
        app.page = Page::Find;
        app.scene.workflow = crate::activity::from_buffer("fn main() {}", "main.rs").unwrap();
        app.scene.mode = Mode::Architectural;
        app.scene.fixed_weave = false;
        let mut h = Harness::builder()
            .with_size(vec2(420., 570.))
            .with_context_setup(theme)
            .build_ui_state(|ui, a: &mut Studio| a.side(ui, None), app);
        for (query, label, page) in [
            ("camera", "Motion · Camera view", Page::Motion),
            ("zoom", "Motion · Camera view", Page::Motion),
            ("seed", "Shape · Seed", Page::Shape),
            ("bloom", "Light · Bloom", Page::Light),
            ("sections", "Shape · Sections", Page::Shape),
            ("pulse markers", "Labels · Pulse markers", Page::Labels),
            ("crop", "Output · Output detail · 1:1", Page::Output),
            ("aperture", "Lens · Aperture", Page::Shape),
        ] {
            h.state_mut().page = Page::Find;
            h.state_mut().desk.lookup = query.to_owned();
            h.run();
            h.get_by_label(label).click();
            h.run();
            assert_eq!(h.state().page, page);
            if page == Page::Labels {
                assert!(h.query_all_by_label("Pulse markers").next().is_some());
            }
            if page == Page::Output {
                assert!(h.query_all_by_label("Centre crop").next().is_some());
            }
            if page == Page::Motion {
                assert_eq!(h.state().motion_tab, 1);
            }
        }
        assert!(h.query_all_by_label("Aperture").next().is_some());
    }
    #[test]
    fn draft_and_gallery_invalidation_and_preview_hysteresis() {
        let mut d = Desk::new();
        d.edit = Some((d.channel, 0.2, 0.5));
        assert!(!d.expire_draft(0.5));
        assert!(d.expire_draft(0.6));
        d.pinned = Some(Scene::default());
        d.gallery
            .push(Card::new(Scene::default(), "old".to_owned()));
        d.compare = true;
        d.labels_changed();
        assert!(d.pinned.is_some() && d.gallery.is_empty() && !d.compare);
        d.source_changed();
        assert!(d.pinned.is_some() && d.gallery.is_empty() && !d.compare);
        d.observe_preview(Duration::from_millis(95));
        assert_eq!(d.limit, 1280);
        for _ in 0..2 {
            d.observe_preview(Duration::from_millis(95));
        }
        assert_eq!(d.limit, 1120);
        for _ in 0..60 {
            d.observe_preview(Duration::from_millis(10));
        }
        assert_eq!(d.limit, 1120);
        for _ in 0..60 {
            d.observe_preview(Duration::from_millis(10));
        }
        assert_eq!(d.limit, 1280);
    }
    #[test]
    fn thread_randomisation_is_bounded_and_repeatable() {
        let mut base = original();
        base.workflow = crate::activity::from_buffer("fn main() {}", "main.rs").unwrap();
        base.mode = Mode::Architectural;
        base.palette[0] = [23, 37, 43];
        base.camera.automate = true;
        base.background = crate::Background::Transparent;
        for seed in (0u32..64)
            .map(|i| i.wrapping_mul(2654435761))
            .chain([u32::MAX, 7389])
        {
            let mut a = base.clone();
            randomise_threads(&mut a, seed, &Locks::default());
            a.validate().unwrap();
            assert_eq!(a.seed, seed);
            assert_eq!(a.workflow, base.workflow);
            assert_eq!(a.camera, base.camera);
            assert_eq!(a.palette[0], base.palette[0]);
            assert_eq!(a.background, base.background);
            assert_eq!(a.animation, base.animation);
            assert_eq!(a.counts(), base.counts());
            assert_eq!(a.count(), base.count());
            let b = a.clone();
            randomise_threads(&mut a, seed, &Locks::default());
            assert_eq!(a, b);
        }
    }
    #[test]
    fn effects_rolls_respect_locks_and_leave_looks_editable() {
        use crate::locks::{Field::*, Roll, Section};
        let mut scene = original();
        let mut locks = Locks::default();
        for key in [FxMix, FxLevel(2), FxLook(4), FxHold] {
            locks.set(key, true);
        }
        scene.finish.fx.set_weight(4, 0.75);
        scene.finish.fx.set_weight(5, 0.25);
        let original = scene.clone();
        let section = Roll::Section(Section::Effects);
        roll_one(&mut scene, section, &locks, 71);
        scene.validate().unwrap();
        let f = &mut scene.finish.fx;
        assert_eq!(f.mix, original.finish.fx.mix);
        assert_eq!(f.grain_hold, 1);
        assert_eq!(f.weights[4], 0.75);
        assert_ne!(f.weights[5], 0.25);
        assert_eq!(f.levels[2], original.finish.fx.levels[2]);
        let before = f.levels;
        f.set_weight(4, 0.);
        assert_ne!(before[3], f.levels[3]);
        scene.finish.fx = original.finish.fx.clone();
        assert_eq!(scene, original);
        locks.set_all(true);
        roll_one(&mut scene, section, &locks, 72);
        assert_eq!(scene, original);
        for i in 0..crate::finish::CONTROLS.len() {
            let old = scene.finish.fx.levels;
            roll_one(&mut scene, Roll::One(FxLevel(i)), &locks, 73);
            for (j, v) in old.iter().enumerate() {
                assert_eq!(i == j, *v != scene.finish.fx.levels[j]);
            }
        }
        let mut clean = Scene::default();
        locks.set_all(false);
        locks.set(FxLevel(0), true);
        roll_one(&mut clean, section, &locks, 74);
        assert!(clean.finish.fx.active());
        assert_eq!(clean.finish.fx.levels[0], 0.);
        assert!(clean.finish.fx.levels[1..].iter().all(|v| *v > 0.));
        let mut loaded: Scene =
            serde_json::from_str(&serde_json::to_string(&clean).unwrap()).unwrap();
        loaded.finish.fx.set_weight(4, 1.);
        assert!(loaded.finish.fx.levels[2] > clean.finish.fx.levels[2]);
        loaded.finish.fx.set_weight(4, 0.);
        assert_eq!(loaded.finish.fx.levels, clean.finish.fx.levels);
    }
    #[test]
    fn section_rolls_respect_locks_and_other_sections() {
        use crate::locks::{Roll, Section};
        let base = original();
        let mut protected = Locks::default();
        for key in [
            Field::Filaments,
            Field::Exposure,
            Field::Colour(2),
            Field::Spin,
            Field::Rotation(1),
        ] {
            protected.set(key, true);
        }
        for section in [Section::Shape, Section::Light, Section::Motion] {
            let mut s = base.clone();
            roll_one(&mut s, Roll::Section(section), &protected, 125);
            s.validate().unwrap();
            assert_eq!(s.filaments, base.filaments);
            assert_eq!(s.exposure, base.exposure);
            assert_eq!(s.palette[2], base.palette[2]);
            assert_eq!(s.spin, base.spin);
            assert_eq!(s.rotation[1], base.rotation[1]);
            assert_eq!(s.knots != base.knots, section == Section::Shape);
            assert_eq!(s.seed != base.seed, section == Section::Shape);
            assert_eq!(s.bloom != base.bloom, section == Section::Light);
            assert_eq!(s.motion != base.motion, section == Section::Motion);
            assert_eq!(s.camera, base.camera);
            assert_eq!(s.workflow, base.workflow);
        }
    }
    #[test]
    fn dice_change_one_setting_even_when_locked() {
        use crate::locks::{Field::*, Roll};
        let mut base = original();
        base.auto_motion = 1.;
        let mut protected = Locks::default();
        protected.set_all(true);
        let mut fields = vec![
            Seed, Filaments, Sections, Samples, Straight, Square, Profile, Scale, Volume, Facets,
            Twist, Split, Family, Fit, Taper, Contrast, Grade, Thread, Exposure, Bloom, Energy,
            Drift, Spin, Strength, Cycles, Automate,
        ];
        for i in 0..12 {
            fields.push(Radius(i));
            for axis in 0..4 {
                fields.push(Point(i, axis));
            }
        }
        for i in 1..9 {
            fields.push(Colour(i));
        }
        for i in 0..2 {
            fields.push(Winding(i));
        }
        for i in 0..4 {
            fields.extend([Frequency(i), Amplitude(i), Harmonic(i), Phase(i)]);
        }
        for i in 0..3 {
            fields.extend([Rotation(i), Orbit(i), Swing(i)]);
        }
        for field in fields {
            let mut next = base.clone();
            roll_one(&mut next, Roll::One(field), &protected, 41307);
            next.validate().unwrap();
            assert_ne!(next, base, "{field:?} did not change");
            let mut undo = Locks::default();
            undo.set(field, true);
            undo.restore(&mut next, &base);
            assert_eq!(next, base, "{field:?} changed another setting");
        }
        protected.set(Colour(4), false);
        let mut next = base.clone();
        roll_one(&mut next, Roll::Palette, &protected, 123);
        assert_ne!(next.palette[4], base.palette[4]);
        next.palette[4] = base.palette[4];
        assert_eq!(next, base);
        let mut dense = Scene {
            filaments: 1024,
            sections: 48,
            samples: 80,
            ..original()
        };
        roll_one(&mut dense, Roll::One(Samples), &protected, 888);
        dense.validate().unwrap();
        assert_eq!((dense.filaments, dense.sections), (1024, 48));
        assert_ne!(dense.samples, 80);
    }
    #[test]
    fn locks_survive_repeated_variations_and_preferences() {
        let base = Scene {
            filaments: 1024,
            sections: 48,
            samples: 80,
            ..original()
        };
        base.validate().unwrap();
        let mut prefs = Preferences::default();
        prefs.locks.set_all(true);
        let mut s = base.clone();
        randomise_threads(&mut s, 3, &prefs.locks);
        assert_eq!(s, base);
        prefs.locks.set_all(false);
        use Field::*;
        for key in [
            Filaments,
            Sections,
            Colour(4),
            Point(8, 1),
            Rotation(2),
            Automate,
            Family,
            Phase(0),
            Seed,
            Grade,
            Thread,
        ] {
            prefs.locks.set(key, true);
        }
        let saved: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert!(saved.locks == prefs.locks);
        for seed in 1..24 {
            randomise_threads(&mut s, seed, &saved.locks);
            s.validate().unwrap();
            assert_eq!(s.samples, 81);
            assert_eq!(s.filaments, 1024);
            assert_eq!(s.sections, 48);
            assert_eq!(s.seed, base.seed);
            assert_eq!(s.palette[4], base.palette[4]);
            assert_eq!(s.knots[8][1], base.knots[8][1]);
            assert_eq!(s.rotation[2], base.rotation[2]);
            assert_eq!(s.auto_motion, 0.);
            assert_eq!(s.visual.family, base.visual.family);
            assert_eq!(s.visual.offset[0], base.visual.offset[0]);
            assert_eq!(s.visual.grade, base.visual.grade);
            assert_eq!(s.thread, base.thread);
        }
        assert_ne!(s.knots, base.knots);
    }
    #[test]
    fn loaded_recovery_is_protected_until_saved_elsewhere() {
        let mut app = Studio::new().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        snapshot(dir.to_owned(), &original(), 1).unwrap();
        let rows = recoveries(dir);
        let origin = rows[0].path.clone();
        let lease = open_recovery(&origin, dir).unwrap();
        app.loaded(original(), origin.clone(), lease);
        let second = open_recovery(&origin, dir).unwrap();
        assert_eq!(remove_reviewed(&rows, None), 0);
        assert_eq!(app.desk.recovery_origin, Some(origin));
        assert!(app.current_path.is_none());
        app.prefs.history = false;
        app.prefs.restore = false;
        app.remember(PathBuf::from("saved-scene.json")).unwrap();
        assert!(app.desk.recovery_origin.is_none());
        assert_eq!(remove_reviewed(&rows, None), 0);
        drop(second);
        assert_eq!(remove_reviewed(&rows, None), 1);
    }
    #[test]
    fn cleanup_respects_live_windows_and_changed_or_foreign_copies() {
        let dir = tempfile::tempdir().unwrap();
        let live = RecoverySession::start(dir.path()).unwrap();
        let other = live.clone();
        snapshot(dir.path().to_owned(), &original(), live.id).unwrap();
        drop(live);
        let rows = recoveries(dir.path());
        assert_eq!(remove_reviewed(&rows, None), 0);
        drop(other);
        assert!(rows[0].removable(None));
        assert_eq!(remove_reviewed(&rows, Some(&rows[0].path)), 0);
        std::fs::write(&rows[0].path, "unrelated").unwrap();
        assert_eq!(remove_reviewed(&rows, None), 0);
        assert_eq!(remove_reviewed(&recoveries(dir.path()), None), 0);
        snapshot(dir.path().to_owned(), &original(), 1).unwrap();
        assert_eq!(remove_reviewed(&recoveries(dir.path()), None), 1);
    }
    #[test]
    fn recovery_retains_other_sessions_and_skips_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        let make = |stamp: u64, id: u64| {
            let path = dir
                .path()
                .join(format!("Recovery-{stamp}-{id:016x}-Demo.json"));
            crate::export::save(&path, &original()).unwrap();
            path
        };
        let first = make(1709164800000, 1);
        let second = make(1709164800001, 1);
        let foreign = make(1709164799999, 2);
        std::fs::write(&foreign, "{}").unwrap();
        let unrelated = dir.path().join("scene.json");
        std::fs::write(&unrelated, "{}").unwrap();
        for i in 1..=14 {
            make(1709164800000 + i, 2);
        }
        rotate_snapshots(dir.path(), 2);
        assert!(first.exists() && second.exists() && unrelated.exists() && foreign.exists());
        assert_eq!(recoveries(dir.path()).len(), 11);
        assert_eq!(utc_label(1709164800000), "2024-02-29  00:00:00 UTC");
    }
    #[test]
    fn incoming_data_preserves_edits_and_rate_undo_is_separate() {
        let mut a = Studio::new().unwrap();
        a.scene.workflow = crate::activity::from_buffer("fn old() {}", "main.rs").unwrap();
        let mut next = crate::activity::from_buffer("fn new() {}", "main.rs").unwrap();
        next.weights[0] = 0.31;
        let old = a.scene.clone();
        a.desk.past.push_back(old.clone());
        a.desk.future.push(old.clone());
        a.desk.edit = Some((0, 0.5, 0.));
        a.desk.rebase_source(&old, &next);
        assert!(a.desk.has_draft());
        for entry in [&a.desk.past[0], &a.desk.future[0]] {
            assert!(Arc::ptr_eq(&entry.workflow.profile, &next.profile));
            assert_eq!(entry.workflow.weights[0], 0.31);
        }
        a.rate_error = Some("pending".into());
        a.rate = "45/".into();
        a.history(false);
        assert_eq!(a.rate, a.scene.rate_name());
        assert!(a.rate_error.is_none() && a.desk.has_draft() && a.desk.past.len() == 1);
    }
    #[test]
    fn variation_and_recovery() {
        let master = original();
        master.validate().unwrap();
        let b = vary(&master, [true, true, false, false, true], 7389);
        assert_ne!(master.camera, b.camera);
        assert_eq!(master.workflow, b.workflow);
        assert_eq!(master.palette, b.palette);
        assert_eq!(b, vary(&master, [true, true, false, false, true], 7389));
        assert_eq!(master, vary(&master, [true; 5], 11));
        let dir = tempfile::tempdir().unwrap();
        snapshot(dir.path().to_owned(), &b, 1).unwrap();
        let file = std::fs::read_dir(dir.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(export::load(&file).unwrap(), b);
    }
    #[test]
    fn edits_coalesce_and_gallery_resets() {
        let mut d = Desk::new();
        let mut s = Scene::default();
        let before = s.clone();
        for n in 2..8 {
            let old = s.clone();
            s.energy = n as f32;
            d.log(old, &s, true);
        }
        assert_eq!(d.past.len(), 1);
        assert_eq!(d.past[0], before);
        d.gallery.push(Card::new(s, "Test".into()));
        d.compare = true;
        d.clear();
        assert!(d.gallery.is_empty() && !d.compare && d.past.is_empty());
    }
    #[test]
    fn animation_safe_and_closed() {
        let mut s = original();
        s.animation.ramp = 0.92;
        for ch in 0..CHANNELS {
            let (_, a, b, _) = param(&s, ch);
            let mut t = Track {
                channel: ch,
                ease: Default::default(),
                keys: vec![],
            };
            t.put(0.1, a);
            t.put(0.9, b);
            assert!((t.sample(0.) - t.sample(1.)).abs() < 1e-6);
            Arc::make_mut(&mut s.animation.tracks).push(t);
        }
        s.validate().unwrap();
        for p in [0., 0.1, 0.5, 0.9, 0.999] {
            assert!((p - s.animation.inverse(s.animation.warp(p))).abs() < 1e-9);
        }
        assert_eq!(
            crate::animate::evaluate(&s, 0.),
            crate::animate::evaluate(&s, s.phase(s.count()))
        );
        Arc::make_mut(&mut s.animation.tracks)[0].keys[0][0] = 0.99;
        assert!(s.validate().is_err());
    }
}

#[test]
fn undo_restores_activity_ownership() {
    use egui_kittest::{Harness, kittest::Queryable};
    let _guard = crate::gpu::test_adapter();
    let mut app = Studio::new().unwrap();
    let old = app.scene.clone();
    app.scene.workflow.weights[0] = 2.75;
    app.scene.workflow.remember_weights(&old.workflow);
    app.desk.log(old.clone(), &app.scene, false);
    let mut h = Harness::builder()
        .with_size(vec2(1320., 810.))
        .with_context_setup(theme)
        .wgpu()
        .build_ui_state(|ui, a: &mut Studio| a.paint(ui), app);
    h.run();
    h.get_by_label("Undo").click();
    h.run();
    let a = h.state();
    assert_eq!(a.scene, old);
    assert!(!a.dirty());
    let mut next = old.workflow.clone();
    next.weights[0] = 0.31;
    next.copy_edits(&a.scene.workflow);
    assert_eq!(next.weights[0], 0.31);
    h.get_by_label("Redo").click();
    h.run();
    assert_eq!(h.state().scene.workflow.edited_weights, 1);
}

#[test]
fn locked_roll_does_not_pin_prism_or_leave_a_false_strength() {
    use crate::locks::{Field::*, Roll, Section};
    let mut s = Scene::default();
    s.finish.fx.set_weight(4, 1.);
    let mut locks = Locks::default();
    locks.set(FxLevel(2), true);
    roll_one(&mut s, Roll::One(FxLook(4)), &locks, 43221);
    assert_eq!(s.finish.fx.levels[2], 0.92);
    assert_eq!(s.finish.fx.overrides, 0);
    s.finish.fx.set_weight(4, 0.);
    assert!(!s.finish.fx.active());
    s.finish.fx.set_weight(4, 1.);
    locks.set_all(true);
    locks.set(FxLook(4), false);
    let before = s.finish.fx.clone();
    roll_one(&mut s, Roll::Section(Section::Effects), &locks, 777);
    assert_eq!(s.finish.fx, before);
    s.finish.fx.set_weight(4, 0.1);
    assert_ne!(before.levels, s.finish.fx.levels);
    locks.set_all(false);
    s.finish.fx.set_weight(5, 1.);
    locks.set(FxLevel(9), true);
    roll_one(&mut s, Roll::One(FxLook(5)), &locks, 43221);
    locks.set(FxLevel(9), false);
    let jitter = s.finish.fx.levels[9];
    roll_one(&mut s, Roll::One(FxLook(4)), &locks, 111);
    assert_eq!(s.finish.fx.levels[9], jitter);
}
#[test]
fn locked_torus_stays_coprime() {
    let mut s = Scene::default();
    s.visual.winding = [3, 2];
    s.visual.family = crate::visual::Family::Torus;
    let mut locks = Locks::default();
    locks.set(Field::Family, true);
    locks.set(Field::Winding(1), true);
    for seed in 0..128 {
        randomise_threads(&mut s, seed, &locks);
        assert_eq!(s.visual.winding[1], 2);
        assert!(coprime(s.visual.winding[0], 2));
    }
}
#[test]
fn slider_key_uses_source_phase_and_replaces_only_the_current_key() {
    let mut app = Studio::new().unwrap();
    app.scene = Scene::default();
    app.scene.reverse = true;
    app.time = 0.5;
    app.playing = true;
    app.page = Page::Shape;
    app.scene.scale = 0.75;
    let phase = app.scene.phase(app.frame());
    app.key_slider(0);
    assert_eq!(app.page, Page::Animate);
    assert_eq!(app.desk.key_origin, Some((Page::Shape, 0)));
    assert!(!app.playing);
    assert_eq!(app.scene.animation.tracks[0].keys, vec![[phase, 0.75]]);
    app.page = Page::Shape;
    app.scene.scale = 1.25;
    app.key_slider(0);
    assert_eq!(app.scene.animation.tracks[0].keys, vec![[phase, 1.25]]);
    app.desk.edit = Some((0, 1., phase));
    app.key_slider(1);
    assert_eq!(app.scene.animation.tracks.len(), 1);
    assert_eq!(app.desk.edit, Some((0, 1., phase)));
}

#[test]
fn pending_key_edit_blocks_seek_and_delete_until_cancelled() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut a = Studio::new().unwrap();
    a.page = Page::Animate;
    a.desk.channel = 145;
    a.scene.animation.tracks = Arc::new(vec![Track {
        channel: 145,
        ease: Default::default(),
        keys: vec![[0.5, 0.15]],
    }]);
    a.time = 0.;
    a.desk.edit = Some((145, 0.6, 0.));
    let tracks = a.scene.animation.tracks.clone();
    let mut h = Harness::builder()
        .with_size(vec2(520., 1800.))
        .build_ui_state(|ui, a: &mut Studio| a.timeline(ui), a);
    h.run();
    for label in ["Seek", "Delete key"] {
        h.get_by_label(label).click();
        h.run();
        assert_eq!(h.state().desk.edit, Some((145, 0.6, 0.)));
        assert_eq!(h.state().time, 0.);
        assert_eq!(h.state().scene.animation.tracks, tracks);
    }
    h.get_by_label("Cancel key edit").click();
    h.run();
    h.get_by_label("Delete key").click();
    h.run();
    assert!(h.state().scene.animation.tracks.is_empty());
}

#[test]
fn clearing_a_track_resolves_the_draft() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut a = Studio::new().unwrap();
    a.page = Page::Animate;
    a.desk.channel = 145;
    a.scene.animation.tracks = Arc::new(vec![Track {
        channel: 145,
        ease: Default::default(),
        keys: vec![[0., 0.15]],
    }]);
    a.desk.edit = Some((145, 0.6, 0.));
    let mut h = Harness::builder()
        .with_size(vec2(520., 1800.))
        .build_ui_state(|ui, a: &mut Studio| a.timeline(ui), a);
    h.run();
    h.get_by_label("Clear track").click();
    h.run();
    let a = h.state();
    assert!(!a.desk.has_draft());
    assert!(
        a.desk
            .with_draft(a.scene.clone())
            .animation
            .tracks
            .is_empty()
    );
}
