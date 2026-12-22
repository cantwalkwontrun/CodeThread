//! Editor-only exclusions for Shape → Randomise all.
use crate::scene::Scene;
use crate::studio::Page;
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Seed,
    Filaments,
    Sections,
    Samples,
    Straight,
    Square,
    Profile,
    Scale,
    Volume,
    Facets,
    Twist,
    Split,
    Point(usize, usize),
    Radius(usize),
    Family,
    Fit,
    Winding(usize),
    Frequency(usize),
    Amplitude(usize),
    Phase(usize),
    Harmonic(usize),
    Taper,
    Contrast,
    Grade,
    Colour(usize),
    Thread,
    Exposure,
    Bloom,
    Energy,
    Rotation(usize),
    Orbit(usize),
    Swing(usize),
    Drift,
    Spin,
    Automate,
    Strength,
    Cycles,
    FxMix,
    FxHold,
    FxLevel(usize),
    FxLook(usize),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Shape,
    Motion,
    Light,
    Effects,
}
impl Field {
    pub(crate) fn section(self) -> Section {
        use Field::*;
        match self {
            Rotation(_) | Orbit(_) | Swing(_) | Drift | Spin | Automate | Strength | Cycles => {
                Section::Motion
            }
            Taper | Contrast | Grade | Colour(_) | Thread | Exposure | Bloom | Energy => {
                Section::Light
            }
            FxMix | FxHold | FxLevel(_) | FxLook(_) => Section::Effects,
            _ => Section::Shape,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Roll {
    Section(Section),
    One(Field),
    Palette,
}

fn dice(ui: &mut Ui, name: &str, group: bool) -> bool {
    let label = if name == "Seed" {
        "Random seed".to_owned()
    } else {
        format!("Randomise {name}")
    };
    let r = ui.allocate_response(Vec2::splat(24.), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
    let p = ui.painter();
    let colour = if r.hovered() || r.has_focus() {
        Color32::from_rgb(86, 228, 193)
    } else {
        Color32::from_gray(171)
    };
    let c = r.rect.center();
    p.rect_stroke(
        Rect::from_center_size(c, Vec2::splat(14.)),
        3.,
        Stroke::new(1.4, colour),
        StrokeKind::Inside,
    );
    for (x, y) in [(-3., -3.), (-3., 3.), (0., 0.), (3., 3.), (3., -3.)] {
        p.circle_filled(c + vec2(x, y), 1.1, colour);
    }
    let hint = if group {
        label
    } else {
        format!("{label} only. Keeps the lock for Randomise all.")
    };
    r.on_hover_text(hint)
        .on_disabled_hover_text(
            "Unlock a contributing effect or release manual values to roll this strength.",
        )
        .clicked()
}
#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Locks {
    #[serde(skip)]
    pub pending: Option<Roll>,
    #[serde(skip)]
    scope: Option<Section>,
    default_locked: bool,
    exceptions: BTreeSet<Field>,
}
impl Locks {
    pub fn locked(&self, key: Field) -> bool {
        self.scope.is_some_and(|scope| key.section() != scope)
            || (self.default_locked ^ self.exceptions.contains(&key))
    }
    pub fn scoped(&self, section: Section) -> Self {
        Self {
            scope: Some(section),
            ..self.clone()
        }
    }
    pub(crate) fn unlocked(&self, s: &Scene, scope: Option<Section>) -> usize {
        let mut count = 0;
        self.visit_fields(s, scope, false, |key| {
            if !self.locked(key) {
                count += 1;
            }
        });
        count
    }
    fn visit_fields(
        &self,
        s: &Scene,
        scope: Option<Section>,
        all: bool,
        mut visit: impl FnMut(Field),
    ) {
        use Field::*;
        let mut add = |key: Field| {
            if scope.is_none_or(|section| section == key.section()) {
                visit(key);
            }
        };
        for k in [
            Seed, Samples, Straight, Square, Profile, Scale, Volume, Facets, Twist, Split, Family,
            Fit, Taper, Contrast, Grade, Thread, Exposure, Bloom, Energy, Drift, Spin, Automate,
            Cycles,
        ] {
            add(k);
        }
        if all || !self.locked(Automate) || s.auto_motion != 0. {
            add(Strength);
        }
        if all || !s.auto_detail || s.fixed_weave || s.mode == crate::mapping::Mode::Obsidian {
            add(Filaments);
            add(Sections);
        }
        for i in 0..12 {
            for j in 0..4 {
                add(Point(i, j));
            }
            add(Radius(i));
        }
        for i in 0..2 {
            add(Winding(i));
        }
        for i in 0..4 {
            add(Frequency(i));
            add(Amplitude(i));
            add(Phase(i));
            add(Harmonic(i));
        }
        for i in 1..9 {
            add(Colour(i));
        }
        for i in 0..3 {
            add(Rotation(i));
            add(Orbit(i));
            add(Swing(i));
        }
        let f = &s.finish.fx;
        if scope == Some(Section::Effects) || (scope.is_none() && f.enabled) {
            add(FxMix);
            add(FxHold);
            for i in 0..f.levels.len() {
                add(FxLevel(i));
            }
            for (i, w) in f.stack().into_iter().enumerate() {
                if all || w > 0. && f.look_can_roll(i, self, true) {
                    add(FxLook(i));
                }
            }
        }
    }
    fn lock_section(&mut self, s: &Scene, section: Section, lock: bool) {
        let original = self.clone();
        original.visit_fields(s, Some(section), true, |key| self.set(key, lock));
    }
    pub(crate) fn section_button(&mut self, ui: &mut Ui, page: Page, scene: &Scene) {
        let (section, label, hint) = match page {
            Page::Shape => (
                Section::Shape,
                "Randomise shape",
                "Geometry, strand count, control points and seed",
            ),
            Page::Effects => (
                Section::Effects,
                "Randomise effects",
                "Vary effect levels, mix, grain hold and active look strengths. Keeps animation keys.",
            ),
            Page::Light => (
                Section::Light,
                "Randomise light",
                "Thread colours, material, grade and pulse energy",
            ),
            Page::Motion => (
                Section::Motion,
                "Randomise motion",
                "Geometry movement and automation. Keeps the camera and playback speed.",
            ),
            _ => return,
        };
        let count = self.unlocked(scene, Some(section));
        let action = ui
            .horizontal_wrapped(|ui| {
                let action = ui
                    .add_enabled(count > 0, crate::studio::icons::Icon::Shuffle.action(label))
                    .on_disabled_hover_text("Unlock a setting in this section first.")
                    .on_hover_text(format!("{hint} · {count} unlocked in this section"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let lock = count != 0;
                    let verb = if lock { "Lock" } else { "Unlock" };
                    let name = label.trim_start_matches("Randomise ");
                    let icon = match section {
                        Section::Shape => crate::studio::icons::Icon::ShapeLock(lock),
                        Section::Motion => crate::studio::icons::Icon::MotionLock(lock),
                        _ => crate::studio::icons::Icon::Pin,
                    };
                    let response = ui
                        .add(icon.action(&format!("{verb} {name}")))
                        .on_hover_text(format!(
                            "{verb} all {name} settings for randomisation. {count} unlocked."
                        ));
                    if response.clicked() {
                        self.lock_section(scene, section, lock);
                    }
                });
                action
            })
            .inner;
        if action.clicked() {
            self.pending = Some(Roll::Section(section));
        }
    }
    pub fn all_locked(&self) -> bool {
        self.default_locked && self.exceptions.is_empty()
    }
    pub(crate) fn merge_changes(&mut self, base: &Self, latest: &Self) {
        if self.default_locked != base.default_locked {
            return;
        }
        let mut merged = latest.clone();
        for &field in self.exceptions.symmetric_difference(&base.exceptions) {
            merged.set(field, self.locked(field));
        }
        *self = merged;
    }
    pub fn set_all(&mut self, locked: bool) {
        self.default_locked = locked;
        self.exceptions.clear();
    }
    pub fn set(&mut self, key: Field, locked: bool) {
        if self.default_locked != locked {
            self.exceptions.insert(key);
        } else {
            self.exceptions.remove(&key);
        }
    }
    pub(crate) const ACTION_WIDTH: f32 = 50.;
    pub fn icon(&mut self, ui: &mut Ui, key: Field, name: &str) {
        self.icon_enabled(ui, key, name, true);
    }
    pub fn icon_enabled(&mut self, ui: &mut Ui, key: Field, name: &str, can_roll: bool) {
        let locked = self.locked(key);
        ui.allocate_ui_with_layout(
            vec2(Self::ACTION_WIDTH, 24.),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                if button(ui, locked, name) {
                    self.set(key, !locked);
                }
                if ui
                    .add_enabled_ui(can_roll, |ui| dice(ui, name, false))
                    .inner
                {
                    self.pending = Some(Roll::One(key));
                }
            },
        );
    }
    pub fn palette(&mut self, ui: &mut Ui) {
        let locked = (1..9).all(|i| self.locked(Field::Colour(i)));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            if button(ui, locked, "all thread colours") {
                for i in 1..9 {
                    self.set(Field::Colour(i), !locked);
                }
            }
            if ui
                .add_enabled_ui(!locked, |ui| dice(ui, "unlocked thread colours", true))
                .inner
            {
                self.pending = Some(Roll::Palette);
            }
        });
    }
    pub fn restore(&self, s: &mut Scene, old: &Scene) {
        use Field::*;
        macro_rules! keep {
            ($key:expr, $($field:tt)+) => {
                if self.locked($key) { s.$($field)+ = old.$($field)+; }
            }
        }
        keep!(Seed, seed);
        keep!(Filaments, filaments);
        keep!(Sections, sections);
        keep!(Samples, samples);
        keep!(Straight, straight);
        keep!(Square, square);
        keep!(Profile, profile_square);
        keep!(Scale, scale);
        keep!(Volume, volume);
        keep!(Facets, facets);
        keep!(Twist, twist);
        keep!(Split, split);
        for i in 0..12 {
            for j in 0..4 {
                keep!(Point(i, j), knots[i][j]);
            }
            keep!(Radius(i), radii[i]);
        }
        keep!(Family, visual.family);
        keep!(Fit, visual.auto_frame);
        keep!(Fit, visual.framing_edited);
        for i in 0..2 {
            keep!(Winding(i), visual.winding[i]);
        }
        for i in 0..4 {
            keep!(Frequency(i), visual.frequency[i]);
            keep!(Amplitude(i), visual.amplitude[i]);
            keep!(Phase(i), visual.offset[i]);
            keep!(Harmonic(i), visual.harmonic[i]);
        }
        keep!(Taper, visual.taper);
        keep!(Contrast, visual.contrast);
        keep!(Grade, visual.grade);
        for i in 1..9 {
            keep!(Colour(i), palette[i]);
        }
        keep!(Thread, thread);
        keep!(Exposure, exposure);
        keep!(Bloom, bloom);
        keep!(Energy, energy);
        for i in 0..3 {
            keep!(Rotation(i), rotation[i]);
            keep!(Orbit(i), orbits[i]);
            keep!(Swing(i), swings[i]);
        }
        keep!(Drift, motion);
        keep!(Spin, spin);
        keep!(Strength, auto_motion);
        keep!(Cycles, auto_cycles);
        if self.locked(Automate) {
            s.mute_motion = old.mute_motion;
            if old.auto_motion == 0. {
                s.auto_motion = 0.;
            }
        }
        // Mixing high locked counts with a random count can exceed the point budget.
        let (sections, filaments) = s.counts();
        if sections * filaments * s.samples > 4_000_000 {
            if !self.locked(Samples) {
                s.samples = 4_000_000 / (sections * filaments);
            } else if !self.locked(Filaments) {
                s.filaments = 4_000_000 / (sections * s.samples);
            } else {
                s.sections = 4_000_000 / (filaments * s.samples);
            }
        }
    }
}
#[test]
fn roll_count_respects_section_and_automation() {
    let mut locks = Locks::default();
    let mut scene = Scene::default();
    locks.set_all(true);
    locks.set(Field::Strength, false);
    scene.auto_motion = 0.;
    assert_eq!(locks.unlocked(&scene, None), 0);
    scene.auto_motion = 1.;
    assert_eq!(locks.unlocked(&scene, Some(Section::Motion)), 1);
    assert_eq!(locks.unlocked(&scene, Some(Section::Shape)), 0);
    locks.set(Field::FxMix, false);
    scene.finish.fx.enabled = false;
    assert_eq!(locks.unlocked(&scene, None), 1);
    assert_eq!(locks.unlocked(&scene, Some(Section::Effects)), 1);
    scene.finish.fx.enabled = true;
    assert_eq!(locks.unlocked(&scene, None), 2);
}

pub(crate) fn global_actions(ui: &mut Ui, locks: &mut Locks) {
    for lock in [false, true] {
        let label = if lock { "Lock all" } else { "Unlock all" };
        if lock_icon(ui, label, lock, None) {
            locks.set_all(lock);
        }
    }
}
fn button(ui: &mut Ui, locked: bool, name: &str) -> bool {
    let label = format!("{} {name}", if locked { "Unlock" } else { "Lock" });
    lock_icon(ui, &label, locked, Some(locked))
}
fn lock_icon(ui: &mut Ui, label: &str, closed: bool, state: Option<bool>) -> bool {
    let locked = state.unwrap_or(false);
    let r = ui.allocate_response(Vec2::splat(24.), Sense::click());
    r.widget_info(|| match state {
        Some(on) => WidgetInfo::selected(Role::Button, ui.is_enabled(), on, label),
        None => WidgetInfo::labeled(Role::Button, ui.is_enabled(), label),
    });
    let p = ui.painter();
    let c = r.rect.center();
    let colour = if locked {
        Color32::from_rgb(86, 228, 193)
    } else if r.hovered() || r.has_focus() {
        Color32::WHITE
    } else {
        Color32::from_gray(171)
    };
    let stroke = Stroke::new(1.5, colour);
    let body = Rect::from_center_size(c + vec2(0., 3.), vec2(12., 9.));
    p.rect_stroke(body, 2., stroke, StrokeKind::Inside);
    let mut arch = vec![c + vec2(-3.5, -1.)];
    for i in 0..=12 {
        let a = std::f32::consts::PI * i as f32 / 12.;
        arch.push(c + vec2(-3.5 * a.cos(), -4. - 3.5 * a.sin()));
    }
    if closed {
        arch.push(c + vec2(3.5, -1.));
    }
    p.add(Shape::line(arch, stroke));
    p.circle_filled(body.center(), 1.25, colour);
    r.on_hover_text(format!("{label} for section rolls and Randomise all"))
        .clicked()
}
