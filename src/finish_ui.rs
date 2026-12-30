use super::*;
use crate::finish::{CAPACITY, CONTROLS, FONTS, LOOKS, MAX, Pin, face};
#[derive(Default)]
pub(super) struct Browser {
    pub(super) style: bool,
    files: bool,
    all: bool,
    selected_page: usize,
    unmatched_page: usize,
    relink: Option<Pin>,
    query: String,
    matches: Option<Vec<usize>>,
    page: usize,
    source: u64,
    profile: std::sync::Weak<crate::structure::Profile>,
}
fn page_controls(ui: &mut Ui, page: &mut usize, total: usize, name: &str) {
    let pages = total.div_ceil(MAX);
    *page = (*page).min(pages.saturating_sub(1));
    if pages > 1 {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(*page > 0, Icon::Back.action("Previous"))
                .on_hover_text(format!("Previous {name} group"))
                .clicked()
            {
                *page -= 1;
            }
            ui.label(format!("{name} {} / {pages}", *page + 1));
            if ui
                .add_enabled(*page + 1 < pages, Icon::Next.action("Next"))
                .on_hover_text(format!("Next {name} group"))
                .clicked()
            {
                *page += 1;
            }
        });
    }
}
fn highlights(p: &crate::structure::Profile, files: bool, ids: &mut Vec<usize>) {
    let mut outgoing = vec![0u64; p.functions.len()];
    for &(caller, _) in &p.links {
        outgoing[caller] += 1;
    }
    if !files {
        ids.retain(|&i| {
            let name = p.local.symbols[i]
                .split(" · ")
                .next()
                .unwrap_or("")
                .trim()
                .to_lowercase();
            !matches!(
                name.as_str(),
                "" | "anonymous" | "callback" | "lambda" | "closure" | "<anonymous>" | "<lambda>"
            )
        });
    }
    ids.sort_by_cached_key(|&i| {
        let (entry, degree, complexity) = if files {
            let m = &p.modules[i];
            (
                m.entries > 0,
                3 * u64::from(m.incoming) + u64::from(m.calls),
                u64::from(m.branches) + u64::from(m.functions),
            )
        } else {
            let f = &p.functions[i];
            (
                f.entry,
                3 * u64::from(f.incoming) + outgoing[i],
                u64::from(f.branches) + 4 * u64::from(f.recursive) + 2 * u64::from(f.parallel),
            )
        };
        std::cmp::Reverse((entry, degree, complexity))
    });
    ids.truncate(MAX);
}
fn picker(ui: &mut Ui, label: &str, current: &mut usize, choices: &[&str]) {
    ui.horizontal(|ui| {
        let cap = ui.add_sized([90., 26.], Label::new(label).halign(Align::Min));
        ComboBox::from_id_salt(label)
            .width(ui.available_width().min(208.))
            .selected_text(choices[*current])
            .show_ui(ui, |ui| {
                for (i, c) in choices.iter().enumerate() {
                    ui.add_enabled_ui(label != "Typeface" || face(i).is_some(), |ui| {
                        ui.choice(current, i, *c)
                            .on_hover_text(crate::studio::help::setting(label));
                    });
                }
            })
            .response
            .on_hover_text(crate::studio::help::setting(label))
            .labelled_by(cap.id);
    });
}
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(160).collect()
}

fn without_names(mut scene: Scene) -> Scene {
    scene.finish.labels.clear();
    scene.workflow.stage_labels = Default::default();
    scene.workflow.stream_labels = Default::default();
    scene
}
#[test]
fn anonymous_copy_discards_hidden_and_unmatched_names() {
    let mut scene = Scene::default();
    scene.workflow.stream_labels[0] = "PrivateLane".into();
    scene.workflow.stage_labels[0] = "PrivateStep".into();
    let pin = Pin {
        side: 0,
        offset: 0.,
        module: 0,
        function: None,
        caption: "PrivateSource".into(),
        detail: "PrivateFile".into(),
    };
    scene.finish.labels.pins.push(pin.clone());
    scene.finish.labels.unresolved.push(pin);
    let clean = without_names(scene.clone());
    assert!(!serde_json::to_string(&clean).unwrap().contains("Private"));
    assert_eq!(scene.finish.labels.retained(), 2);
}
impl Studio {
    pub(super) fn saved_names(source: &Scene) -> usize {
        source
            .workflow
            .stage_labels
            .iter()
            .chain(source.workflow.stream_labels.iter())
            .filter(|x| !x.is_empty())
            .count()
    }
    pub(super) fn sharing(&mut self, ui: &mut Ui, source: &Scene) {
        let labels = &source.finish.labels;
        let names = Self::saved_names(source);
        if names + labels.retained() == 0 {
            return;
        }
        let visible = if labels.enabled
            && !source.fixed_weave
            && source.mode != Mode::Obsidian
            && labels.source == source.workflow.fingerprint
        {
            labels.pins.len()
        } else {
            0
        };
        let first =
            crate::finish::group_start(visible, source.phase(source.frame_at(self.time)) as f32);
        let current = &labels.pins[first..(first + MAX).min(visible)];
        if visible > 0 && labels.layout != 3 && face(labels.font).is_none() {
            ui.colored_label(AMBER, "Typeface unavailable. Using fallback fonts.");
        }
        if visible > 0
            && labels.layout != 3
            && current.iter().any(|p| {
                crate::finish::missing(labels.font, &p.caption)
                    || labels.layout == 0 && crate::finish::missing(labels.font, &p.detail)
            })
        {
            ui.colored_label(AMBER,"Some characters are unavailable in the selected and fallback fonts. Check the output proof.");
        }
        CollapsingHeader::new((crate::studio::icons::Icon::Tag.atom(),"Sharing · saved names")).show(ui, |ui| {
            ui.small(format!(
                "Points · {} visible / {} saved    ·    Custom names · {names}",
                current.len(),
                labels.retained()
            ));
            ui.small(
                "Hiding labels keeps their names in the scene. Earlier copies keep their own labels.",
            );
            if ui.add_enabled(self.export_ready(),Icon::Save.action("Save copy without names")).on_hover_text("Removes points and custom activity names from a new scene. Background images and project statistics remain.").clicked()
            && let Some(path)=save_dialog("json","Weave-without-names.json") {
                if self.current_path.as_ref()==Some(&path) {
                    self.note(Err("Choose a new file for the copy.".into()));
                    return;
                }
                let clean=without_names(source.clone());
                self.start(ui.ctx(),"Saving copy",0,move |_,_| {
                    export::save(&path,&clean)?;
                    Ok(ResultKind::Saved(path))
                });
            }
        }).header_response.on_hover_text("Review saved names or save a copy without them.");
    }

    pub(super) fn effects(&mut self, ui: &mut Ui) {
        let locks = &mut self.prefs.locks;
        let f = &mut self.scene.finish.fx;
        let mut enabled = f.enabled;
        if ui
            .checkbox(&mut enabled, "Enable effects")
            .on_hover_text("Bypass all effects without losing the mix.")
            .changed()
        {
            f.toggle_enabled();
        }
        locks.slider(ui, Field::FxMix, "Mix", &mut f.mix, 0.0..=1., 0.8);
        let keyed = self
            .scene
            .animation
            .tracks
            .iter()
            .filter_map(|track| match track.channel {
                144 => Some("Mix"),
                145.. => CONTROLS.get(track.channel - 145).copied(),
                _ => None,
            })
            .collect::<Vec<_>>();
        if !keyed.is_empty() {
            ui.small(format!(
                "Animation keys take priority for {}. Edit in Animate or bypass with {}.",
                keyed.join(", "),
                self.prefs.keys.effects_hint()
            ));
        }
        ui.small("Looks blend together in any order. Manual edits override the blend, then animation keys set the final values. Mix controls overall strength.");
        if f.stack().iter().chain(&f.bypassed).any(|w| *w > 0.) {
            title(ui, "ACTIVE LOOKS");
        }
        for (i, mut weight) in f.stack().into_iter().enumerate() {
            let bypassed = f.bypassed[i] > 0.;
            if bypassed {
                weight = f.bypassed[i];
            }
            if weight > 0.
                && ui
                    .scope_builder(
                        UiBuilder::new().scope_id(Id::unique("fx-weight").with(i)),
                        |ui| {
                            let name = format!("{} strength", LOOKS[i].0);
                            let can_roll = f.look_can_roll(i, locks, false);
                            let old = weight;
                            ui.add_enabled_ui(!bypassed, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.;
                                    locks.icon_enabled(ui, Field::FxLook(i), &name, can_roll);
                                    value_reset(ui, &name, &mut weight, 0.0..=1., 1.);
                                })
                            });
                            let action = if bypassed { "Restore" } else { "Bypass" };
                            if ui
                                .small_button(format!("{action} {}", LOOKS[i].0))
                                .on_hover_text(
                                    "Switch this look off or on while keeping its strength.",
                                )
                                .clicked()
                            {
                                f.toggle_bypass(i);
                            }
                            weight != old
                        },
                    )
                    .inner
            {
                f.set_weight(i, weight);
            }
        }
        if f.stack()
            .iter()
            .enumerate()
            .any(|(i, w)| *w > 0. && !f.look_can_roll(i, locks, false))
        {
            ui.small("Some strength rolls are unavailable. Unlock an effect in that look or choose Use look values to release manual edits.");
        }
        title(ui, "LOOK CATALOGUE");
        ui.small("Choose multiple looks. Select again to remove.");
        let weights = f.stack();
        for (row, pair) in LOOKS.chunks(2).enumerate() {
            ui.columns(2, |cols| {
                for (j, (col, (name, levels))) in cols.iter_mut().zip(pair).enumerate() {
                    let i = row * 2 + j;
                    let selected = weights[i] > 0. || f.bypassed[i] > 0.;
                    let response = col
                        .add_sized(
                            [col.available_width(), 30.],
                            if selected {
                                Button::selectable(true, (Icon::Check.atom(), *name))
                            } else {
                                Button::selectable(false, *name)
                            },
                        )
                        .on_hover_ui(|ui| {
                            ui.strong(if selected {
                                "Remove this look"
                            } else {
                                "Add this look"
                            });
                            ui.label(
                                CONTROLS
                                    .iter()
                                    .zip(levels)
                                    .filter_map(|(name, v)| (*v > 0.).then_some(*name))
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            );
                        });
                    reveal(&response, name);
                    if response.clicked() {
                        f.set_weight(i, if selected { 0. } else { 1. });
                    }
                }
            });
        }
        ui.small("Individual edits stay fixed when you change looks.");
        let mut open = true;
        for (i, name) in CONTROLS.into_iter().enumerate() {
            if let Some(label) = match i {
                0 => Some("Monitor"),
                3 => Some("Lens and film"),
                7 => Some("Display and tape"),
                11 => Some("Softness and colour"),
                _ => None,
            } {
                open = section(ui, label, true, target(ui).is_some());
            }
            if !open {
                continue;
            }
            let mut level = f.level(i);
            if ui
                .scope_builder(
                    UiBuilder::new().scope_id(Id::unique("fx-level").with(i)),
                    |ui| {
                        let old = level;
                        locks.slider(ui, Field::FxLevel(i), name, &mut level, 0.0..=1., 0.);
                        level != old
                    },
                )
                .inner
            {
                f.set_level(i, level);
            }
        }
        ui.separator();
        locks.slider(
            ui,
            Field::FxHold,
            "Grain hold (frames)",
            &mut f.grain_hold,
            1..=120,
            1,
        );
        ui.horizontal_wrapped(|ui|{
            if ui.add(Icon::Clear.action("Clear all")).on_hover_text("Remove looks and zero all individual effects. Animation keys are kept.").clicked(){
                f.weights.fill(0.);
                f.bypassed.fill(0.);
                f.overrides=0;
                f.levels.fill(0.);
                f.foundation.fill(0.);
            }
            if (f.overrides!=0 || f.foundation!=[0.;15]) && f.weights.iter().any(|w|*w>0.) && ui.add(Icon::Settings.action("Use look values")).on_hover_text("Release manual adjustments and recalculate all effects from the selected looks.").clicked(){
                f.overrides=0;
                f.foundation.fill(0.);
                f.rebuild();
            }
        });
        if f.overrides != 0 {
            let names = CONTROLS
                .iter()
                .enumerate()
                .filter_map(|(i, name)| (f.overrides & (1 << i) != 0).then_some(*name))
                .collect::<Vec<_>>();
            ui.small(format!("Manual · {}", names.join(", ")));
        }

        ui.small("Animate can keyframe the mix and each effect. Labels and background pictures stay clear.");
    }
    pub(super) fn labels(&mut self, ui: &mut Ui) {
        self.label_editor(ui);
        self.sharing(ui, &self.scene.clone());
    }
    fn label_editor(&mut self, ui: &mut Ui) {
        let period = self.scene.period();
        let count = self.scene.counts().1 as usize;
        let frames = self.scene.count() as usize;
        let s = &mut self.scene;
        let wf = &s.workflow;
        let p = &wf.profile;
        let l = &mut s.finish.labels;
        if wf.fingerprint != self.pin_browser.source
            || !self.pin_browser.profile.ptr_eq(&Arc::downgrade(p))
        {
            self.pin_browser = Browser {
                source: wf.fingerprint,
                profile: Arc::downgrade(p),
                style: self.pin_browser.style,
                files: p.functions.is_empty(),
                ..Default::default()
            };
        }
        if l.retained() > 0
            && (p.modules.is_empty() || s.fixed_weave || s.mode == Mode::Obsidian)
            && ui
                .add(Icon::Trash.action("Clear points"))
                .on_hover_text("Remove all selected and unmatched labels from this scene.")
                .clicked()
        {
            l.clear();
        }
        if p.modules.is_empty() {
            ui.heading("Source labels");
            ui.label("Import code to mark functions and files on the weave.");
            if ui
                .add(Icon::Import.action("Import code"))
                .on_hover_text("Open Activity to import the code used to place labels.")
                .clicked()
            {
                self.navigate(Page::Activity);
            }
            return;
        }
        if s.fixed_weave || s.mode == Mode::Obsidian {
            ui.label("Source labels need project geometry. The original weave stays unlabelled.");
            if ui
                .add(Icon::Shape.action("Use Architectural mode"))
                .on_hover_text(
                    "Use project geometry so labels can attach to source files and functions.",
                )
                .clicked()
            {
                s.fixed_weave = false;
                s.mode = Mode::Architectural;
            }
            return;
        }
        ui.checkbox(&mut l.enabled, "Show source labels")
            .on_hover_text("Visible labels appear in exports.");

        if !l.unresolved.is_empty() {
            ui.colored_label(AMBER,"Unmatched points are hidden. Select Relink, then choose the new file or function. The caption stays and the detail updates.");
            let mut discard = None;
            page_controls(
                ui,
                &mut self.pin_browser.unmatched_page,
                l.unresolved.len(),
                "Unmatched",
            );
            for (j, pin) in l
                .unresolved
                .iter()
                .enumerate()
                .skip(self.pin_browser.unmatched_page * MAX)
                .take(MAX)
            {
                ui.push_id(("unmatched", j), |ui| {
                    ui.label(&pin.caption);
                    ui.small(&pin.detail);
                    ui.horizontal(|ui| {
                        if ui
                            .add(Icon::Branch.action("Relink"))
                            .on_hover_text(
                                "Choose a replacement source item for this unmatched point.",
                            )
                            .clicked()
                        {
                            self.pin_browser.relink = Some(pin.clone());
                            self.pin_browser.style = false;
                            self.pin_browser.files = pin.function.is_none();
                            self.pin_browser.query.clear();
                            self.pin_browser.matches = None;
                            self.pin_browser.page = 0;
                        }
                        if ui
                            .add(Icon::Trash.action("Discard point"))
                            .on_hover_text(
                                "Remove this unmatched label permanently from the scene.",
                            )
                            .clicked()
                        {
                            discard = Some(j);
                        }
                    });
                });
            }
            if let Some(j) = discard {
                l.unresolved.remove(j);
            }
        }
        if self
            .pin_browser
            .relink
            .as_ref()
            .is_some_and(|r| !l.unresolved.contains(r))
        {
            self.pin_browser.matches = None;
            self.pin_browser.page = 0;
            self.pin_browser.relink = None;
        }
        if let Some(pin) = &self.pin_browser.relink {
            ui.strong(format!("Relinking {}", pin.caption));
            if ui
                .button("Cancel relink")
                .on_hover_text("Stop choosing a replacement and keep the point unmatched.")
                .clicked()
            {
                self.pin_browser.matches = None;
                self.pin_browser.page = 0;
                self.pin_browser.relink = None;
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.choice(
                &mut self.pin_browser.style,
                false,
                (Icon::Add.atom(), "Add points"),
            )
            .on_hover_text("Search for source files and functions to mark on the weave.");
            ui.choice(
                &mut self.pin_browser.style,
                true,
                (Icon::Settings.atom(), "Style"),
            )
            .on_hover_text("Change the appearance of all source markers and labels.");
        });
        if self.pin_browser.style {
            title(ui, "APPEARANCE");
            picker(
                ui,
                "Display",
                &mut l.layout,
                &["Diagram", "Captions", "Inline tags", "Points only"],
            );
            if l.layout != 3 {
                if l.layout == 2 {
                    ui.small("Inline tags follow their points automatically.");
                } else {
                    ui.checkbox(&mut l.follow,"Follow animation").on_hover_text("Move the text with each point in the preview and exports. Turn off to keep labels in side columns.");
                }
                picker(ui, "Typeface", &mut l.font, &FONTS);
                if face(l.font).is_none() {
                    ui.label("Font unavailable. Using Ubuntu Light.");
                }
                value_reset(ui, "Text size", &mut l.size, 12.0..=44., 30.);
            }
            picker(
                ui,
                "Marker",
                &mut l.marker,
                &["Ring", "Dot", "Crosshair", "Glow"],
            );
            if l.layout < 3 {
                picker(
                    ui,
                    "Leader line",
                    &mut l.leader,
                    &["Straight", "Elbow", "Dashed", "None"],
                );
            }
            ui.horizontal_wrapped(|ui| {
                for (label, c) in [("Highlight", &mut l.accent), ("Text", &mut l.text)] {
                    if l.layout == 3 && label == "Text" {
                        continue;
                    }
                    let cap = ui.label(label);
                    ui.color_edit_button_srgb(c)
                        .on_hover_text("Choose the colour used for this part of every label.")
                        .labelled_by(cap.id);
                }
            });
            CollapsingHeader::new((
                crate::studio::icons::Icon::Settings.atom(),
                "Size, opacity and pulse",
            ))
            .open((super::target(ui) == Some("Pulse markers")).then_some(true))
            .show(ui, |ui| {
                value_reset(ui, "Point radius", &mut l.radius, 2.0..=16., 6.);
                if matches!(l.marker, 0 | 2) || (l.layout != 3 && l.leader != 3) {
                    value_reset(ui, "Line weight", &mut l.weight, 0.5..=4., 1.35);
                }
                if l.layout != 3 {
                    value_reset(ui, "Label backing", &mut l.plate, 0.0..=1., 0.85);
                }
                reveal(
                    &ui.checkbox(&mut l.pulse, "Pulse markers").on_hover_text(
                        "Animate the brightness of source markers as the scene plays.",
                    ),
                    "Pulse markers",
                );
                ui.checkbox(&mut l.group, "Group shared markers")
                    .on_hover_text(
                        "Draw a single marker where several points share the same location.",
                    );
            })
            .header_response
            .on_hover_text("Adjust marker size, backing, line width and animation.");
        } else {
            self.pin_browser.source_picker(ui, wf, l, period, frames);
        }
        ui.separator();
        if l.retained() == CAPACITY && self.pin_browser.relink.is_none() {
            ui.small("Point limit reached. Remove a point to choose another.");
        }
        if !l.pins.is_empty() {
            title(ui, "SELECTED POINTS");
            ui.horizontal(|ui| {
                ui.strong(if l.pins.len() == 1 {
                    "1 point".to_owned()
                } else {
                    format!("{} points", l.pins.len())
                });
                if ui
                    .add(Icon::Trash.action("Clear points"))
                    .on_hover_text("Remove all selected and unmatched labels from this scene.")
                    .clicked()
                {
                    l.clear();
                }
            });
            let mut remove = None;
            let mut swap = None;
            if l.pins.len() > MAX {
                let groups = l.pins.len().div_ceil(MAX);
                ui.small(format!(
                    "{groups} groups of up to eight appear in order over one loop."
                ));
                if frames < groups {
                    ui.colored_label(AMBER,"Too few frames to show every group. Increase duration or select fewer points.");
                }
            }
            page_controls(
                ui,
                &mut self.pin_browser.selected_page,
                l.pins.len(),
                "Points",
            );
            for (i, pin) in l
                .pins
                .iter_mut()
                .enumerate()
                .skip(self.pin_browser.selected_page * MAX)
                .take(MAX)
            {
                ui.push_id(i, |ui| {
                    let title = if pin.caption.is_empty() {
                        "Untitled"
                    } else {
                        &pin.caption
                    };
                    let mut file=false;
                    let exact=(0..count).any(|k|{
                        let id=crate::live::function(p,k,count,s.live.focus);
                        file |= p.functions.get(id).map_or(k%p.modules.len()==pin.module,|f|f.module==pin.module);
                        Some(id)==pin.function && p.functions.get(id).is_some_and(|f|f.module==pin.module)
                    });
                    let kind=if exact {"Exact"}else if file {"File"}else {"Sector"};
                    CollapsingHeader::new((Icon::Tag.atom(),format!("{}   {} · {kind}", i + 1, title)))
                        .id_salt("point")
                        .show(ui, |ui| {
                            if let Some(fid)=pin.function && fid<p.functions.len() {
                                if s.live.focus==Some(fid) {
                                    if ui.button("Release dedicated strand").on_hover_text("Return this function to automatic strand assignment.").clicked(){s.live.focus=None;}
                                } else if !exact && ui.add(Icon::Pin.action("Give dedicated strand")).on_hover_text("Focus this function in the weave. Replaces any previous focus and changes the geometry.").clicked(){s.live.focus=Some(fid);}
                            }
                            if l.layout!=3 {picker(ui,"Side",&mut pin.side,&["Auto","Left","Right"]);
                            value_reset(ui,"Vertical %",&mut pin.offset,-40.0..=40.,0.);}
                            for (label, txt) in
                                [("Caption", &mut pin.caption), ("Detail", &mut pin.detail)]
                            {
                                if l.layout==3 || (label=="Detail" && l.layout!=0){continue;}
                                let lab = ui.label(label);
                                if ui
                                    .add(
                                        TextEdit::singleline(txt)
                                            .char_limit(160)
                                            .desired_width(f32::INFINITY),
                                    ).on_hover_text("Edit the text shown on the weave and in exported frames.")
                                    .labelled_by(lab.id)
                                    .changed()
                                {
                                    *txt = clean(txt);
                                }
                            }
                            ui.horizontal(|ui| {
                                if ui.add_enabled(i > 0, Button::new("Move up")).on_hover_text("Move this point earlier in the label order.").on_disabled_hover_text("Move this point earlier in the label order.").clicked() {
                                    swap = Some(i);
                                }
                                if ui.add(Icon::Trash.action("Remove point")).on_hover_text("Remove this point without changing the source code.").clicked() {
                                    remove = Some(i);
                                }
                            });
                        }).header_response.on_hover_text("Edit this label’s text, position and source mapping.");
                });
            }
            if let Some(i) = remove {
                l.pins.remove(i);
                if l.retained() == 0 {
                    l.clear();
                }
            }
            if let Some(i) = swap {
                l.pins.swap(i, i - 1);
            }
        }
    }
}
impl Browser {
    fn source_picker(
        &mut self,
        ui: &mut Ui,
        wf: &crate::activity::Workflow,
        l: &mut crate::finish::Labels,
        period: f64,
        frames: usize,
    ) {
        let first = l.retained() == 0;
        let p = &wf.profile;
        if p.recorded > 0 && p.local.paths.is_empty() {
            ui.label("Trace events are available in the Activity event inspector. Import code to label files and functions.");
            return;
        }
        if p.local.paths.is_empty() {
            ui.label("Reimport the source to browse more names. Saved points can still be edited.");
            return;
        }
        let b = self;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 4.;
            ui.spacing_mut().item_spacing.x = 5.;
            for (files, name) in [(false, "Functions"), (true, "Files")] {
                if ui
                    .choice(&mut b.files, files, (if files {Icon::File}else{Icon::Code}.atom(),name))
                    .on_hover_text("Choose whether to search functions or whole files.")
                    .changed()
                {
                    b.page = 0;
                    b.matches = None;
                }
            }
            if b.relink.is_none() && b.query.trim().is_empty() {
                ui.separator();
                for (all, name) in [(false, "Highlights"), (true, "All")] {
                    let hint = if all {
                        "Browse every source item."
                    } else {
                        "Top eight by entry points, connections and complexity. Omits unnamed callbacks."
                    };
                    if ui.choice(&mut b.all, all, (if all {Icon::Queue}else{Icon::Effects}.atom(),name)).on_hover_text(hint).changed() {
                        b.matches = None;
                        b.page = 0;
                    }
                }
            }
        });
        let label = ui.label("Filter by file or function");
        if ui
            .add(TextEdit::singleline(&mut b.query).desired_width(f32::INFINITY))
            .on_hover_text("Filter the available source items by name.")
            .labelled_by(label.id)
            .changed()
        {
            b.page = 0;
            b.matches = None;
        }
        // Filter once per edit, even during playback of large workspaces.
        let matches = b.matches.get_or_insert_with(|| {
            let q = b.query.trim().to_lowercase();
            let count = if b.files {
                p.local.paths.len()
            } else {
                p.local.symbols.len()
            };
            let mut ids: Vec<_> = (0..count)
                .filter(|&i| {
                    let Some(m) = (if b.files {
                        Some(i)
                    } else {
                        p.functions.get(i).map(|f| f.module)
                    }) else {
                        return false;
                    };
                    let Some(path) = p.local.paths.get(m) else {
                        return false;
                    };
                    m < p.modules.len()
                        && (q.is_empty()
                            || (!b.files && p.local.symbols[i].to_lowercase().contains(&q))
                            || path.to_lowercase().contains(&q))
                })
                .collect();
            if q.is_empty() && !b.all && b.relink.is_none() {
                highlights(p, b.files, &mut ids);
            }
            ids
        });
        if b.relink.is_none() && !matches.is_empty() {
            let selected: std::collections::HashSet<_> = l
                .pins
                .iter()
                .filter_map(|pin| {
                    if b.files {
                        pin.function.is_none().then_some(pin.module)
                    } else {
                        pin.function
                    }
                })
                .collect();
            let missing = matches.iter().filter(|id| !selected.contains(*id)).count();
            let fits = missing + l.retained() <= CAPACITY;
            let scope = if !b.query.trim().is_empty() {
                "Search across all names"
            } else if b.all {
                "All pages"
            } else {
                "Highlights only"
            };
            let total = l.pins.len() + missing;
            let groups = total.div_ceil(MAX);
            ui.small(format!(
                "{scope} · {} of {} selected",
                matches.len() - missing,
                matches.len()
            ));
            ui.small(format!(
                "Select all · {total} {} · {groups} {} · {:.3} s per group on average",
                if total == 1 { "point" } else { "points" },
                if groups == 1 { "group" } else { "groups" },
                period / groups as f64
            ));
            if fits && frames < groups {
                ui.colored_label(
                    AMBER,
                    "Too few frames to show every group. Increase duration or select fewer points.",
                );
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().button_padding.x = 4.;
                if ui
                    .add_enabled(fits && missing > 0, Icon::Select.action("Select all"))
                    .on_hover_text(
                        "Add all matching points across every page. Keep existing captions.",
                    )
                    .on_disabled_hover_text("All selected or selection exceeds the limit.")
                    .clicked()
                {
                    for &i in matches.iter().filter(|id| !selected.contains(*id)) {
                        let (m, f) = if b.files {
                            (i, None)
                        } else {
                            (p.functions[i].module, Some(i))
                        };
                        if let Some(pin) = Pin::generated(p, m, f) {
                            l.pins.push(pin);
                        }
                    }
                    l.source = wf.fingerprint;
                    l.enabled |= first;
                }
                if ui
                    .add_enabled(missing < matches.len(), Icon::Clear.action("Deselect all"))
                    .on_hover_text("Remove only the matching points across all pages.")
                    .clicked()
                {
                    let ids: std::collections::HashSet<_> = matches.iter().copied().collect();
                    l.pins.retain(|pin| match pin.function {
                        Some(i) => b.files || !ids.contains(&i),
                        None => !b.files || !ids.contains(&pin.module),
                    });
                    if l.retained() == 0 {
                        l.clear();
                    }
                }
            });
            if !fits {
                ui.small(format!("Filter to fit the {CAPACITY} point limit."));
            }
        }
        let pages = matches.len().div_ceil(MAX);
        let more = b.page + 1 < pages;
        let hits = matches.chunks(MAX).nth(b.page).unwrap_or_default();
        if hits.is_empty() {
            ui.label("No matches. Try All, Files or a different filter.");
        }
        for &i in hits {
            let (m, f, sym) = if b.files {
                (i, None, "")
            } else {
                let Some(func) = p.functions.get(i) else {
                    continue;
                };
                let Some(sym) = p.local.symbols.get(i) else {
                    continue;
                };
                (func.module, Some(i), sym.as_str())
            };
            let Some(path) = p.local.paths.get(m) else {
                continue;
            };
            if m >= p.modules.len() {
                continue;
            }
            let found = l
                .pins
                .iter()
                .any(|pin| pin.module == m && pin.function == f);
            let name = if f.is_some() {
                format!("{sym}  /  {path}")
            } else {
                path.clone()
            };
            if ui
                .add_enabled_ui(
                    if found {
                        b.relink.is_none()
                    } else {
                        l.retained() < CAPACITY || b.relink.is_some()
                    },
                    |ui| {
                        ui.add_sized(
                            [ui.available_width(), 31.],
                            if found {
                                Button::selectable(
                                    true,
                                    (Icon::Check.atom(), name, egui::Atom::grow()),
                                )
                            } else {
                                Button::selectable(false, (name, egui::Atom::grow()))
                            }
                            .truncate(),
                        )
                        .on_hover_text(path)
                    },
                )
                .inner
                .clicked()
            {
                if found {
                    l.pins.retain(|pin| pin.module != m || pin.function != f);
                    if l.retained() == 0 {
                        l.clear();
                    }
                    continue;
                }
                let Some(mut point) = Pin::generated(p, m, f) else {
                    continue;
                };
                if let Some(old) = b.relink.take() {
                    let Some(j) = l.unresolved.iter().position(|p| *p == old) else {
                        continue;
                    };
                    point.relink(l.unresolved.remove(j));
                    b.matches = None;
                    b.page = 0;
                    l.pins.push(point);
                    l.source = wf.fingerprint;
                    l.enabled |= first;
                    return;
                }
                l.pins.push(point);
                l.source = wf.fingerprint;
                l.enabled |= first;
            }
        }
        if pages < 2 {
            return;
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(b.page > 0, Icon::Back.action("Previous"))
                .on_hover_text("Show the preceding page of source matches.")
                .on_disabled_hover_text("Show the preceding page of source matches.")
                .clicked()
            {
                b.page -= 1;
            }
            ui.label(format!("{} of {pages}", b.page + 1));
            if ui
                .add_enabled(more, Icon::Next.action("Next"))
                .on_hover_text("Show the next page of source matches.")
                .on_disabled_hover_text("Show the next page of source matches.")
                .clicked()
            {
                b.page += 1;
            }
        });
    }
}

#[test]
fn bulk_labels_and_highlights() {
    use egui_kittest::{Harness, kittest::Queryable};
    let _lock = crate::gpu::test_adapter();
    let mut app = Studio::new().unwrap();
    let code = "fn main(){a();} fn a(){} fn b(){} fn callback(){} fn anonymous(){} fn c(){} fn d(){} fn e(){} fn f(){} fn g(){} fn h(){}";
    app.apply_workflow(crate::activity::from_buffer(code, "canvas.rs").unwrap());
    let mut h = Harness::builder()
        .with_size(vec2(540., 1700.))
        .with_context_setup(theme)
        .build_ui_state(|ui, app: &mut Studio| app.labels(ui), app);
    h.run();
    for (name, count) in [
        ("Select all", 8),
        ("All", 8),
        ("Select all", 11),
        ("Files", 11),
        ("Select all", 12),
        ("Deselect all", 11),
        ("Functions", 11),
        ("Deselect all", 0),
    ] {
        if name == "All" {
            h.get_by_label("Highlights only · 8 of 8 selected");
            h.state_mut().scene.finish.labels.enabled = false;
        }
        h.get_by_label(name).click();
        h.run();
        if name == "All" {
            h.get_by_label("All pages · 8 of 11 selected");
        }
        if count > 8 {
            assert!(!h.state().scene.finish.labels.enabled);
        }
        let pins = &h.state().scene.finish.labels.pins;
        assert_eq!(pins.len(), count, "{name}");
        if count == 8 {
            assert_eq!(pins[0].caption, "main");
            assert!(
                pins.iter()
                    .all(|pin| !matches!(pin.caption.as_str(), "callback" | "anonymous"))
            );
        }
    }
}
#[test]
fn editing_finish_in_preview() {
    use egui_kittest::{Harness, kittest::Queryable};
    let _lock = crate::gpu::test_adapter();
    let mut app = Studio::new().unwrap();
    app.apply_workflow(
        crate::activity::from_buffer(
            "fn main(){ draw(); }
fn draw(){}",
            "canvas.rs",
        )
        .unwrap(),
    );
    let mut h = Harness::builder()
        .with_max_steps(10)
        .with_size(vec2(1320., 810.))
        .with_context_setup(theme)
        .with_accessibility_check(true)
        .wgpu()
        .build_ui_state(|ui, app: &mut Studio| app.paint(ui), app);
    h.run();
    for name in [
        "Effects",
        "VHS",
        "Anamorphic",
        "Labels",
        "draw · line 2  /  canvas.rs",
    ] {
        h.get_by_label(name).click();
        h.run();
        if name == "Anamorphic" {
            let before = h.state().scene.finish.fx.clone();
            h.get_by_label("Bypass VHS").click();
            h.run();
            assert_eq!(h.state().scene.finish.fx.weights[5], 0.);
            h.get_by_label("Restore VHS").click();
            h.run();
            assert_eq!(h.state().scene.finish.fx, before);
            h.get_by_label("Lock Mix").click();
            h.run();
            h.get_by_label("Randomise effects").click();
            h.run();
            let rolled = &h.state().scene.finish.fx;
            assert_eq!(rolled.mix, before.mix);
            assert_ne!(rolled.levels, before.levels);
            h.get_by_label("Undo").click();
            h.run();
            assert_eq!(h.state().scene.finish.fx, before);
            h.get_by_label("Unlock Mix").click();
            h.run();
        }
        if matches!(name, "Anamorphic" | "draw · line 2  /  canvas.rs")
            && let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES")
        {
            let im = h.render().unwrap();
            image::save_buffer(
                PathBuf::from(dir).join(format!("tab{}.png", h.state().page as usize)),
                &im,
                1320,
                810,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    assert!(h.state().scene.finish.fx.enabled);
    assert_eq!(
        h.state()
            .scene
            .finish
            .fx
            .weights
            .iter()
            .filter(|v| **v > 0.)
            .count(),
        2
    );
    let l = &h.state().scene.finish.labels;
    assert!(l.enabled);
    assert_eq!(l.pins[0].caption, "draw");
    h.get_by_label("Style").click();
    h.run();
    h.get_by_label("Follow animation").click();
    h.run();
    assert!(h.state().scene.finish.labels.follow);
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let im = h.render().unwrap();
        image::save_buffer(
            PathBuf::from(dir).join("follow.png"),
            &im,
            1320,
            810,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    h.get_by_label("Undo").click();
    h.run();
    assert!(!h.state().scene.finish.labels.follow);
    h.get_by_label("Undo").click();
    h.run();
    assert!(h.state().scene.finish.labels.pins.is_empty());
}

#[test]
fn startup_and_both_edit_orders() {
    let mut app = Studio::new().unwrap();
    assert!(app.prefs.random_start);
    let master = Scene::default();
    app.start_shape(187);
    let first = app.scene.clone();
    for seed in 1..=32 {
        app.start_shape(seed);
        let s = &app.scene;
        s.validate().unwrap();
        assert!(!app.dirty());
        assert_ne!(first, s.clone());
        assert_eq!(s.palette, master.palette);
        assert_eq!(s.camera, master.camera);
        assert_eq!(s.finish, master.finish);
        assert_eq!(s.speed, master.speed);
        assert!(!s.auto_detail);
    }
    app.scene.workflow.stream_labels[0] = "Review".into();
    app.scene.workflow.lanes[0] = 2.9;
    app.scene.workflow.weights[5] = 1.8;
    app.scene.workflow.remember_weights(&master.workflow);
    app.scene.sections = 17;
    app.scene.filaments = 156;
    app.scene.visual.auto_frame = false;
    app.scene.visual.framing_edited = true;
    app.scene.finish.fx.enabled = true;
    app.scene.camera.sweep = 27.;
    app.scene.palette[2] = [125, 63, 184];
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("sample.rs"), "fn draw(){}").unwrap();
    let w = crate::activity::scan(dir.path()).unwrap();
    let before = app.scene.clone();
    app.apply_workflow(w.clone());
    assert_eq!(app.scene.counts(), (17, 156));
    assert_eq!(app.scene.visual, before.visual);
    assert_eq!(app.scene.knots, before.knots);
    assert_eq!(app.scene.camera, before.camera);
    assert_eq!(app.scene.finish, before.finish);
    assert_eq!(app.scene.palette, before.palette);
    app.scene.twist = 11;
    app.scene.sections = 9;
    app.refresh = true;
    app.apply_workflow(w);
    assert_eq!(app.scene.counts(), (9, 156));
    assert_eq!(app.scene.twist, 11);
    assert_eq!(app.scene.workflow.stream_labels[0], "Review");
    assert_eq!(app.scene.workflow.lanes[0], 2.9);
    assert_eq!(app.scene.workflow.weights[5], 1.8);
    assert_eq!(*ORIGINAL, master);
}
