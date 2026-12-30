use crate::scene::Scene;
use serde::{Deserialize, Serialize};
use skrifa::outline::OutlinePen;
#[path = "lettering.rs"]
mod text;
pub(crate) fn missing(index: usize, value: &str) -> bool {
    text::missing(index, value)
}
use tiny_skia as sk;

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Finish {
    pub fx: Effects,
    pub labels: Labels,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub enabled: bool,
    pub mix: f32,
    pub grain_hold: u32,
    #[serde(deserialize_with = "read_levels", serialize_with = "write_levels")]
    pub levels: [f32; 15],
    pub weights: [f32; LOOKS.len()],
    // Bypassed looks keep their strength outside the mix and randomisation.
    pub bypassed: [f32; LOOKS.len()],
    pub overrides: u16,
    // Randomised levels underneath the stack, independent of manual overrides.
    pub foundation: [f32; 15],
}
fn write_levels<S: serde::Serializer>(levels: &[f32; 15], s: S) -> Result<S::Ok, S::Error> {
    if levels[7..].iter().all(|v| *v == 0.) {
        levels[..7].serialize(s)
    } else {
        levels.serialize(s)
    }
}
// Older scenes have only the original seven channels, in the same order.
fn read_levels<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[f32; 15], D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Levels {
        Original([f32; 7]),
        Current([f32; 15]),
    }
    Ok(match Levels::deserialize(d)? {
        Levels::Original(old) => recipe(old, [0.; 8]),
        Levels::Current(current) => current,
    })
}
const fn recipe(a: [f32; 7], b: [f32; 8]) -> [f32; 15] {
    [
        a[0], a[1], a[2], a[3], a[4], a[5], a[6], b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
    ]
}
pub const CONTROLS: [&str; 15] = [
    "Scanlines",
    "Phosphor mask",
    "RGB separation",
    "Light streaks",
    "Halation",
    "Film grain",
    "Edge falloff",
    "Dot matrix",
    "Rolling scan",
    "Tape jitter",
    "Signal echo",
    "Diffusion",
    "Monochrome",
    "Split tone",
    "Posterise",
];
// Append only. Scene files store strengths in this order.
#[rustfmt::skip]
pub const LOOKS: [(&str, [f32; 15]); 12] = [
    ("CRT monitor", recipe([0.63, 0.68, 0.32, 0., 0.12, 0.12, 0.53],[0.;8])),
    ("Scan display", recipe([0.87, 0., 0.08, 0., 0., 0.21, 0.3],[0.;8])),
    ("Anamorphic", recipe([0., 0., 0.21, 0.84, 0.38, 0.08, 0.36],[0.;8])),
    ("Soft film", recipe([0., 0., 0.05, 0., 0.65, 0.48, 0.4],[0.;8])),
    ("Prism", recipe([0., 0., 0.92, 0.35, 0.06, 0., 0.12],[0.;8])),
    ("VHS", recipe([0.38,0.,0.6,0.,0.,0.35,0.25],[0.,0.34,0.88,0.42,0.,0.,0.,0.])),
    ("Arcade", recipe([0.2,0.4,0.,0.,0.1,0.,0.3],[0.9,0.,0.,0.,0.,0.,0.,0.38])),
    ("Radar", recipe([0.45,0.,0.,0.,0.,0.,0.5],[0.2,1.,0.,0.27,0.,0.,0.,0.])),
    ("Silver print", recipe([0.,0.,0.,0.,0.,0.32,0.48],[0.,0.,0.,0.,0.12,1.,0.,0.])),
    ("Dream glow", recipe([0.,0.,0.,0.23,0.56,0.,0.18],[0.,0.,0.,0.,0.95,0.,0.,0.])),
    ("Cine colour", recipe([0.,0.,0.,0.,0.12,0.14,0.3],[0.,0.,0.,0.,0.,0.,0.95,0.])),
    ("Screen print", recipe([0.,0.,0.18,0.,0.,0.,0.1],[0.42,0.,0.,0.,0.,0.,0.44,1.])),
];
#[test]
fn looks_stack_reversibly_and_keep_manual_edits() {
    let mut f = Effects::default();
    f.set_weight(2, 1.);
    assert_eq!(f.levels, LOOKS[2].1);
    f.set_weight(5, 0.65);
    assert!(f.levels[2] > LOOKS[2].1[2] && f.levels[9] > 0.);
    let saved = serde_json::to_string(&f).unwrap();
    assert_eq!(serde_json::from_str::<Effects>(&saved).unwrap(), f);
    f.set_weight(5, 0.);
    assert_eq!(f.levels, LOOKS[2].1);
    f.set_level(2, 0.);
    for i in 0..LOOKS.len() {
        f.set_weight(i, 1.);
    }
    assert_eq!(f.levels[2], 0.);
    assert!(f.levels.iter().all(|v| (0.0..=1.).contains(v)));
    f.overrides = 0;
    f.rebuild();
    assert!(f.levels[2] > 0.);
    for i in 0..LOOKS.len() {
        f.set_weight(i, 0.);
    }
    assert!(!f.active());
}
#[test]
fn bypassing_initial_crt_preserves_the_mix_on_next_edit() {
    let mut fx = Effects::default();
    fx.toggle_enabled();
    assert!(fx.active());
    fx.toggle_enabled();
    assert!(!fx.active());
    assert_eq!(fx.level(0), LOOKS[0].1[0]);
    fx.set_level(9, 0.7);
    let mut expected = LOOKS[0].1;
    expected[9] = 0.7;
    assert_eq!(fx.levels, expected);
    assert_eq!(fx.weights[0], 1.);
}
#[test]
fn bypass_restores_saved_strength_and_preserves_manual_edits() {
    let mut fx = Effects::default();
    fx.set_weight(5, 0.37);
    fx.set_level(2, 0.6);
    let original = fx.clone();
    fx.toggle_bypass(5);
    assert_eq!(fx.levels[9], 0.);
    assert_eq!(fx.levels[2], 0.6);
    let mut loaded: Effects = serde_json::from_str(&serde_json::to_string(&fx).unwrap()).unwrap();
    loaded.toggle_bypass(5);
    assert_eq!(loaded, original);
    loaded.toggle_bypass(5);
    loaded.set_weight(5, 0.);
    assert_eq!(loaded.bypassed[5], 0.);
}
#[test]
fn original_effects_load_and_extend() {
    let mut manual = Effects::default();
    manual.set_level(9, 0.7);
    assert_eq!(manual.levels.iter().sum::<f32>(), 0.7);
    assert_eq!(manual.stack(), [0.; LOOKS.len()]);
    let mut scene = Scene::default();
    scene.finish.fx.set_weight(5, 0.6);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("stack.json");
    crate::export::save(&file, &scene).unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(doc["version"], 3);
    let rolled = dir.path().join("randomised.json");
    let mut randomised = scene.clone();
    randomised.finish.fx.foundation[0] = 0.3;
    randomised.finish.fx.rebuild();
    crate::export::save(&rolled, &randomised).unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&rolled).unwrap()).unwrap();
    assert_eq!(saved["version"], 4);
    assert_eq!(
        crate::export::load(&rolled).unwrap().finish,
        randomised.finish
    );
    assert_eq!(crate::export::load(&file).unwrap().finish, scene.finish);
    let mut f: Effects =
        serde_json::from_str(r#"{"enabled":true,"levels":[0,0,0.21,0.84,0.38,0.08,0.36]}"#)
            .unwrap();
    assert_eq!(f.levels, LOOKS[2].1);
    f.set_weight(6, 1.);
    assert_eq!(f.weights[2], 1.);
    assert!(f.levels[7] > 0.);
    assert!(serde_json::from_str::<Effects>(r#"{"levels":[1,1]}"#).is_err());
}
impl Default for Effects {
    fn default() -> Self {
        Self {
            enabled: false,
            mix: 0.8,
            grain_hold: 1,
            levels: LOOKS[0].1,
            weights: [0.; LOOKS.len()],
            bypassed: [0.; LOOKS.len()],
            overrides: 0,
            foundation: [0.; 15],
        }
    }
}
impl Effects {
    // Recognise old single-look scenes without changing them just by opening the panel.
    pub fn stack(&self) -> [f32; LOOKS.len()] {
        let mut weights = self.weights;
        if self.foundation == [0.; 15]
            && self.overrides == 0
            && self.bypassed == [0.; LOOKS.len()]
            && weights == [0.; LOOKS.len()]
            && (self.enabled || self.levels != LOOKS[0].1)
            && let Some(i) = LOOKS.iter().position(|(_, v)| *v == self.levels)
        {
            weights[i] = 1.;
        }
        weights
    }
    fn capture_stack(&mut self) {
        self.weights = self.stack();
        if self.foundation == [0.; 15]
            && self.weights == [0.; LOOKS.len()]
            && self.levels != LOOKS[0].1
        {
            for (i, v) in self.levels.iter().enumerate() {
                if *v > 0. {
                    self.overrides |= 1 << i;
                }
            }
        }
    }
    pub fn level(&self, i: usize) -> f32 {
        if self.dormant() { 0. } else { self.levels[i] }
    }
    pub fn look_can_roll(&self, index: usize, locks: &crate::locks::Locks, group: bool) -> bool {
        LOOKS[index].1.iter().enumerate().any(|(i, v)| {
            *v > 0.
                && !locks.locked(crate::locks::Field::FxLevel(i))
                && (group || self.overrides & (1 << i) == 0)
        })
    }
    pub fn dormant(&self) -> bool {
        !self.enabled
            && self.overrides == 0
            && self.foundation == [0.; 15]
            && self.levels == LOOKS[0].1
            && self.weights == [0.; LOOKS.len()]
    }
    pub fn set_level(&mut self, index: usize, level: f32) {
        let dormant = self.dormant();
        self.capture_stack();
        if dormant {
            self.levels.fill(0.);
        }
        self.enabled = true;
        self.levels[index] = level;
        self.overrides |= 1 << index;
    }
    pub fn toggle_enabled(&mut self) {
        // Once disabled, the implicit CRT look would resemble an untouched scene.
        if self.enabled {
            self.weights = self.stack();
        }
        self.enabled = !self.enabled;
    }
    pub fn toggle_bypass(&mut self, index: usize) {
        self.capture_stack();
        std::mem::swap(&mut self.weights[index], &mut self.bypassed[index]);
        self.rebuild();
    }
    pub fn set_weight(&mut self, index: usize, weight: f32) {
        self.capture_stack();
        self.bypassed[index] = 0.;
        self.weights[index] = weight;
        self.rebuild();
        if weight > 0. {
            self.enabled = true;
            if self.mix == 0. {
                self.mix = 0.8;
            }
        }
    }
    // Screen-blend from scratch so removing a look restores the exact prior mix.
    pub fn rebuild(&mut self) {
        for (i, v) in self.levels.iter_mut().enumerate() {
            if self.overrides & (1 << i) == 0 {
                *v = self
                    .weights
                    .iter()
                    .zip(&LOOKS)
                    .fold(self.foundation[i], |sum, (w, (_, look))| {
                        sum + (1. - sum) * (w * look[i])
                    });
            }
        }
    }
    pub fn active(&self) -> bool {
        self.enabled && self.mix > 0. && self.levels.iter().any(|v| *v > 0.)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub module: usize,
    pub function: Option<usize>,
    #[serde(default)]
    pub side: usize,
    #[serde(default)]
    pub offset: f32,
    pub caption: String,
    pub detail: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Labels {
    pub enabled: bool,
    pub pins: Vec<Pin>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unresolved: Vec<Pin>,
    pub source: u64,
    pub font: usize,
    pub size: f32,
    pub marker: usize,
    pub leader: usize,
    pub layout: usize,
    pub follow: bool,
    pub text: [u8; 3],
    pub accent: [u8; 3],
    pub weight: f32,
    pub plate: f32,
    pub radius: f32,
    pub pulse: bool,
    pub group: bool,
}
impl Default for Labels {
    fn default() -> Self {
        Self {
            enabled: false,
            pins: vec![],
            unresolved: vec![],
            source: 0,
            font: 0,
            size: 30.,
            marker: 0,
            leader: 1,
            layout: 0,
            follow: false,
            text: [228, 243, 248],
            accent: [83, 226, 191],
            weight: 1.35,
            plate: 0.85,
            radius: 6.,
            pulse: false,
            group: true,
        }
    }
}
pub const FONTS: [&str; 4] = ["Ubuntu Light", "Hack Mono", "Georgia", "Segoe UI"];
pub const MAX: usize = 8;
pub const CAPACITY: usize = 4096;

pub(crate) fn group_start(count: usize, phase: f32) -> usize {
    let groups = count.div_ceil(MAX);
    ((phase.rem_euclid(1.) * groups as f32) as usize).min(groups.saturating_sub(1)) * MAX
}
impl Finish {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn validate(&self) -> Result<(), String> {
        let l = &self.labels;
        if !self
            .fx
            .levels
            .iter()
            .chain(&self.fx.weights)
            .chain(&self.fx.bypassed)
            .chain(&self.fx.foundation)
            .chain([&self.fx.mix, &l.plate])
            .all(|v| (0.0..=1.).contains(v))
            || self
                .fx
                .weights
                .iter()
                .zip(self.fx.bypassed)
                .any(|(w, b)| *w > 0. && b > 0.)
            || self.fx.overrides >> CONTROLS.len() != 0
            || !(1..=120).contains(&self.fx.grain_hold)
            || !(12.0..=44.).contains(&l.size)
            || !(0.5..=4.).contains(&l.weight)
            || !(2.0..=16.).contains(&l.radius)
            || l.font >= FONTS.len()
            || l.marker >= 4
            || l.leader >= 4
            || l.layout >= 4
            || l.retained() > CAPACITY
            || l.pins.iter().chain(&l.unresolved).any(|p| {
                p.side > 2
                    || !(-40.0..=40.).contains(&p.offset)
                    || [&p.caption, &p.detail]
                        .iter()
                        .any(|s| s.chars().count() > 160 || s.chars().any(char::is_control))
            })
        {
            return Err("Invalid effects or diagram settings".into());
        }
        Ok(())
    }
}
impl Pin {
    pub(crate) fn generated(
        p: &crate::structure::Profile,
        module: usize,
        function: Option<usize>,
    ) -> Option<Self> {
        let file = p.local.paths.get(module)?.rsplit(['/', '\\']).next()?;
        let m = p.modules.get(module)?;
        let (caption, detail) = if let Some(id) = function {
            let sym = p.local.symbols.get(id)?;
            let (name, line) = sym.rsplit_once(" · ").unwrap_or((sym, ""));
            (name, format!("{file} · {line}"))
        } else {
            (
                file,
                format!("{} functions · {} calls", m.functions, m.calls),
            )
        };
        let clean = |s: &str| s.chars().filter(|c| !c.is_control()).take(160).collect();
        Some(Self {
            module,
            function,
            side: 0,
            offset: 0.,
            caption: clean(caption),
            detail: clean(&detail),
        })
    }
    pub(crate) fn relink(&mut self, old: Self) {
        self.caption = old.caption;
        self.side = old.side;
        self.offset = old.offset;
    }
}
impl Labels {
    pub fn retained(&self) -> usize {
        self.pins.len() + self.unresolved.len()
    }

    pub fn refresh(&mut self, old: &crate::activity::Workflow, new: &crate::activity::Workflow) {
        if self.retained() == 0 {
            return;
        }
        let a = &old.profile;
        let b = &new.profile;
        if a.local.editor_document != b.local.editor_document
            || a.local.remote_sources != b.local.remote_sources
            || a.local.url != b.local.url
            || a.local.roots != b.local.roots && !a.local.paths.is_empty()
        {
            self.unresolved.append(&mut self.pins);
            self.source = new.fingerprint;
            return;
        }
        if self.source == new.fingerprint
            && (a.local.paths.is_empty()
                || (a.local.paths == b.local.paths
                    && a.local.symbols == b.local.symbols
                    && a.modules == b.modules))
        {
            return;
        }
        // Index once per refresh. Duplicate names must remain unresolved.
        let mut paths = std::collections::HashMap::new();
        for (i, path) in b.local.paths.iter().enumerate() {
            paths
                .entry(path)
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
        fn symbol_index(
            profile: &crate::structure::Profile,
        ) -> std::collections::HashMap<(usize, &str), Option<usize>> {
            let mut symbols = std::collections::HashMap::new();
            for (i, (sym, f)) in profile
                .local
                .symbols
                .iter()
                .zip(&profile.functions)
                .enumerate()
            {
                if let Some((name, _)) = sym.rsplit_once(" · ") {
                    symbols
                        .entry((f.module, name))
                        .and_modify(|v| *v = None)
                        .or_insert(Some(i));
                }
            }
            symbols
        }
        let previous_symbols = symbol_index(a);
        let symbols = symbol_index(b);
        let remap = |pin: &mut Pin| -> Option<()> {
            let path = a.local.paths.get(pin.module)?;
            let module = paths.get(path).copied().flatten()?;
            let function = if let Some(id) = pin.function {
                let (name, _) = a.local.symbols.get(id)?.rsplit_once(" · ")?;
                if previous_symbols.get(&(pin.module, name)) != Some(&Some(id)) {
                    return None;
                }
                Some(symbols.get(&(module, name)).copied().flatten()?)
            } else {
                None
            };
            if Pin::generated(a, pin.module, pin.function)?.detail == pin.detail {
                pin.detail = Pin::generated(b, module, function)?.detail;
            }
            pin.function = function;
            pin.module = module;
            Some(())
        };
        self.pins.retain_mut(|pin| {
            if remap(pin).is_some() {
                true
            } else {
                self.unresolved.push(pin.clone());
                false
            }
        });
        self.source = new.fingerprint;
    }
    pub fn clear(&mut self) {
        self.pins.clear();
        self.unresolved.clear();
        self.source = 0;
        self.enabled = false;
    }
    // Projected vertex addresses, using the same strand reduction as Scene::strands.
    pub fn anchors(&self, s: &Scene, routes: &[[f32; 4]], phase: f32) -> Vec<(usize, u64)> {
        let p = &s.workflow.profile;
        if !self.enabled
            || self.pins.is_empty()
            || s.fixed_weave
            || s.mode == crate::mapping::Mode::Obsidian
            || self.source != s.workflow.fingerprint
            || p.modules.is_empty()
        {
            return vec![];
        }
        let count = s.filaments as usize;
        let focus = s.live.focus.filter(|&f| f < p.functions.len());
        let n = s.steps() as usize;

        self.pins
            .iter()
            .enumerate()
            .skip(group_start(self.pins.len(), phase))
            .take(MAX)
            .filter_map(|(index, pin)| {
                if pin.module >= p.modules.len() {
                    return None;
                }
                let home = pin.module as f32 / p.modules.len() as f32;
                let mut strand = None;
                if let Some(f) = pin.function {
                    if p.functions.get(f)?.module != pin.module {
                        return None;
                    }
                    strand = (0..count).find(|&i| crate::live::function(p, i, count, focus) == f);
                }
                // A reduced weave may not allocate a separate strand for every function.
                // Use its module's home on the continuous path in that case.
                let id = match strand {
                    Some(id) => id,
                    None => {
                        routes
                            .iter()
                            .enumerate()
                            .min_by(|(_, a), (_, b)| {
                                let distance = |route: &[f32; 4]| {
                                    let d = (route[0] - home).abs();
                                    d.min(1. - d)
                                };
                                distance(a).total_cmp(&distance(b))
                            })?
                            .0
                    }
                };
                let position = if strand.is_some() && !p.links.is_empty() {
                    routes.get(id)?[0]
                } else if strand.is_some() {
                    home + 0.22 / (s.sections as usize).max(p.modules.len()) as f32
                } else {
                    home
                };
                let step = ((position * n as f32).round() as usize) % n;
                Some((index, ((id * n + step) * 32) as u64))
            })
            .collect()
    }
}

pub fn face(index: usize) -> Option<&'static [u8]> {
    static LOCAL: std::sync::OnceLock<[Option<Vec<u8>>; 2]> = std::sync::OnceLock::new();
    match index {
        0 => Some(epaint_default_fonts::UBUNTU_LIGHT),
        1 => Some(epaint_default_fonts::HACK_REGULAR),
        2 | 3 => LOCAL.get_or_init(|| {
            ["georgia.ttf", "segoeui.ttf"].map(|name| {
                let dir = std::env::var_os("WINDIR")?;
                std::fs::read(std::path::PathBuf::from(dir).join("Fonts").join(name)).ok()
            })
        })[index - 2]
            .as_deref(),
        _ => None,
    }
}
struct Pen<'a>(&'a mut sk::PathBuilder, f32, f32);
impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(self.1 + x, self.2 - y)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(self.1 + x, self.2 - y)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0
            .quad_to(self.1 + a, self.2 - b, self.1 + x, self.2 - y)
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(
            self.1 + a,
            self.2 - b,
            self.1 + c,
            self.2 - d,
            self.1 + x,
            self.2 - y,
        )
    }
    fn close(&mut self) {
        self.0.close()
    }
}
fn ink(rgb: [u8; 3], a: u8) -> sk::Paint<'static> {
    let mut p = sk::Paint::default();
    p.set_color_rgba8(rgb[0], rgb[1], rgb[2], a);
    p
}
struct Item {
    anchor: [f32; 2],
    left: bool,
    leader: Option<sk::Path>,
    title: Option<sk::Path>,
    sub: Option<sk::Path>,
    rect: sk::Rect,
}
pub struct Diagram {
    items: Vec<Item>,
    size: f32,
    scale: f32,
    phase: f32,
    width: f32,
}
impl Diagram {
    pub fn new(s: &Scene, points: Vec<(usize, [f32; 2])>, phase: f32) -> Self {
        let cfg = &s.finish.labels;
        let (w, h) = (s.width as f32, s.height as f32);
        let scale = (h / 1080.).min(w / 1200.);
        let size = cfg.size * scale;
        let mut items: Vec<Item> = vec![];
        let on_left = |i: usize| match cfg.pins[i].side {
            1 => true,
            2 => false,
            _ => i.is_multiple_of(2),
        };
        let first = group_start(cfg.pins.len(), phase);
        let end = (first + MAX).min(cfg.pins.len());
        for (i, anchor) in points {
            let pin = &cfg.pins[i];
            let left = on_left(i);
            let rows = (first..end).filter(|&j| on_left(j) == left).count();
            let rank = (first..i).filter(|&j| on_left(j) == left).count();
            let y = h * (0.1 + 0.8 * (rank as f32 + 0.5) / rows as f32 + pin.offset / 100.);
            let max = (w * 0.31 - size).max(size * 2.);
            let (title, tw) = if cfg.layout == 3 {
                (None, 0.)
            } else {
                text::lettering(cfg.font, &pin.caption, size, max)
            };
            let (sub, sw) = if cfg.layout == 0 {
                text::lettering(cfg.font, &pin.detail, size * 0.76, max)
            } else {
                (None, 0.)
            };
            let width = tw.max(sw) + size * 1.1;
            let height = size * if sub.is_some() { 2.72 } else { 1.65 };
            let x = if left { w * 0.025 } else { w * 0.975 - width };
            let Some(rect) =
                sk::Rect::from_xywh(x, (y - height / 2.).clamp(0., h - height), width, height)
            else {
                continue;
            };
            let mut rect = rect;
            let mut left = left;
            if cfg.layout == 2 || cfg.follow && cfg.layout < 2 {
                // Search both sides by increasing distance, keeping text within
                // the canvas. Never reuse an occupied tag position.
                'place: for row in 0..=MAX * 2 {
                    let offset = (row.div_ceil(2) as f32) * if row % 2 == 0 { 1. } else { -1. };
                    let top = (anchor[1] + h * pin.offset / 100. - height / 2.
                        + offset * (height + size * 0.15))
                        .clamp(0., h - height);
                    for side in [false, true] {
                        if pin.side != 0 && side != left {
                            continue;
                        }
                        let x = if side {
                            anchor[0] - width - size
                        } else {
                            anchor[0] + size
                        };
                        if x < 0. || x + width > w {
                            continue;
                        }
                        let Some(r) = sk::Rect::from_xywh(x, top, width, height) else {
                            continue;
                        };
                        if items.iter().any(|old| old.rect.intersect(&r).is_some()) {
                            continue;
                        }
                        rect = r;
                        left = side;
                        break 'place;
                    }
                }
            }
            items.push(Item {
                anchor,
                left,
                leader: None,
                title,
                sub,
                rect,
            });
        }
        // At maximum size eight two-line plates plus gaps fit within 1080 scaled pixels.
        // Reserve space for later rows before applying each requested position.
        if cfg.layout < 3 {
            for left in [true, false] {
                let mut column: Vec<_> = items
                    .iter_mut()
                    .filter(|it| it.left == left || cfg.layout == 2 || cfg.follow)
                    .collect();
                column.sort_by(|a, b| a.rect.top().total_cmp(&b.rect.top()));
                if column.iter().enumerate().any(|(i, it)| {
                    column[..i]
                        .iter()
                        .any(|other| other.rect.intersect(&it.rect).is_some())
                }) {
                    let gap = size * 0.15;
                    let mut remaining =
                        column.iter().map(|it| it.rect.height() + gap).sum::<f32>() - gap;
                    let mut top = 0_f32;
                    for it in column {
                        let r = it.rect;
                        let y = r.top().min(h - remaining).max(top);
                        if let Some(moved) = sk::Rect::from_xywh(r.x(), y, r.width(), r.height()) {
                            it.rect = moved;
                        }
                        top = y + r.height() + gap;
                        remaining -= r.height() + gap;
                    }
                }
                if cfg.layout == 2 || cfg.follow {
                    break;
                }
            }
        }
        let mut diagram = Self {
            items,
            size,
            scale,
            phase,
            width: w,
        };
        if cfg.layout < 3 && cfg.leader != 3 {
            let bend = diagram.elbow(cfg);
            for it in &mut diagram.items {
                let a = if it.left {
                    it.rect.right()
                } else {
                    it.rect.left()
                };
                let b = it.rect.y() + it.rect.height() * 0.5;
                let mut pb = sk::PathBuilder::new();
                pb.move_to(a, b);
                if bend > 0. {
                    pb.line_to(a + if it.left { bend } else { -bend }, b);
                }
                pb.line_to(it.anchor[0], it.anchor[1]);
                it.leader = pb.finish();
            }
        }
        diagram
    }
    fn elbow(&self, cfg: &Labels) -> f32 {
        match (cfg.leader, cfg.layout) {
            (1, 2) => self.size * 0.5,
            (1, _) if cfg.follow => self.size * 0.5,
            (1, _) => self.size,
            _ => 0.,
        }
    }
    fn paint(&self, cfg: &Labels, pix: &mut sk::Pixmap, origin: [u32; 2]) {
        let t = sk::Transform::from_translate(-(origin[0] as f32), -(origin[1] as f32));
        let sz = self.size;
        let left = origin[0] as f32;
        let top = origin[1] as f32;
        let right = left + pix.width() as f32;
        let bottom = top + pix.height() as f32;
        let overlaps = |r: sk::Rect, pad: f32| {
            r.left() - pad < right
                && r.right() + pad > left
                && r.top() - pad < bottom
                && r.bottom() + pad > top
        };
        let accent = ink(cfg.accent, 255);
        let width = (cfg.weight * self.scale).max(0.7);
        let stroke = sk::Stroke {
            width,
            ..Default::default()
        };
        let line = sk::Stroke {
            dash: if cfg.leader == 2 {
                sk::StrokeDash::new(vec![width * 4., width * 3.], 0.)
            } else {
                None
            },
            ..stroke.clone()
        };
        for (index, it) in self.items.iter().enumerate() {
            let [x, y] = it.anchor;
            let mut radius = (cfg.radius * self.scale).max(1.5);
            if cfg.pulse {
                radius *= 1. + 0.2 * (self.phase * std::f32::consts::TAU * 3.).sin();
            }
            if let Some(path) = &it.leader
                && overlaps(path.bounds(), width * 4. + 3.)
            {
                pix.stroke_path(path, &ink(cfg.accent, 182), &line, t, None);
            }
            let pad = radius * 2.5 + width + 3.;
            if x + pad < left || x - pad > right || y + pad < top || y - pad > bottom {
                continue;
            }
            // Keep every leader but draw a shared anchor once.
            if cfg.group
                && self.items[..index]
                    .iter()
                    .any(|prev| prev.anchor == it.anchor)
            {
                continue;
            }
            let fill = |p: &mut sk::Pixmap, path: &sk::Path, paint: &sk::Paint<'_>| {
                p.fill_path(path, paint, sk::FillRule::Winding, t, None)
            };
            if let Some(dot) = sk::PathBuilder::from_circle(x, y, radius) {
                match cfg.marker {
                    1 => fill(pix, &dot, &accent),
                    2 => {
                        let mut pb = sk::PathBuilder::new();
                        pb.move_to(x - radius * 1.5, y);
                        pb.line_to(x + radius * 1.5, y);
                        pb.move_to(x, y - radius * 1.5);
                        pb.line_to(x, y + radius * 1.5);
                        if let Some(path) = pb.finish() {
                            pix.stroke_path(&path, &accent, &stroke, t, None);
                        }
                    }
                    3 => {
                        for (k, alpha) in [(2.5, 28), (1.7, 55), (1., 230)] {
                            if let Some(halo) = sk::PathBuilder::from_circle(x, y, k * radius) {
                                fill(pix, &halo, &ink(cfg.accent, alpha));
                            }
                        }
                    }
                    _ => {
                        fill(pix, &dot, &ink([5, 14, 19], 170));
                        pix.stroke_path(&dot, &accent, &stroke, t, None);
                        if let Some(core) = sk::PathBuilder::from_circle(x, y, radius * 0.32) {
                            fill(pix, &core, &accent);
                        }
                    }
                }
            }
        }
        if cfg.layout == 3 {
            return;
        }
        for it in &self.items {
            if !overlaps(it.rect, sz * 1.5 + 3.) {
                continue;
            }
            let r = it.rect;
            let (x, y) = (r.x(), r.y());
            pix.fill_rect(r, &ink([5, 13, 20], (cfg.plate * 255.) as u8), t, None);
            let tx = x + sz * 0.55;
            for (path, baseline, col) in [
                (
                    &it.title,
                    if it.sub.is_some() { 1.12 } else { 1.15 },
                    cfg.text,
                ),
                (&it.sub, 2.15, cfg.accent),
            ] {
                if let Some(path) = path {
                    let shift = sk::Transform::from_translate(
                        tx - origin[0] as f32,
                        y + sz * baseline - origin[1] as f32,
                    );
                    pix.fill_path(path, &ink(col, 255), sk::FillRule::Winding, shift, None);
                }
            }
        }
    }

    // The leader is a segment from the plate edge (or elbow) to the marker.
    // Bound only its intersection with this strip, including stroke and AA.
    fn spans(&self, cfg: &Labels, top: f32, bottom: f32) -> Vec<(usize, usize)> {
        let mut spans = Vec::with_capacity(3 * self.items.len());
        let mut add = |a: f32, b: f32| {
            let x = (a.floor() as usize).min(self.width as usize);
            let end = (b.ceil() as usize).min(self.width as usize);
            if x < end {
                spans.push((x, end));
            }
        };
        let pad = 3. + cfg.weight * self.scale * 3.;
        let radius = pad + (cfg.radius * self.scale).max(1.5) * 3.;
        for it in &self.items {
            let [x, y] = it.anchor;
            if y + radius >= top && y - radius <= bottom {
                add(x - radius, x + radius);
            }
            if cfg.layout == 3 {
                continue;
            }
            let r = it.rect;
            let margin = pad + self.size * 1.5;
            if r.bottom() + margin >= top && r.top() - margin <= bottom {
                add(r.left() - margin, r.right() + margin);
            }
            if cfg.leader == 3 {
                continue;
            }
            let elbow = self.elbow(cfg);
            let a = if it.left {
                r.right() + elbow
            } else {
                r.left() - elbow
            };
            let b = r.y() + r.height() * 0.5;
            if y.min(b) > bottom + pad || y.max(b) < top - pad {
                continue;
            }
            if (y - b).abs() < 1. {
                add(a.min(x) - pad, a.max(x) + pad);
            } else {
                let at = |v: f32| a + (x - a) * ((v - b) / (y - b)).clamp(0., 1.);
                let (u, v) = (at(top - pad), at(bottom + pad));
                add(u.min(v) - pad, u.max(v) + pad);
            }
        }
        spans.sort_unstable();
        let mut out: Vec<(usize, usize)> = vec![];
        for (x, end) in spans {
            if let Some(last) = out.last_mut()
                && x <= last.1 + 32
            {
                last.1 = last.1.max(end);
            } else {
                out.push((x, end));
            }
        }
        out
    }
    // Bound scratch memory even during very wide strip exports.
    pub fn blend(
        &self,
        cfg: &Labels,
        data: &mut [u8],
        [y, strip_rows]: [u32; 2],
        bpp: usize,
        hdr: bool,
        crop: Option<[u32; 4]>,
    ) -> Result<(), String> {
        // Retain the full export's label raster grid but composite only pixels
        // inside the compact intersection of this strip and the proof.
        let [cx, cy, cw, ch] = crop.unwrap_or([0, y, self.width as u32, strip_rows]);
        let rows = strip_rows as usize;
        let first = y.max(cy);
        let last = (y + strip_rows).min(cy + ch);
        debug_assert_eq!(data.len(), (last - first) as usize * cw as usize * bpp);
        for top in (0..rows).step_by(256) {
            let h = (rows - top).min(256);
            // Preserve the export's rasterisation boundaries for exact crop parity.
            let y0 = y + top as u32;
            if y0 >= last || y0 + h as u32 <= first {
                continue;
            }
            for (start, end) in self.spans(
                cfg,
                (y as usize + top) as f32,
                (y as usize + top + h) as f32,
            ) {
                for left in (start..end).step_by(2048) {
                    let w = (end - left).min(2048);
                    let x0 = left.max(cx as usize);
                    let x1 = (left + w).min((cx + cw) as usize);
                    if x0 >= x1 {
                        continue;
                    }
                    let mut pix = sk::Pixmap::new(w as u32, h as u32)
                        .ok_or("Diagram buffer allocation failed")?;
                    self.paint(cfg, &mut pix, [left as u32, y + top as u32]);
                    for (i, row) in pix.data().chunks_exact(w * 4).enumerate() {
                        let row_y = y0 + i as u32;
                        if !(first..last).contains(&row_y) {
                            continue;
                        }
                        let offset = (((row_y - first) * cw) as usize + x0 - cx as usize) * bpp;
                        for (fg, bg) in row[(x0 - left) * 4..(x1 - left) * 4]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .zip(data[offset..].chunks_exact_mut(bpp))
                        {
                            if fg[3] != 0 {
                                over(bg, fg, hdr);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
fn over(dst: &mut [u8], src: &[u8], hdr: bool) {
    let a = src[3] as f32 / 255.;
    if dst.len() == 4 {
        let keep = (1. - a) * dst[3] as f32 / 255.;
        for i in 0..3 {
            dst[i] = ((src[i] as f32 + keep * dst[i] as f32) / (a + keep)).round() as u8;
        }
        dst[3] = ((a + keep) * 255.).round() as u8;
    } else if hdr {
        for (i, d) in dst.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let back = half::f16::from_le_bytes(*d).to_f32();
            let front = (src[i] as f32 / src[3] as f32).powf(2.2) * a;
            *d = half::f16::from_f32(front + (1. - a) * back).to_le_bytes();
        }
    } else {
        let d = dst.as_chunks_mut::<2>().0;
        let keep = (1. - a) * u16::from_be_bytes(d[3]) as f32 / 65535.;
        for i in 0..3 {
            let c = (src[i] as f32 * 257. + keep * u16::from_be_bytes(d[i]) as f32) / (a + keep);
            d[i] = (c.round() as u16).to_be_bytes();
        }
        d[3] = (((a + keep) * 65535.).round() as u16).to_be_bytes();
    }
}

#[test]
fn projected_pin_and_effects() {
    let _lock = crate::gpu::test_adapter();
    let mut renderer = crate::gpu::Renderer::new().unwrap();
    let mut s = Scene {
        width: 1280,
        height: 720,
        ..Default::default()
    };
    let base = renderer.draw(&s, 0).unwrap();
    s.finish.fx.enabled = true;
    for (_, look) in LOOKS {
        s.finish.fx.levels = look;
        let rendered = renderer.draw(&s, 0).unwrap();
        assert_eq!(base == rendered, look == [0.; 15]);
    }
    s.finish.fx.enabled = false;
    let w = crate::activity::from_buffer(
        "fn main(){ scan(); }\nfn scan(){ analyse(); }\nfn analyse(){}",
        "pipeline.rs",
    )
    .unwrap();
    crate::live::apply(&mut s, w);
    let clean = renderer.draw(&s, 0).unwrap();
    let l = &mut s.finish.labels;
    l.source = s.workflow.fingerprint;
    l.size = 27.;
    for (i, f) in s.workflow.profile.functions.iter().enumerate() {
        l.pins.push(Pin {
            side: 0,
            offset: 0.,
            module: f.module,
            function: Some(i),
            caption: s.workflow.profile.local.symbols[i]
                .split(" ·")
                .next()
                .unwrap()
                .into(),
            detail: format!(
                "pipeline.rs · {}",
                s.workflow.profile.local.symbols[i]
                    .split(" · ")
                    .nth(1)
                    .unwrap()
            ),
        });
    }
    assert_eq!(l.pins.len(), 3);
    assert!(clean == renderer.draw(&s, 0).unwrap());
    s.finish.labels.enabled = true;
    let marked = renderer.draw(&s, 0).unwrap();
    assert!(marked != clean);
    assert!(marked == renderer.draw(&s, s.count()).unwrap());
    let loaded: Scene = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert!(marked == renderer.draw(&loaded, 0).unwrap());
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        image::save_buffer(
            std::path::PathBuf::from(dir).join("diagram.png"),
            &marked,
            s.width,
            s.height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    for hdr in [false, true] {
        let mut dst = vec![];
        renderer
            .stream16(
                &s,
                0,
                &mut dst,
                &std::sync::atomic::AtomicBool::new(false),
                hdr,
            )
            .unwrap();
        assert_eq!(dst.len(), 1280 * 720 * 8);
    }
    crate::live::apply(&mut s, crate::activity::from_text("other").unwrap());
    assert!(s.finish.labels.pins.is_empty());
    assert_eq!(s.finish.labels.retained(), 0);
}

#[test]
fn pin_refresh_versioning_and_inline_layout() {
    let mut s = Scene::default();
    let source = |code: &str| crate::activity::from_buffer(code, "flow.rs").unwrap();
    crate::live::apply(&mut s, source("fn stage(){}"));
    s.finish.labels = Labels {
        enabled: true,
        source: s.workflow.fingerprint,
        layout: 2,
        pins: vec![Pin {
            side: 0,
            offset: 0.,
            module: 0,
            function: Some(0),
            caption: "Dispatch".into(),
            detail: "flow.rs · line 1".into(),
        }],
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("annotated.json");
    crate::export::save(&path, &s).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(json["version"], 2);
    let mut copy = crate::export::load(&path).unwrap();
    crate::live::apply(&mut copy, source("fn stage(){}"));
    assert_eq!(copy.finish, s.finish);
    crate::live::map_workflow(&mut s, source("// note\nfn stage(){}"));
    assert_eq!(s.finish.labels.pins[0].detail, "flow.rs · line 2");
    assert_eq!(s.finish.labels.pins[0].caption, "Dispatch");
    let mut adjusted = s.clone();
    adjusted.finish.labels.layout = 0;
    adjusted.finish.labels.pins[0].side = 2;
    adjusted.finish.labels.pins[0].offset = 15.;
    let d = Diagram::new(&adjusted, vec![(0, [500., 500.])], 0.);
    assert!(!d.items[0].left && d.items[0].rect.y() > 540.);
    adjusted.finish.labels.follow = true;
    let near = Diagram::new(&adjusted, vec![(0, [500., 500.])], 0.);
    let moved = Diagram::new(&adjusted, vec![(0, [600., 520.])], 0.5);
    assert!((moved.items[0].rect.x() - near.items[0].rect.x() - 100.).abs() < 0.01);
    assert!((moved.items[0].rect.y() - near.items[0].rect.y() - 20.).abs() < 0.01);
    adjusted
        .finish
        .labels
        .pins
        .resize(MAX + 1, adjusted.finish.labels.pins[0].clone());
    let indices = |phase| {
        adjusted
            .finish
            .labels
            .anchors(&adjusted, &adjusted.strands(), phase)
            .into_iter()
            .map(|p| p.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(indices(0.), (0..MAX).collect::<Vec<_>>());
    assert_eq!(indices(0.75), [MAX]);
    assert_eq!(indices(1.), indices(0.));
    let mut crowded = s.clone();
    crowded.finish.labels.pins = vec![s.finish.labels.pins[0].clone(); MAX];
    let d = Diagram::new(&crowded, (0..MAX).map(|i| (i, [960., 540.])).collect(), 0.);
    for (i, item) in d.items.iter().enumerate() {
        assert!(
            d.items[..i]
                .iter()
                .all(|other| item.rect.intersect(&other.rect).is_none())
        );
    }
    crate::live::map_workflow(&mut s, source("fn other(){}"));
    assert!(s.finish.labels.pins.is_empty());
    assert_eq!(s.finish.labels.unresolved[0].caption, "Dispatch");
    assert!(s.finish.labels.anchors(&s, &s.strands(), 0.).is_empty());
    s.finish.labels.clear();
    assert_eq!(s.finish.labels.retained(), 0);
}
#[test]
fn all_families_reflect_control_edits() {
    let _lock = crate::gpu::test_adapter();
    let mut r = crate::gpu::Renderer::new().unwrap();
    let mut s = Scene {
        width: 480,
        height: 270,
        ..Scene::default()
    };
    for family in crate::visual::Family::ALL {
        s.visual.family = family;
        s.square = 0.;
        let a = r.draw(&s, 0).unwrap();
        s.square = 0.7;
        assert!(a != r.draw(&s, 0).unwrap(), "{family:?} did not react");
    }
}

#[test]
fn removing_one_of_two_same_named_methods_requires_relinking() {
    let old = crate::activity::from_buffer(
        "impl A { fn draw() {} }\nimpl B { fn draw() {} }",
        "test.rs",
    )
    .unwrap();
    let new = crate::activity::from_buffer("impl B { fn draw() {} }", "test.rs").unwrap();
    let pins = vec![
        Pin::generated(&old.profile, 0, Some(0)).unwrap(),
        Pin::generated(&old.profile, 0, Some(1)).unwrap(),
    ];
    let mut labels = Labels {
        source: old.fingerprint,
        pins: pins.clone(),
        ..Default::default()
    };
    labels.refresh(&old, &new);
    assert!(labels.pins.is_empty());
    assert_eq!(labels.unresolved, pins);
}

#[test]
fn generated_details_refresh_and_relink_keeps_placement() {
    let old = crate::activity::from_buffer("fn step(){}", "test.rs").unwrap();
    let new = crate::activity::from_buffer("// change\nfn step(){draw();}\nfn draw(){}", "test.rs")
        .unwrap();
    let mut pin = Pin::generated(&old.profile, 0, Some(0)).unwrap();
    pin.detail = "Compare with baseline 1".into();
    pin.side = 2;
    pin.offset = 25.;
    pin.caption = "Custom".into();
    let mut labels = Labels {
        source: old.fingerprint,
        pins: vec![pin.clone(), Pin::generated(&old.profile, 0, None).unwrap()],
        ..Default::default()
    };
    labels.refresh(&old, &new);
    assert_eq!(labels.pins[0].detail, pin.detail);
    assert_ne!(
        Pin::generated(&old.profile, 0, None).unwrap().detail,
        labels.pins[1].detail
    );
    assert_eq!(
        labels.pins[1].detail,
        Pin::generated(&new.profile, 0, None).unwrap().detail
    );
    let mut linked = Pin::generated(&new.profile, 0, Some(0)).unwrap();
    let detail = linked.detail.clone();
    linked.relink(pin);
    assert_eq!((linked.side, linked.offset), (2, 25.));
    assert_eq!(linked.caption, "Custom");
    assert_eq!(linked.detail, detail);
}

#[test]
fn crowded_labels_fit_canvas_and_inline_elbow_is_distinct() {
    let mut s = Scene {
        width: 1920,
        height: 1080,
        ..Default::default()
    };
    s.finish.labels.size = 44.;
    for layout in 0..=2 {
        s.finish.labels.layout = layout;
        s.finish.labels.pins = vec![
            Pin {
                side: 1,
                offset: if layout == 0 { 0. } else { 40. },
                module: 0,
                function: None,
                caption: "Caption".into(),
                detail: "Detail".into()
            };
            MAX
        ];
        let diagram = Diagram::new(&s, (0..MAX).map(|i| (i, [0., 540.])).collect(), 0.);
        assert_eq!(diagram.items.len(), MAX);
        for (i, it) in diagram.items.iter().enumerate() {
            assert!(it.rect.top() >= 0. && it.rect.bottom() <= 1080.01);
            assert!(
                diagram.items[..i]
                    .iter()
                    .all(|other| it.rect.intersect(&other.rect).is_none())
            );
        }
        assert!(diagram.elbow(&s.finish.labels) > 0.);
    }
}

#[test]
fn linked_projects_cannot_share_pin_identity_by_filename() {
    let mut s = Scene::default();
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    for dir in [&a, &b] {
        std::fs::write(dir.path().join("main.rs"), "fn main(){}").unwrap();
    }
    crate::live::apply(&mut s, crate::activity::scan(a.path()).unwrap());
    s.finish.labels.source = s.workflow.fingerprint;
    let mut pin = Pin::generated(&s.workflow.profile, 0, Some(0)).unwrap();
    pin.caption = "Internal project A".into();
    s.finish.labels.pins.push(pin);
    std::fs::write(a.path().join("main.rs"), "// edit\nfn main(){}").unwrap();
    crate::live::map_workflow(&mut s, crate::activity::scan(a.path()).unwrap());
    assert_eq!(s.finish.labels.pins.len(), 1);
    crate::live::map_workflow(&mut s, crate::activity::scan(b.path()).unwrap());
    assert!(s.finish.labels.pins.is_empty());
    assert_eq!(s.finish.labels.unresolved.len(), 1);
}
