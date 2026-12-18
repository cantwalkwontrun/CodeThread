use crate::{
    project,
    structure::{Index, Profile},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::{collections::HashSet, path::Path};
pub const STAGES: [&str; 12] = [
    "Initialisation",
    "Input",
    "Dependencies",
    "Processing",
    "Decisions",
    "Calls",
    "Execution",
    "Dispatch",
    "Parallel work",
    "Validation",
    "Output",
    "Feedback",
];
pub const LANES: [&str; 4] = ["Stream 1", "Stream 2", "Stream 3", "Stream 4"];
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Workflow {
    // Bits 0..12 are hand-edited stage weights, 12..16 are stream weights.
    #[serde(skip_serializing_if = "is_unedited")]
    pub edited_weights: u16,
    pub stream_labels: Box<[String; 4]>,
    pub stage_labels: Box<[String; 12]>,
    pub profile: Arc<Profile>,
    pub weights: [f32; 12],
    pub lanes: [f32; 4],
    pub fingerprint: u64,
    pub files: u64,
    pub tokens: u64,
    pub skipped: u64,
    pub repeats: u64,
}
fn is_unedited(bits: &u16) -> bool {
    *bits == 0
}
impl Default for Workflow {
    fn default() -> Self {
        Self {
            edited_weights: 0,
            stream_labels: Default::default(),
            stage_labels: Default::default(),
            profile: Arc::default(),
            weights: [
                0.64, 0.93, 1.02, 0.8, 1.35, 0.94, 1.2, 1., 1.25, 1.16, 0.78, 0.98,
            ],
            lanes: [0.79, 1.04, 0.91, 1.26],
            fingerprint: 7389,
            files: 0,
            tokens: 0,
            skipped: 0,
            repeats: 0,
        }
    }
}
pub struct Event {
    pub source: usize,
    pub target: usize,
    pub start: f32,
    pub duration: f32,
    pub status: &'static str,
    pub position: f32,
    pub width: f32,
    pub strength: f32,
    pub lane: usize,
    pub reverse: bool,
}
struct Plan {
    decision_at: f32,
    ready: f32,
    correction: bool,
    retry: usize,
    unit: f32,
    times: [f32; 4],
}
impl Workflow {
    pub fn remember_weights(&mut self, old: &Self) {
        self.remember_defaults(&old.weights, &old.lanes);
    }
    pub(crate) fn remember_defaults(&mut self, weights: &[f32; 12], lanes: &[f32; 4]) {
        for (i, (a, b)) in self
            .weights
            .iter()
            .chain(&self.lanes)
            .zip(weights.iter().chain(lanes))
            .enumerate()
        {
            if a != b {
                self.edited_weights |= 1 << i;
            }
        }
    }
    pub fn copy_edits(&mut self, old: &Self) {
        self.stream_labels.clone_from(&old.stream_labels);
        self.stage_labels.clone_from(&old.stage_labels);
        self.edited_weights = old.edited_weights;
        for (i, (a, b)) in self
            .weights
            .iter_mut()
            .chain(&mut self.lanes)
            .zip(old.weights.iter().chain(&old.lanes))
            .enumerate()
        {
            if self.edited_weights & (1 << i) != 0 {
                *a = *b;
            }
        }
    }
    pub fn title(&self) -> &str {
        if !self.profile.local.source_title.is_empty() {
            &self.profile.local.source_title
        } else if self.files > 0 {
            "Saved analysis"
        } else {
            "Simulation"
        }
    }
    pub fn stream(&self, i: usize) -> &str {
        let custom = self.stream_labels[i].trim();
        let auto = &self.profile.local.stream_names[i];
        if !custom.is_empty() {
            custom
        } else if !auto.is_empty() {
            auto
        } else {
            LANES[i]
        }
    }
    pub fn stage(&self, i: usize) -> &str {
        let custom = self.stage_labels[i].trim();
        if custom.is_empty() { STAGES[i] } else { custom }
    }

    fn unit(&self, code: u64) -> f32 {
        (2.05 + 0.24 * ((code >> 8) & 255) as f32 / 255.) / self.weights.iter().sum::<f32>()
    }
    fn branch_time(&self, code: u64, j: usize) -> f32 {
        let variation = 0.85 + 0.30 * ((code.rotate_right(7 * j as u32)) & 31) as f32 / 31.;
        self.unit(code)
            * (self.weights[7] + self.weights[8])
            * (variation * self.lanes[j] / (self.lanes.iter().sum::<f32>() * 0.25))
                .clamp(0.42, 1.50)
    }
    // Verification is committed on the reserved, unaccelerated schedule so
    // an earlier optimisation cannot move the same feedback to a prior pass.
    fn gate(&self, id: usize) -> Plan {
        let code = self.fingerprint.rotate_right((id * 7) as u32);
        let retry = (code as usize).wrapping_add(id * 3) % 4;
        let correction = id.is_multiple_of(2) || self.repeats > self.tokens / 2;
        let unit = self.unit(code);
        let decision_at = unit * self.weights[..4].iter().sum::<f32>();
        let fork = unit * self.weights[..7].iter().sum::<f32>();
        let times = std::array::from_fn(|j| self.branch_time(code, j));
        let joined = (0..4)
            .map(|j| times[j] + if j == retry && correction { 0.33 } else { 0. })
            .fold(0f32, f32::max);
        Plan {
            decision_at,
            ready: fork + joined + self.weights[9] * unit,
            correction,
            retry,
            unit,
            times,
        }
    }
    fn verified(plans: &[Plan], launch: i32) -> bool {
        let at = |k: i32| &plans[k.rem_euclid(plans.len() as i32) as usize];
        let first = at(launch - 1).decision_at - 1.;
        let now = at(launch).decision_at;
        (1..=6).any(|offset| {
            let prev = at(launch - offset);
            let ready = prev.ready - offset as f32;
            prev.correction && ready > first && ready <= now
        })
    }
    #[cfg(test)]
    pub fn improved(&self, launch: i32, period: i32) -> bool {
        let plans: Vec<_> = (0..period as usize).map(|i| self.gate(i)).collect();
        Self::verified(&plans, launch)
    }
    // Times are measured in launch intervals. All launches repeat cyclically,
    // including jobs that started in the preceding period.
    pub fn events(&self, phase: f32, cycles: u32) -> Vec<Event> {
        let mut out = Vec::new();
        let period = cycles as i32;
        let now = phase.rem_euclid(1.) * cycles as f32;
        let plans: Vec<_> = (0..cycles as usize).map(|i| self.gate(i)).collect();
        for launch in (now.floor() as i32 - 5)..=now.floor() as i32 {
            let id = launch.rem_euclid(period) as usize;
            let age = now - launch as f32;
            let plan = &plans[id];
            let retry = plan.retry;
            let improved = Self::verified(&plans, launch);
            let improve = if improved { 0.89 } else { 1. };
            let unit = plan.unit;
            let mut segment =
                |age: f32, start: f32, duration: f32, a: f32, b: f32, lane: usize, power: f32| {
                    let t = (age - start) / duration;
                    if (0.0..1.0).contains(&t) {
                        let u = t - 0.065 * (2. * std::f32::consts::PI * t).sin();

                        let status = if a == 9. && b == 8. {
                            "Retry requested"
                        } else if a == 8. && b == 9. {
                            "Retry running"
                        } else if age >= plan.ready {
                            "Verified"
                        } else if a == 9. {
                            "Verifying"
                        } else if plan.correction && lane == plan.retry && a == 7. {
                            "Parallel checks · retry scheduled"
                        } else if (a == 4. || a == 5.) && improved {
                            "Using verified correction"
                        } else {
                            "In progress"
                        };
                        out.push(Event {
                            source: a as usize,
                            target: b as usize,
                            status,
                            start: ((launch as f32 + start) / cycles as f32).rem_euclid(1.),
                            duration: duration / cycles as f32,
                            position: a + (b - a) * u,
                            width: if a > b { 0.044 } else { 0.052 },
                            strength: power * (0.48 + 0.52 * (std::f32::consts::PI * t).sin()),
                            lane,
                            reverse: a > b,
                        });
                    }
                };

            let mut start = 0.;
            for (k, &weight) in self.weights.iter().enumerate().take(7) {
                let duration = weight * unit * if k == 4 || k == 5 { improve } else { 1. };
                for j in 0..4 {
                    segment(
                        age,
                        start,
                        duration,
                        k as f32,
                        k as f32 + 1.,
                        j,
                        if j == id % 4 { 1.3 } else { 0.22 },
                    );
                }
                start += duration;
            }
            let mut joined = start;
            for j in 0..4 {
                let duration = plan.times[j];
                segment(age, start, duration, 7., 9., j, 1.5);
                let mut end = start + duration;
                if j == retry && plan.correction {
                    segment(age, end, 0.15, 9., 8., j, 1.25);
                    segment(age, end + 0.15, 0.18, 8., 9., j, 1.7);
                    end += 0.33;
                }
                joined = joined.max(end);
            }
            // A join barrier delays output until the last result and retry.
            start = joined;
            for (k, &weight) in self.weights.iter().enumerate().skip(9) {
                let duration = if k == 9 {
                    (plan.ready - start).max(weight * unit)
                } else {
                    weight * unit
                };
                for j in 0..4 {
                    segment(age, start, duration, k as f32, k as f32 + 1., j, 0.64);
                }
                start += duration;
            }
            segment(age, joined, 0.91, 9., 4., retry, 1.2);
            segment(age, start, 0.58, 12., 9., retry, 0.85);
        }
        out
    }
}
struct Analyzer {
    nested: std::collections::HashMap<std::path::PathBuf, usize>,
    checkouts: std::collections::HashMap<std::path::PathBuf, usize>,
    scope: usize,
    index: Index,
    wf: Workflow,
    seen: HashSet<String>,
    pending: HashSet<String>,
    load: [u64; 12],
    lanes: [u64; 4],
    previous: u64,
    symbols: u64,
}
impl Analyzer {
    fn new() -> Self {
        Self {
            nested: Default::default(),
            checkouts: Default::default(),
            scope: 0,
            index: Index::default(),
            wf: Workflow {
                fingerprint: 0xcbf29ce484222325,
                ..Workflow::default()
            },
            seen: HashSet::new(),
            pending: HashSet::new(),
            load: [0; 12],
            lanes: [0; 4],
            previous: 0,
            symbols: 0,
        }
    }
    fn repository(&mut self, name: String, path: Option<std::path::PathBuf>) -> usize {
        let local = &mut self.index.profile.local;
        let id = local.repositories.len();
        let checkout = path.map_or(id, |p| *self.checkouts.entry(p).or_insert(id));
        local.repositories.push(crate::structure::Repository {
            name,
            checkout,
            ..Default::default()
        });
        self.index.isolate_repositories |= id > 0;
        id
    }
    fn feed(&mut self, text: &str) {
        self.symbols += text.chars().filter(|c| !c.is_whitespace()).count() as u64;
        for b in text.bytes() {
            self.wf.fingerprint = (self.wf.fingerprint ^ b as u64).wrapping_mul(1099511628211);
        }
        let mut prev = self.previous;
        for word in text
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|w| !w.is_empty())
        {
            let mut h = 0u64;
            for b in word.bytes() {
                h = h.wrapping_mul(131) + b as u64;
            }
            let key = word.to_lowercase();
            let repeated = self.seen.contains(&key) || self.pending.contains(&key);
            let stage = match key.as_str() {
                "init" | "new" | "start" | "main" => 0,
                "auth" | "user" | "tenant" | "login" => 1,
                "import" | "use" | "include" | "require" | "from" => 2,
                "fn" | "def" | "function" | "class" | "for" | "while" => 3,
                "if" | "else" | "match" | "case" | "switch" | "why" => 4,
                "call" | "tool" | "api" | "select" => 5,
                "exec" | "run" | "async" | "await" | "do" => 6,
                "send" | "dispatch" | "spawn" => 7,
                "watch" | "remove" | "process" | "update" => 8,
                "check" | "verify" | "test" | "assert" | "error" => 9,
                "store" | "save" | "write" | "return" | "memory" => 10,
                "fix" | "retry" | "learn" | "improve" => 11,
                _ => ((h ^ prev) % 12) as usize,
            };
            if repeated {
                self.wf.repeats += 1;
            } else if self.seen.len() + self.pending.len() < 200000 && key.len() < 128 {
                self.pending.insert(key);
            }
            self.load[stage] += if repeated { 2 } else { 1 };
            self.lanes[((h ^ prev) % 4) as usize] += word.len() as u64;
            self.wf.tokens += 1;
            prev = h.rotate_left(11);
        }
        self.previous = prev;
    }
    fn finish(mut self, name: String) -> Result<Workflow, String> {
        if self.wf.files == 0 && !self.index.profile.local.roots.is_empty() {
            return Err("No readable source code found. Choose another project or use Text to import prose.".into());
        }
        if self.wf.tokens == 0 {
            if self.symbols == 0 {
                return Err("No readable text or code tokens found.".into());
            }
            // Symbolic languages and punctuation-only inputs have no word boundaries.
            self.wf.tokens = self.symbols;
            self.load[(self.wf.fingerprint % 12) as usize] = self.symbols;
            self.lanes[(self.wf.fingerprint % 4) as usize] = self.symbols;
        }
        self.index.profile.local.source_title = name;
        let normalize =
            |x: u64, total: u64, n: u64| 0.42 + 0.58 * ((x * n) as f32 / total as f32).sqrt();
        self.wf.weights = self.load.map(|x| normalize(x, self.load.iter().sum(), 12));
        self.wf.lanes = self.lanes.map(|x| normalize(x, self.lanes.iter().sum(), 4));
        self.index.profile.excluded_entries = Some(self.index.profile.local.excluded.len());
        let mut profile = self.index.finish();
        // Preserve file boundaries and relative module identity in addition to source bytes.
        // Absolute paths, commit metadata and generated root numbers are deliberately absent.
        if profile.modules.len() > 1 {
            for (path, module) in profile.local.paths.iter().zip(&profile.modules) {
                let relative = if profile.local.roots.len() > 1 {
                    path.split_once('/').map_or(path.as_str(), |(_, rest)| rest)
                } else {
                    path.as_str()
                };
                self.wf.fingerprint = (self.wf.fingerprint.rotate_left(17)
                    ^ crate::structure::hash(relative)
                    ^ module.bytes)
                    .wrapping_mul(1099511628211);
            }
        }
        if let Some(sizes) = profile.group_sources() {
            let total = sizes.iter().sum();
            self.wf.lanes = sizes.map(|size| normalize(size, total, 4));
        }
        self.wf.profile = Arc::new(profile);
        Ok(self.wf)
    }
}
pub fn from_text(text: &str) -> Result<Workflow, String> {
    let suffix = if text.contains("fn ") {
        "rs"
    } else if text.contains("def ") {
        "py"
    } else if text.contains("local function ") || text.contains("vim.api.") {
        "lua"
    } else if text.contains("function ") || text.contains("=>") {
        "js"
    } else {
        "txt"
    };
    from_buffer(text, &format!("selection.{suffix}"))
}
const MAX_PARSE_BYTES: usize = 4 * 1024 * 1024;

pub fn from_buffer(text: &str, filename: &str) -> Result<Workflow, String> {
    let mut a = Analyzer::new();
    let source = if text.len() <= MAX_PARSE_BYTES {
        text
    } else {
        ""
    };
    a.index.add(filename, source, text.len() as u64);
    if let Some(line) = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|n| n.strip_prefix("selection-line-"))
        .and_then(|v| v.parse::<u32>().ok())
    {
        for name in &mut a.index.profile.local.symbols {
            if let Some((sym, n)) = name.rsplit_once(" · line ")
                && let Ok(n) = n.parse::<u32>()
            {
                *name = format!("{sym} · line {}", line.saturating_sub(1).saturating_add(n));
            }
        }
    }
    a.wf.files = 1;
    a.feed(text);
    a.finish("Pasted text".into())
}

#[cfg(test)]
pub fn scan(root: &Path) -> Result<Workflow, String> {
    scan_options(root, &Default::default(), || false)
}

fn read_source(
    file: impl std::io::Read,
    a: &mut Analyzer,
    cancel: &impl Fn() -> bool,
) -> std::io::Result<(String, u64)> {
    use std::io::{Error, ErrorKind, Read};
    let mut source = String::new();
    let mut len = 0;
    let mut reader = encoding_rs_io::DecodeReaderBytesBuilder::new()
        .strip_bom(true)
        .build(file);
    let mut bytes = Vec::with_capacity(262_148);
    a.previous = 0;
    // Carry an incomplete UTF-8 scalar or word to the next block. Split a single
    // unbounded token if it would otherwise defeat the memory bound.
    loop {
        if cancel() {
            return Err(Error::from(ErrorKind::Interrupted));
        }
        let read = (&mut reader).take(131072).read_to_end(&mut bytes)?;
        if bytes.contains(&0) {
            return Err(Error::from(ErrorKind::InvalidData));
        }
        let valid = match std::str::from_utf8(&bytes) {
            Ok(s) => s,
            Err(e) if read != 0 && e.error_len().is_none() => {
                std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap()
            }
            Err(_) => return Err(Error::from(ErrorKind::InvalidData)),
        };
        let n = if read == 0 || valid.len() >= 262144 {
            valid.len()
        } else {
            valid
                .rmatch_indices(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .map_or(0, |(i, c)| i + c.len())
        };
        a.feed(&valid[..n]);
        len += n;
        if len <= MAX_PARSE_BYTES {
            source.push_str(&valid[..n]);
        } else {
            source.clear();
        }
        bytes.drain(..n);
        if read == 0 {
            break;
        }
    }
    Ok((source, len as u64))
}
fn accept(a: &mut Analyzer, path: &str, file: impl std::io::Read, cancel: &impl Fn() -> bool) {
    let before = (a.wf.clone(), a.load, a.lanes, a.symbols);
    if let Ok((text, bytes)) = read_source(file, a, cancel) {
        a.seen.extend(std::mem::take(&mut a.pending));
        a.wf.files += 1;
        if bytes > 0 {
            a.index.add(path, &text, bytes);
        } else {
            a.index.profile.local.empty_sources.insert(path.to_owned());
        }
    } else {
        a.pending.clear();
        (a.wf, a.load, a.lanes, a.symbols) = before;
        a.wf.skipped += 1;
    }
}
// Project discovery is deliberately narrower than an explicit text or IDE buffer.
fn vendor_folder(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    ["vendor", "third_party", "third-party"]
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}
fn skip_reason(key: &str, opt: &project::Options, rules: &Rules, dir: bool) -> &'static str {
    let path = Path::new(key);
    if path.iter().any(|n| omit(&n.to_string_lossy())) {
        "Excluded by built-in project rules"
    } else if !opt.include_vendor && path.iter().any(vendor_folder) {
        "Vendored source · enable Include vendored source"
    } else if excluded_as(path, rules, dir) {
        "Excluded by .gitignore"
    } else {
        "Outside source scope · build, generated or non-code item"
    }
}
fn rust_bin(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("bin"))
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|n| n.eq_ignore_ascii_case("src"))
}
fn code_path(path: &Path, vendor: bool) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if !vendor && path.iter().any(vendor_folder) {
        return false;
    }
    if path
        .parent()
        .is_some_and(|d| d.iter().any(|c| c.eq_ignore_ascii_case("bin")))
        && !(name.ends_with(".rs") && path.ancestors().any(rust_bin))
    {
        return false;
    }
    if name.contains(".min.")
        || name.contains(".generated.")
        || name.contains(".bundle.")
        || name.ends_with(".g.cs")
        || name.ends_with(".designer.cs")
        || name.ends_with(".pb.go")
        || path.parent().is_some_and(|parent| {
            parent.iter().any(|part| {
                matches!(
                    part.to_string_lossy().to_ascii_lowercase().as_str(),
                    "generated" | "node_modules" | ".github" | "docs" | "documentation"
                )
            })
        })
    {
        return false;
    }
    crate::structure::language(path).is_some()
        || matches!(
            name.rsplit_once('.').map(|(_, ext)| ext),
            Some(
                "swift"
                    | "kt"
                    | "kts"
                    | "scala"
                    | "dart"
                    | "rb"
                    | "php"
                    | "pl"
                    | "pm"
                    | "r"
                    | "jl"
                    | "ex"
                    | "exs"
                    | "erl"
                    | "hs"
                    | "fs"
                    | "fsx"
                    | "vb"
                    | "m"
                    | "mm"
                    | "zig"
                    | "nim"
                    | "clj"
                    | "groovy"
                    | "pas"
                    | "asm"
                    | "s"
                    | "cu"
                    | "cuh"
                    | "sh"
                    | "bash"
                    | "zsh"
                    | "fish"
                    | "ps1"
                    | "psm1"
                    | "bat"
                    | "cmd"
                    | "sql"
                    | "vue"
                    | "svelte"
                    | "astro"
                    | "gd"
                    | "glsl"
                    | "wgsl"
                    | "hlsl"
                    | "vert"
                    | "frag"
                    | "shader"
                    | "sol"
                    | "v"
                    | "vhd"
                    | "sv"
                    | "f90"
                    | "cxx"
                    | "inl"
                    | "ipp"
                    | "cjs"
                    | "luau"
                    | "ahk"
                    | "tcl"
                    | "d"
                    | "ml"
                    | "lisp"
                    | "el"
                    | "cljs"
                    | "coffee"
                    | "cr"
                    | "hx"
                    | "razor"
                    | "cshtml"
            )
        )
}
fn omit(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let name = lower.as_str();
    matches!(
        name,
        ".git"
            | ".svn"
            | ".hg"
            | "target"
            | "node_modules"
            | "dist"
            | "build"
            | ".venv"
            | "__pycache__"
            | ".idea"
            | ".vscode"
            | ".vs"
            | "obj"
            | ".gradle"
            | "out"
            | ".next"
            | "coverage"
    ) || name.starts_with(".env")
}
pub fn prefix(index: usize, count: usize) -> String {
    if count > 1 {
        format!("root-{}/", index + 1)
    } else {
        String::new()
    }
}
type Rules = std::collections::BTreeMap<std::path::PathBuf, ignore::gitignore::Gitignore>;
fn ignore_text(reader: impl std::io::Read) -> Result<String, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    reader
        .take(1_048_577)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 1_048_576 {
        return Err(
            "A .gitignore exceeds 1 MiB. Reduce it or turn off Respect .gitignore files.".into(),
        );
    }
    String::from_utf8(bytes).map_err(|_| "A .gitignore is not valid UTF-8.".to_owned())
}
fn rule(rules: &mut Rules, path: &Path, content: &str) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut builder = ignore::gitignore::GitignoreBuilder::new(dir);
    for line in content.lines() {
        builder
            .add_line(None, line)
            .map_err(|e| format!("{} · {e}", path.display()))?;
    }
    rules.insert(
        dir.to_path_buf(),
        builder.build().map_err(|e| e.to_string())?,
    );
    Ok(())
}
fn excluded(path: &Path, rules: &Rules) -> bool {
    excluded_as(path, rules, false)
}
fn excluded_as(path: &Path, rules: &Rules, dir_entry: bool) -> bool {
    if path.iter().any(|n| omit(&n.to_string_lossy())) {
        return true;
    }
    if rules.is_empty() {
        return false;
    }
    // A negation can override an earlier match on the same entry, but Git
    // never descends into an ignored directory to re-include a child.
    path.ancestors().any(|entry| {
        for dir in entry.ancestors().skip(1) {
            if let Some(rule) = rules.get(dir) {
                let m = rule.matched(entry, dir_entry || entry != path);
                if !m.is_none() {
                    return m.is_ignore();
                }
            }
        }
        false
    })
}
fn record(a: &mut Analyzer, name: &str, file: impl std::io::Read, cancel: &impl Fn() -> bool) {
    let n = a.wf.files;
    let parsed = a.index.profile.parsed;
    let functions = a.index.profile.functions.len();
    accept(a, name, file, cancel);
    let details = &mut a.index.profile.local;
    if n == a.wf.files {
        details
            .excluded
            .push(format!("{name} (unreadable or binary)"))
    } else {
        if let Some(r) = details.repositories.get_mut(a.scope) {
            r.included += 1;
            r.parsed += a.index.profile.parsed - parsed;
            r.functions += a.index.profile.functions.len() - functions;
            if details.module_repository.len() < details.paths.len() {
                r.modules += 1;
                details.module_repository.push(a.scope);
            }
        }
        details.included.push(name.into())
    }
}
pub fn archive(
    path: &Path,
    opt: &project::Options,
    cancel: &impl Fn() -> bool,
) -> Result<Workflow, String> {
    archives(
        &[(path.to_owned(), path.display().to_string())],
        opt,
        cancel,
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    )
}

pub(crate) fn archives(
    inputs: &[(std::path::PathBuf, String)],
    opt: &project::Options,
    cancel: &impl Fn() -> bool,
    title: String,
) -> Result<Workflow, String> {
    use std::io::Read;
    let mut a = Analyzer::new();
    let mut total = 0u64;
    a.index.isolate_repositories = inputs.len() > 1;
    let mut entries = 0;
    for (idx, (path, name)) in inputs.iter().enumerate() {
        let prefix = prefix(idx, inputs.len());
        a.scope = a.repository(name.clone(), Some(path.clone()));
        a.index.profile.local.root_repository.push(a.scope);
        a.index.profile.local.roots.push(format!("{prefix}{name}"));
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        entries += zip.len();
        if entries > 100000 {
            return Err("More than 100,000 ZIP entries across the import.".into());
        }
        let mut rules = Rules::new();
        let mut ignore_files = vec![];
        let mut files = vec![];

        for i in 0..zip.len() {
            if cancel() {
                return Err("Import cancelled".into());
            }
            let Ok(file) = zip.by_index(i) else {
                a.wf.skipped += 1;
                continue;
            };
            if !file.is_file() || file.is_symlink() {
                continue;
            }
            let Some(path) = file.enclosed_name() else {
                a.wf.skipped += 1;
                continue;
            };
            let key = path.to_string_lossy().replace('\\', "/");
            if file.size() > 128 * 1024 * 1024
                && !(opt.ignore
                    && path
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case(".gitignore")))
            {
                a.wf.skipped += 1;
                let name = format!("{prefix}{key}");
                a.index
                    .profile
                    .local
                    .skip_reasons
                    .insert(name.clone(), "Archive member exceeds 128 MiB");
                a.index.profile.local.excluded.push(name);
                continue;
            }
            total += file.size();
            if total > 1024 * 1024 * 1024 {
                return Err("ZIP exceeds 1 GiB uncompressed.".into());
            }
            if opt.ignore
                && path
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case(".gitignore"))
            {
                ignore_files.push((path.components().count(), path, i));
            }
            files.push((key, i));
        }
        ignore_files.sort();
        for (_, path, i) in ignore_files {
            if cancel() {
                return Err("Import cancelled".into());
            }
            if path.parent().is_some_and(|d| excluded_as(d, &rules, true)) {
                continue;
            }
            let data = ignore_text(zip.by_index(i).map_err(|e| e.to_string())?)?;
            rule(&mut rules, &path, &data)?;
        }
        files.sort();
        for (key, i) in files {
            if cancel() {
                return Err("Import cancelled".into());
            }
            if !code_path(Path::new(&key), opt.include_vendor) || excluded(Path::new(&key), &rules)
            {
                let name = format!("{prefix}{key}");
                a.index
                    .profile
                    .local
                    .skip_reasons
                    .insert(name.clone(), skip_reason(&key, opt, &rules, false));
                a.index.profile.local.excluded.push(name);
                continue;
            }
            let file = zip.by_index(i).map_err(|e| e.to_string())?;
            let size = file.size();
            record(
                &mut a,
                &format!("{prefix}{key}"),
                file.take(size + 1),
                cancel,
            );
        }
    }
    a.finish(title)
}
#[cfg(test)]
pub fn scan_with_cancel(root: &Path, cancel: impl Fn() -> bool) -> Result<Workflow, String> {
    scan_options(root, &Default::default(), cancel)
}
// Share exactly the same traversal and ignore rules with the metadata watcher.
fn collect_files(
    base: &Path,
    prefix: &str,
    opt: &project::Options,
    cancel: &impl Fn() -> bool,
    a: &mut Analyzer,
) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    let checkout = base
        .ancestors()
        .find(|d| d.join(".git").exists())
        .map(Path::to_owned);
    a.scope = a.repository(
        base.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        checkout,
    );
    a.index.profile.local.root_repository.push(a.scope);
    a.nested.clear();
    let mut files = vec![];
    let mut rules = Rules::new();
    let mut it = walkdir::WalkDir::new(base)
        .follow_links(false)
        .sort_by_key(|e| {
            (
                !e.file_name().eq_ignore_ascii_case(".gitignore"),
                e.file_name().to_owned(),
            )
        })
        .into_iter();
    while let Some(item) = it.next() {
        if cancel() {
            return Err("Import cancelled".into());
        }
        let Ok(e) = item else {
            a.wf.skipped += 1;
            continue;
        };
        let path = if e.depth() == 0 {
            Path::new(e.file_name())
        } else {
            e.path().strip_prefix(base).unwrap_or(e.path())
        };
        let key = path.to_string_lossy().replace('\\', "/");
        if e.depth() > 1 && e.file_name().eq_ignore_ascii_case(".git") {
            let parent = e.path().parent().unwrap();
            let id = a.repository(
                path.parent().unwrap().display().to_string(),
                Some(parent.to_owned()),
            );
            a.nested.insert(parent.to_owned(), id);
        }
        if e.depth() != 0
            && (omit(&e.file_name().to_string_lossy())
                || e.file_type().is_symlink()
                || (e.file_type().is_dir()
                    && ((!opt.include_vendor && vendor_folder(e.file_name()))
                        || (e.file_name().eq_ignore_ascii_case("bin") && !rust_bin(path))
                        || excluded_as(path, &rules, true))))
        {
            let suffix = if e.file_type().is_dir() {
                it.skip_current_dir();
                "/ (subtree)"
            } else {
                ""
            };
            let name = format!("{prefix}{key}{suffix}");
            a.index.profile.local.skip_reasons.insert(
                name.clone(),
                if e.file_type().is_symlink() {
                    "Symbolic link"
                } else {
                    skip_reason(&key, opt, &rules, e.file_type().is_dir())
                },
            );
            a.index.profile.local.excluded.push(name);
            continue;
        }
        if !e.file_type().is_file() {
            continue;
        }
        if opt.ignore && e.file_name().eq_ignore_ascii_case(".gitignore") {
            let content = ignore_text(std::fs::File::open(e.path()).map_err(|e| e.to_string())?)?;
            rule(&mut rules, path, &content)?;
        }
        files.push((key, e.into_path()));
    }
    files.sort();
    let mut included = Vec::with_capacity(files.len());
    let folder = base.is_dir();
    for (key, file) in files {
        if cancel() {
            return Err("Import cancelled".into());
        }
        let name = format!("{prefix}{key}");
        if folder
            && (!code_path(Path::new(&key), opt.include_vendor)
                || excluded(Path::new(&key), &rules))
        {
            a.index
                .profile
                .local
                .skip_reasons
                .insert(name.clone(), skip_reason(&key, opt, &rules, false));
            a.index.profile.local.excluded.push(name);
            continue;
        }

        included.push((name, file));
    }
    Ok(included)
}
struct FolderSnapshot {
    analyzer: Analyzer,
    root: std::path::PathBuf,
    files: Vec<(String, std::path::PathBuf)>,
    mark: u64,
}
fn folder_snapshot(base: &Path, cancel: &impl Fn() -> bool) -> Result<FolderSnapshot, String> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let mut a = Analyzer::new();
    let base = base.canonicalize().map_err(|e| e.to_string())?;
    let opt = project::Options {
        ignore: true,
        ..Default::default()
    };
    let files = collect_files(&base, "", &opt, cancel, &mut a)?;
    for (name, path) in &files {
        if cancel() {
            return Err("Cancelled".into());
        }
        let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        name.hash(&mut hash);
        meta.len().hash(&mut hash);
        meta.modified().ok().hash(&mut hash);
    }
    a.wf.skipped.hash(&mut hash);
    for r in &a.index.profile.local.repositories {
        r.name.hash(&mut hash);
        r.checkout.hash(&mut hash);
    }
    let local = &a.index.profile.local;
    for name in &local.excluded {
        name.hash(&mut hash);
        local.skip_reasons.get(name).hash(&mut hash);
    }
    project::watched_revision(&base, cancel).hash(&mut hash);
    if cancel() {
        return Err("Cancelled".into());
    }
    Ok(FolderSnapshot {
        analyzer: a,
        root: base,
        files,
        mark: hash.finish(),
    })
}
#[cfg(test)]
pub(crate) fn folder_stamp(base: &Path, cancel: &impl Fn() -> bool) -> Result<u64, String> {
    Ok(folder_snapshot(base, cancel)?.mark)
}
pub(crate) fn changed_folder(
    base: &Path,
    old: Option<u64>,
    cancel: &impl Fn() -> bool,
) -> Result<Option<(u64, Workflow)>, String> {
    let FolderSnapshot {
        mut analyzer,
        root,
        files,
        mark,
    } = folder_snapshot(base, cancel)?;
    if old == Some(mark) {
        return Ok(None);
    }
    analyzer
        .index
        .profile
        .local
        .roots
        .push(root.display().to_string());
    read_files(&mut analyzer, files, cancel)?;
    let mut w = analyzer.finish(
        root.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    )?;
    project::histories(
        &[root],
        &mut w,
        &project::Options {
            ignore: true,
            ..Default::default()
        },
        cancel,
    )?;
    Ok(Some((mark, w)))
}
fn read_files(
    a: &mut Analyzer,
    files: Vec<(String, std::path::PathBuf)>,
    cancel: &impl Fn() -> bool,
) -> Result<(), String> {
    // Query nested checkouts only on an actual scan, never on idle watcher ticks.
    for (root, &index) in &a.nested {
        if cancel() {
            return Err("Import cancelled".into());
        }
        if let Some(head) = project::watched_revision(root, cancel) {
            a.index.profile.local.repositories[index].revision =
                format!("HEAD {}", head.trim().chars().take(10).collect::<String>());
        }
    }
    let base_scope = a.scope;
    for (name, file) in files {
        if !a.nested.is_empty() {
            a.scope = file
                .ancestors()
                .find_map(|d| a.nested.get(d))
                .copied()
                .unwrap_or(base_scope);
        }
        if cancel() {
            return Err("Import cancelled".into());
        }
        if let Ok(f) = std::fs::File::open(file) {
            record(a, &name, f, cancel);
        } else {
            a.wf.skipped += 1;
            a.index
                .profile
                .local
                .skip_reasons
                .insert(name.clone(), "File unreadable");
            a.index.profile.local.excluded.push(name);
        }
    }
    Ok(())
}
pub fn scan_options(
    root: &Path,
    opt: &project::Options,
    cancel: impl Fn() -> bool,
) -> Result<Workflow, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if root.is_file() && project::extension(&root) == "zip" {
        if !opt.branch.trim().is_empty() || !opt.range.trim().is_empty() {
            return Err(
                "A ZIP has no Git history. Clear the comparison or choose a repository.".into(),
            );
        }
        return archive(&root, opt, &cancel);
    }
    if !opt.branch.trim().is_empty() || !opt.range.trim().is_empty() {
        if !root.is_dir() {
            return Err("Choose a local Git folder for branch or range comparison.".into());
        }
        return project::snapshot(&root, opt, &cancel);
    }
    let roots = project::roots(&root)?;
    let mut a = Analyzer::new();
    // Workspace folders in a shared checkout can reference each other.
    // Separate checkouts must not supply candidates for each other's calls.
    a.index.isolate_repositories = roots.len() > 1;
    for (index, base) in roots.iter().enumerate() {
        let prefix = prefix(index, roots.len());
        a.index
            .profile
            .local
            .roots
            .push(format!("{prefix}{}", base.display()));
        let files = collect_files(base, &prefix, opt, &cancel, &mut a)?;
        read_files(&mut a, files, &cancel)?;
    }
    if cancel() {
        return Err("Import cancelled".into());
    }
    let mut w = a.finish(
        root.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    )?;
    project::histories(&roots, &mut w, opt, &cancel)?;
    Ok(w)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_and_zip_keep_rust_tools() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("tree");
        let archive = dir.path().join("code.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        for name in ["src/bin/tool.rs", "vendor/lib.rs", "bin/debug/junk.rs"] {
            let file = folder.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, b"fn main() {}").unwrap();
            z.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b"fn main() {}").unwrap();
        }
        z.finish().unwrap();
        for include_vendor in [false, true] {
            let options = project::Options {
                include_vendor,
                ..Default::default()
            };
            for path in [&archive, &folder] {
                let w = scan_options(path, &options, || false).unwrap();
                assert_eq!(w.files, if include_vendor { 2 } else { 1 });
            }
        }
    }
    #[test]
    fn source_context_and_selection_lines() {
        assert!(code_path(Path::new("repo/src/bin/debug/main.rs"), false));
        assert!(!code_path(Path::new("bin/debug/main.cs"), true));
        assert!(!code_path(Path::new("vendor/lib.go"), false));
        assert!(code_path(Path::new("vendor/lib.go"), true));
        let w = from_buffer("// é\nfn main(){}", "selection-line-150.rs").unwrap();
        assert_eq!(w.profile.local.symbols, ["main · line 151"]);
    }
    #[test]
    fn routes_by_group_without_serializing_project_names() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("private-project");
        for (i, name) in ["alpha", "beta", "gamma", "delta", "epsilon"]
            .iter()
            .enumerate()
        {
            let base = dir.join(name);
            std::fs::create_dir_all(&base).unwrap();
            std::fs::write(
                base.join("main.rs"),
                format!("fn main() {{}}{}", " ".repeat(10 - i)),
            )
            .unwrap();
        }
        let mut w = scan(&dir).unwrap();
        assert_eq!(w.title(), "private-project");
        assert_eq!(w.stream(0), "alpha");
        assert_eq!(w.stream(3), "Other (2)");
        assert_eq!(w.profile.source_lanes, [0, 1, 3, 3, 2]);
        let scene = crate::scene::Scene {
            mode: crate::mapping::Mode::Architectural,
            workflow: w.clone(),
            ..Default::default()
        };
        for event in scene.traffic(0.2) {
            assert_eq!(event.lane, w.profile.source_lanes[event.source] as usize);
        }
        w.stream_labels[1] = "Testing".into();
        w.stage_labels[3] = "Run".into();
        let json = serde_json::to_string(&w).unwrap();
        for private in ["private-project", "alpha", "beta", "main.rs"] {
            assert!(!json.contains(private));
        }
        let mut saved: Workflow = serde_json::from_str(&json).unwrap();
        assert_eq!(saved.title(), "Saved analysis");
        assert_eq!(saved.stream(0), "Stream 1");
        assert_eq!(saved.stream(1), "Testing");
        assert_eq!(saved.stage(3), "Run");
        assert_eq!(saved.profile.source_lanes, w.profile.source_lanes);
        Arc::make_mut(&mut saved.profile).source_lanes[0] = 4;
        assert!(saved.profile.validate().is_err());
        assert_eq!(from_text("some text").unwrap().stream(0), "Stream 1");
        assert_eq!(Workflow::default().title(), "Simulation");
    }
    #[test]
    fn workspace_roots_supply_project_names() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["client", "server"] {
            let dir = tmp.path().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("lib.rs"), "fn run(){}").unwrap();
        }
        let file = tmp.path().join("pair.code-workspace");
        std::fs::write(
            &file,
            r#"{"folders":[{"path":"client"},{"path":"server"}]}"#,
        )
        .unwrap();
        let w = scan(&file).unwrap();
        assert_eq!(
            [w.stream(0), w.stream(1), w.stream(2)],
            ["client", "server", "Stream 3"]
        );
    }
    #[test]
    fn chunks_unicode_and_cancellation() {
        let dir = std::env::temp_dir().join(format!("codethread-tests-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let input = format!("{}é check save retry", "a ".repeat(65535) + "x");
        let path = dir.join("ok.rs");
        std::fs::write(&path, &input).unwrap();
        let mut bad = input.as_bytes().to_vec();
        bad.push(0);
        let malformed = dir.join("broken.rs");
        std::fs::write(&malformed, bad).unwrap();
        let w = scan(&dir).unwrap();
        let from_clip = from_text(&input).unwrap();
        assert_eq!(w.files, 1);
        assert_eq!(w.skipped, 1);
        assert_eq!(w.fingerprint, from_clip.fingerprint);
        assert_eq!(w.weights, from_clip.weights);
        assert_eq!(w.lanes, from_clip.lanes);
        assert!(scan_with_cancel(&dir, || true).is_err());
        let utf16: Vec<u8> = "\u{feff}Ж retry"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        std::fs::write(&path, utf16).unwrap();
        assert_eq!(scan(&path).unwrap().tokens, 2);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(malformed).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}

#[test]
fn workspace_calls_respect_checkout_boundaries() {
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join(".git")).unwrap();
    fs::create_dir(root.join("a")).unwrap();
    fs::create_dir(root.join("b")).unwrap();
    fs::write(root.join("a/main.rs"), "fn main(){run()}").unwrap();
    fs::write(root.join("b/lib.rs"), "fn run(){}").unwrap();
    let ws = root.join("test.code-workspace");
    fs::write(&ws, r#"{"folders":[{"path":"a"},{"path":"b"}]}"#).unwrap();
    assert_eq!(scan(&ws).unwrap().profile.links.len(), 1);
    fs::create_dir(root.join("b/.GIT")).unwrap();
    assert!(scan(&ws).unwrap().profile.links.is_empty());
    let w = scan(root).unwrap();
    assert!(w.profile.links.is_empty());
    let local = &w.profile.local;
    assert_eq!(local.module_repository, [0, 1]);
    assert!(
        local
            .repositories
            .iter()
            .all(|r| r.parsed == 1 && r.functions == 1 && r.included == 1)
    );
    assert!(
        changed_folder(root, None, &|| false)
            .unwrap()
            .unwrap()
            .1
            .profile
            .links
            .is_empty()
    );
    let mut s = crate::Scene {
        workflow: w,
        mode: crate::mapping::Mode::Architectural,
        filaments: 4,
        ..Default::default()
    };
    let normal = serde_json::to_vec(&s).unwrap();
    s.preview_repository = Some(1);
    let strands = s.strands();
    assert!(strands.iter().any(|v| v[2] == 7.));
    assert!(strands.iter().any(|v| v[2] == 0.05));
    assert_eq!(normal, serde_json::to_vec(&s).unwrap());
}

#[test]
fn empty_sources_have_no_module_and_keep_correct_repository() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("other/.git")).unwrap();
    std::fs::write(root.join("empty.py"), "").unwrap();
    std::fs::write(root.join("other/a.py"), "def a(): pass").unwrap();
    let w = scan(root).unwrap();
    let local = &w.profile.local;
    assert!(local.empty_sources.contains("empty.py"));
    assert_eq!(local.empty_sources.len(), 1);
    assert_eq!(local.repositories[0].included, 1);
    assert_eq!(local.repositories[0].parsed, 0);
    assert_eq!(local.repositories[0].modules, 0);
    assert_eq!(local.repositories[1].modules, 1);
    assert_eq!(local.module_repository, [1]);
    assert_eq!(local.repositories[1].parsed, 1);
}

#[test]
fn bounded_ignore_rules() {
    assert_eq!(ignore_text(&b"*.tmp"[..]).unwrap(), "*.tmp");
    assert!(
        ignore_text(&vec![b'a'; 1_048_577][..])
            .unwrap_err()
            .contains("1 MiB")
    );
}

#[test]
fn exclusions_distinguish_builtin_and_ignore_rules() {
    use std::{fs, io::Write};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("tree");
    fs::create_dir_all(dir.join("target")).unwrap();
    let archive = temp.path().join("test.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
    for (name, text) in [
        ("target/lib.rs", "fn lib(){}"),
        ("skip.rs", "fn skip(){}"),
        ("main.rs", "fn main(){}"),
        (".gitignore", "skip.rs\n"),
    ] {
        fs::write(dir.join(name), text).unwrap();
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    for ignore in [false, true] {
        let opt = project::Options {
            ignore,
            ..Default::default()
        };
        for path in [&dir, &archive] {
            let w = scan_options(path, &opt, || false).unwrap();
            let reasons = &w.profile.local.skip_reasons;
            assert!(reasons.iter().any(
                |(k, v)| k.starts_with("target/") && *v == "Excluded by built-in project rules"
            ));
            assert_eq!(
                reasons.get("skip.rs").copied(),
                ignore.then_some("Excluded by .gitignore")
            );
        }
    }
}

#[test]
fn standalone_workspace_scopes_and_case_variants() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("a/Build")).unwrap();
    fs::create_dir(root.join("b")).unwrap();
    let ws = root.join("fixture.code-workspace");
    fs::write(&ws, r#"{"folders":[{"path":"a"},{"path":"b"}]}"#).unwrap();
    fs::write(root.join("a/main.rs"), "fn main(){run()}").unwrap();
    fs::write(root.join("b/lib.rs"), "fn run(){}").unwrap();
    fs::write(root.join("a/Build/output.cs"), "class Output {}").unwrap();
    fs::write(root.join("a/.ENV.local.py"), "pass").unwrap();
    let w = scan(&ws).unwrap();
    assert_eq!(w.profile.local.paths.len(), 2);
    assert!(w.profile.links.is_empty());
    fs::write(root.join("a/.GITIGNORE"), "ignored.rs\n").unwrap();
    fs::write(root.join("a/ignored.rs"), "fn extra(){}").unwrap();
    let filtered = scan_options(
        &ws,
        &project::Options {
            ignore: true,
            ..Default::default()
        },
        || false,
    )
    .unwrap();
    assert_eq!(filtered.profile.local.paths.len(), 2);
}
#[test]
fn emitted_typescript_paths_prefer_literal_then_source() {
    for (ext, src) in [("js", "ts"), ("mjs", "mts"), ("cjs", "cts")] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(root.join(format!("helper.{src}")), "export const x=1;").unwrap();
        std::fs::write(
            root.join("main.TS"),
            format!("import {{ x }} from './helper.{ext}'; console.log(x);"),
        )
        .unwrap();
        for suffix in [src, ext] {
            std::fs::write(root.join(format!("helper.{suffix}")), "export const x=1;").unwrap();
            let w = scan(root).unwrap();
            let e = w.profile.edges.iter().find(|e| e.imports > 0).unwrap();
            assert_eq!(w.profile.local.paths[e.to], format!("helper.{suffix}"));
        }
    }
}
