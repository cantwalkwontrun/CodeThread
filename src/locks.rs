//! Editor-only exclusions for Shape → Randomise all.
use crate::scene::Scene;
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
}
#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Locks {
    default_locked: bool,
    exceptions: BTreeSet<Field>,
}
impl Locks {
    pub fn locked(&self, key: Field) -> bool {
        self.default_locked ^ self.exceptions.contains(&key)
    }
    pub fn all_locked(&self) -> bool {
        self.default_locked && self.exceptions.is_empty()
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
    pub fn icon(&mut self, ui: &mut Ui, key: Field, name: &str) {
        let locked = self.locked(key);
        if button(ui, locked, name) {
            self.set(key, !locked);
        }
    }
    pub fn palette(&mut self, ui: &mut Ui) {
        let locked = (1..9).all(|i| self.locked(Field::Colour(i)));
        if button(ui, locked, "all thread colours") {
            for i in 1..9 {
                self.set(Field::Colour(i), !locked);
            }
        }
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
fn button(ui: &mut Ui, locked: bool, name: &str) -> bool {
    let label = format!("{} {name}", if locked { "Unlock" } else { "Lock" });
    let r = ui.allocate_response(Vec2::splat(24.), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), locked, &label));
    let p = ui.painter();
    let c = r.rect.center();
    let colour = if locked {
        Color32::from_rgb(86, 228, 193)
    } else if r.hovered() || r.has_focus() {
        Color32::WHITE
    } else {
        Color32::from_rgb(148, 169, 183)
    };
    let stroke = Stroke::new(1.5, colour);
    if locked || r.hovered() {
        p.rect_filled(
            r.rect,
            5.,
            if locked {
                Color32::from_rgb(22, 62, 57)
            } else {
                Color32::from_rgb(41, 55, 68)
            },
        );
    }
    if r.has_focus() {
        p.rect_stroke(r.rect, 5., stroke, StrokeKind::Inside);
    }
    let body = Rect::from_center_size(c + vec2(0., 3.), vec2(12., 9.));
    p.rect_stroke(body, 2., stroke, StrokeKind::Inside);
    let mut arch = vec![c + vec2(-3.5, -1.)];
    for i in 0..=12 {
        let a = std::f32::consts::PI * i as f32 / 12.;
        arch.push(c + vec2(-3.5 * a.cos(), -4. - 3.5 * a.sin()));
    }
    if locked {
        arch.push(c + vec2(3.5, -1.));
    }
    p.add(Shape::line(arch, stroke));
    p.circle_filled(body.center(), 1.25, colour);
    r.on_hover_text(format!("{label} for Randomise all"))
        .clicked()
}
