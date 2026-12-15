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
    recovery: Option<Instant>,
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
    v.frequency = [2, 3, 1 + (rand() * 7.) as i32, 1 + (rand() * 7.) as i32];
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
                    let choices: Vec<_> = (1..=12)
                        .filter(|&v| {
                            v != scene.visual.winding[i]
                                && !(2..=v.min(other)).any(|d| v % d == 0 && other % d == 0)
                        })
                        .collect();
                    scene.visual.winding[i] = choices[seed as usize % choices.len()];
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
    pub fn new() -> Self {
        Self {
            seed: 7389,
            locks: [true, true, false, false, true],
            limit: 1280,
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
        self.gallery.clear();
        self.compare = false;
        self.cursor = 0;
        self.pinned = None;
        self.worker = None;
        self.last_saved = None;
        self.recovery = None;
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
    pub(super) fn tools_row(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let wide = ui.available_width() > 380.;
            ui.spacing_mut().button_padding.x = if wide { 7. } else { 4. };
            ui.spacing_mut().item_spacing.x = if wide { 5. } else { 3. };
            ui.spacing_mut().interact_size.y = 31.;
            for i in Page::TOOLS {
                let name = i.title();
                ui.selectable_value(&mut self.page, i, name);
            }
            ui.separator();
            if ui
                .add_enabled(
                    self.pending.is_some() || self.desk.has_draft() || !self.desk.past.is_empty(),
                    Button::new("Undo"),
                )
                .clicked()
            {
                self.history(false)
            }
            if ui
                .add_enabled(
                    self.pending.is_none()
                        && !self.desk.has_draft()
                        && !self.desk.future.is_empty(),
                    Button::new("Redo"),
                )
                .clicked()
            {
                self.history(true)
            }
            self.reset_panel(ui);
        });
    }
    pub(super) fn timeline(&mut self, ui: &mut Ui) {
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
 if ui.add_enabled(s.camera.path.len()>2,Button::new("Smooth take")).clicked(){self.camera_undo=Some(s.camera.clone());smooth(&mut s.camera.path);}
 if ui.button("Soften seam").on_hover_text("Reduce speed at both ends and blend neighbouring camera keys. Check the result in Output.").clicked(){s.animation.ramp=0.9;if s.camera.path.len()>2{smooth(&mut s.camera.path);}s.camera.ease=crate::camera::Ease::Smooth;}
 });
        ui.separator();
        title(ui, "Parameter timeline");
        let d = &mut self.desk;
        let label = ui.label("Filter channels");
        ui.add(TextEdit::singleline(&mut d.find).hint_text("Try scale or zoom"))
            .labelled_by(label.id)
            .on_hover_text("Filter by parameter name");
        ui.horizontal_wrapped(|ui| {
            for &i in &self.prefs.channels {
                if i < CHANNELS
                    && ui
                        .selectable_value(&mut d.channel, i, format!("★ {}", param(s, i).0))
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
                        && ui.selectable_value(&mut d.channel, i, label).changed()
                    {
                        d.edit = None;
                        d.key = 0;
                    }
                }
            });
        let (name, min, max, base) = param(s, d.channel);
        ui.horizontal_wrapped(|ui| {
            for tr in s.animation.tracks.iter() {
                if ui
                    .selectable_value(&mut d.channel, tr.channel, param(s, tr.channel).0)
                    .changed()
                {
                    d.edit = None;
                    d.key = 0;
                }
            }
        });
        if name != param(s, d.channel).0 {
            return;
        }
        let ch = d.channel;
        let active = s.animation.tracks.iter().find(|t| t.channel == ch);
        let sample = active.map_or(base, |t| t.sample(phase));
        let mut v = d.edit.filter(|e| e.0 == ch).map_or(sample, |e| e.1);
        if value_reset(ui, &name, &mut v, min..=max, base) {
            d.edit = Some((ch, v, phase));
            self.playing = false;
        }
        if d.has_draft() {
            ui.colored_label(
                AMBER,
                format!(
                    "Unset key at {:.2}% · Apply before moving or exporting.",
                    phase * 100.
                ),
            );
            if ui.button("Cancel key edit").clicked() {
                d.edit = None;
                return;
            }
        }
        let limit = active.is_some_and(|tr| tr.keys.len() >= 4096)
            || s.animation
                .tracks
                .iter()
                .map(|t| t.keys.len())
                .sum::<usize>()
                >= 65536;
        let update = active.is_some_and(|tr| tr.keys.iter().any(|k| (k[0] - phase).abs() < 1e-9));
        if limit && !update {
            ui.colored_label(AMBER, "Key limit reached. Remove a key to add another.");
        }
        let add = ui
            .add_enabled(
                !limit || update,
                Button::new(if d.has_draft() {
                    "Apply key".to_owned()
                } else {
                    format!("Set key at {:.2}% of source", phase * 100.)
                }),
            )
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
        let period = s.period();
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
        if let Some(pos) = response.interact_pointer_pos() {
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
                d.edit = None;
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
            ui.selectable_value(&mut tr.ease, Ease::Linear, "Linear");
            ui.selectable_value(&mut tr.ease, Ease::Smooth, "Smooth");
            ui.selectable_value(&mut tr.ease, Ease::InOut, "Ease in/out");
        });
        ui.horizontal_wrapped(|ui| {
            let mut k = d.key + 1;
            let l = ui.label("Key");
            ui.add(DragValue::new(&mut k).range(1..=tr.keys.len()))
                .labelled_by(l.id);
            d.key = k - 1;
            if ui.button("Seek").clicked() {
                let p = s.animation.inverse(tr.keys[d.key][0]);
                self.time = if s.reverse { (1. - p) % 1. } else { p } * period;
                self.playing = false;
                d.edit = None;
            }
            if ui.button("Delete key").clicked() {
                tr.keys.remove(d.key);
            }
            if ui.button("Clear track").clicked() {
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
                ui.add(
                    Slider::new(&mut tr.keys[d.key][0], lo..=hi)
                        .text("Key time")
                        .max_decimals(8),
                );
            }
            ui.add(Slider::new(&mut tr.keys[d.key][1], min..=max).text("Key value"));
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
        title(ui, "Presets");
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
            if ui.button("Save preset").clicked() {
                self.save_scene(ui.ctx(), None);
            }
            if ui.button("Pin A").clicked() {
                self.desk.pinned = Some(self.scene.clone());
            }
            if ui
                .add_enabled(self.desk.pinned.is_some(), Button::new("Compare A / B"))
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
            if ui.button("Unpin A").clicked() {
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
        ui.collapsing("Pinned presets and recent scenes", |ui| {
            ui.small("Enable recent scenes in Options. Only saved files appear here.");
            for (f, p) in self
                .prefs
                .favourites
                .clone()
                .into_iter()
                .map(|p| (true, p))
                .chain(self.prefs.recent.clone().into_iter().map(|p| (false, p)))
            {
                let name = p.file_stem().unwrap_or_default().to_string_lossy();
                if let Some(texture) = self.desk.thumbs.get(&p) {
                    ui.add(
                        Image::new((texture.id(), texture.resolution_vec2()))
                            .alt_text(name.to_string()),
                    );
                } else if ui.small_button(format!("Preview {name}")).clicked() {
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
        });
        if let Some(dir) = recovery_dir() {
            ui.collapsing("Recover autosaves",|ui|{
 ui.small("Optional local recovery copies are kept separately from your project. Enable in Options.");
 if ui.button("Open recovery folder").clicked(){let _=std::fs::create_dir_all(&dir);let _=std::process::Command::new("explorer.exe").arg(&dir).spawn();}
 let mut files:Vec<_>=std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e|e.path()).filter(|p|p.extension().is_some_and(|e|e=="json")).collect();files.sort();
 for f in files.into_iter().rev().take(12){if ui.button(f.file_name().unwrap().to_string_lossy()).clicked(){self.request(ui.ctx(),Action::Open(f));}}
 });
        }
        ui.separator();
        title(ui, "Generate variations");
        ui.small("Lock the parts to keep. Source data is always preserved.");
        let d = &mut self.desk;
        ui.horizontal_wrapped(|ui| {
            for (j, l) in ["Geometry", "Palette", "Camera", "Motion", "Activity"]
                .iter()
                .enumerate()
            {
                ui.checkbox(&mut d.locks[j], *l);
            }
        });
        ui.horizontal(|ui| {
            let l = ui.label("Seed");
            ui.add(DragValue::new(&mut d.seed)).labelled_by(l.id);
            if ui.button("Next set").clicked() {
                d.seed = d.seed.wrapping_add(12);
            }
        });
        if ui
            .add_enabled(
                d.locks.contains(&false) && self.scene.validate().is_ok(),
                Button::new("Generate 12 previews"),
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
            ui.checkbox(&mut d.compare, "Show animated previews");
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
                || d.stamp != Some(self.time)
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
        ScrollArea::vertical().show(ui, |ui| {
            for (row, cards) in d.gallery.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    for (j, card) in cards.iter().enumerate() {
                        let i = row * cols + j;
                        ui.push_id(i, |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(width, height), Sense::click());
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
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button(&card.name).clicked() || resp.clicked() {
                                        pick = Some(i);
                                    }
                                    if ui
                                        .add_enabled(
                                            ready && card.shown_frame.is_some(),
                                            Button::new("+ Queue").small(),
                                        )
                                        .clicked()
                                    {
                                        queue = Some(i);
                                    }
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
            let result = self.batch.enqueue(&d.gallery[i].scene, &folder, frame);
            self.note(result.map(|_| "Added to Queue".into()));
        }
        if let Some(i) = pick {
            let scene = self.desk.gallery[i].scene.clone();
            self.desk.compare = false;
            self.install_edit(scene);
        }
    }
    pub(super) fn open_find(&mut self) {
        self.page = Page::Find;
        self.desk.focus_lookup = true;
    }
    pub(super) fn find_settings(&mut self, ui: &mut Ui) {
        title(ui, "Find a control");
        if ui.button("Keyboard shortcuts").clicked() {
            self.page = Page::Shortcuts;
        }
        let label = ui.label("Search settings");
        let search = ui
            .add(TextEdit::singleline(&mut self.desk.lookup).hint_text("Try bloom, seed or camera"))
            .labelled_by(label.id);
        if std::mem::take(&mut self.desk.focus_lookup) {
            search.request_focus();
            search.scroll_to_me(Some(Align::Min));
        }
        let enter = search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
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
        for (name, page, group) in controls_index::ALL
            .iter()
            .copied()
            .chain(
                controls_index::SOURCES
                    .into_iter()
                    .map(|n| (n, Page::Activity, "Activity")),
            )
            .chain(crate::finish::CONTROLS.map(|name| (name, Page::Effects, "Effects")))
            .chain(sections)
        {
            let label = format!("{group} · {name}");
            let aliases = match name {
                "Output detail · 1:1" => "proof crop render pixels scanlines",
                "Recovery and checksums" => "repair restore damaged queue checkpoint",
                "Camera view" => "yaw tilt zoom lens camera recording record keyframes easing",
                "Automate camera" => "sweep turns travel tilt range",
                "Palette and background" => "colours colors picture transparent opacity",
                "Geometry family" => "grade grading colour correction knot",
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
            if ui.button(label).clicked() || (enter && count == 0) {
                self.page = page;
                if page == Page::Labels {
                    self.pin_browser.style =
                        name.starts_with("Typeface") || name == "Pulse markers";
                }
                if page == Page::Motion {
                    self.motion_tab = usize::from(name.contains("camera") || name == "Camera view");
                }
                if page == Page::Activity {
                    self.source_tab = controls_index::SOURCES
                        .iter()
                        .position(|n| *n == name)
                        .unwrap_or_default();
                }
                if matches!(
                    name,
                    "Pulse markers"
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
        if ui.button("Focus mode   ·   Esc to exit").clicked() {
            self.desk.focus = true;
        }
        ui.checkbox(&mut self.desk.smooth_playback,"Supersample playback").on_hover_text("Render at twice the display dimensions when the preview budget allows. Paused frames do this automatically.");
        ui.checkbox(&mut self.desk.adaptive, "Adaptive preview");
        ui.checkbox(&mut self.desk.suspend, "Pause preview when inactive");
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
                        Ok(s) => self.desk.last_saved = Some(s),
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
                let _ = tx.send(snapshot(dir, &s).map(|_| s));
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
fn snapshot(dir: PathBuf, s: &Scene) -> Result<(), String> {
    use std::{fs, time::SystemTime};
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let file = dir.join(format!("Recovery-{stamp}-{}.json", std::process::id()));
    export::save(&file, s)?;
    let mut paths: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|s| s.to_str()).is_some_and(|s| {
                s.strip_prefix("Recovery-")
                    .and_then(|t| t.strip_suffix(".json"))
                    .and_then(|t| t.split_once('-'))
                    .is_some_and(|(x, y)| {
                        x.len() == 13 && x.parse::<u64>().is_ok() && y.parse::<u32>().is_ok()
                    })
            })
        })
        .collect();
    paths.sort();
    for p in paths.iter().rev().skip(8) {
        let _ = fs::remove_file(p);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
            .build_ui_state(|ui, a: &mut Studio| a.side(ui), app);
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
        snapshot(dir.path().to_owned(), &b).unwrap();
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
