use super::*;
use egui::emath::Numeric;
use std::ops::RangeInclusive;

// Use physical notches for edits. egui smooths scrolling across later frames,
// so suppress that tail too after a field has claimed the gesture.
#[derive(Clone, Default)]
struct Wheel {
    owner: Option<Id>,
    remainder: [f32; 2],
    pending: bool,
    last: f64,
    claimed: bool,
}

fn delta(i: &InputState, zoom: bool) -> [f32; 2] {
    let mut lines = [0.; 2];
    for event in &i.events {
        if let Event::MouseWheel {
            unit,
            delta,
            modifiers,
            ..
        } = event
            && (modifiers.ctrl || modifiers.command) == zoom
            && !modifiers.alt
            && delta.y != 0.
        {
            lines[usize::from(modifiers.shift && !zoom)] += match unit {
                MouseWheelUnit::Point => delta.y / 32.,
                MouseWheelUnit::Line => delta.y,
                MouseWheelUnit::Page => delta.y.signum(),
            };
        }
    }
    lines
}

// Camera zoom interpolates continuously, including fractional trackpad input.
// Read the gesture once, without also applying egui's inertial scroll tail.
pub(super) fn camera_delta(ui: &Ui) -> f32 {
    if ui.ctx().text_edit_focused() {
        return 0.;
    }
    ui.input(|i| delta(i, false).iter().sum::<f32>() * 0.08)
}

fn claim(ctx: &Context, id: Id, lines: [f32; 2]) -> [f64; 2] {
    let now = ctx.input(|i| i.time);
    let steps = ctx.data_mut(|d| {
        let wheel = d.get_temp_mut_or_default::<Wheel>(Id::unique("edit-wheel"));
        if wheel.claimed {
            return [0.; 2];
        }
        if wheel.owner != Some(id) || now - wheel.last > 0.4 {
            wheel.remainder = [0.; 2];
        }
        wheel.owner = Some(id);
        wheel.last = now;
        wheel.claimed = true;
        let mut steps = [0.; 2];
        for i in 0..2 {
            wheel.remainder[i] += lines[i];
            steps[i] = f64::from(wheel.remainder[i].trunc());
            wheel.remainder[i] = wheel.remainder[i].fract();
        }
        steps
    });
    ctx.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
    steps
}

// Clear egui's internal smoothing before the next real scroll.
pub(super) fn clear_tail(ctx: &Context, raw: &mut RawInput) {
    if ctx.data(|d| {
        d.get_temp::<Wheel>(Id::unique("edit-wheel"))
            .is_some_and(|w| w.claimed && w.pending)
    }) {
        raw.events.insert(
            0,
            Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                source: MouseWheelSource::Unknown,
                phase: TouchPhase::Cancel,
                delta: Vec2::ZERO,
                modifiers: Modifiers::NONE,
            },
        );
    }
}

pub(super) fn begin(ctx: &Context) {
    let (zoom, fresh) = ctx.input(|i| {
        (
            delta(i, true),
            i.events
                .iter()
                .any(|e| matches!(e, Event::MouseWheel {delta,..} if *delta != Vec2::ZERO)),
        )
    });
    let tail = ctx.data_mut(|d| {
        let wheel = d.get_temp_mut_or_default::<Wheel>(Id::unique("edit-wheel"));
        if wheel.pending && !wheel.claimed {
            wheel.owner = None;
        }
        wheel.pending = fresh;
        if fresh {
            wheel.claimed = false;
        }
        wheel.claimed
    });
    if tail {
        ctx.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
    }
    if zoom[0] != 0. {
        let steps = claim(ctx, Id::unique("app-zoom"), zoom)[0] as f32;
        if steps != 0. {
            let zoom = (ctx.zoom_factor() * 10.).round();
            ctx.set_zoom_factor(((zoom + steps) / 10.).clamp(0.2, 5.));
        }
    }
}

pub(super) fn steps(ui: &Ui, r: &Response, fine: bool) -> f64 {
    if !r.enabled()
        || !r.hovered()
        || ui.ctx().text_edit_focused()
        || ui.input(|i| i.pointer.any_down())
    {
        return 0.;
    }
    let lines = ui.input(|i| delta(i, false));
    if lines == [0.; 2] {
        return 0.;
    }
    let [normal, shifted] = claim(ui.ctx(), r.id, lines);
    normal + if fine { shifted / 10. } else { shifted }
}

pub(super) fn adjust<T: Numeric>(
    ui: &Ui,
    mut r: Response,
    value: &mut T,
    range: RangeInclusive<T>,
    step: f64,
) -> Response {
    let ticks = steps(ui, &r, !T::INTEGRAL);
    if ticks != 0. && !range.is_empty() {
        let next =
            (value.to_f64() + ticks * step).clamp(range.start().to_f64(), range.end().to_f64());
        let next = T::from_f64(next);
        if next != *value {
            *value = next;
            r.mark_changed();
            ui.ctx().request_repaint();
        }
    }
    r
}

pub(super) fn step<T: Numeric>(range: &RangeInclusive<T>) -> f64 {
    if T::INTEGRAL {
        return 1.;
    }
    let span = (range.end().to_f64() - range.start().to_f64()).abs();
    if span == 0. {
        return 0.;
    }
    10_f64.powf((span / 100.).log10().round()).min(1.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    fn wheel(lines: f32, modifiers: Modifiers) -> Event {
        Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            source: MouseWheelSource::Unknown,
            phase: TouchPhase::Move,
            delta: vec2(0., lines),
            modifiers,
        }
    }
    #[test]
    fn wheel_routing() {
        #[derive(Default)]
        struct Fields {
            slider: f32,
            number: i32,
            disabled: i32,
            targets: [Pos2; 4],
            top: f32,
            zoom: f32,
            changes: u32,
        }
        let mut h = Harness::builder()
            .with_context_setup(theme)
            .with_size(vec2(500., 300.))
            .with_step_dt(1. / 60.)
            .build_ui_state(
                |ui, f: &mut Fields| {
                    begin(ui.ctx());
                    f.zoom = ui.ctx().zoom_factor();
                    ScrollArea::vertical().show(ui, |ui| {
                        f.top = ui.cursor().top();
                        let r = ui.slide(&mut f.slider, 0.0..=1.0, |s| s.text("Amount"));
                        f.targets[0] = r.rect.left_center() + vec2(35., 0.);
                        f.targets[1] = r.rect.left_center()
                            + vec2(
                                ui.spacing().slider_width + ui.spacing().item_spacing.x + 15.,
                                0.,
                            );
                        let label = ui.label("Number");
                        let n = ui.dial(&mut f.number, 0..=3, 1.).labelled_by(label.id);
                        f.targets[2] = n.rect.center();
                        if n.changed() {
                            f.changes += 1;
                        }
                        let disabled = ui.label("Disabled");
                        f.targets[3] = ui
                            .add_enabled_ui(false, |ui| {
                                ui.dial(&mut f.disabled, 0..=10, 1.)
                                    .labelled_by(disabled.id)
                            })
                            .inner
                            .rect
                            .center();
                        ui.add_space(800.);
                    });
                },
                Fields::default(),
            );
        h.run();
        let top = h.state().top;
        for (idx, lines, mods) in [
            (0, 1., Modifiers::NONE),
            (1, 1., Modifiers::SHIFT),
            (2, 0.5, Modifiers::NONE),
            (2, 0.5, Modifiers::NONE),
            (2, 4., Modifiers::NONE),
            (2, -1., Modifiers::NONE),
        ] {
            h.hover_at(h.state().targets[idx]);
            h.step();
            h.event(wheel(lines, mods));
            h.run_steps(3);
        }
        assert!(
            (h.state().slider - 0.011).abs() < 1e-6,
            "slider {}",
            h.state().slider
        );
        assert_eq!((h.state().number, h.state().changes), (2, 3));
        assert_eq!(h.state().top, top);
        // Two isolated half-notches must not add up across gestures.
        h.event(wheel(0.5, Modifiers::NONE));
        h.run_steps(30);
        h.event(wheel(0.5, Modifiers::NONE));
        h.run_steps(2);
        assert_eq!(h.state().number, 2);
        h.event(wheel(1., Modifiers::CTRL));
        h.run_steps(4);
        assert_eq!(h.state().number, 2);
        assert!((h.state().zoom - 1.1).abs() < 0.001);
        h.key_press_modifiers(Modifiers::COMMAND, Key::Num0);
        h.run_steps(4);
        assert_eq!(h.state().zoom, 1.);
        h.hover_at(h.state().targets[3]);
        h.step();
        h.event(wheel(-1., Modifiers::NONE));
        h.run_steps(8);
        assert_eq!(h.state().disabled, 0);
        assert!(h.state().top < top);
    }
    #[test]
    fn wheel_camera_and_interface_are_independent() {
        let _adapter = crate::gpu::test_adapter();
        let mut h = Harness::builder()
            .with_size(vec2(1550., 900.))
            .with_context_setup(theme)
            .build_ui_state(|ui, app: &mut Studio| app.paint(ui), Studio::new().unwrap());
        h.run();
        let timeline = h.get_by_label("Timeline").rect().center();
        h.hover_at(timeline);
        h.step();
        h.event(wheel(1., Modifiers::NONE));
        h.run_steps(4);
        assert_eq!(h.state().frame(), 1);
        assert!(!h.state().playing);
        h.hover_at(h.get_by_label("Time").rect().center());
        h.step();
        h.event(wheel(1., Modifiers::SHIFT));
        h.run_steps(4);
        assert_eq!(h.state().frame(), 2);
        let camera = h.state().scene.camera.clone();
        h.hover_at(pos2(750., 400.));
        h.step();
        h.event(wheel(1., Modifiers::CTRL));
        h.run_steps(5);
        assert_eq!(h.state().scene.camera, camera);
        h.event(wheel(1., Modifiers::NONE));
        h.run_steps(6);
        assert_ne!(h.state().scene.camera.view[2], camera.view[2]);
        let track = |channel| crate::animate::Track {
            channel,
            ease: crate::camera::Ease::Linear,
            keys: vec![[0., 1.]],
        };
        h.state_mut().scene.animation.tracks = Arc::new(vec![track(20)]);
        let before = h.state().scene.camera.view;
        h.event(wheel(1., Modifiers::NONE));
        h.run_steps(6);
        let after = h.state().scene.camera.view;
        assert_eq!(before[0], after[0]);
        assert!(after[2] > before[2]);
        h.state_mut().scene.animation.tracks = Arc::new(vec![track(22)]);
        h.event(wheel(1., Modifiers::NONE));
        h.run_steps(6);
        assert_eq!(h.state().scene.camera.view, after);
    }
}
