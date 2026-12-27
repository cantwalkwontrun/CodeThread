use super::*;
use crate::camera::{Camera, Key as CameraKey};

/// Logarithmic interpolation makes a wheel notch feel the same at any scale.
#[derive(Clone, Copy)]
pub(super) struct ZoomMotion {
    applied: f32,
    target: f32,
    time: f64,
}

impl ZoomMotion {
    pub(super) fn step(
        motion: &mut Option<Self>,
        value: f32,
        delta: f32,
        time: f64,
        reduced: bool,
    ) -> f32 {
        let previous = motion
            .take()
            .filter(|m| m.applied == value && time - m.time < 0.4);
        if previous.is_none() && delta == 0. {
            return value;
        }
        let dt = previous.map_or(1. / 60., |m| (time - m.time).max(0.) as f32);
        let target = (previous.map_or(value, |m| m.target) * delta.exp()).clamp(0.1, 5.);
        let remaining = (target / value).ln();
        if reduced || remaining.abs() < 0.0005 {
            return target;
        }
        let applied = value * (remaining * (1. - (-dt / 0.042).exp())).exp();
        *motion = Some(Self {
            applied,
            target,
            time,
        });
        applied
    }
}

#[test]
fn zoom_eases_both_ways_and_releases() {
    let mut motion = None;
    let mut value = 1.;
    let mut time = 0.;
    for delta in [0.25_f32, -0.25, 10., -10.] {
        let target = (value * delta.exp()).clamp(0.1, 5.);
        for frame in 0..60 {
            time += 1. / 60.;
            let next = ZoomMotion::step(
                &mut motion,
                value,
                if frame == 0 { delta } else { 0. },
                time,
                false,
            );
            assert!((target - next).abs() <= (target - value).abs());
            if frame == 0 {
                assert!(next != value && next != target);
            }
            value = next;
        }
        assert_eq!(value, target);
        assert!(motion.is_none());
    }
    assert_eq!(
        ZoomMotion::step(&mut motion, 1., 0.2, time, true),
        0.2_f32.exp()
    );
    assert!(motion.is_none());
    ZoomMotion::step(&mut motion, 1., 0.2, time, false);
    assert_eq!(
        ZoomMotion::step(&mut motion, 2., 0., time + 0.01, false),
        2.
    );
    assert!(motion.is_none());
}

#[derive(PartialEq, Clone, Copy)]
enum Stage {
    Rehearse,
    Counting,
    Capture,
    Review,
}
pub(super) struct Take {
    pub(super) original: Camera,
    time: f64,
    playing: bool,
    stage: Stage,
    remaining: f64,
    keys: Vec<CameraKey>,
}
const RETURN: f64 = 0.92;
impl Take {
    pub(super) fn label(&self) -> &'static str {
        match self.stage {
            Stage::Rehearse => "Rehearsal",
            Stage::Counting => "Get ready",
            Stage::Capture => "Recording camera",
            Stage::Review => "Review take",
        }
    }
    pub(super) fn reviewing(&self) -> bool {
        self.stage == Stage::Review
    }
}
fn stationary(keys: &[CameraKey]) -> bool {
    keys.windows(2).all(|pair| pair[0].view == pair[1].view)
}
pub(super) fn keyed_axes(s: &Scene) -> [Option<f32>; 3] {
    std::array::from_fn(|i| {
        s.animation
            .tracks
            .iter()
            .find(|t| t.channel == 20 + i && !t.keys.is_empty())
            .map(|_| s.camera.view[i])
    })
}

fn driven_value(ui: &mut Ui, label: &str, value: f32, driver: &str) {
    let row = |ui: &mut Ui| {
        property_label(ui, label);
        ui.label(format!("{value:.3} · {driver}")).on_hover_text(
            "Edit the controlling track or Autopilot in Animate to change this value.",
        );
    };
    if compact_slider(ui) {
        ui.vertical(row);
    } else {
        ui.horizontal(row);
    }
}

fn view_sliders(ui: &mut Ui, view: &mut [f32; 3], manual: bool, keyed: [Option<f32>; 3]) {
    for (i, (label, range)) in [
        ("View angle °", -360.0..=360.),
        ("Tilt °", -180.0..=180.),
        ("Zoom ×", 0.1..=5.),
    ]
    .into_iter()
    .enumerate()
    {
        Locks::property_cells(ui, |ui| {
            if let Some(value) = keyed[i] {
                driven_value(ui, label, value, "Keyed");
                return;
            }
            slider_value(
                ui,
                label,
                &mut view[i],
                range,
                ORIGINAL.camera.view[i],
                manual.then_some(20 + i),
            );
        });
    }
}
pub(super) fn speed(ui: &mut Ui, s: &mut Scene) {
    let mut actions = Locks::property_cells(ui, |ui| {
        let compact = compact_slider(ui);
        let row = |ui: &mut Ui| {
            let label = if compact {
                ui.label(controls_index::SPEED)
            } else {
                property_label(ui, controls_index::SPEED)
            };
            slider_columns(ui);
            let speed = ui
                .slide(&mut s.speed, 0.125..=32., |slider| {
                    slider.logarithmic(true).suffix("×").max_decimals(3)
                })
                .on_hover_text("Change animation speed in the rendered scene, including exports.")
                .labelled_by(label.id);
            reveal(&speed, crate::studio::controls_index::SPEED);
        };
        if compact {
            ui.vertical(row);
        } else {
            ui.horizontal(row);
        }
    });
    if actions
        .button("1×")
        .on_hover_text("Restore normal speed")
        .clicked()
    {
        s.speed = 1.;
    }
    ui.horizontal(|ui| {
        reveal(
            &ui.checkbox(&mut s.reverse, crate::studio::controls_index::REVERSE)
                .on_hover_text("Run the animation backwards in previews and exports."),
            crate::studio::controls_index::REVERSE,
        );
        ui.label(format!(
            "{:.3} s  ·  {} frames per loop",
            s.period(),
            s.count()
        ));
    });
    if let Some(msg) = s.sampling_hint() {
        ui.colored_label(AMBER, msg);
        if s.count() < 4
            && ui
                .button("Use at least four frames")
                .on_hover_text(
                    "Increase the loop length to provide enough frames for camera recording.",
                )
                .clicked()
        {
            s.speed = 1.;
            s.seconds = s.seconds.max((4. / s.rate()).ceil() as u32);
        }
    }
}

impl Studio {
    pub(super) fn camera_snapshot(&self) -> (Scene, f64) {
        let source = self.desk.with_draft(self.render_scene());
        let phase = source.phase(source.frame_at(self.time));
        let evaluated = crate::animate::evaluate(&source, phase);
        (evaluated, phase)
    }

    fn keyed_camera(&self) -> bool {
        self.scene
            .animation
            .tracks
            .iter()
            .any(|t| (20..=22).contains(&t.channel))
    }

    pub(super) fn camera_ready(&self) -> bool {
        !self.keyed_camera()
            && self.export_ready()
            && self.scene.validate().is_ok()
            && self.scene.count() >= 4
            && self
                .displayed_frame(&self.render_scene())
                .is_some_and(|frame| self.playing || frame == self.frame())
    }

    pub(super) fn camera_record_button(&mut self, ui: &mut Ui) {
        let ready = self.camera_ready();
        let button = if ui.available_width() > 340. {
            ui.add_enabled(ready, Icon::Record.action("Record"))
        } else {
            ui.add_enabled(ready, Icon::Record.compact("Record"))
        };
        if button.on_hover_text("Record camera movement · drag to orbit, right-drag or scroll to zoom. Review before keeping.")
            .on_disabled_hover_text(if self.keyed_camera(){"Clear camera tracks in Animate before recording."}else{"Wait for a valid preview with at least four frames and finish any pending edits."}).clicked(){
            self.edit_import();
            self.begin_take(false);
        }
    }

    fn preview_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(218.);
        self.history_actions(ui, true);
        ui.separator();
        let action = |ui: &mut Ui, icon: Icon, label: &str, enabled: bool| {
            let button = Button::new((icon.atom(), label, Atom::grow())).gap(6.);
            if ui.add_enabled(enabled, button).clicked() {
                ui.close();
                true
            } else {
                false
            }
        };
        if action(
            ui,
            Icon::Reset,
            "Reset camera to default",
            self.export_ready() && !self.keyed_camera(),
        ) {
            self.edit_import();
            self.camera_undo = Some(self.scene.camera.clone());
            let path = self.scene.camera.path.clone();
            self.scene.camera = Camera {
                path,
                ..Default::default()
            };
        }
        if action(ui, Icon::Expand, "Fit preview", true) {
            ui.data_mut(|d| d.insert_temp(Id::unique("preview-zoom"), 100_u32));
        }
        if action(ui, Icon::Camera, "Camera controls", self.job.is_none()) {
            self.motion_tab = 1;
            self.navigate(Page::Motion);
        }
        if action(
            ui,
            Icon::Record,
            "Record camera movement",
            self.camera_ready(),
        ) {
            self.edit_import();
            self.begin_take(false);
        }
        ui.separator();
        if action(
            ui,
            Icon::Play,
            if self.playing {
                "Pause preview"
            } else {
                "Play preview"
            },
            self.job.is_none(),
        ) {
            self.toggle_playback();
        }
        if action(ui, Icon::Back, "Return to start", self.job.is_none()) {
            self.seek_frame(0);
        }
        if action(ui, Icon::Expand, "Cinema view", true) {
            self.toggle(ui.ctx());
        }
        ui.separator();
        self.panel_menu(ui);
    }

    pub(super) fn preview_gestures(&mut self, ui: &mut Ui, rect: Rect) {
        let stage = self.take.as_ref().map(|t| t.stage);
        let [yaw, tilt, zoom] = keyed_axes(&self.scene).map(|v| v.is_none());
        let can_move = !self.cinema
            && self.job.is_none()
            && self.confirm.is_none()
            && !self.desk.has_draft()
            && !self.stale_import()
            && !self.scene.camera.replay
            && (yaw || tilt || zoom)
            && matches!(stage, None | Some(Stage::Rehearse | Stage::Capture));
        if !can_move || !zoom || self.desk.travel || ui.input(|i| i.pointer.any_pressed()) {
            self.zoom_motion = None;
        }
        // Leave the resize hit zones on both sides to the dock handles.
        let inset = ui.style().interaction.resize_grab_radius_side + 2.;
        let response = ui.interact(
            rect.intersect(ui.max_rect().shrink2(vec2(inset, 0.))),
            ui.scope_id().with("cinema"),
            if can_move {
                Sense::click_and_drag()
            } else {
                Sense::click()
            },
        );
        if stage.is_none()
            && !self.cinema
            && response.context_menu(|ui| self.preview_menu(ui)).is_some()
        {
            return;
        }
        if response.double_clicked() && stage.is_none() {
            self.toggle(ui.ctx());
            return;
        }
        if !can_move {
            return;
        }
        let primary = response.dragged_by(PointerButton::Primary);
        let secondary = response.dragged_by(PointerButton::Secondary);
        let delta = response.drag_delta();
        let wheel = if zoom && response.hovered() {
            wheel::camera_delta(ui)
        } else {
            0.
        };
        let zoom_drag = secondary || (primary && ui.input(|i| i.modifiers.shift));
        let orbit = primary && !zoom_drag && (yaw || tilt);
        let cursor = if (zoom_drag && !zoom) || (primary && !zoom_drag && !orbit) {
            CursorIcon::NotAllowed
        } else if zoom_drag {
            CursorIcon::ResizeVertical
        } else if primary {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        };
        response.on_hover_cursor(cursor).on_hover_text(if !zoom {
            "Drag to orbit unkeyed axes. Zoom is controlled by Animate."
        } else if !yaw && !tilt {
            "Scroll to zoom. Orbit is controlled by Animate."
        } else {
            "Drag to orbit · Right-drag, Shift-drag or scroll to zoom · Ctrl+wheel scales the editor · Double-click for Cinema"
        });
        if (orbit || (zoom_drag && zoom)) && delta != Vec2::ZERO
            || wheel != 0.
            || self.zoom_motion.is_some()
        {
            if stage.is_none() {
                self.edit_import();
            }
            let view = &mut self.scene.camera.view;
            let height = rect.height().max(1.);
            if orbit && yaw {
                view[0] = (view[0] + delta.x * 360. / rect.width().max(1.)).clamp(-360., 360.);
            }
            if orbit && tilt {
                view[1] = (view[1] - delta.y * 180. / height).clamp(-180., 180.);
            }
            let z = wheel
                - if zoom_drag {
                    delta.y * 2.5 / height
                } else {
                    0.
                };
            view[2] = ZoomMotion::step(
                &mut self.zoom_motion,
                view[2],
                z,
                ui.input(|i| i.time),
                self.prefs.reduced,
            );
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn begin_take(&mut self, rehearse: bool) {
        if self.rate_error.is_some()
            || self.scene.validate().is_err()
            || self.scene.count() < 4
            || self.take.is_some()
            || self.job.is_some()
            || self.preview_error.is_some()
        {
            return;
        }
        self.desk.focus = false;
        let camera = &mut self.scene.camera;
        let original = camera.clone();
        let initial = original.recorded(0.);
        camera.replay = false;
        camera.view = initial;
        self.take = Some(Take {
            original,
            time: self.time,
            playing: self.playing,
            stage: if rehearse {
                Stage::Rehearse
            } else if self.countdown {
                Stage::Counting
            } else {
                Stage::Capture
            },
            remaining: 3.,
            keys: vec![CameraKey {
                phase: 0.,
                view: initial,
            }],
        });
        self.playing = true;
        self.time = 0.;
        self.last = None;
    }
    pub(super) fn discard_take(&mut self) {
        if let Some(take) = self.take.take() {
            self.scene.camera = take.original;
            self.time = take.time;
            self.playing = take.playing;
            self.last = None;
        }
    }
    pub(super) fn keep_take(&mut self) {
        if !self.take.as_ref().is_some_and(Take::reviewing) {
            return;
        }
        let take = self.take.take().unwrap();
        let mut previous = self.scene.clone();
        previous.camera = take.original.clone();
        self.desk.log(previous, &self.scene, false);
        self.camera_undo = Some(take.original);
        self.playing = false;
        self.time = 0.;
        self.last = None;
        self.note(Ok("Take kept. Save as stores the path in the scene.".into()));
    }
    pub(super) fn record_view(&mut self, stop: bool) {
        let n = self.scene.count();
        let phase = self.scene.animation.warp(self.frame() as f64 / n as f64);
        let period = self.scene.period();
        let Some(take) = &mut self.take else { return };
        if take.stage != Stage::Capture {
            return;
        }
        let cam = &mut self.scene.camera;
        let keys = &mut take.keys;
        if self.time < period * RETURN
            && let Some(last) = keys.last_mut()
        {
            if phase == last.phase {
                last.view = cam.view;
            } else if phase > last.phase
                && (phase - last.phase >= (1. / (60. * period)).max(1. / 4096.) * 0.99999 || stop)
            {
                keys.push(CameraKey {
                    phase,
                    view: cam.view,
                });
            }
        }
        if stop || self.time >= period * RETURN {
            let mut path = std::mem::take(keys);
            if self.scene.reverse {
                for k in &mut path[1..] {
                    k.phase = 1. - k.phase;
                }
                path[1..].reverse();
            }
            cam.path = Arc::new(path);
            cam.replay = true;
            take.stage = Stage::Review;
            self.playing = true;
            self.time = 0.;
            self.last = None;
            self.key_index = 0;
        }
    }
    pub(super) fn advance_clock(&mut self, dt: f64) {
        if !self.playing || self.job.is_some() || self.confirm.is_some() {
            return;
        }
        let mut elapsed = if self.take.is_none() {
            dt * self.preview_rate
        } else {
            dt
        };
        if let Some(t) = &mut self.take
            && t.stage == Stage::Counting
        {
            t.remaining -= dt;
            if t.remaining > 0. {
                return;
            }
            elapsed = -t.remaining;
            t.stage = Stage::Capture;
        }
        self.time += elapsed;
        let period = self.scene.period();
        if self.time >= period * RETURN {
            self.record_view(true);
        }
        if self.time >= period {
            if self.looping || self.take.is_some() {
                self.time %= period;
            } else {
                self.time = (self.scene.count() - 1) as f64 / self.scene.rate();
                self.playing = false;
            }
        }
    }
    pub(super) fn take_panel(&mut self, ui: &mut Ui) {
        let Some(t) = self.take.as_ref() else { return };
        let stage = t.stage;
        title(ui, t.label());
        if self.preview_error.is_some() {
            ui.colored_label(
                AMBER,
                "Preview unavailable. Discard this pass and check the renderer.",
            );
        }
        if stage == Stage::Review {
            ui.label(format!(
                "{} keys  ·  {:.3} s loop",
                self.scene.camera.path.len(),
                self.scene.period()
            ));
            if stationary(&self.scene.camera.path) {
                ui.colored_label(AMBER,"No manual movement detected. Keeping this replaces the previous path with a stationary view.");
            }
            if ui
                .button(if self.playing {
                    "Pause review"
                } else {
                    "Play review"
                })
                .on_hover_text("Play or pause the recorded path before accepting it.")
                .clicked()
            {
                self.toggle_playback();
            }
            if ui
                .add_enabled(
                    self.preview_error.is_none(),
                    Button::new(RichText::new("Keep take").color(MINT)),
                )
                .on_hover_text("Apply the recorded camera path to the scene as one edit.")
                .on_disabled_hover_text("Apply the recorded camera path to the scene as one edit.")
                .clicked()
            {
                self.keep_take();
                return;
            }
        } else {
            if stage == Stage::Counting {
                ui.heading(format!("Starting in {:.0}", t.remaining.ceil()));
            }
            if stage == Stage::Rehearse {
                ui.label("Try a move without recording. Your previous take is safe.");
            } else {
                ui.label("Drag the preview to orbit. Right-drag or scroll to zoom. The last 8% returns to your first view.");
            }
            ui.add_enabled_ui(stage != Stage::Counting, |ui| {
                view_sliders(ui, &mut self.scene.camera.view, false, [None; 3])
            });
            if stage == Stage::Capture
                && ui
                    .button("Stop and review")
                    .on_hover_text("End recording and preview the take before committing it.")
                    .clicked()
            {
                self.record_view(true);
            }
        }
        if matches!(stage, Stage::Review | Stage::Rehearse)
            && ui
                .button(if stage == Stage::Review {
                    "Retake"
                } else {
                    "Start recording"
                })
                .on_hover_text("Begin a fresh camera take and replace any unaccepted recording.")
                .clicked()
        {
            self.discard_take();
            self.begin_take(false);
        }
        if ui
            .button("Discard   Esc")
            .on_hover_text("Discard this take and restore the previous camera settings.")
            .clicked()
        {
            self.discard_take();
        }
    }
    pub(super) fn take_transport(&mut self, ui: &mut Ui) {
        let Some(t) = &self.take else { return };
        ui.label(format!(
            "{}   ·   {:.3} / {:.3} s",
            t.label(),
            self.time,
            self.scene.period()
        ));
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.), Sense::hover());
        ui.painter().rect_filled(bar, 3., Color32::from_gray(59));
        let at = |x: f64| bar.left() + bar.width() * x as f32;
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(at(RETURN), bar.top()), bar.max),
            2.,
            Color32::from_rgb(135, 99, 58),
        );
        ui.painter().rect_filled(
            Rect::from_min_max(
                bar.min,
                pos2(at(self.time / self.scene.period()), bar.bottom()),
            ),
            2.,
            MINT,
        );
        ui.small("Amber region   ·   automatic return");
    }
    fn key_editor(&mut self, ui: &mut Ui) {
        let s = &mut self.scene;
        let n = s.count();
        let phase = s.phase(s.frame_at(self.time));
        let now = s.camera.recorded(phase);
        let c = &mut s.camera;
        ui.small("Set a view at the playhead. Select a key to edit its time and framing.");
        if ui
            .add(Icon::Keyframe.action("Add key at playhead"))
            .on_hover_text("Insert a camera position at the current frame.")
            .clicked()
        {
            if let Some(existing) = c.path.iter().position(|k| (k.phase - phase).abs() < 1e-9) {
                self.key_index = existing;
            } else if c.path.len() < 4096 {
                self.camera_undo = Some(c.clone());
                let keys = Arc::make_mut(&mut c.path);
                let i = keys.partition_point(|key| key.phase < phase);
                keys.insert(i, CameraKey { phase, view: now });
                self.key_index = i;
                c.replay = true;
                self.playing = false;
            } else {
                self.error = true;
                self.note = "The camera path already has 4096 keys.".into();
            }
        }
        let len = c.path.len();
        if len == 0 {
            return;
        }
        self.key_index = self.key_index.min(len - 1);
        let mut number = self.key_index + 1;
        let mut seek = false;
        ui.horizontal(|ui| {
            let label = ui.label("Key");
            if ui
                .dial(&mut number, 1..=len, 1.)
                .on_hover_text("Choose a camera key by its position on the path.")
                .labelled_by(label.id)
                .changed()
            {
                self.key_index = number - 1;
                seek = true;
            }
            ui.label(format!("of {len}"));
            seek |= ui
                .button("Go to key")
                .on_hover_text("Move the playhead to the selected camera key.")
                .clicked();
        });
        let i = self.key_index;
        let mut k = c.path[i].clone();
        let rate = s.fps as f64 / s.fps_den as f64;
        let mut at = s.animation.key_frames(k.phase, n, s.reverse).0;
        ui.horizontal(|ui| {
            let l = ui.label("Source frame");
            if ui
                .dial(&mut at, 0..=n - 1, 1.)
                .on_hover_text("Move the selected camera position to a different frame.")
                .labelled_by(l.id)
                .changed()
            {
                let p = at as f64 / n as f64;
                if c.path
                    .iter()
                    .enumerate()
                    .any(|(j, x)| i != j && (p - x.phase).abs() < 1e-9)
                {
                    ui.colored_label(AMBER, "Key exists");
                } else {
                    k.phase = p;
                    seek = true;
                }
            }
        });
        view_sliders(ui, &mut k.view, false, [None; 3]);
        if k != c.path[i] {
            self.camera_undo = Some(c.clone());
            let keys = Arc::make_mut(&mut c.path);
            keys[i] = k.clone();
            keys.sort_by(|a, b| a.phase.total_cmp(&b.phase));
            self.key_index = keys.partition_point(|x| x.phase < k.phase);
            seek = true;
        }
        let (_, frame) = s.animation.key_frames(k.phase, n, s.reverse);
        ui.small(format!(
            "Output frame {frame} · includes speed ramp and reversal"
        ));
        if seek {
            self.time = frame as f64 / rate;
            self.playing = false;
            c.replay = true;
        }
        if ui
            .button("Remove selected key")
            .on_hover_text("Delete this position from the recorded camera path.")
            .clicked()
        {
            self.camera_undo = Some(c.clone());
            Arc::make_mut(&mut c.path).remove(self.key_index);
            c.replay = !c.path.is_empty();
        }
    }
    fn camera_panel(&mut self, ui: &mut Ui) {
        ui.collapsing(
            (
                crate::studio::icons::Icon::Keyframe.atom(),
                "Keyframes and easing",
            ),
            |ui| {
                ui.horizontal(|ui| {
                    use crate::camera::Ease;
                    ui.label("Easing");
                    for (v, name) in [
                        (Ease::Smooth, "Smooth"),
                        (Ease::Linear, "Linear"),
                        (Ease::InOut, "Ease in/out"),
                    ] {
                        ui.choice(&mut self.scene.camera.ease, v, name)
                            .on_hover_text(
                                "Choose how camera motion accelerates between positions.",
                            );
                    }
                });
                self.key_editor(ui);
            },
        )
        .header_response
        .on_hover_text("Edit camera positions and how the path moves between them.");
        let (evaluated, _) = self.camera_snapshot();
        let keyed = keyed_axes(&evaluated);
        let c = &mut self.scene.camera;
        ui.horizontal(|ui| {
            ui.choice(&mut c.replay, false, "Manual view")
                .on_hover_text("Control the view directly with the camera sliders.");
            ui.add_enabled_ui(!c.path.is_empty(), |ui| {
                ui.choice(&mut c.replay, true, "Recorded path")
                    .on_hover_text(
                        "Follow your saved camera positions during playback and export.",
                    );
            });
        });
        if !c.replay {
            view_sliders(ui, &mut c.view, true, keyed);
        }
        reveal(
            &ui.checkbox(&mut c.automate, crate::studio::controls_index::CAMERA_AUTO)
                .on_hover_text("Add a repeating camera sweep to the current view."),
            crate::studio::controls_index::CAMERA_AUTO,
        );
        let pilot = evaluated.animation.pilot > 0.;
        let sweep_keyed = |ch| {
            evaluated
                .animation
                .tracks
                .iter()
                .any(|t| t.channel == ch && !t.keys.is_empty())
        };
        if c.automate || evaluated.camera.automate {
            if !c.automate {
                ui.small("Animate controls the sweep. Enable camera automation to customise its cycles and turns.");
            }
            for (ch, label, value, range, default, current) in [
                (
                    23,
                    "Sweep °",
                    &mut c.sweep,
                    -360.0..=360.,
                    ORIGINAL.camera.sweep,
                    evaluated.camera.sweep,
                ),
                (
                    24,
                    "Tilt range °",
                    &mut c.lift,
                    -180.0..=180.,
                    ORIGINAL.camera.lift,
                    evaluated.camera.lift,
                ),
                (
                    25,
                    "Zoom travel",
                    &mut c.push,
                    0.0..=0.8,
                    ORIGINAL.camera.push,
                    evaluated.camera.push,
                ),
            ] {
                let driven = sweep_keyed(ch);
                if c.automate || driven || pilot {
                    Locks::property_cells(ui, |ui| {
                        if driven || pilot {
                            driven_value(
                                ui,
                                label,
                                current,
                                if driven { "Keyed" } else { "Autopilot" },
                            );
                        } else {
                            value_reset(ui, label, value, range, default);
                        }
                    });
                }
            }
        }
        if c.automate {
            Locks::property_cells(ui, |ui| {
                value_reset(
                    ui,
                    "Sweep cycles",
                    &mut c.cycles,
                    1..=32,
                    ORIGINAL.camera.cycles,
                );
            });
            Locks::property_cells(ui, |ui| {
                value_reset(
                    ui,
                    "Full turns",
                    &mut c.turns,
                    -32..=32,
                    ORIGINAL.camera.turns,
                );
            });
        }
        let has = !c.path.is_empty();
        let direct = self.keyed_camera();
        let (evaluated, phase) = self.camera_snapshot();
        let v = evaluated.camera.uniform(phase);
        if direct {
            ui.colored_label(AMBER,"Director tracks override keyed camera axes. Clear yaw, tilt and zoom tracks to record a new take.");
        }

        ui.label(
            RichText::new(format!(
                "View   {:.1}°   /   {:.1}°   /   {:.2}×",
                v[0].to_degrees(),
                v[1].to_degrees(),
                v[2]
            ))
            .color(MINT),
        );
        let ready = self.camera_ready();
        if self.rate_error.is_some() {
            ui.colored_label(AMBER, "Correct the frame rate in Output before recording.");
        } else if !ready
            && (self.scene.validate().is_err()
                || self.scene.count() < 4
                || self.preview_error.is_some())
        {
            ui.colored_label(
                AMBER,
                "Recording needs a valid preview with at least four frames.",
            );
        }
        ui.checkbox(&mut self.countdown, "3 second countdown")
            .on_hover_text("Wait three seconds before capturing the camera movement.");
        ui.add_enabled_ui(ready, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(Icon::Play.action("Rehearse"))
                    .on_hover_text("Practise moving the camera without committing a path.")
                    .clicked()
                {
                    self.begin_take(true);
                }
                if ui
                    .add(Icon::Record.action(if has {
                        "Record new take"
                    } else {
                        "Record camera"
                    }))
                    .on_hover_text("Capture camera changes over the loop for review.")
                    .clicked()
                {
                    self.begin_take(false);
                }
            })
        });
        if self.take.is_some() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.camera_undo.is_some(), Button::new("Undo camera"))
                .on_hover_text("Restore the previous camera setup.")
                .on_disabled_hover_text("Restore the previous camera setup.")
                .clicked()
                && let Some(cam) = self.camera_undo.take()
            {
                self.scene.camera = cam;
            }
        });
    }
    pub(super) fn motion(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.choice(&mut self.motion_tab, 0, "Geometry")
                .on_hover_text("Adjust how the weave turns through four dimensions.");
            reveal(
                &ui.choice(
                    &mut self.motion_tab,
                    1,
                    crate::studio::controls_index::CAMERA,
                )
                .on_hover_text("Adjust the viewpoint, automation and recorded path."),
                crate::studio::controls_index::CAMERA,
            );
        });
        if self.motion_tab == 1 {
            self.camera_panel(ui);
            return;
        }
        if section(
            ui,
            "Playback settings",
            true,
            find_group(ui, "Motion").is_some(),
        ) {
            speed(ui, &mut self.scene);
        }
        let keyed = if self.keyed_camera() || self.desk.has_draft() {
            keyed_axes(&self.camera_snapshot().0)
        } else {
            [None; 3]
        };
        let s = &mut self.scene;
        if section(ui, "4D motion", true, find_group(ui, "Motion").is_some()) {
            ui.small("Movement presets").on_hover_text("Changes plane motion, drift, spin and automation. Camera, source and timing stay unchanged.");
            ui.horizontal_wrapped(|ui| {
                for (name, angles, drift, spin, orbits, strength, cycles) in [
                    ("Original", [18., 15., 26.], 1., 1, [0; 3], 0., 1),
                    ("Gentle", [9., 6., 11.], 0.6, 1, [0; 3], 0.45, 1),
                    ("Orbit", [26., 14., 20.], 1.2, -2, [1, 0, 0], 0.7, 1),
                    ("Fold", [70., -42., 68.], 2., 3, [0, 0, -1], 1.25, 2),
                    ("Extreme", [145., 110., -165.], 4., -6, [1, -2, 1], 2.6, 3),
                ] {
                    let active = s.rotation == angles
                        && s.motion == drift
                        && s.spin == spin
                        && s.orbits == orbits
                        && s.auto_motion == strength
                        && s.auto_cycles == cycles
                        && !s.mute_motion
                        && s.swings == [1, 1, 2];
                    let option = ui.selectable_label(active, name);
                    if mark_selected(ui, option, active)
                        .on_hover_text("Apply this preset to the rotation and swing controls.")
                        .clicked()
                    {
                        s.rotation = angles;
                        s.motion = drift;
                        s.spin = spin;
                        s.orbits = orbits;
                        s.swings = [1, 1, 2];
                        s.auto_motion = strength;
                        s.mute_motion = false;
                        s.auto_cycles = cycles;
                    }
                }
            });
            title(ui, "ROTATION");
            for (i, name) in ["XW degrees", "YZ degrees", "ZW degrees"]
                .iter()
                .enumerate()
            {
                self.prefs.locks.slider(
                    ui,
                    Field::Rotation(i),
                    name,
                    &mut s.rotation[i],
                    -720.0..=720.,
                    ORIGINAL.rotation[i],
                );
            }
            title(ui, "MOVEMENT");
            self.prefs.locks.slider(
                ui,
                Field::Drift,
                crate::studio::controls_index::DRIFT,
                &mut s.motion,
                0.0..=8.,
                ORIGINAL.motion,
            );
            self.prefs.locks.slider(
                ui,
                Field::Spin,
                crate::studio::controls_index::SPIN,
                &mut s.spin,
                -128..=128,
                ORIGINAL.spin,
            );
        }
        let camera_controls = |ui: &mut Ui, s: &mut Scene| {
            if section(ui, "Camera", true, false) {
                if s.camera.replay {
                    ui.small("Recorded path active. Open Camera view to edit the recording.");
                } else {
                    view_sliders(ui, &mut s.camera.view, true, keyed);
                }
            }
        };
        // Keep automation next to motion on shorter displays.
        let tall = ui.ctx().content_rect().height() >= 870.;
        if tall {
            camera_controls(ui, s);
        }
        if section(ui, "Automation", true, false) {
            let mut active = !s.mute_motion && s.auto_motion > 0.;
            let previous = active;
            self.prefs
                .locks
                .property(ui, Field::Automate, "Automate motion", |ui| {
                    ui.checkbox(&mut active, "Automate motion")
                        .on_hover_text("Vary the movement automatically as the loop plays.");
                });
            if previous != active {
                s.mute_motion = !active;
                if active && s.auto_motion == 0. {
                    s.auto_motion = 1.;
                }
            }
            if active {
                self.prefs.locks.slider(
                    ui,
                    Field::Strength,
                    "Strength",
                    &mut s.auto_motion,
                    0.05..=4.,
                    1.,
                );
                self.prefs.locks.slider(
                    ui,
                    Field::Cycles,
                    "Geometry cycles",
                    &mut s.auto_cycles,
                    1..=16,
                    ORIGINAL.auto_cycles,
                );
                ui.small("The seed sets the rhythm of angles, drift and spin.");
            }
        }
        if !tall {
            camera_controls(ui, s);
        }
        ui.collapsing(
            (
                crate::studio::icons::Icon::Motion.atom(),
                "Plane turns and swings",
            ),
            |ui| {
                ui.small(
                    "Whole turns and oscillations per loop. Negative values reverse the direction.",
                );
                for (i, plane) in ["XW", "YZ", "ZW"].iter().enumerate() {
                    self.prefs.locks.slider(
                        ui,
                        Field::Orbit(i),
                        &format!("{plane} turns"),
                        &mut s.orbits[i],
                        -128..=128,
                        ORIGINAL.orbits[i],
                    );
                    self.prefs.locks.slider(
                        ui,
                        Field::Swing(i),
                        &format!("{plane} swings"),
                        &mut s.swings[i],
                        -128..=128,
                        ORIGINAL.swings[i],
                    );
                }
            },
        )
        .header_response
        .on_hover_text("Set how far each plane rotates and how often it oscillates.");
    }
}

#[test]
fn short_loop_end_and_stationary_draft() {
    assert_eq!(Scene::default().animation.key_frames(0.99, 10, false).0, 0);
    let mut a = Studio::new().unwrap();
    a.countdown = false;
    a.begin_take(false);
    a.scene.camera.view[0] = 22.;
    a.record_view(true);
    assert!(stationary(&a.scene.camera.path));
    assert_eq!(a.scene.camera.path[0].view[0], 22.);
}

#[test]
fn accepted_take_is_one_undo_step() {
    let mut s = Studio::new().unwrap();
    let original = s.scene.camera.clone();
    s.countdown = false;
    s.begin_take(false);
    s.scene.camera.view[0] = 41.;
    s.record_view(true);
    s.keep_take();
    assert_ne!(s.scene.camera, original);
    s.history(false);
    assert_eq!(s.scene.camera, original);
    s.history(true);
    assert_eq!(s.scene.camera.path[0].view[0], 41.);
}

#[test]
fn recovery_uses_committed_camera_throughout_a_take() {
    let mut app = Studio::new().unwrap();
    app.scene.seed = 752;
    let committed = app.scene.clone();
    app.begin_take(true);
    for stage in [
        Stage::Rehearse,
        Stage::Counting,
        Stage::Capture,
        Stage::Review,
    ] {
        app.take.as_mut().unwrap().stage = stage;
        app.scene.camera.view[0] = 51.;
        assert_eq!(app.committed_scene(), committed);
    }
}

#[test]
fn duplicate_and_full_camera_path_preserve_undo() {
    use egui_kittest::{Harness, kittest::Queryable};
    for full in [false, true] {
        let mut a = Studio::new().unwrap();
        a.playing = true;
        a.time = 0.;
        let original = a.scene.camera.clone();
        a.camera_undo = Some(original.clone());
        let camera = &mut a.scene.camera;
        camera.replay = false;
        let count = if full { 4096 } else { 1 };
        camera.path = Arc::new(
            (0..count)
                .map(|i| CameraKey {
                    phase: if full { (i + 1) as f64 / 4097. } else { 0. },
                    view: camera.view,
                })
                .collect(),
        );
        let before = camera.clone();
        let mut h = Harness::builder()
            .with_size(vec2(700., 720.))
            .build_ui_state(|ui, a: &mut Studio| a.key_editor(ui), a);
        h.run();
        h.get_by_label("Add key at playhead").click();
        h.run();
        assert_eq!(h.state().scene.camera, before);
        assert_eq!(h.state().camera_undo.as_ref(), Some(&original));
        assert!(h.state().playing);
        if full {
            assert!(h.state().error);
        }
    }
}

#[test]
fn record_preview_drag_and_context_history() {
    use egui_kittest::{Harness, kittest::Queryable};
    let _adapter = crate::gpu::test_adapter();
    let mut app = Studio::new().unwrap();
    app.countdown = false;
    app.playing = false;
    let mut h = Harness::builder()
        .with_size(vec2(1600., 900.))
        .with_max_steps(36)
        .with_context_setup(theme)
        .with_accessibility_check(true)
        .wgpu()
        .build_ui_state(|ui, a: &mut Studio| a.paint(ui), app);
    h.run();
    let point = pos2(800., 380.);
    let right = |pressed| Event::PointerButton {
        pos: point,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.hover_at(point);
    h.step();
    h.event(right(true));
    h.step();
    let zoom = pos2(800., 322.);
    h.hover_at(zoom);
    h.step();
    h.event(Event::PointerButton {
        pos: zoom,
        button: PointerButton::Secondary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run();
    assert!(h.state().scene.camera.view[2] > 1.);
    assert!(h.query_by_label("Reset camera to default").is_none());
    let previous = h.state().scene.camera.view;
    h.hover_at(point);
    h.step();
    h.event(right(true));
    h.step();
    h.event(right(false));
    h.run();
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        image::save_buffer(
            PathBuf::from(dir).join("preview-menu.png"),
            &h.render().unwrap(),
            1600,
            900,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    h.get_by_label("Reset camera to default").click();
    h.run();
    assert_eq!(h.state().scene.camera.view, [0., 0., 1.]);
    assert_eq!(
        h.state().camera_undo.as_ref().map(|c| c.view),
        Some(previous)
    );
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(h.state().scene.camera.view, previous);
    h.get_by_label("Record").click();
    h.run_steps(2);
    assert!(h.state().take.is_some());
    h.state_mut().playing = false;
    h.state_mut().time = 3.;
    h.hover_at(point);
    h.step();
    h.drag_at(point);
    h.step();
    let moved = point + vec2(80., 40.);
    h.hover_at(moved);
    h.step();
    h.drop_at(moved);
    h.run();
    let view = h.state().scene.camera.view;
    assert!(view[0] > 0. && view[1] < 0.);
    h.get_by_label("Stop and review").click();
    h.run_steps(2);
    h.state_mut().playing = false;
    h.run();
    h.get_by_label("Keep take").click();
    h.run();
    let scene = &h.state().scene;
    assert!(scene.camera.replay);
    assert_eq!(scene.camera.recorded(scene.phase(scene.frame_at(3.))), view);
    scene.validate().unwrap();
}
