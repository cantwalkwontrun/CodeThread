//! Versioned optical controls. Defaults use the original single-sample pipeline.
use crate::studio::Choice as _;
use crate::studio::NumericUi;
use crate::{
    locks::{Field, Locks},
    scene::Scene,
};
use eframe::egui;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[repr(u8)]
pub enum Family {
    #[default]
    Obsidian,
    Hopf,
    Clifford,
    Torus,
    Lissajous,
    Mobius,
    Hyperbolic,
    Custom,
}
impl Family {
    pub(crate) const ALL: [Self; 8] = [
        Self::Obsidian,
        Self::Hopf,
        Self::Clifford,
        Self::Torus,
        Self::Lissajous,
        Self::Mobius,
        Self::Hyperbolic,
        Self::Custom,
    ];
    pub(crate) fn name(self) -> &'static str {
        [
            "Obsidian Weave",
            "Hopf fibration",
            "Clifford torus",
            "Torus knot",
            "Lissajous",
            "Möbius weave",
            "Hyperbolic weave",
            "Custom parametric",
        ][self as usize]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Visual {
    pub family: Family,
    pub auto_frame: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub framing_edited: bool,
    pub taper: f32,
    pub aperture: f32,
    pub focus: f32,
    pub contrast: f32,
    pub grade: u32,
    pub shutter: f32,
    pub temporal: u32,
    pub spatial: u32,
    pub gpu: String,
    pub budget: u32,
    pub winding: [i32; 2],
    pub frequency: [i32; 4],
    pub amplitude: [f32; 4],
    pub offset: [f32; 4],
    pub harmonic: [f32; 4],
}
const GRADES: [&str; 5] = [
    "Original",
    "Candlelight",
    "Arctic",
    "Silver",
    "Copper & teal",
];
impl Default for Visual {
    fn default() -> Self {
        Self {
            family: Family::Obsidian,
            auto_frame: false,
            framing_edited: false,
            taper: 0.,
            aperture: 0.,
            focus: 0.,
            contrast: 1.,
            grade: 0,
            shutter: 0.,
            temporal: 4,
            spatial: 1,
            gpu: String::new(),
            budget: 640,
            winding: [2, 3],
            frequency: [2, 3, 5, 4],
            amplitude: [490., 310., 220., 190.],
            offset: [90., 0., 45., 30.],
            harmonic: [60., -55., 40., 30.],
        }
    }
}
impl Visual {
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0..=1.).contains(&self.taper)
            || !(0.0..=8.).contains(&self.aperture)
            || !(-1000.0..=1000.).contains(&self.focus)
            || !(0.25..=3.).contains(&self.contrast)
            || self.grade >= GRADES.len() as u32
            || !(0.0..=360.).contains(&self.shutter)
            || !(2..=16).contains(&self.temporal)
            || !(1..=8).contains(&self.spatial)
            || !(192..=4096).contains(&self.budget)
            || self.frequency.iter().any(|x| !(-24..=24).contains(x))
            || self.winding.iter().any(|x| !(1..=12).contains(x))
            || self
                .amplitude
                .iter()
                .chain(&self.harmonic)
                .chain(&self.offset)
                .any(|x| !(-720.0..=720.).contains(x))
        {
            return Err("Optical or parametric settings outside supported ranges.".into());
        }
        Ok(())
    }
    pub fn spatial_samples(&self) -> u32 {
        if self.aperture > 0. && self.shutter == 0. {
            self.spatial.max(4)
        } else {
            self.spatial
        }
    }
    pub fn samples(&self) -> u32 {
        self.spatial_samples() * if self.shutter > 0. { self.temporal } else { 1 }
    }
    pub fn tile_limit(&self) -> u32 {
        // 123 MiB for vertices, spine and fixed storage. Each tile pixel
        // needs < 28 B even with half-float readback. Reserve extra padding.
        let available = self.budget.saturating_sub(144) as f64 * 1048576.;
        (((available / 30.).sqrt() as u32 / 64) * 64).clamp(1024, 4096)
    }
}

fn named(response: egui::Response, axis: &str, name: &str) {
    let caption = format!("{axis} {name}");
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_label(caption.clone()));
    response.on_hover_ui(|ui| {
        ui.strong(caption);
        ui.label(match name {
            "Amplitude" => "Set the size of the main wave along this axis.",
            "Frequency" => "Set the number of oscillations along this axis per circuit.",
            "Phase in degrees" => "Shift where this axis begins its oscillation.",
            _ => "Set the size of the second wave, which completes one extra oscillation.",
        });
    });
}

pub fn material(ui: &mut egui::Ui, v: &mut Visual, locks: &mut Locks) {
    let original = Visual::default();

    locks.slider(
        ui,
        Field::Taper,
        crate::studio::controls_index::TAPER,
        &mut v.taper,
        0.0..=1.,
        original.taper,
    );
    locks.slider(
        ui,
        Field::Contrast,
        crate::studio::controls_index::CONTRAST,
        &mut v.contrast,
        0.25..=3.,
        original.contrast,
    );
    ui.horizontal(|ui| {
        locks.icon(ui, Field::Grade, "Grade");
        let response = egui::ComboBox::from_label("Grade")
            .selected_text(*GRADES.get(v.grade as usize).unwrap_or(&"Original"))
            .show_ui(ui, |ui| {
                for (i, name) in GRADES.iter().enumerate() {
                    ui.choice(&mut v.grade, i as u32, *name)
                        .on_hover_text("Apply this colour treatment to the weave.");
                }
            })
            .response
            .on_hover_text("Choose the colour treatment applied to the rendered weave.");
        crate::studio::reveal(&response, "Grade");
    });
}
pub fn family_panel(ui: &mut egui::Ui, s: &mut Scene, locks: &mut Locks) {
    let original = Visual::default();
    let v = &mut s.visual;
    locks.property(
        ui,
        Field::Family,
        crate::studio::controls_index::FAMILY,
        |ui| {
            let family_label =
                crate::studio::property_label(ui, crate::studio::controls_index::FAMILY);
            let family = egui::ComboBox::from_id_salt("family")
                .width((ui.available_width() - 4.).max(80.))
                .selected_text(v.family.name())
                .show_ui(ui, |ui| {
                    for f in Family::ALL {
                        ui.choice(&mut v.family, f, f.name())
                        .on_hover_text(match f {
                            Family::Obsidian => {
                                "Use the original twelve control points as the basis for the curve."
                            }
                            Family::Hopf => "Distribute the weave along linked Hopf fibres.",
                            Family::Clifford => "Wind the curve around a torus in four dimensions.",
                            Family::Torus => "Wind a knot through and around a torus.",
                            Family::Lissajous => {
                                "Combine oscillations along several axes to form a looping path."
                            }
                            Family::Mobius => "Introduce a half twist into the path.",
                            Family::Hyperbolic => "Use a hyperbolic curve to shape the weave.",
                            Family::Custom => {
                                "Define amplitudes, phases and harmonics separately for each axis."
                            }
                        });
                    }
                })
                .response
                .on_hover_text("Choose the mathematical curve used to construct the weave.")
                .labelled_by(family_label.id);
            crate::studio::reveal(&family, crate::studio::controls_index::FAMILY);
        },
    );
    if v.family == Family::Torus {
        locks.slider(
            ui,
            Field::Winding(0),
            "Outer turns",
            &mut v.winding[0],
            1..=12,
            original.winding[0],
        );
        locks.slider(
            ui,
            Field::Winding(1),
            "Inner turns",
            &mut v.winding[1],
            1..=12,
            original.winding[1],
        );
        let [a, b] = v.winding;
        if (2..=a.min(b)).any(|i| a % i == 0 && b % i == 0) {
            ui.small("Choose coprime turn counts to avoid retracing the knot.");
        }
    }
    if v.family == Family::Custom {
        ui.small("Each axis = A sin(nt + φ) + B sin((n + 1)t). Drag values or type. Phase is in degrees.");
        for (i, axis) in ["X", "Y", "Z", "W"].iter().enumerate() {
            ui.separator();
            for (field, label) in [
                (Field::Amplitude(i), "Amplitude"),
                (Field::Frequency(i), "Frequency"),
                (Field::Phase(i), "Phase in degrees"),
                (Field::Harmonic(i), "Second amplitude"),
            ] {
                ui.horizontal(|ui| {
                    locks.icon(ui, field, &format!("{axis} {label}"));
                    let drag = match field {
                        Field::Amplitude(_) => {
                            egui::DragValue::new(&mut v.amplitude[i]).range(-720.0..=720.)
                        }
                        Field::Frequency(_) => {
                            egui::DragValue::new(&mut v.frequency[i]).range(-24..=24)
                        }
                        Field::Phase(_) => {
                            egui::DragValue::new(&mut v.offset[i]).range(-720.0..=720.)
                        }
                        _ => egui::DragValue::new(&mut v.harmonic[i]).range(-720.0..=720.),
                    };
                    named(ui.number(drag), axis, label);
                    ui.label(format!("{axis} · {label}"));
                });
            }
        }
    }
}
pub fn panel(ui: &mut egui::Ui, s: &mut Scene, locks: &mut Locks) {
    let original = Visual::default();
    let v = &mut s.visual;
    ui.horizontal(|ui| {
        locks.icon(ui, Field::Fit, "Fit projected strands");
        let fit = ui
            .checkbox(&mut v.auto_frame, crate::studio::controls_index::FIT)
            .on_hover_text("Reduces magnification only where necessary. Can vary during playback.");
        if fit.changed() {
            v.framing_edited = true;
        }
        crate::studio::reveal(&fit, crate::studio::controls_index::FIT);
    });
    ui.separator();
    ui.label("Lens");
    crate::studio::value_reset(
        ui,
        crate::studio::controls_index::APERTURE,
        &mut v.aperture,
        0.0..=8.,
        original.aperture,
    );
    crate::studio::value_reset(
        ui,
        crate::studio::controls_index::FOCUS,
        &mut v.focus,
        -1000.0..=1000.,
        original.focus,
    );
    crate::studio::value_reset(
        ui,
        crate::studio::controls_index::SHUTTER,
        &mut v.shutter,
        0.0..=360.,
        original.shutter,
    );
    if v.shutter > 0. {
        crate::studio::value_reset(
            ui,
            "Time samples",
            &mut v.temporal,
            2..=16,
            original.temporal,
        );
    }
    crate::studio::value_reset(
        ui,
        crate::studio::controls_index::AA,
        &mut v.spatial,
        1..=8,
        original.spatial,
    );
    if v.aperture > 0. && v.samples() < 4 {
        ui.small("Use at least four samples for a smoother depth of field.");
    }
    ui.small(format!(
        "{} passes per frame. Higher counts slow previews and exports.",
        v.samples()
    ));
    egui::CollapsingHeader::new((crate::studio::icons::Icon::Settings.atom(),"GPU and memory")).open(crate::studio::find_group(ui,"GPU")).show(ui, |ui|{
        egui::ComboBox::from_label("Graphics adapter").selected_text(if v.gpu.is_empty(){"Automatic"}else{&v.gpu}).show_ui(ui, |ui| {
            ui.choice(&mut v.gpu,String::new(),"Automatic").on_hover_text("Let CodeThread choose a compatible graphics device.");
            for name in crate::gpu::adapters(){ui.choice(&mut v.gpu,name.clone(),name).on_hover_text("Use this device to render the scene.");}
        }).response.on_hover_text("Choose the graphics device used for rendering.");
        crate::studio::value_reset(ui,crate::studio::controls_index::BUDGET,&mut v.budget,192..=4096,original.budget);
        ui.small(format!("Tile area up to {0} × {0} pixels. Wide effects use shorter tiles. The budget covers render buffers only. Preview and export use separate allocations.",v.tile_limit()));
    }).header_response.on_hover_text("Choose a graphics adapter and limit memory used by render buffers.");
}

#[test]
fn custom_geometry_names() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut s = Scene::default();
    s.visual.family = Family::Custom;
    let mut h = Harness::builder()
        .with_size(egui::vec2(900., 1100.))
        .with_accessibility_check(true)
        .build_ui_state(
            |ui, s| {
                let mut locks = Locks::default();
                family_panel(ui, s, &mut locks);
                panel(ui, s, &mut locks);
            },
            s,
        );
    h.run();
    h.get_by_label("X Amplitude");
    h.get_by_label("Y Frequency");
    h.get_by_label("Z Phase in degrees");
    h.get_by_label("W Second amplitude");
    h.get_by_label("GPU and memory").click();
    h.run();
}
