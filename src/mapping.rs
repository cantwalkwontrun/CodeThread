use crate::{
    activity::Event,
    scene::Scene,
    structure::{Profile, Pulse},
};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Serialize, Deserialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Obsidian,
    Architectural,
    Execution,
    Evolution,
}
impl Mode {
    pub const ALL: [Self; 4] = [
        Self::Obsidian,
        Self::Architectural,
        Self::Execution,
        Self::Evolution,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Obsidian => "Obsidian Weave",
            Self::Architectural => "Architectural",
            Self::Execution => "Execution",
            Self::Evolution => "Evolution",
        }
    }
    pub fn reason(self, p: &Profile) -> Option<&'static str> {
        match self {
            Self::Execution if p.trace.is_empty() => {
                Some("Import a Chrome Trace Event JSON file to use Execution.")
            }
            Self::Evolution if p.commits.is_empty() => {
                Some("Open a Git project with history to use Evolution.")
            }
            Self::Architectural if p.modules.is_empty() => {
                Some("Import code, a project or text to use Architectural.")
            }
            _ => None,
        }
    }
}
#[derive(Clone, Debug)]
pub struct LayoutStats {
    bins: [[f32; 5]; 12],
    parallel: u64,
}
impl LayoutStats {
    fn new(p: &Profile) -> Self {
        let mut bins = [[0f32; 5]; 12];
        let mut parallel = 0u64;
        for (i, m) in p.modules.iter().enumerate() {
            parallel += u64::from(m.parallel);
            let k = i * 12 / p.modules.len();
            let b = &mut bins[k];
            b[0] += m.functions as f32 + m.classes as f32 + 1.;
            b[1] += m.branches as f32;
            b[2] += m.incoming as f32;
            b[3] += m.parallel as f32 + m.recursive as f32;
            b[4] += 1. + (m.bytes as f32).ln_1p() * 0.3;
        }

        Self { bins, parallel }
    }
}
// The editor and renderer must use the same sampling, including focused symbols
// and the heatmap fallback for projects with no parsed functions.
fn strand_source(
    p: &Profile,
    i: usize,
    count: usize,
    focus: Option<usize>,
    heat: &[f32],
) -> (usize, usize) {
    let n = p.modules.len().max(1);
    let fid = crate::live::function(p, i, count, focus);
    let f = p.functions.get(fid);
    let from = if p.functions.is_empty() && heat.len() > count {
        // Keep the hottest operation in each sector even when the
        // trace has more distinct operations than visible strands.
        (i * n / count..(i + 1) * n / count)
            .max_by(|&a, &b| heat[a].total_cmp(&heat[b]))
            .unwrap_or(i % n)
    } else {
        f.map_or(i % n, |v| v.module)
    };
    (fid, from)
}
impl Scene {
    pub(crate) fn repository_samples(&self) -> Vec<usize> {
        let p = &self.workflow.profile;
        let mut sampled = vec![0; p.local.repositories.len()];
        if self.mode == Mode::Obsidian || self.fixed_weave || sampled.is_empty() {
            return sampled;
        }
        let count = self.counts().1 as usize;
        let heat = if p.functions.is_empty() && p.modules.len() > count {
            crate::live::heatmap(p, self.live.heat)
        } else {
            Vec::new()
        };
        let focus = self.live.focus.filter(|&id| id < p.functions.len());
        for i in 0..count {
            let (_, from) = strand_source(p, i, count, focus, &heat);
            if let Some(&repo) = p.local.module_repository.get(from)
                && let Some(total) = sampled.get_mut(repo)
            {
                *total += 1;
            }
        }
        sampled
    }

    pub fn counts(&self) -> (u32, u32) {
        if self.mode == Mode::Obsidian || self.fixed_weave || !self.auto_detail {
            return (self.sections, self.filaments);
        }
        let p = &self.workflow.profile;
        let count = p.modules.len() as u32;
        let sections = count.clamp(3, 32);
        let functions = p.functions.len() as u32;
        let filaments = if functions > 0 {
            functions.clamp(56, 352)
        } else {
            64 + count.min(32) * 4
        };
        (sections, filaments)
    }
    // Choose corners from the stationary control polygon. A near
    // diagonal segment must never switch elbows in the middle of a pulse.
    pub fn corner_axes(&self) -> [bool; 12] {
        let points = self.knots;
        std::array::from_fn(|i| {
            let a = points[i];
            let b = points[(i + 1) % 12];
            (b[0] - a[0]).abs() >= (b[1] - a[1]).abs()
        })
    }
    pub fn layout(&self, phase: f32) -> Self {
        let mut s = self.clone();
        if s.mode == Mode::Obsidian || s.fixed_weave {
            return s;
        }
        let p = &self.workflow.profile;
        (s.sections, s.filaments) = self.counts();
        s.scale *= 0.93;
        s.exposure *= (164. / s.filaments as f32).sqrt().clamp(0.5, 1.65);
        // The time-dependent geometry uses periodic coordinates only, even in history mode.
        let stats = p.local.layout_stats.get_or_init(|| LayoutStats::new(p));
        let mut activity = [0f32; 12];
        if self.mode == Mode::Evolution {
            for pulse in &p.commits {
                let t = (phase - pulse.start).rem_euclid(1.);
                let k = pulse.to * 12 / p.modules.len();
                let env = (std::f32::consts::PI * (t / (pulse.duration * 2.).min(1.)).min(1.))
                    .sin()
                    .powi(2);
                activity[k] += pulse.strength * env * if pulse.reverse { -0.6 } else { 1. };
            }
        }
        let off = (self.workflow.fingerprint % 65536) as f32 / 65536. * TAU;
        for (i, k) in s.knots.iter_mut().enumerate() {
            let [size, branches, refs, threads, bytes] = stats.bins[i];
            let t = i as f32 * TAU / 12.;
            let growth = activity[i].tanh();
            if s.live.dependencies && self.mode == Mode::Architectural {
                // Each fold samples a different part of the source fingerprint.
                let bits = self.workflow.fingerprint.rotate_left(i as u32 * 5);
                let fold = (bits as u16 as f32 / 65536.) * TAU;
                k[0] += 54. * fold.cos();
                k[1] += 42. * fold.sin();
                k[3] += 60. * (fold + refs.ln_1p()).sin();
            }
            let gain = 0.84 + 0.09 * bytes.ln_1p() + 0.05 * size.ln_1p();
            s.radii[i] *= (gain + 0.06 * branches.ln_1p()).clamp(0.62, 1.24) * (1. + growth * 0.2);
            // Deform the closed 4D control polygon. Local structure displaces the depth
            // axes while the project fingerprint sets the phase of the two broad folds.
            k[0] = k[0] * (0.91 + 0.085 * (2. * t + off).cos() + 0.05 * growth)
                + 47. * (3. * t + off).sin();
            k[1] = k[1] * (0.89 + 0.09 * (3. * t - off).sin() + 0.04 * growth)
                + 40. * (2. * t + off).cos();
            k[2] += 72. * (t * 3. + refs.ln_1p() + off).sin() + growth * 85.;
            k[3] += 96. * (t * 2. + threads.ln_1p() + off).cos();
        }
        crate::live::shape(&mut s, p, phase);
        s.split *= 0.4 + 0.6 * (stats.parallel as f32 + p.threads as f32).ln_1p().min(1.5);
        s
    }
    pub fn strands(&self) -> Vec<[f32; 4]> {
        let p = &self.workflow.profile;
        let n = p.modules.len().max(1);
        if self.mode == Mode::Obsidian || self.fixed_weave {
            return vec![[0.; 4]; self.filaments as usize];
        }
        let heat = crate::live::heatmap(p, self.live.heat);
        let focus = self.live.focus.filter(|&i| i < p.functions.len());
        let mut module_targets = vec![None; n];
        for e in &p.edges {
            if e.imports > 0 {
                module_targets[e.from].get_or_insert(e.to);
            }
        }
        let mut targets = vec![None; p.functions.len()];
        for &(caller, target) in &p.links {
            if let Some(t) = targets.get_mut(caller) {
                t.get_or_insert(p.functions[target].module);
            }
        }
        let mut highlighted = Vec::new();
        let mut values: Vec<_> = (0..self.filaments as usize)
            .map(|i| {
                let (fid, from) = strand_source(p, i, self.filaments as usize, focus, &heat);
                let f = p.functions.get(fid);
                let target = targets
                    .get(fid)
                    .copied()
                    .flatten()
                    .or(module_targets[from])
                    .unwrap_or(from);
                let home = from as f32 / n as f32;
                let gain = f.map_or(1., |func| {
                    1. + 0.38 * (func.incoming as f32).ln_1p() + if func.entry { 0.6 } else { 0. }
                });
                let turn = if f.is_some_and(|v| v.recursive) {
                    -1.
                } else if f.is_some_and(|v| v.parallel) {
                    2.
                } else {
                    1.
                };
                // The shader reserves gains 4–6 for the heat ramp and >6 for spotlight.
                let weight = match focus {
                    Some(id) if fid == id => 7.,
                    Some(_) => 0.05,
                    None => heat.get(from).map_or(gain.min(3.), |v| 4. + 2. * v),
                };
                if let Some(id) = self.preview_repository
                    && p.local.module_repository.get(from) == Some(&id)
                {
                    highlighted.push(i);
                }
                [home, target as f32 / n as f32, weight, turn]
            })
            .collect();
        // A tiny project in a reduced sample may own no visible strand.
        // Preserve the normal image instead of dimming the whole weave.
        if !highlighted.is_empty() {
            for strand in &mut values {
                strand[2] = 0.05;
            }
            for i in highlighted {
                values[i][2] = 7.;
            }
        }
        values
    }
    pub fn traffic(&self, phase: f32) -> Vec<Event> {
        let p = &self.workflow.profile;
        let n = p.modules.len().max(1);
        match self.mode {
            Mode::Obsidian => self.workflow.events(phase, self.cycles),
            Mode::Execution => timeline(&p.trace, n, phase, &p.trace_threads, self, &p.outcomes),
            Mode::Evolution => timeline(&p.commits, n, phase, &[], self, &[]),
            Mode::Architectural => {
                let mut out = vec![];
                let edges = p.edges.len();
                let count = if edges > 0 { edges.min(6) } else { n.min(6) };
                for i in 0..count {
                    let x = phase * self.cycles as f32 + i as f32 / count as f32;
                    let step = x.floor() as usize;
                    let available = if edges == 0 { n } else { edges };
                    let slots = count * self.cycles as usize;
                    let sequence = i + (step % self.cycles as usize) * count;
                    let idx = if available > slots {
                        sequence * available / slots
                    } else {
                        sequence % available
                    };
                    let edge = p.edges.get(idx % edges.max(1));
                    let from = edge.map_or(idx % n, |e| e.from);
                    let to = edge.map_or(from, |e| e.to);
                    let m = &p.modules[from];
                    let primary = p.source_lanes.get(from).map_or(i % 4, |v| *v as usize);
                    let gain = (0.8
                        + 0.17 * (m.incoming as f32).ln_1p()
                        + if m.entries > 0 { 0.5 } else { 0. })
                    .min(2.8);
                    let t = x.fract();
                    let env = (std::f32::consts::PI * t).sin().powf(0.6);
                    let lanes = if m.parallel > 0 { 4 } else { 1 };
                    let gain = if lanes == 4 { gain * 0.68 } else { gain };
                    for j in 0..lanes {
                        let u = t.powf(1. + 0.25 * j as f32);
                        let a = from as f32 / n as f32;
                        let len = if from == to {
                            1.
                        } else {
                            (to as f32 / n as f32 - a).rem_euclid(1.)
                        };
                        let pos = (a + len * u).fract() * 12.;
                        out.push(Event {
                            source: from,
                            target: to,
                            status: if edge.is_some() {
                                "Inferred route"
                            } else {
                                "Source activity"
                            },
                            start: (phase - t / self.cycles as f32).rem_euclid(1.),
                            duration: 1. / self.cycles as f32,
                            position: pos,
                            width: 0.065,
                            lane: (primary + j) % 4,
                            reverse: false,
                            strength: gain * env,
                        });
                        if m.recursive > 0 && j == 0 {
                            out.push(Event {
                                source: from,
                                target: from,
                                status: "Inferred route",
                                start: (phase - t / self.cycles as f32).rem_euclid(1.),
                                duration: 1. / self.cycles as f32,
                                position: (a - u).rem_euclid(1.) * 12.,
                                width: 0.055,
                                lane: primary,
                                reverse: true,
                                strength: gain * env,
                            });
                        }
                    }
                }
                out
            }
        }
    }
}
pub fn display_duration(p: &Pulse, frames: u32) -> f32 {
    p.duration.max(0.018).max(2. / frames as f32).min(1.)
}
pub fn visual_duration(p: &Pulse, s: &Scene) -> f32 {
    display_duration(p, s.count())
        .max(2. * (1. + s.animation.ramp.abs()) / s.count() as f32)
        .min(1.)
}
pub fn locate(p: &Pulse, s: &Scene) -> u32 {
    let n = s.count();
    let middle = p.start as f64 + visual_duration(p, s) as f64 * 0.5;
    let index = (s.animation.inverse(middle.rem_euclid(1.)) * n as f64).round() as u32 % n;
    if s.reverse { (n - index) % n } else { index }
}
fn timeline(
    events: &[Pulse],
    n: usize,
    phase: f32,
    threads: &[usize],
    s: &Scene,
    outcomes: &[crate::live::Outcome],
) -> Vec<Event> {
    let mut active = vec![];
    for (index, pulse) in events.iter().enumerate() {
        let t = (phase - pulse.start).rem_euclid(1.) / visual_duration(pulse, s);
        if t >= 1. {
            continue;
        }
        let start = pulse.from as f32 / n as f32;
        let dest = pulse.to as f32 / n as f32;
        use crate::live::Outcome;
        let (status, width, power, reverse) = match outcomes.get(index).copied().unwrap_or_default()
        {
            Outcome::Normal => ("Recorded", 0.082, 1., pulse.reverse),
            Outcome::Error => ("Failed", 0.105, 2.5, true),
            Outcome::Retry => ("Retry", 0.165, 1.45, false),
            Outcome::Recovered => ("Recovered", 0.067, 2., false),
        };
        let sign = if reverse { -1. } else { 1. };
        let length = if pulse.from == pulse.to {
            1.
        } else {
            ((dest - start) * sign).rem_euclid(1.)
        };
        active.push(Event {
            source: index,
            target: pulse.to,
            status,
            start: pulse.start,
            duration: visual_duration(pulse, s),
            position: (start + sign * length * t).rem_euclid(1.) * 12.,
            width,
            lane: pulse.lane,
            strength: power * pulse.strength * (std::f32::consts::PI * t).sin().sqrt(),
            reverse,
        });
    }
    if active.len() > 40 {
        active.sort_by(|a, b| b.strength.total_cmp(&a.strength));
        let mut seen = std::collections::HashSet::new();
        let mut top = 0;
        for i in 0..active.len() {
            let thread = threads
                .get(active[i].source)
                .copied()
                .unwrap_or(active[i].lane);
            if seen.insert(thread) {
                active.swap(top, i);
                top += 1;
                if top == 40 {
                    break;
                }
            }
        }
        active[top..].sort_by(|a, b| b.strength.total_cmp(&a.strength));
        active.truncate(40);
    }
    active
}

#[test]
fn mixed_language_repository_samples_match_the_renderer() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for dir in ["a", "b"] {
        std::fs::create_dir(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("a/main.rs"), "fn main(){}").unwrap();
    std::fs::write(root.join("b/task.ps1"), "Write-Output 'hello'").unwrap();
    let ws = root.join("pair.code-workspace");
    std::fs::write(&ws, r#"{"folders":[{"path":"a"},{"path":"b"}]}"#).unwrap();
    let mut scene = Scene {
        workflow: crate::activity::scan(&ws).unwrap(),
        mode: Mode::Architectural,
        auto_detail: true,
        ..Default::default()
    };
    let counts = scene.repository_samples();
    assert_eq!(counts, [scene.counts().1 as usize, 0]);
    for (i, n) in counts.into_iter().enumerate() {
        let mut layout = scene.layout(0.);
        layout.preview_repository = Some(i);
        assert_eq!(n, layout.strands().iter().filter(|s| s[2] == 7.).count());
    }
    scene.fixed_weave = true;
    assert_eq!(scene.repository_samples(), [0, 0]);
    scene.fixed_weave = false;
    scene.mode = Mode::Obsidian;
    assert_eq!(scene.repository_samples(), [0, 0]);
}
