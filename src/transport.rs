use super::*;

// Only phase, ramp, frame count and direction determine a timeline marker.
// Retain one bounded list per visible row, even for very dense imported tracks.
#[derive(Clone, Default)]
struct MarkerFrames {
    timing: (f32, u32, bool),
    entries: Vec<(f64, u32)>,
}

impl MarkerFrames {
    fn update(
        &mut self,
        a: &crate::animate::Animation,
        n: u32,
        reverse: bool,
        keys: &[[f64; 2]],
        stride: usize,
    ) {
        let timing = (a.ramp, n, reverse);
        if timing != self.timing {
            self.entries.clear();
            self.timing = timing;
        }
        self.entries
            .resize(keys.len().div_ceil(stride), (f64::NAN, 0));
        for (slot, key) in self.entries.iter_mut().zip(keys.iter().step_by(stride)) {
            if slot.0 != key[0] {
                *slot = (key[0], a.key_frames(key[0], n, reverse).1);
            }
        }
    }
}

#[test]
fn marker_frame_invalidation() {
    let mut cache = MarkerFrames::default();
    let mut animation = crate::animate::Animation::default();
    let mut keys: Vec<_> = (0..1024).map(|i| [i as f64 / 1024., 0.]).collect();
    for (n, ramp, reverse, stride) in [
        (90, 0., false, 2),
        (90, 0.5, false, 2),
        (90, 0.5, true, 2),
        (240, 0.5, true, 2),
        (240, 0.5, true, 3),
        (240, 0.5, true, 3),
    ] {
        animation.ramp = ramp;
        keys[3][0] += 0.0001;
        cache.update(&animation, n, reverse, &keys, stride);
        assert_eq!(
            cache.entries,
            keys.iter()
                .step_by(stride)
                .map(|k| (k[0], animation.key_frames(k[0], n, reverse).1))
                .collect::<Vec<_>>()
        );
    }
}

#[derive(Clone, Copy)]
enum Transport {
    Restart,
    Previous,
    Next,
    Play,
    Pause,
    Stop,
}

impl Transport {
    fn clicked(self, ui: &mut Ui, key: &str) -> bool {
        let (label, tip) = match self {
            Self::Previous => ("Previous frame", "Previous frame"),
            Self::Next => ("Next frame", "Next frame"),
            Self::Play => ("Play", "Play"),
            Self::Pause => ("Pause", "Pause"),
            Self::Restart => ("Restart", "Return to the start without changing playback"),
            Self::Stop => ("Stop", "Stop and return to the first frame"),
        };
        let size = if matches!(self, Self::Play | Self::Pause) {
            40.
        } else {
            36.
        };
        let response = ui.allocate_response(Vec2::splat(size), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
        let style = ui.style().interact(&response);
        let primary = matches!(self, Self::Play | Self::Pause);
        let fg = match (primary, response.hovered()) {
            (true, true) => Color32::WHITE,
            (true, false) | (false, true) => MINT,
            _ => style.fg_stroke.color,
        };
        let p = ui.painter();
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
            Self::Previous | Self::Next => {
                let dir = if matches!(self, Self::Next) { 1. } else { -1. };
                p.add(Shape::line(
                    vec![
                        center + vec2(-3. * dir, -6.),
                        center + vec2(3. * dir, 0.),
                        center + vec2(-3. * dir, 6.),
                    ],
                    Stroke::new(2., fg),
                ));
            }
            Self::Restart => {
                bar(-6., 2., 14.);
                triangle(7., -4.);
            }
        }
        response
            .on_hover_text(if key.is_empty() {
                tip.to_owned()
            } else {
                format!("{tip}   ·   {key}")
            })
            .clicked()
    }
}

fn frame_at_fraction(u: f64, n: u32) -> u32 {
    (u.clamp(0., 1.) * f64::from(n - 1)).round() as u32
}
fn frame_fraction(f: u32, n: u32) -> f32 {
    (f64::from(f) / f64::from((n - 1).max(1))) as f32
}

#[derive(Default)]
pub(super) struct RotationPlot {
    source: Option<Scene>,
    angles: Vec<[f32; 4]>,
}
// Camera, lighting and UI adjustments do not change the rotation plot.
// Reactive curves additionally depend on the workflow and its timing.
fn same_rotation(a: &Scene, b: &Scene) -> bool {
    a.count() == b.count()
        && a.reverse == b.reverse
        && a.animation.ramp == b.animation.ramp
        && a.animation.pilot == b.animation.pilot
        && a.animation.react == b.animation.react
        && a.rotation == b.rotation
        && a.auto_motion == b.auto_motion
        && a.auto_cycles == b.auto_cycles
        && a.seed == b.seed
        && a.mute_motion == b.mute_motion
        && a.orbits == b.orbits
        && a.swings == b.swings
        && (a.animation.react == 0.
            || (a.mode == b.mode
                && a.cycles == b.cycles
                && Arc::ptr_eq(&a.workflow.profile, &b.workflow.profile)
                && a.workflow == b.workflow))
}
impl RotationPlot {
    fn sample(&mut self, scene: &Scene, phases: &[f64]) -> &[[f32; 4]] {
        // The sample grid is determined by scene timing and sample count.
        // Avoid scanning the activity stream on every playback repaint.
        if self.angles.len() != phases.len()
            || self
                .source
                .as_ref()
                .is_none_or(|old| !same_rotation(old, scene))
        {
            self.source = Some(scene.clone());
            self.angles.clear();
            self.angles.extend(phases.iter().map(|&phase| {
                if scene.animation.react > 0. || scene.animation.pilot > 0. {
                    crate::animate::evaluate(scene, phase).movement(phase).0
                } else {
                    scene.movement(phase).0
                }
            }));
        }
        &self.angles
    }
}

#[test]
fn frame_domain_and_plot_match_output() {
    for n in [1, 2, 3, 30, 1080, 100_000] {
        for f in [0, n / 2, n - 1] {
            assert_eq!(frame_at_fraction(frame_fraction(f, n).into(), n), f);
        }
        assert_eq!(frame_at_fraction(1., n), n - 1);
    }
    let mut s = Scene::default();
    s.set_rate("60000/1001").unwrap();
    s.seconds = 3;
    assert_eq!(timecode(s.period()), "00:03.003");
    let mut changed = s.clone();
    changed.camera.view[2] = 2.;
    assert!(same_rotation(&s, &changed));
    changed.seed = changed.seed.wrapping_add(1);
    assert!(!same_rotation(&s, &changed));
    let mut plot = RotationPlot::default();
    let phases = [0., 0.1, 0.45, 0.66];
    for (pilot, react) in [(0., 0.), (0.9, 0.), (0., 1.), (0.8, 0.8)] {
        s.animation.pilot = pilot;
        s.animation.react = react;
        let expected = phases.map(|phase| crate::animate::evaluate(&s, phase).movement(phase).0);
        assert_eq!(plot.sample(&s, &phases), expected);
        assert_eq!(plot.sample(&s, &phases), expected);
    }
}
fn timecode(t: f64) -> String {
    let ms = (t * 1000.).round() as u64;
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}
fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim();
    let v = if let Some((m, s)) = s.split_once(':') {
        let seconds = s.parse::<f64>().ok()?;
        if !(0.0..60.0).contains(&seconds) {
            return None;
        }
        m.parse::<u32>().ok()? as f64 * 60. + seconds
    } else {
        s.parse().ok()?
    };
    (v.is_finite() && v >= 0.).then_some(v)
}

#[test]
fn time_entry() {
    assert_eq!(timecode(59.9999), "01:00.000");
    assert_eq!(parse_time("02:12.125"), Some(132.125));
    assert_eq!(parse_time("132.125"), Some(132.125));
    assert_eq!(parse_time("00:60"), None);
    assert_eq!(parse_time("NaN"), None);
}

impl Studio {
    pub(super) fn toggle_playback(&mut self) {
        if !self.playing && !self.looping && self.frame() + 1 >= self.scene.count() {
            self.time = 0.;
        }
        self.playing = !self.playing;
        self.last = None;
    }
    pub(super) fn status_issues(&self) -> [(&'static str, Option<String>); 3] {
        [
            ("Output", self.scene.video_ready().err()),
            ("Frame rate", self.rate_error.clone()),
            ("Preview", self.preview_error.clone()),
        ]
    }
    // Plot the same source phases used by the renderer. A project without keys
    // shows its procedural rotations instead of synthetic keyframe markers.
    pub(super) fn curves(&mut self, ui: &mut Ui) {
        let s = self.desk.with_draft(self.render_scene());
        let tracks = &s.animation.tracks;
        let n = s.count();
        let channel = self.desk.current_channel();
        let start = tracks
            .iter()
            .position(|t| t.channel == channel)
            .unwrap_or(0)
            / 3
            * 3;
        let rows = if tracks.is_empty() {
            3
        } else {
            (tracks.len() - start).min(3)
        };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 108.), Sense::hover());
        let x = r.left() + (r.width() * 0.24).min(164.);
        let bounds = Rect::from_min_max(pos2(x, r.top()), r.max);
        let seek = ui.interact(
            bounds,
            ui.scope_id().with("curve-seek"),
            Sense::click_and_drag(),
        );
        seek.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Seek on curves"));
        if (seek.clicked() || seek.dragged())
            && let Some(p) = seek.interact_pointer_pos()
        {
            self.seek_frame(frame_at_fraction(f64::from((p.x - x) / bounds.width()), n));
        } else if seek.has_focus()
            && ui.input(|i| i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::ArrowLeft))
        {
            self.seek_frame(self.frame().saturating_add_signed(
                if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
                    1
                } else {
                    -1
                },
            ));
        }
        seek.on_hover_cursor(CursorIcon::ResizeHorizontal)
            .on_hover_text("Scrub the animation. Use the arrow keys for individual frames.");
        let p = ui.painter_at(r);
        p.rect_filled(bounds, 0., Color32::from_gray(26));
        let tick = Color32::from_gray(56);
        let font = TextStyle::Small.resolve(ui.style());
        let label = |v: f64| {
            let seconds = format!("{v:.3}");
            format!("{}s", seconds.trim_end_matches('0').trim_end_matches('.'))
        };
        let last_time = f64::from(n - 1) / s.rate();
        let spacing = (p
            .layout_no_wrap(label(last_time), font.clone(), MUTED)
            .size()
            .x
            + 32.)
            .max(76.);
        let ticks = ((bounds.width() / spacing).floor().clamp(1., 6.) as u32).min(n - 1);
        for j in 0..=ticks {
            // Keep whole-second divisions for a standard loop. The final tick
            // is the last selectable frame, never the wrapped first frame.
            let f = if j == ticks {
                n - 1
            } else {
                (j * n + ticks / 2) / ticks
            };
            let x = x + bounds.width() * frame_fraction(f, n);
            p.vline(x, r.y_range(), Stroke::new(1., tick));
            let (align, offset) = if j == ticks && j != 0 {
                (Align2::RIGHT_CENTER, -4.)
            } else if j == 0 {
                (Align2::LEFT_CENTER, 4.)
            } else {
                (Align2::CENTER_CENTER, 0.)
            };
            p.text(
                pos2(x + offset, r.top() + 10.),
                align,
                label(f64::from(f) / s.rate()),
                font.clone(),
                MUTED,
            );
        }
        let key_area = Rect::from_min_max(r.min, pos2(x - 3., r.top() + 22.));
        if ui
            .put(
                key_area,
                Button::new((
                    Icon::Keyframe.atom(),
                    if tracks.is_empty() {
                        "Rotation"
                    } else {
                        "Keyframes"
                    },
                ))
                .frame(false),
            )
            .on_hover_text("Open Animate to add or edit tracks")
            .clicked()
        {
            self.navigate(Page::Animate);
        }
        let step = (r.height() - 22.) / rows as f32;
        let samples = (bounds.width() / 3.).clamp(96., 512.) as usize;
        let phases: Vec<_> = (0..=samples)
            .map(|j| s.phase_fraction(f64::from(n - 1) * j as f64 / samples as f64))
            .collect();
        let mut open_channel = None;
        let planes = if tracks.is_empty() {
            self.rotation_plot.sample(&s, &phases)
        } else {
            &[]
        };
        for i in 0..rows {
            let color = [
                MINT,
                Color32::from_rgb(134, 182, 238),
                Color32::from_rgb(191, 167, 246),
            ][i];
            let tr = tracks.get(start + i);
            let ch = tr.map_or(26 + i, |t| t.channel);
            let name = if tr.is_none() {
                ["XW plane", "YZ plane", "ZW plane"][i].to_owned()
            } else {
                crate::animate::param(&s, ch).0
            };
            let top = r.top() + 22. + i as f32 * step;
            p.hline(r.x_range(), top, Stroke::new(1., tick));
            let row = Rect::from_min_max(pos2(r.left(), top), pos2(x - 2., top + step));
            let action = ui.put(
                row,
                Button::new(RichText::new(&name).color(color).small())
                    .truncate()
                    .frame(false),
            );
            if action
                .on_hover_text(format!("Edit {name} in Animate"))
                .clicked()
            {
                open_channel = Some(ch);
            }
            let values: Vec<_> = phases
                .iter()
                .enumerate()
                .map(|(j, &phase)| {
                    if let Some(t) = tr {
                        t.sample(phase)
                    } else {
                        planes[j][i] as f64
                    }
                })
                .collect();
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for &v in values
                .iter()
                .chain(tr.into_iter().flat_map(|t| t.keys.iter().map(|k| &k[1])))
            {
                lo = lo.min(v);
                hi = hi.max(v);
            }
            let point = |u: f32, v: f64| {
                pos2(
                    x + u * bounds.width(),
                    top + step / 2.
                        - if hi > lo {
                            ((v - lo) / (hi - lo) - 0.5) as f32 * (step - 10.)
                        } else {
                            0.
                        },
                )
            };
            let points = values
                .iter()
                .enumerate()
                .map(|(j, &v)| point(j as f32 / samples as f32, v))
                .collect();
            p.add(Shape::line(points, Stroke::new(1.3, color)));
            if let Some(t) = tr {
                let stride = t.keys.len().div_ceil(samples).max(1);
                let id = ui.scope_id().with(("curve-markers", i));
                let mut frames = ui
                    .data_mut(|d| d.remove_temp::<MarkerFrames>(id))
                    .unwrap_or_default();
                frames.update(&s.animation, n, s.reverse, &t.keys, stride);
                for (&[_, v], &(_, f)) in t.keys.iter().step_by(stride).zip(&frames.entries) {
                    let c = point(frame_fraction(f, n), v);
                    let d = vec2(4., 0.);
                    let h = vec2(0., 4.);
                    p.add(Shape::convex_polygon(
                        vec![c - d, c - h, c + d, c + h],
                        color,
                        Stroke::NONE,
                    ));
                }
                ui.data_mut(|d| d.insert_temp(id, frames));
            }
        }
        if let Some(ch) = open_channel {
            self.open_curve(ch);
        }
        let head = x + bounds.width() * frame_fraction(self.frame(), n);
        p.vline(head, r.y_range(), Stroke::new(1.5, AMBER));
    }
    pub(super) fn transport(&mut self, ui: &mut Ui) {
        if self.take.is_some() {
            self.take_transport(ui);
            return;
        }
        self.transport_rows(ui, !self.prefs.hidden.timeline, !self.prefs.hidden.playback);
    }
    pub(super) fn transport_rows(&mut self, ui: &mut Ui, timeline: bool, playback: bool) {
        ui.spacing_mut().item_spacing = vec2(6., 4.);
        ui.spacing_mut().button_padding = vec2(6., 4.);
        if timeline {
            ui.horizontal(|ui| {
                let mut t = self.frame() as f64 / self.scene.rate();
                let time = ui.number(
                    DragValue::new(&mut t)
                        .range(0.0..=self.scene.period())
                        .speed(1. / self.scene.rate())
                        .fixed_decimals(3)
                        .custom_formatter(|v, _| timecode(v))
                        .custom_parser(parse_time),
                );
                let ticks = wheel::steps(ui, &time, false);
                if ticks != 0. {
                    self.seek_frame((self.frame() as f64 + ticks).max(0.) as u32);
                }
                time.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, "Time"));
                if time
                    .on_hover_text("Go to time · enter seconds or minutes:seconds")
                    .changed()
                {
                    self.seek_frame((t * self.scene.rate()).round() as u32);
                }
                let mut f = self.frame();
                let duration = timecode(self.scene.period());
                let end = ui.painter().layout_no_wrap(
                    duration,
                    TextStyle::Monospace.resolve(ui.style()),
                    MUTED,
                );
                ui.spacing_mut().slider_width = ui.available_width() - end.size().x - 8.;
                ui.visuals_mut().selection.bg_fill = MINT;
                let timeline = ui.slide(&mut f, 0..=self.scene.count() - 1, |slider| {
                    slider.show_value(false).trailing_fill(true)
                });
                timeline.widget_info(|| WidgetInfo::labeled(Role::Slider, true, "Timeline"));
                if timeline
                    .on_hover_text("Timeline · drag to seek or scroll by frame")
                    .changed()
                {
                    self.seek_frame(f);
                }
                let (rect, _) = ui.allocate_exact_size(end.size(), Sense::hover());
                ui.painter().galley(rect.min, end, MUTED);
            });
        }
        if !playback {
            return;
        }
        ui.horizontal(|ui| {
            // The speed readout shortens before the playback controls move off centre.
            let wing = (ui.available_width() - (4. * 36. + 40. + 6. * ui.spacing().item_spacing.x)) / 2.;
            ui.allocate_ui_with_layout(
                vec2(wing, 40.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(wing);
                    let mut frame = self.frame();
                    let cap = ui.label("Frame");
                    if ui
                        .dial(&mut frame,0..=self.scene.count()-1,1.)
                        .labelled_by(cap.id)
                        .on_hover_text(format!("{} frames · starts at zero", self.scene.count()))
                        .changed()
                    {
                        self.seek_frame(frame);
                    }
                },
            );

            if Transport::Restart.clicked(ui, "") {
                self.time = 0.;
                self.last = None;
            }
            if Transport::Previous.clicked(ui, self.prefs.keys.name(2)) {
                self.seek_frame(self.frame().saturating_sub(1));
            }
            if (if self.playing {
                Transport::Pause
            } else {
                Transport::Play
            })
            .clicked(ui, self.prefs.keys.name(0))
            {
                self.toggle_playback();
            }
            if Transport::Next.clicked(ui, self.prefs.keys.name(3)) {
                self.seek_frame(self.frame() + 1);
            }
            if Transport::Stop.clicked(ui, self.prefs.keys.name(1)) {
                self.seek_frame(0);
            }
            ui.horizontal(|ui| {
                let label = ui.painter().layout_no_wrap(
                    "Loop".into(),
                    TextStyle::Button.resolve(ui.style()),
                    MUTED,
                );
                let space = ui.available_width()
                    - label.size().x
                    - ui.spacing().icon_width
                    - ui.spacing().icon_spacing
                    - ui.spacing().item_spacing.x;
                let speed_width = if ui.text_style_height(&TextStyle::Button) > 16. {
                    131.
                } else {
                    109.
                };
                ui.add_space((space - speed_width - 1.).max(0.));
                let speed=ComboBox::from_id_salt("preview_rate")
                    .width(speed_width.min(space).max(72.))
                    .selected_text(if space < speed_width {format!("{}×",self.preview_rate)} else {format!("Preview {}×", self.preview_rate)})
                    .show_ui(ui, |ui| {
                        ui.strong("Preview only"); ui.small("Recording and export use the Output frame rate.");
                        for speed in [0.25, 0.5, 1., 1.5, 2.] {
                            ui.choice(&mut self.preview_rate, speed, format!("{speed}×")).on_hover_text("Set the preview playback rate without changing the exported movie.");
                        }
                    })
                    .response
                    .on_hover_text("Preview speed · recording and export stay at normal speed");
                ui.ctx().accesskit_node_builder(speed.id,|node|node.set_description("Preview only. Export timing is unchanged."));
                ui.checkbox(&mut self.looping, "Loop").on_hover_text("Restart playback at the beginning when the preview reaches the end.");
            });
        });
    }
    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().button_padding = vec2(5., 3.);
        if let Some(j) = &self.job {
            ui.horizontal(|ui| {
                let stopping = j.cancel.load(Ordering::Relaxed);
                ui.label(if stopping { "Cancelling…" } else { j.label });
                if j.total > 0 {
                    let done = j.progress.load(Ordering::Relaxed);
                    ui.add(
                        ProgressBar::new(done as f32 / j.total as f32)
                            .desired_width((ui.available_width() - 100.).max(70.))
                            .text(format!("{done} / {}", j.total)),
                    );
                } else {
                    ui.spinner();
                }
                if j.cancellable
                    && !stopping
                    && ui
                        .button("Cancel")
                        .on_hover_text("Request cancellation of the current operation.")
                        .clicked()
                {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            });
        } else {
            ui.horizontal(|ui| {
                if ui.add(Icon::Info.action("Status")).on_hover_text("Read the full status message, preview and output warnings, and last saved location.").clicked() {
                    self.details_open = true;
                }
                if let Some(p) = &self.saved
                    && ui.add(Icon::Folder.action("Open folder")).on_hover_text("Show the most recently saved file’s folder in Windows Explorer.").clicked()
                {
                    let dir = if p.is_dir() {
                        Some(p.as_path())
                    } else {
                        p.parent()
                    };
                    if let Some(dir) = dir {
                        let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
                    }
                }
                let issue = self.status_issues().into_iter().find_map(|(_,w)|w);
                let col = if issue.is_some() || self.error {
                    AMBER
                } else {
                    MUTED
                };
                let msg = if self.error{&self.note}else{issue.as_ref().unwrap_or(&self.note)};
                let short=if ui.available_width()<330. && msg.chars().count()>38{
                if self.error && msg.starts_with("Export failed"){"Export failed · Open Status"}else if self.error && msg.starts_with("Save failed"){"Save failed · Open Status"}else if self.error{"Error · Open Status for details"}else if self.rate_error.is_some(){"Fix frame rate in Output"}else if self.stale_import(){"Review import in Activity"}else if issue.is_some(){"Open Status for details"}else if self.saved.is_some() && msg.starts_with("Saved ") && msg.contains(['\\','/']){"Saved · See Status for path"}else{msg.as_str()}
                }else{msg.as_str()};
                let s=&self.render_scene();
                let info=format!("{} × {}    ·    {} fps    ·    {:.3} s",s.width,s.height,s.rate_name(),s.period()*f64::from(s.repeats));
                let galley=ui.painter().layout_no_wrap(info,TextStyle::Small.resolve(ui.style()),MUTED);
                let w=galley.size().x;
                let space=ui.available_width();
                let details=space>w+240.;
                let label_width=if details{space-w-ui.spacing().item_spacing.x-2.}else{space};
                ui.allocate_ui_with_layout(vec2(label_width,24.),Layout::left_to_right(Align::Center),|ui|{
                    ui.set_width(label_width);
                    ui.add(Label::new(RichText::new(short).color(col)).truncate()).on_hover_text(msg);
                });
                if details{ui.label(galley).on_hover_text("Output size, applied frame rate and total movie duration.");}
            });
        }
    }
}
