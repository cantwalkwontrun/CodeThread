use crate::activity::Workflow;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Scene {
    #[serde(skip_serializing_if = "crate::finish::Finish::is_default")]
    pub finish: crate::finish::Finish,
    pub visual: crate::visual::Visual,
    pub animation: crate::animate::Animation,
    #[serde(skip)]
    pub preview_repository: Option<usize>,
    pub live: crate::live::Live,
    pub camera: crate::camera::Camera,
    pub mode: crate::mapping::Mode,
    pub auto_detail: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub fps_den: u32,
    pub repeats: u32,
    pub speed: f32,
    pub orbits: [i32; 3],
    pub swings: [i32; 3],
    pub spin: i32,
    pub straight: f32,
    pub square: f32,
    pub profile_square: f32,
    pub fixed_weave: bool,
    pub background: crate::Background,
    pub picture: Option<crate::Picture>,
    pub picture_opacity: f32,
    pub fit: crate::Fit,
    pub seconds: u32,
    pub crf: u32,
    pub seed: u32,
    pub filaments: u32,
    pub samples: u32,
    pub sections: u32,
    pub scale: f32,
    pub volume: f32,
    pub twist: i32,
    pub facets: f32,
    pub thread: f32,
    pub split: f32,
    pub exposure: f32,
    pub bloom: f32,
    pub energy: f32,
    pub motion: f32,
    pub auto_motion: f32,
    pub mute_motion: bool,
    pub reverse: bool,
    pub auto_cycles: u32,
    pub rotation: [f32; 3],
    pub cycles: u32,
    pub palette: [[u8; 3]; 9],
    pub knots: [[f32; 4]; 12],
    pub radii: [f32; 12],
    pub workflow: Workflow,
}
impl Default for Scene {
    fn default() -> Self {
        Self {
            finish: Default::default(),
            visual: Default::default(),
            animation: Default::default(),
            preview_repository: None,
            live: Default::default(),
            camera: Default::default(),
            mode: Default::default(),
            auto_detail: true,
            width: 1920,
            height: 1080,
            fps: 30,
            fps_den: 1,
            repeats: 1,
            speed: 1.,
            orbits: [0; 3],
            swings: [1, 1, 2],
            spin: 1,
            straight: 0.,
            square: 0.,
            profile_square: 0.,
            fixed_weave: false,
            background: Default::default(),
            picture: None,
            picture_opacity: 1.,
            fit: Default::default(),
            seconds: 36,
            crf: 13,
            seed: 7389,
            filaments: 164,
            samples: 144,
            sections: 12,
            scale: 0.956,
            volume: 1.,
            twist: 4,
            facets: 0.72,
            thread: 0.78,
            split: 1.,
            exposure: 1.,
            bloom: 1.,
            energy: 1.,
            motion: 1.,
            auto_motion: 0.,
            mute_motion: false,
            reverse: false,
            auto_cycles: 1,
            rotation: [18., 15., 26.],
            cycles: 4,
            palette: [
                0x04090f, 0x47e4ba, 0x4fc792, 0x50aadc, 0xf2d88b, 0xf4a060, 0xc97865, 0xfae0ae,
                0x8ce4d9,
            ]
            .map(|v: u32| [(v >> 16) as u8, (v >> 8) as u8, v as u8]),
            knots: [
                [-38., -52., -68., 85.],
                [474., -98., 155., -70.],
                [714., 163., 38., -149.],
                [367., 351., -172., 70.],
                [-164., 147., 30., -50.],
                [-295., -211., 152., 114.],
                [14., -390., 8., -75.],
                [281., -229., -170., -90.],
                [163., 95., -62., 140.],
                [-331., 254., 154., -56.],
                [-696., 78., -4., -125.],
                [-542., -103., -167., 104.],
            ],
            radii: [
                68., 117., 108., 120., 88., 90., 91., 88., 87., 102., 72., 68.,
            ],
            workflow: Workflow::default(),
        }
    }
}
impl Scene {
    pub fn validate(&self) -> Result<(), String> {
        self.visual.validate()?;
        self.finish.validate()?;
        self.animation.validate()?;
        self.camera.validate()?;
        if self.background == crate::Background::Picture && self.picture.is_none() {
            return Err("Choose a background picture.".into());
        }
        if !self.width.is_multiple_of(2)
            || !self.height.is_multiple_of(2)
            || !(64..=32768).contains(&self.width)
            || !(64..=32768).contains(&self.height)
        {
            return Err("Use even dimensions from 64 to 32768 pixels.".into());
        }
        if [
            self.scale,
            self.volume,
            self.facets,
            self.thread,
            self.split,
            self.exposure,
            self.bloom,
            self.energy,
        ]
        .iter()
        .chain(self.knots.iter().flatten())
        .chain(&self.radii)
        .any(|x| !x.is_finite())
        {
            return Err("Geometry and lighting settings must be finite.".into());
        }
        if self.knots.iter().flatten().any(|x| x.abs() > 10000.)
            || self.radii.iter().any(|x| !(0.0..=10000.).contains(x))
            || [
                self.scale,
                self.volume,
                self.thread,
                self.split,
                self.exposure,
                self.bloom,
                self.energy,
                self.motion,
            ]
            .iter()
            .any(|x| !(0.0..=100.).contains(x))
            || !(0.0..=1.).contains(&self.facets)
        {
            return Err("Geometry or lighting exceeds the renderer's safe range.".into());
        }
        if !(-64..=64).contains(&self.twist)
            || !(0.0..=4.).contains(&self.auto_motion)
            || !(1..=16).contains(&self.auto_cycles)
            || !self.motion.is_finite()
            || self.rotation.iter().any(|v| !v.is_finite())
        {
            return Err("Use twist ±64, automation 0–4, 1–16 automation cycles and finite angles and drift.".into());
        }
        if self.fps_den == 0
            || !(1.0..=1000.0).contains(&self.rate())
            || !(1..=100).contains(&self.repeats)
            || !(0.125..=32.).contains(&self.speed)
            || [
                self.square,
                self.straight,
                self.profile_square,
                self.picture_opacity,
            ]
            .iter()
            .any(|v| !(0.0..=1.).contains(v))
            || self
                .swings
                .iter()
                .chain(&self.orbits)
                .chain([&self.spin])
                .any(|v| !(-128..=128).contains(v))
            || !(1..=3600).contains(&self.seconds)
            || self.crf > 51
        {
            return Err(
                "Check rate, duration, speed, repeats, shape, CRF and turn counts (±128).".into(),
            );
        }
        let (sections, filaments) = self.counts();
        if !(4..=1024).contains(&self.filaments)
            || !(24..=256).contains(&self.samples)
            || !(3..=48).contains(&self.sections)
            || self.samples * sections * filaments > 4000000
        {
            return Err("Use 4–1024 strands, 3–48 sections and 24–256 samples per section, up to 4 million points.".into());
        }
        if !(1..=16).contains(&self.cycles)
            || self
                .workflow
                .weights
                .iter()
                .any(|&x| !(0.1..=4.).contains(&x))
            || self
                .workflow
                .lanes
                .iter()
                .any(|&x| !(0.1..=4.).contains(&x))
        {
            return Err("Use 1–16 cycles and activity weights from 0.1 to 4.".into());
        }
        if let Some(reason) = self.mode.reason(&self.workflow.profile) {
            return Err(reason.into());
        }
        Ok(())
    }
    pub fn preview(&self, limit: u32) -> Self {
        let mut t = self.clone();
        let long = self.width.max(self.height);
        if long > limit {
            let scale = |x: u32| ((x as f64 * limit as f64 / long as f64).round() as u32).max(1);
            t.width = scale(self.width);
            t.height = scale(self.height);
        }
        t
    }
    pub fn frame_at(&self, time: f64) -> u32 {
        ((time * self.rate() + 0.00001) as u32) % self.count()
    }
    pub fn video_ready(&self) -> Result<(), String> {
        self.validate()?;
        if self.count() < 2 {
            return Err("One frame per loop would create a still. Lower speed, increase duration or use Save PNG.".into());
        }
        Ok(())
    }
    pub fn sampling_hint(&self) -> Option<String> {
        let n = self.count();
        if n < 4 {
            return Some(format!(
                "{n} frame(s) per loop. Increase duration or lower speed for a loop check."
            ));
        }
        let points = self.counts().0 * self.samples;
        if self.twist.unsigned_abs() * 2 >= points {
            return Some(format!(
                "Winding may reverse at {points} samples per strand. Increase Samples or reduce Twist."
            ));
        }
        let mut peak = self.spin.unsigned_abs().max(4);
        for i in 0..3 {
            peak = peak.max(self.orbits[i].unsigned_abs());
            if self.rotation[i] != 0. {
                peak = peak.max(self.swings[i].unsigned_abs());
            }
        }
        let positive = |channel, base: f32| {
            self.animation
                .tracks
                .iter()
                .find(|t| t.channel == channel && !t.keys.is_empty())
                .map_or(base > 0., |t| t.keys.iter().any(|k| k[1] > 0.))
        };
        if !self.mute_motion && positive(14, self.auto_motion) {
            peak = peak.max(3 * self.auto_cycles);
        }
        if self.camera.automate {
            peak = peak
                .max(self.camera.turns.unsigned_abs())
                .max(2 * self.camera.cycles);
        }
        if self.finish.fx.enabled
            && positive(144, self.finish.fx.mix)
            && positive(154, self.finish.fx.levels[9])
        {
            peak = peak.max(10);
        }
        if self.animation.pilot > 0. {
            peak = peak.max(3 * self.auto_cycles);
        }
        let needed = (2. * peak as f32 * (1. + self.animation.ramp.abs())).ceil() as u32;
        (needed >= n).then(|| {
            format!(
                "Motion may appear to reverse at {n} frames per loop. Use more than {} frames or reduce turns and cycles.",
                needed
            )
        })
    }
    pub fn count(&self) -> u32 {
        (self.rate() * self.seconds as f64 / self.speed as f64)
            .round()
            .max(1.) as u32
    }
    pub fn total(&self) -> u32 {
        self.count().saturating_mul(self.repeats)
    }
    pub fn rate(&self) -> f64 {
        self.fps as f64 / self.fps_den.max(1) as f64
    }
    pub fn period(&self) -> f64 {
        self.count() as f64 / self.rate().max(1.)
    }
    pub fn rate_name(&self) -> String {
        if self.fps_den == 1 {
            self.fps.to_string()
        } else {
            format!("{}/{}", self.fps, self.fps_den)
        }
    }
    pub fn set_rate(&mut self, v: &str) -> Result<(), String> {
        let v = v.trim();
        let (num, den) = if let Some((n, d)) = v.split_once('/') {
            (
                n.parse::<u32>().map_err(|_| "Invalid rate")?,
                d.parse::<u32>().map_err(|_| "Invalid denominator")?,
            )
        } else if v.contains('.') {
            let n = v.parse::<f64>().map_err(|_| "Invalid rate")?;
            ((n * 1000000.).round() as u32, 1000000)
        } else {
            (v.parse::<u32>().map_err(|_| "Invalid rate")?, 1)
        };
        if den == 0 || !(1.0..=1000.0).contains(&(num as f64 / den as f64)) {
            return Err("Use 1 to 1000 fps.".into());
        }
        let (mut a, mut b) = (num, den);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        self.fps = num / a;
        self.fps_den = den / a;
        Ok(())
    }
    pub fn steps(&self) -> u32 {
        self.samples * self.sections
    }
    pub fn phase(&self, frame: u32) -> f64 {
        self.phase_fraction(frame as f64)
    }
    pub fn phase_fraction(&self, frame: f64) -> f64 {
        let n = self.count() as f64;
        let f = frame.rem_euclid(n);
        let p = if self.reverse && f != 0. {
            (n - f) / n
        } else {
            f / n
        };
        self.animation.warp(p)
    }
    // Sample the closed motion curve directly so scrubbing, tile order and
    // rendering speed cannot affect a frame. Reduce angles before GPU upload.
    pub fn movement(&self, phase: f64) -> ([f32; 4], f32) {
        use std::f64::consts::TAU;
        let angle = |n: i32| (phase * f64::from(n)).fract() * TAU;
        let offset = f64::from(self.seed.wrapping_mul(2654435761)) * TAU / 4294967296.;
        let t = angle(self.auto_cycles as i32) + offset;
        let strength = if self.mute_motion {
            0.
        } else {
            f64::from(self.auto_motion)
        };
        let mut angles = [0.; 4];
        for (i, lag) in [0., 1.3, -0.6].into_iter().enumerate() {
            let wave = t + (i as f64) * TAU / 3.;
            let variation = strength * (0.48 * wave.sin() + 0.17 * (2. * wave + lag).cos());
            let swing =
                f64::from(self.rotation[i]).to_radians() * (angle(self.swings[i]) + lag).sin();
            angles[i] = ((swing + angle(self.orbits[i]) + variation) % TAU) as f32;
        }
        let drift = f64::from(self.motion);
        angles[3] =
            (drift + strength * 0.23 * drift.min((8. - drift).max(0.)) * (2. * t).cos()) as f32;
        let spin = angle(self.spin) + strength * (0.85 * (t - 0.3).sin() + 0.27 * (3. * t).cos());
        (angles, (spin % TAU) as f32)
    }
    pub fn scale_px(&self) -> f32 {
        (self.width as f32 / 1920.).min(self.height as f32 / 1080.)
    }
}
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Sample {
    center: [f32; 4], // xyzw on the closed spline
    normal: [f32; 4], // planar normal, section envelope, fork
    activity: [f32; 4],
    signals: [f32; 4], // padding, warmth, width, twist
    back: [f32; 4],
}
fn spline(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    b + 0.5 * t * (c - a + t * ((2. * a - 5. * b + 4. * c - d) + t * (3. * (b - c) + d - a)))
}
fn spine(s: &Scene, axes: &[bool; 12], u: f32) -> [f32; 4] {
    let x = u.rem_euclid(12.);
    let i = x.floor() as usize;
    let k = |o: usize| s.knots[(i + o) % 12];
    let t = x.fract();
    let horizontal_first = axes[i];
    std::array::from_fn(|d| {
        let round = spline(k(11)[d], k(0)[d], k(1)[d], k(2)[d], t);
        let delta = k(1)[d] - k(0)[d];
        let linear = k(0)[d] + delta * t;
        let base = round + s.straight * (linear - round);
        let right = if d > 1 {
            t
        } else if (d == 0) == horizontal_first {
            (2. * t).min(1.)
        } else {
            (2. * t - 1.).max(0.)
        };
        base + s.square * (k(0)[d] + delta * right - base)
    })
}
pub fn samples(
    s: &Scene,
    phase: f32,
    bundle_spin: f32,
    axes: &[bool; 12],
    events: &[crate::activity::Event],
) -> Vec<Sample> {
    // Parametric families supply their own base curve. Transfer only the
    // displacement of the editable/project spline relative to the master.
    static MASTER: std::sync::LazyLock<Scene> = std::sync::LazyLock::new(Scene::default);
    let parametric = s.visual.family != crate::visual::Family::Obsidian;
    let spine = |u| {
        let mut pt = spine(s, axes, u);
        if parametric {
            let base = spine(&MASTER, axes, u);
            for (v, b) in pt.iter_mut().zip(base) {
                *v -= b;
            }
        }
        pt
    };
    let time = phase * TAU;
    (0..s.steps())
        .map(|i| {
            let v = i as f32 / s.samples as f32;
            let u = 12. * i as f32 / s.steps() as f32;
            let f = v.fract();

            // Linear chord component gives the spine its shallow planar breaks.
            let q = (u * 4.).floor() * 0.25;
            let start = spine(q);
            let end = spine(q + 0.25);
            let mut center = spine(u);
            for k in 0..4 {
                center[k] +=
                    s.facets * (start[k] + (end[k] - start[k]) * ((u - q) * 4.) - center[k]);
            }
            let l = spine(u - 0.005);
            let r = spine(u + 0.005);
            let dx = r[0] - l[0];
            let dy = r[1] - l[1];
            let len = dx.hypot(dy).max(0.001);
            let shape = |t: f32| {
                (PI * t).sin().max(0.).powf(0.79)
                    * (1. + 0.29 * (TAU * t).sin() * (1.67 * v.floor()).cos())
            };
            let g = (f * 5.).floor() * 0.2;
            let anchor = shape(g);
            let envelope = shape(f) * (1. - s.facets)
                + s.facets * (anchor + (shape(g + 0.2) - anchor) * ((f - g) * 5.));
            let b = (u + 11.5) % 12.;
            let breadth =
                s.radii[b as usize] * (1. - b.fract()) + s.radii[(b as usize + 1) % 12] * b.fract();
            let width =
                breadth * s.volume * (1. + 0.105 * s.motion * (time * 2. + u * PI / 3.).sin());
            let progress = (u - 4.).rem_euclid(12.);
            let fork = (PI * ((progress - 7.) / 2.).clamp(0., 1.))
                .sin()
                .max(0.)
                .powf(0.85);
            let mut forward = [0f32; 4];
            let mut back = [0f32; 4];
            for e in events {
                let path_position = if s.mode == crate::mapping::Mode::Obsidian {
                    progress
                } else {
                    u
                };
                let distance = (path_position - e.position + 6.).rem_euclid(12.) - 6.;
                let z = distance / e.width;
                if z.abs() < 4. {
                    let val = e.strength * (-z * z * 0.5).exp();
                    if e.reverse {
                        back[e.lane] += val;
                    } else {
                        forward[e.lane] += val;
                    }
                }
            }
            let mut heat = (-f.min(1. - f).powi(2) * 345.).exp();
            let mut width = width;
            if s.mode != crate::mapping::Mode::Obsidian && !s.fixed_weave {
                let modules = &s.workflow.profile.modules;
                let section = u / 12. * modules.len() as f32;
                let m = &modules[(section.floor() as usize) % modules.len()];
                let next = &modules[(section.floor() as usize + 1) % modules.len()];
                let blend = |a: u32, b: u32| {
                    (a as f32) * (1. - section.fract()) + (b as f32) * section.fract()
                };
                heat *= 1. + 0.24 * blend(m.incoming, next.incoming).ln_1p().min(4.);
                width *= 0.9 + 0.065 * blend(m.branches, next.branches).ln_1p().min(5.);
            }
            let spin = u * TAU / 12. * s.twist as f32
                + s.animation.twist_offset * (u * TAU / 12.).sin()
                + 0.38 * (u * PI + time).sin()
                + bundle_spin
                + s.motion * 0.3 * (time * 2. + u * PI / 3.).sin();
            Sample {
                center,
                normal: [-dy / len, dx / len, envelope, fork * s.split],
                activity: forward,
                signals: [0., heat, width, spin],
                back,
            }
        })
        .collect()
}
