//! Versioned optical controls. Defaults use the original single-sample pipeline.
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
    fn name(self) -> &'static str {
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
    response.on_hover_text(caption);
}

pub fn panel(ui: &mut egui::Ui, s: &mut Scene, locks: &mut Locks) {
    let v = &mut s.visual;
    let family_label = ui
        .horizontal(|ui| {
            locks.icon(ui, Field::Family, "Geometry family");
            ui.label("Geometry family")
        })
        .inner;
    egui::ComboBox::from_id_salt("family")
        .selected_text(v.family.name())
        .show_ui(ui, |ui| {
            for f in Family::ALL {
                ui.selectable_value(&mut v.family, f, f.name());
            }
        })
        .response
        .labelled_by(family_label.id);
    if v.family == Family::Torus {
        ui.horizontal(|ui| {
            locks.icon(ui, Field::Winding(0), "Outer turns");
            ui.add(egui::Slider::new(&mut v.winding[0], 1..=12).text("Outer turns"));
        });
        ui.horizontal(|ui| {
            locks.icon(ui, Field::Winding(1), "Inner turns");
            ui.add(egui::Slider::new(&mut v.winding[1], 1..=12).text("Inner turns"));
        });
        let [a, b] = v.winding;
        if (2..=a.min(b)).any(|i| a % i == 0 && b % i == 0) {
            ui.small("Choose coprime turn counts to avoid retracing the knot.");
        }
    }
    if v.family == Family::Custom {
        ui.small("Each axis = A sin(nt + φ) + B sin((n + 1)t). Drag values or type. Phase is in degrees.");
        egui::Grid::new("harmonics")
            .spacing([2., 5.])
            .show(ui, |ui| {
                for title in ["Axis", "A", "n", "φ", "B"] {
                    if title != "Axis" {
                        ui.label("");
                    }
                    ui.strong(title);
                }
                ui.end_row();
                for (i, axis) in ["X", "Y", "Z", "W"].iter().enumerate() {
                    ui.label(*axis);
                    locks.icon(ui, Field::Amplitude(i), &format!("{axis} amplitude"));
                    named(
                        ui.add(egui::DragValue::new(&mut v.amplitude[i]).range(-720.0..=720.)),
                        axis,
                        "Amplitude",
                    );
                    locks.icon(ui, Field::Frequency(i), &format!("{axis} frequency"));
                    named(
                        ui.add(egui::DragValue::new(&mut v.frequency[i]).range(-24..=24)),
                        axis,
                        "Frequency",
                    );
                    locks.icon(ui, Field::Phase(i), &format!("{axis} phase"));
                    named(
                        ui.add(egui::DragValue::new(&mut v.offset[i]).range(-720.0..=720.)),
                        axis,
                        "Phase in degrees",
                    );
                    locks.icon(ui, Field::Harmonic(i), &format!("{axis} second amplitude"));
                    named(
                        ui.add(egui::DragValue::new(&mut v.harmonic[i]).range(-720.0..=720.)),
                        axis,
                        "Second amplitude",
                    );
                    ui.end_row();
                }
            });
    }
    ui.horizontal(|ui| {
        locks.icon(ui, Field::Fit, "Fit projected strands");
        ui.checkbox(&mut v.auto_frame, "Fit projected strands inside frame")
            .on_hover_text("Reduces magnification only where necessary. Can vary during playback.");
    });
    ui.separator();
    ui.label("Lens and grade");
    ui.horizontal(|ui| {
        locks.icon(ui, Field::Taper, "Taper");
        ui.add(egui::Slider::new(&mut v.taper, 0.0..=1.).text("Taper"));
    });
    ui.horizontal(|ui| {
        locks.icon(ui, Field::Contrast, "Contrast");
        ui.add(egui::Slider::new(&mut v.contrast, 0.25..=3.).text("Contrast"));
    });
    ui.horizontal(|ui| {
        locks.icon(ui, Field::Grade, "Grade");
        egui::ComboBox::from_label("Grade")
            .selected_text(*GRADES.get(v.grade as usize).unwrap_or(&"Original"))
            .show_ui(ui, |ui| {
                for (i, name) in GRADES.iter().enumerate() {
                    ui.selectable_value(&mut v.grade, i as u32, *name);
                }
            });
    });
    ui.add(egui::Slider::new(&mut v.aperture, 0.0..=8.).text("Aperture"));
    ui.add(egui::Slider::new(&mut v.focus, -1000.0..=1000.).text("Focus depth"));
    ui.add(egui::Slider::new(&mut v.shutter, 0.0..=360.).text("Shutter °"));
    if v.shutter > 0. {
        ui.add(egui::Slider::new(&mut v.temporal, 2..=16).text("Time samples"));
    }
    ui.add(egui::Slider::new(&mut v.spatial, 1..=8).text("Supersampling"));
    if v.aperture > 0. && v.samples() < 4 {
        ui.small("Use at least four samples for a smoother depth of field.");
    }
    ui.small(format!(
        "{} passes per frame. Higher counts slow previews and exports.",
        v.samples()
    ));
    ui.collapsing("GPU and memory", |ui|{
        egui::ComboBox::from_label("Graphics adapter").selected_text(if v.gpu.is_empty(){"Automatic"}else{&v.gpu}).show_ui(ui, |ui| {
            ui.selectable_value(&mut v.gpu,String::new(),"Automatic");
            for name in crate::gpu::adapters(){ui.selectable_value(&mut v.gpu,name.clone(),name);}
        });
        ui.add(egui::Slider::new(&mut v.budget,192..=4096).text("MiB per renderer"));
        ui.small(format!("Up to {} px per tile. The budget covers render buffers only. Preview and export use separate allocations.",v.tile_limit()));
    });
}

#[test]
fn custom_geometry_names() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut s = Scene::default();
    s.visual.family = Family::Custom;
    let mut h = Harness::builder()
        .with_size(egui::vec2(900., 1100.))
        .with_accessibility_check(true)
        .build_ui_state(|ui, s| panel(ui, s, &mut Locks::default()), s);
    h.run();
    h.get_by_label("X Amplitude");
    h.get_by_label("Y Frequency");
    h.get_by_label("Z Phase in degrees");
    h.get_by_label("W Second amplitude");
    h.get_by_label("GPU and memory").click();
    h.run();
}
