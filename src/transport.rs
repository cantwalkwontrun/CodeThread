use super::*;
#[derive(Clone, Copy)]
enum Transport {
    Restart,
    Play,
    Pause,
    Stop,
}

impl Transport {
    fn clicked(self, ui: &mut Ui) -> bool {
        let (label, tip) = match self {
            Self::Play => ("Play", "Play"),
            Self::Pause => ("Pause", "Pause"),
            Self::Restart => ("Restart", "Return to the start without changing playback"),
            Self::Stop => ("Stop", "Stop and return to the first frame"),
        };
        let response = ui.allocate_response(vec2(42., 32.), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
        let style = ui.style().interact(&response);
        let primary = matches!(self, Self::Play | Self::Pause);
        let bg = if primary {
            if response.hovered() {
                Color32::from_rgb(129, 250, 221)
            } else {
                MINT
            }
        } else {
            style.weak_bg_fill
        };
        let fg = if primary { INK } else { style.fg_stroke.color };
        let p = ui.painter();
        p.rect_filled(response.rect, 6., bg);
        if response.has_focus() {
            p.rect_stroke(
                response.rect.expand(2.),
                7.,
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
            Self::Restart => {
                bar(-6., 2., 14.);
                triangle(7., -4.);
            }
        }
        response.on_hover_text(tip).clicked()
    }
}

impl Studio {
    pub(super) fn toggle_playback(&mut self) {
        if !self.playing && !self.looping && self.frame() + 1 >= self.scene.count() {
            self.time = 0.;
        }
        self.playing = !self.playing;
        self.last = None;
    }
    pub(super) fn transport(&mut self, ui: &mut Ui) {
        if self.take.is_some() {
            self.take_transport(ui);
            return;
        }
        ui.spacing_mut().item_spacing = vec2(6., 4.);
        ui.spacing_mut().button_padding = vec2(6., 4.);
        ui.horizontal(|ui| {
            if Transport::Restart.clicked(ui) {
                self.time = 0.;
            }
            if (if self.playing {
                Transport::Pause
            } else {
                Transport::Play
            })
            .clicked(ui)
            {
                self.toggle_playback();
            }
            if Transport::Stop.clicked(ui) {
                self.playing = false;
                self.time = 0.;
                self.last = None;
            }
            ui.checkbox(&mut self.looping, "Loop");
            let mut f = self.frame();
            ui.spacing_mut().slider_width = (ui.available_width() - 6.).max(80.);
            if ui
                .add(Slider::new(&mut f, 0..=self.scene.count() - 1).show_value(false))
                .on_hover_text("Timeline")
                .changed()
            {
                self.seek_frame(f);
            }
        });
        ui.horizontal(|ui| {
            let n = self.scene.count();
            let mut frame = self.frame();
            if ui
                .button("−1")
                .on_hover_text(format!("Previous frame · {}", self.prefs.keys.name(2)))
                .clicked()
            {
                self.seek_frame(frame.saturating_sub(1));
            }
            let cap = ui.label("Frame");
            if ui
                .add(DragValue::new(&mut frame).range(0..=n - 1))
                .labelled_by(cap.id)
                .changed()
            {
                self.seek_frame(frame);
            }
            if ui
                .button("+1")
                .on_hover_text(format!("Next frame · {}", self.prefs.keys.name(3)))
                .clicked()
            {
                self.seek_frame(frame + 1);
            }
            let l = ui.label("Time");
            let mut t = self.time;
            if ui
                .add(
                    DragValue::new(&mut t)
                        .range(0.0..=self.scene.period())
                        .speed(0.01)
                        .fixed_decimals(3)
                        .suffix(" s"),
                )
                .labelled_by(l.id)
                .changed()
            {
                self.seek_frame((t * self.scene.rate()).round() as u32);
            }
            ui.label(format!("/ {:.3} s", self.scene.period()));
            if ui.available_width() > 145. {
                ui.label(format!("{} frames", n));
            }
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
                if j.cancellable && !stopping && ui.button("Cancel").clicked() {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            });
        } else {
            ui.horizontal(|ui| {
                if ui.button("Details").clicked() {
                    self.details_open = true;
                }
                if let Some(p) = &self.saved
                    && ui.button("Open folder").clicked()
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
                let issue = self
                    .scene
                    .video_ready()
                    .err()
                    .or_else(|| self.rate_error.clone())
                    .or_else(|| self.preview_error.clone());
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
