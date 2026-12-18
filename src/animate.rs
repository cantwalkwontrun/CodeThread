use crate::Scene;
use serde::{Deserialize, Serialize};
use std::{f64::consts::TAU, sync::Arc};
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Animation {
    pub ramp: f32,
    pub pilot: f32,
    pub react: f32,
    pub tracks: Arc<Vec<Track>>,
    #[serde(skip)]
    pub twist_offset: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub channel: usize,
    pub ease: crate::camera::Ease,
    pub keys: Vec<[f64; 2]>,
}
impl Track {
    pub fn put(&mut self, t: f64, v: f64) {
        let t = t.rem_euclid(1.);
        if let Some(k) = self.keys.iter_mut().find(|k| (k[0] - t).abs() < 1e-9) {
            k[1] = v;
        } else if self.keys.len() < 4096 {
            let i = self.keys.partition_point(|k| k[0] < t);
            self.keys.insert(i, [t, v]);
        }
    }
    pub fn sample(&self, t: f64) -> f64 {
        use crate::camera::Ease;
        let n = self.keys.len();
        if n == 0 {
            return 0.;
        }
        let i = self.keys.partition_point(|k| k[0] <= t);
        let [a, x] = self.keys[(i + n - 1) % n];
        let [b, y] = self.keys[i % n];
        let u = (t - a + if i == 0 { 1. } else { 0. }) / (if a >= b { 1. + b - a } else { b - a });
        x + (y - x)
            * match self.ease {
                Ease::Linear => u,
                Ease::Smooth => u * u * (3. - 2. * u),
                Ease::InOut => u * u * u * (10. + u * (-15. + 6. * u)),
            }
    }
}
static DEFAULT: std::sync::LazyLock<Scene> = std::sync::LazyLock::new(Scene::default);
impl Animation {
    pub fn validate(&self) -> Result<(), String> {
        let mut seen = [false; CHANNELS];
        if self.tracks.len() > CHANNELS
            || self.tracks.iter().map(|t| t.keys.len()).sum::<usize>() > 65536
            || !(-0.95..=0.95).contains(&self.ramp)
            || !(0.0..=1.).contains(&self.pilot)
            || !(0.0..=1.).contains(&self.react)
        {
            return Err("Check animation strength, ramp and key count".into());
        }
        for t in self.tracks.iter() {
            if t.channel >= CHANNELS
                || std::mem::replace(&mut seen[t.channel], true)
                || t.keys.is_empty()
                || t.keys.len() > 4096
                || t.keys.windows(2).any(|k| k[1][0] - k[0][0] < 1e-9)
            {
                return Err("Invalid animation track or key order".into());
            }
            let (_, a, b, _) = param(&DEFAULT, t.channel);
            if t.keys
                .iter()
                .any(|[p, v]| !(0.0..1.).contains(p) || !(a..=b).contains(v))
            {
                return Err("Keyframe is out of bounds".into());
            }
        }
        Ok(())
    }
    pub fn warp(&self, p: f64) -> f64 {
        if self.ramp == 0. {
            return p;
        }
        p - f64::from(self.ramp) * (TAU * p).sin() / TAU
    }
    pub(crate) fn key_frames(&self, phase: f64, n: u32, reverse: bool) -> (u32, u32) {
        let nearest = |t: f64| ((t * n as f64).round() as u32) % n;
        let frame = nearest(self.inverse(phase));
        (
            nearest(phase),
            if reverse { (n - frame) % n } else { frame },
        )
    }
    pub fn inverse(&self, p: f64) -> f64 {
        if self.ramp == 0. || p == 0. {
            return p;
        }
        let (mut a, mut b) = (0., 1.);
        for _ in 0..48 {
            let m = (a + b) * 0.5;
            if self.warp(m) < p { a = m } else { b = m }
        }
        (a + b) * 0.5
    }
}
pub const CHANNELS: usize = 145 + crate::finish::CONTROLS.len();
pub fn param(s: &Scene, i: usize) -> (String, f64, f64, f64) {
    let (name, a, b, v) = match i {
        0 => ("Scale".into(), 0.3f64, 1.5f64, f64::from(s.scale)),
        1 => ("Volume".into(), 0.1f64, 2.5f64, f64::from(s.volume)),
        2 => ("Faceting".into(), 0f64, 1f64, f64::from(s.facets)),
        3 => ("Stream split".into(), 0f64, 2f64, f64::from(s.split)),
        4 => ("Twist".into(), -64f64, 64f64, f64::from(s.twist)),
        5 => ("Straight".into(), 0f64, 1f64, f64::from(s.straight)),
        6 => ("Square".into(), 0f64, 1f64, f64::from(s.square)),
        7 => (
            "Bundle shape".into(),
            0f64,
            1f64,
            f64::from(s.profile_square),
        ),
        8 => ("Thread width".into(), 0.2f64, 3f64, f64::from(s.thread)),
        9 => ("Exposure".into(), 0.1f64, 3f64, f64::from(s.exposure)),
        10 => ("Bloom".into(), 0f64, 3f64, f64::from(s.bloom)),
        11 => ("Pulse energy".into(), 0f64, 4f64, f64::from(s.energy)),
        12 => (
            "Picture opacity".into(),
            0f64,
            1f64,
            f64::from(s.picture_opacity),
        ),
        13 => ("Drift".into(), 0f64, 8f64, f64::from(s.motion)),
        14 => ("Automation".into(), 0f64, 4f64, f64::from(s.auto_motion)),
        15 => ("Taper".into(), 0f64, 1f64, f64::from(s.visual.taper)),
        16 => ("Aperture".into(), 0f64, 8f64, f64::from(s.visual.aperture)),
        17 => ("Focus".into(), -1000f64, 1000f64, f64::from(s.visual.focus)),
        18 => (
            "Contrast".into(),
            0.25f64,
            3f64,
            f64::from(s.visual.contrast),
        ),
        19 => ("Shutter".into(), 0f64, 360f64, f64::from(s.visual.shutter)),
        20 => ("Yaw".into(), -360f64, 360f64, f64::from(s.camera.view[0])),
        21 => ("Tilt".into(), -180f64, 180f64, f64::from(s.camera.view[1])),
        22 => ("Zoom".into(), 0.1f64, 5f64, f64::from(s.camera.view[2])),
        23 => ("Sweep".into(), -360f64, 360f64, f64::from(s.camera.sweep)),
        24 => ("Lift".into(), -180f64, 180f64, f64::from(s.camera.lift)),
        25 => ("Push".into(), 0f64, 0.8f64, f64::from(s.camera.push)),
        26 => ("XW".into(), -720f64, 720f64, f64::from(s.rotation[0])),
        27 => ("YZ".into(), -720f64, 720f64, f64::from(s.rotation[1])),
        28 => ("ZW".into(), -720f64, 720f64, f64::from(s.rotation[2])),
        29..=55 => {
            let j = i - 29;
            (
                format!("Colour {} · {}", j / 3 + 1, ["Red", "Green", "Blue"][j % 3]),
                0.,
                255.,
                s.palette[j / 3][j % 3] as f64,
            )
        }
        56..=103 => {
            let j = i - 56;
            (
                format!("Point {} · {}", j / 4 + 1, ["X", "Y", "Z", "W"][j % 4]),
                -900.,
                900.,
                s.knots[j / 4][j % 4] as f64,
            )
        }
        104..=115 => (
            format!("Radius {}", i - 103),
            1.,
            240.,
            s.radii[i - 104] as f64,
        ),
        116..=127 => (
            format!("Stage {} · {}", i - 115, s.workflow.stage(i - 116)),
            0.1,
            4.,
            s.workflow.weights[i - 116] as f64,
        ),
        144 => ("Effects · Mix".into(), 0., 1., s.finish.fx.mix as f64),
        145..=159 => (
            format!("Effects · {}", crate::finish::CONTROLS[i - 145]),
            0.,
            1.,
            s.finish.fx.level(i - 145) as f64,
        ),
        132..=143 => {
            let axis = (i - 132) % 4;
            let (label, value) = match i {
                132..=135 => ("Amplitude", s.visual.amplitude[axis]),
                136..=139 => ("Phase", s.visual.offset[axis]),
                _ => ("Second amplitude", s.visual.harmonic[axis]),
            };
            (
                format!("Custom {} · {label}", ["X", "Y", "Z", "W"][axis]),
                -720.,
                720.,
                f64::from(value),
            )
        }
        _ => (
            format!("Lane {} · {}", i - 127, s.workflow.stream(i - 128)),
            0.1,
            4.,
            s.workflow.lanes[i - 128] as f64,
        ),
    };
    (name, a, b, v.clamp(a, b))
}
fn write(s: &mut Scene, i: usize, v: f32) {
    match i {
        0 => s.scale = v,
        1 => s.volume = v,
        2 => s.facets = v,
        3 => s.split = v,
        4 => {
            s.animation.twist_offset = v - s.twist as f32;
        }
        5 => s.straight = v,
        6 => s.square = v,
        7 => s.profile_square = v,
        8 => s.thread = v,
        9 => s.exposure = v,
        10 => s.bloom = v,
        11 => s.energy = v,
        12 => s.picture_opacity = v,
        13 => s.motion = v,
        14 => s.auto_motion = v,
        15 => s.visual.taper = v,
        16 => s.visual.aperture = v,
        17 => s.visual.focus = v,
        18 => s.visual.contrast = v,
        19 => s.visual.shutter = v,
        20 => s.camera.view[0] = v,
        21 => s.camera.view[1] = v,
        22 => s.camera.view[2] = v,
        23 => s.camera.sweep = v,
        24 => s.camera.lift = v,
        25 => s.camera.push = v,
        26 => s.rotation[0] = v,
        27 => s.rotation[1] = v,
        28 => s.rotation[2] = v,
        29..=55 => s.palette[(i - 29) / 3][(i - 29) % 3] = v.round() as u8,
        56..=103 => s.knots[(i - 56) / 4][(i - 56) % 4] = v,
        104..=115 => s.radii[i - 104] = v,
        116..=127 => s.workflow.weights[i - 116] = v,
        132..=135 => s.visual.amplitude[i - 132] = v,
        136..=139 => s.visual.offset[i - 136] = v,
        140..=143 => s.visual.harmonic[i - 140] = v,
        144 => s.finish.fx.mix = v.clamp(0., 1.),
        145..=159 => s.finish.fx.levels[i - 145] = v.clamp(0., 1.),
        _ => s.workflow.lanes[i - 128] = v,
    }
}
pub fn evaluate(source: &Scene, phase: impl Into<f64>) -> Scene {
    evaluate_with_events(source, phase.into()).0
}
pub(crate) fn pilot_camera(pilot: f32) -> [f32; 3] {
    [42. * pilot, 19. * pilot, 0.14 * pilot]
}
pub(crate) fn evaluate_with_events(
    source: &Scene,
    phase: f64,
) -> (Scene, Option<Vec<crate::activity::Event>>) {
    let mut s = source.clone();
    let a = &source.animation;
    let p = phase.rem_euclid(1.);
    let phase = p as f32;
    // Respect direct keyframes per axis. Unkeyed axes still follow a recorded path.
    if a.tracks.iter().any(|t| (20..=22).contains(&t.channel)) {
        s.camera.view = s.camera.recorded(p);
        s.camera.replay = false;
    }
    if !s.camera.automate
        && (a.pilot > 0. || a.tracks.iter().any(|t| (23..=25).contains(&t.channel)))
    {
        s.camera.cycles = 1;
        s.camera.automate = true;
        s.camera.sweep = 0.;
        s.camera.lift = 0.;
        s.camera.push = 0.;
        s.camera.turns = 0;
    }
    if a.pilot > 0. {
        s.camera.automate = true;
        [s.camera.sweep, s.camera.lift, s.camera.push] = pilot_camera(a.pilot);
    }
    for tr in a.tracks.iter() {
        if !tr.keys.is_empty() {
            write(&mut s, tr.channel, tr.sample(p) as f32);
        }
    }
    if a.pilot > 0. {
        let t = phase * std::f32::consts::TAU;
        let k = a.pilot;
        s.auto_motion = (s.auto_motion + 1.25 * k).min(4.);
        s.mute_motion = false;
        s.volume *= 1. + 0.12 * k * (t * 2.).sin();
        s.rotation[1] += 14. * k * (t + 1.).sin();
    }
    let events = (a.react > 0.).then(|| s.traffic(phase));
    if let Some(events) = &events {
        let power = events.iter().map(|e| e.strength.max(0.)).sum::<f32>();
        let level = a.react * (power * 0.15).tanh();
        s.volume *= 1. + 0.16 * level;
        s.exposure *= 1. + 0.2 * level;
        s.rotation[0] += level * 12.;
    }
    (s, events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{Ease, Key};
    fn key(channel: usize, v: f64) -> Track {
        Track {
            channel,
            ease: Ease::Linear,
            keys: vec![[0., v]],
        }
    }
    #[test]
    fn camera_channels_override_only_their_axes() {
        let mut s = Scene::default();
        s.camera.replay = true;
        s.camera.path = Arc::new(vec![Key {
            phase: 0.,
            view: [17., 32., 2.],
        }]);
        s.animation.tracks = Arc::new(vec![key(20, 88.), key(23, 14.)]);
        let evaluated = evaluate(&s, 0.25);
        assert_eq!(evaluated.camera.recorded(0.25), [88., 32., 2.]);
        assert!(evaluated.camera.automate);
        assert_eq!(evaluated.camera.lift, 0.);
        s.animation.pilot = 0.8;
        assert_eq!(evaluate(&s, 0.25).camera.sweep, 14.);
        assert!(s.camera.replay);
    }
    #[test]
    fn every_channel_accepts_its_base_and_custom_axes_close() {
        let mut s = Scene::default();
        s.animation.tracks = Arc::new((0..CHANNELS).map(|i| key(i, param(&s, i).3)).collect());
        s.validate().unwrap();
        s.animation.tracks = Arc::new(vec![key(144, 0.4), key(151, 0.6), key(159, 0.75)]);
        let mix = evaluate(&s, 0.).finish.fx;
        assert!(!mix.enabled);
        assert_eq!(mix.levels[14], 0.75);
        assert_eq!((mix.mix, mix.levels[6]), (0.4, 0.6));
        s.animation.tracks = Arc::new(vec![key(132, -33.), key(137, 17.), key(143, 123.)]);
        let v = evaluate(&s, 0.).visual;
        assert_eq!(v.amplitude[0], -33.);
        assert_eq!(v.offset[1], 17.);
        assert_eq!(v.harmonic[3], 123.);
        assert_eq!(v, evaluate(&s, 1.).visual);
    }
    #[test]
    fn steep_ramps_warn_and_unsafe_values_rejected() {
        let mut s = Scene {
            seconds: 1,
            spin: 9,
            ..Default::default()
        };
        assert!(s.sampling_hint().is_none());
        s.animation.ramp = 0.9;
        assert!(s.sampling_hint().is_some());
        s.knots[0][0] = f32::MAX;
        assert!(s.validate().is_err());
    }
}

#[test]
fn key_seek_uses_nearest_frame_before_reversing() {
    for ramp in [0., 0.45, -0.75] {
        let animation = Animation {
            ramp,
            ..Default::default()
        };
        let p = animation.warp(0.26);
        assert_eq!(animation.key_frames(p, 10, false).1, 3);
        assert_eq!(animation.key_frames(p, 10, true).1, 7);
        assert_eq!(animation.key_frames(0., 10, true).1, 0);
    }
}

#[test]
fn disabled_turns_and_dormant_effects_stay_inactive() {
    let mut s = Scene {
        seconds: 1,
        fps: 12,
        ..Default::default()
    };
    assert_eq!(param(&s, 145).3, 0.);
    for reverse in [false, true] {
        assert_eq!(s.animation.key_frames(0.99, 10, reverse), (0, 0));
    }
    s.camera.turns = 8;
    s.camera.automate = false;
    s.animation.pilot = 0.01;
    assert_eq!(evaluate(&s, 0.0625).camera.turns, 0);
    s.finish.fx.set_weight(5, 1.);
    assert!(s.sampling_hint().is_some());
    let constant = |channel, value| Track {
        channel,
        ease: Default::default(),
        keys: vec![[0., value]],
    };
    for channel in [144, 154] {
        s.animation.tracks = Arc::new(vec![constant(channel, 0.)]);
        assert!(s.sampling_hint().is_none());
    }
    s.animation.tracks = Default::default();
    s.fps = 24;
    assert!(s.sampling_hint().is_none());
    s.animation.pilot = 0.;
    s.mute_motion = false;
    s.auto_cycles = 12;
    s.auto_motion = 0.;
    s.animation.tracks = Arc::new(vec![constant(14, 1.)]);
    assert!(s.sampling_hint().is_some());
}
