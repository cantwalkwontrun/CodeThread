use serde::{Deserialize, Serialize};
use std::{f64::consts::TAU, sync::Arc};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Key {
    pub phase: f64,
    pub view: [f32; 3],
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub enum Ease {
    #[default]
    Smooth,
    Linear,
    InOut,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Camera {
    pub ease: Ease,
    pub view: [f32; 3],
    pub automate: bool,
    pub sweep: f32,
    pub lift: f32,
    pub push: f32,
    pub cycles: u32,
    pub turns: i32,
    pub replay: bool,
    pub path: Arc<Vec<Key>>,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            ease: Ease::default(),
            view: [0., 0., 1.],
            automate: false,
            sweep: 32.,
            lift: 12.,
            push: 0.08,
            cycles: 1,
            turns: 0,
            replay: false,
            path: Arc::default(),
        }
    }
}
impl Camera {
    pub fn validate(&self) -> Result<(), String> {
        let valid = |[yaw, tilt, zoom]: [f32; 3]| {
            (-360.0..=360.).contains(&yaw)
                && (-180.0..=180.).contains(&tilt)
                && (0.1..=5.).contains(&zoom)
        };
        if !valid(self.view)
            || !(-360.0..=360.).contains(&self.sweep)
            || !(-180.0..=180.).contains(&self.lift)
            || !(0.0..=0.8).contains(&self.push)
            || !(1..=32).contains(&self.cycles)
            || !(-32..=32).contains(&self.turns)
            || self.path.len() > 4096
            || self
                .path
                .iter()
                .any(|k| !valid(k.view) || !(0.0..1.).contains(&k.phase))
            || self.path.windows(2).any(|w| w[1].phase - w[0].phase < 1e-9)
        {
            return Err("Invalid camera settings or recorded keyframes.".into());
        }
        Ok(())
    }
    // Non-uniform cubic interpolation. The tangent vanishes at reversals
    // so a fast slider gesture cannot overshoot a zoom limit.
    pub fn recorded(&self, phase: f64) -> [f32; 3] {
        let n = self.path.len();
        if !self.replay || n == 0 {
            return self.view;
        }
        if n == 1 {
            return self.path[0].view;
        }
        let i = self.path.partition_point(|key| key.phase <= phase) as isize;
        let key = |index: isize| {
            let k = &self.path[index.rem_euclid(n as isize) as usize];
            (k.phase + index.div_euclid(n as isize) as f64, k.view)
        };
        let [a, b, c, d] = [i - 2, i - 1, i, i + 1].map(key);
        let span = c.0 - b.0;
        let u = (phase - b.0) / span;
        if self.ease != Ease::Smooth {
            let v = if self.ease == Ease::InOut {
                u * u * (3. - 2. * u)
            } else {
                u
            };
            return std::array::from_fn(|j| b.1[j] + (c.1[j] - b.1[j]) * v as f32);
        }
        std::array::from_fn(|j| {
            let slope = |p: (f64, [f32; 3]), q: (f64, [f32; 3])| {
                (f64::from(q.1[j]) - f64::from(p.1[j])) / (q.0 - p.0)
            };
            let tangent = |x: f64, y: f64| {
                if x * y <= 0. {
                    0.
                } else {
                    2. * x * y / (x + y)
                }
            };
            let m = slope(b, c);
            let left = tangent(slope(a, b), m);
            let right = tangent(m, slope(c, d));
            (f64::from(b.1[j])
                + span
                    * u
                    * (left + u * ((3. * m - 2. * left - right) + u * (left + right - 2. * m))))
                as f32
        })
    }
    pub fn uniform(&self, phase: f64) -> [f32; 4] {
        let phase = phase.rem_euclid(1.);
        let [yaw, pitch, zoom] = self.recorded(phase);
        let mut view = [yaw.to_radians(), pitch.to_radians(), zoom, 0.];
        if self.automate {
            let t = TAU * phase * f64::from(self.cycles);
            view[0] += self.sweep.to_radians() * t.sin() as f32
                + (TAU * (phase * f64::from(self.turns)).fract()) as f32;
            view[1] += self.lift.to_radians() * t.cos() as f32;
            view[2] *= 1. + self.push * (t * 2.).sin() as f32;
        }
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cyclic_view() {
        let mut c = Camera::default();
        assert_eq!(c.uniform(0.4), [0., 0., 1., 0.]);
        c.path = Arc::new(vec![
            Key {
                phase: 0.,
                view: c.view,
            },
            Key {
                phase: 0.2,
                view: [60., -30., 5.],
            },
            Key {
                phase: 0.9,
                view: [-90., 10., 0.1],
            },
        ]);
        c.replay = true;
        c.validate().unwrap();
        assert_eq!(c.recorded(0.2), c.path[1].view);
        for i in 0..1000 {
            assert!((0.1..=5.).contains(&c.recorded(i as f64 / 1000.)[2]));
        }
        c.automate = true;
        c.turns = -3;
        assert_eq!(c.uniform(0.), c.uniform(1.));
        assert_eq!(c.uniform(0.25), c.uniform(1.25));
        Arc::make_mut(&mut c.path)[1].phase = 0.;
        assert!(c.validate().is_err());
    }
}
