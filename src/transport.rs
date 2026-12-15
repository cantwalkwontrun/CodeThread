use super::*;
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
        let bg = if primary {
            if response.hovered() {
                Color32::from_rgb(129, 250, 221)
            } else {
                MINT
            }
        } else if response.hovered() {
            style.weak_bg_fill
        } else {
            Color32::TRANSPARENT
        };
        let fg = if primary { INK } else { style.fg_stroke.color };
        let p = ui.painter();
        p.rect_filled(response.rect, 20., bg);
        if response.has_focus() {
            p.rect_stroke(
                response.rect.expand(2.),
                22.,
                Stroke::new(1., MINT),
                StrokeKind::Outside,
            );
        }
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
    pub(super) fn transport(&mut self, ui: &mut Ui) {
        if self.take.is_some() {
            self.take_transport(ui);
            return;
        }
        ui.spacing_mut().item_spacing = vec2(6., 4.);
        ui.spacing_mut().button_padding = vec2(6., 4.);
        ui.horizontal(|ui| {
            let mut t = self.frame() as f64 / self.scene.rate();
            let time = ui.add(
                DragValue::new(&mut t)
                    .range(0.0..=self.scene.period())
                    .speed(1. / self.scene.rate())
                    .fixed_decimals(3)
                    .custom_formatter(|v, _| timecode(v))
                    .custom_parser(parse_time),
            );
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
            let timeline = ui.add(
                Slider::new(&mut f, 0..=self.scene.count() - 1)
                    .show_value(false)
                    .trailing_fill(true),
            );
            timeline.widget_info(|| WidgetInfo::labeled(Role::Slider, true, "Timeline"));
            if timeline.on_hover_text("Timeline · drag to seek").changed() {
                self.seek_frame(f);
            }
            let (rect, _) = ui.allocate_exact_size(end.size(), Sense::hover());
            ui.painter().galley(rect.min, end, MUTED);
        });
        ui.horizontal(|ui| {
            let wing = ((ui.available_width() - (4. * 36. + 40. + 6. * 6.)) / 2.)
                .min((ui.available_width() - 420.).max(94.));
            ui.allocate_ui_with_layout(
                vec2(wing, 40.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(wing);
                    let mut frame = self.frame();
                    let cap = ui.label("Frame");
                    if ui
                        .add(DragValue::new(&mut frame).range(0..=self.scene.count() - 1))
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
                ComboBox::from_id_salt("preview_rate")
                    .width(speed_width.min(space).max(72.))
                    .selected_text(format!("Preview {}×", self.preview_rate))
                    .show_ui(ui, |ui| {
                        ui.label("Preview speed");
                        for speed in [0.25, 0.5, 1., 1.5, 2.] {
                            ui.selectable_value(&mut self.preview_rate, speed, format!("{speed}×")).on_hover_text("Set the preview playback rate without changing the exported movie.");
                        }
                    })
                    .response
                    .on_hover_text("Preview speed · recording and export stay at normal speed");
                ui.checkbox(&mut self.looping, "Loop").on_hover_text("Restart playback at the beginning when the preview reaches the end.");
            });
        });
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
                if ui.button("Status").on_hover_text("Read the full status message, preview and output warnings, and last saved location.").clicked() {
                    self.details_open = true;
                }
                if let Some(p) = &self.saved
                    && ui.button("Open folder").on_hover_text("Show the most recently saved file’s folder in Windows Explorer.").clicked()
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
                let msg = issue.as_ref().unwrap_or(&self.note);
                ui.add(Label::new(RichText::new(msg).color(col)).truncate())
                    .on_hover_text(msg);
            });
        }
    }
}
