use crate::{
    activity::Workflow,
    structure::{Profile, Pulse, hash},
};
use std::{
    collections::HashMap,
    fs,
    io::{self, Read},
    path::Path,
};

// Parse one event at a time. The retained object graph excludes event arguments.
#[derive(Default)]
struct TraceBuilder {
    raw: Vec<(f64, f64, u64, usize, crate::live::Outcome)>,
    stacks: HashMap<String, Vec<(f64, u64, crate::live::Outcome)>>,
    lanes: HashMap<String, usize>,
    names: HashMap<u64, String>,
    count: usize,
}
impl TraceBuilder {
    fn push(&mut self, r: &serde_json::Value) -> Result<(), String> {
        self.count += 1;
        if self.count > 1_000_000 {
            return Err("Trace exceeds one million rows. Export a shorter window.".into());
        }
        let Self {
            raw,
            stacks,
            lanes,
            names,
            ..
        } = self;
        let Some(ts) = r["ts"].as_f64() else {
            return Ok(());
        };
        let phase = r["ph"].as_str().unwrap_or("X");
        if !matches!(phase, "B" | "E" | "i" | "I" | "X") {
            return Ok(());
        }
        let key = format!("{}:{}", r["pid"], r["tid"]);
        if key.len() > 256 {
            return Err("Trace thread identifier exceeds 256 bytes.".into());
        }
        if stacks.len() >= 65536 && !stacks.contains_key(&key) && phase == "B" {
            return Err("Too many open trace threads.".into());
        }
        let mut operation = || -> Result<u64, String> {
            let name = r["name"].as_str().unwrap_or("operation");
            let sym = hash(name);
            if names.len() >= 131072 && !names.contains_key(&sym) {
                return Err("Too many distinct trace operations. Export a shorter window.".into());
            }
            names
                .entry(sym)
                .or_insert_with(|| name.chars().take(120).collect());
            Ok(sym)
        };
        let mut outcome = crate::live::Outcome::read(r);
        let (start, duration, id) = match phase {
            "B" => {
                stacks
                    .entry(key)
                    .or_default()
                    .push((ts, operation()?, outcome));
                return Ok(());
            }
            "E" => {
                let Some((t, id, initial)) = stacks.get_mut(&key).and_then(|s| s.pop()) else {
                    return Ok(());
                };
                if outcome == crate::live::Outcome::Normal {
                    outcome = initial;
                }
                (t, ts - t, id)
            }
            "i" | "I" | "X" => (ts, r["dur"].as_f64().unwrap_or(0.), operation()?),
            _ => return Ok(()),
        };
        if duration < 0. || !(start + duration).is_finite() {
            return Ok(());
        }
        if lanes.len() >= 65536 && !lanes.contains_key(&key) {
            return Err("Too many trace threads. Export a shorter window.".into());
        }
        let next = lanes.len();
        let lane = *lanes.entry(key).or_insert(next);
        raw.push((start, duration, id, lane, outcome));

        Ok(())
    }
}
struct Events<'a>(&'a mut TraceBuilder, &'a dyn Fn() -> bool);
impl<'de> serde::de::DeserializeSeed<'de> for Events<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
        de.deserialize_seq(self)
    }
}
impl<'de> serde::de::Visitor<'de> for Events<'_> {
    type Value = ();
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Chrome Trace Event array")
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(row) = seq.next_element::<serde_json::Value>()? {
            if (self.1)() {
                return Err(serde::de::Error::custom("Import cancelled"));
            }
            self.0.push(&row).map_err(serde::de::Error::custom)?;
        }
        Ok(())
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut seen = false;
        while let Some(key) = map.next_key::<String>()? {
            if key == "traceEvents" {
                if seen {
                    return Err(serde::de::Error::duplicate_field("traceEvents"));
                }
                seen = true;
                map.next_value_seed(Events(self.0, self.1))?;
            } else {
                map.next_value::<serde::de::IgnoredAny>()?;
            }
        }
        if !seen {
            return Err(serde::de::Error::missing_field("traceEvents"));
        }
        Ok(())
    }
}
struct TraceInput<'a>(fs::File, &'a dyn Fn() -> bool);
impl Read for TraceInput<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if (self.1)() {
            return Err(io::Error::other("Import cancelled"));
        }
        self.0.read(buf)
    }
}
pub fn trace(path: &Path, cancel: impl Fn() -> bool) -> Result<Workflow, String> {
    use serde::Deserializer;
    let f = fs::File::open(path).map_err(|e| e.to_string())?;
    const LIMIT: u64 = 128 * 1024 * 1024;
    if f.metadata().map_err(|e| e.to_string())?.len() > LIMIT {
        return Err("Trace exceeds 128 MiB. Export a shorter window.".into());
    }
    let mut de = serde_json::Deserializer::from_reader(io::BufReader::new(
        TraceInput(f, &cancel).take(LIMIT),
    ));
    let mut builder = TraceBuilder::default();
    de.deserialize_any(Events(&mut builder, &cancel))
        .and_then(|_| de.end())
        .map_err(|e| e.to_string())?;
    finish_trace(path, builder, cancel)
}
pub(crate) fn trace_rows(
    path: &Path,
    rows: &[serde_json::Value],
    cancel: impl Fn() -> bool,
) -> Result<Workflow, String> {
    let mut builder = TraceBuilder::default();
    for row in rows {
        if cancel() {
            return Err("Import cancelled".into());
        }
        builder.push(row)?;
    }
    finish_trace(path, builder, cancel)
}
fn finish_trace(
    path: &Path,
    builder: TraceBuilder,
    cancel: impl Fn() -> bool,
) -> Result<Workflow, String> {
    let TraceBuilder {
        mut raw,
        lanes,
        names,
        ..
    } = builder;
    if cancel() {
        return Err("Import cancelled".into());
    }
    if raw.is_empty() {
        return Err("No complete, paired or instant trace events.".into());
    }
    raw.sort_by(|a, b| a.0.total_cmp(&b.0));
    let min = raw[0].0;
    let end = raw.iter().map(|r| r.0 + r.1).fold(min, f64::max);
    // Keep a full visual interval after the final start, including an instant.
    let span = (end - min)
        .max((raw.last().unwrap().0 - min) / 0.981)
        .max(1.);
    if !span.is_finite() {
        return Err("Trace time range is too large.".into());
    }
    let mut p = Profile {
        recorded: raw.len(),
        threads: lanes.len(),
        ..Default::default()
    };
    let mut ops = HashMap::new();
    let mut prev = vec![None; lanes.len()];
    p.local.thread_names = vec![String::new(); lanes.len()];
    for (name, &id) in &lanes {
        p.local.thread_names[id] = name.clone();
    }
    let mut groups = vec![Vec::new(); lanes.len()];
    for (i, r) in raw.iter().enumerate() {
        groups[r.3].push(i);
    }
    let mut retained = vec![];
    let budget = raw.len().min(16384);
    let remaining = budget.saturating_sub(groups.len());
    let extra = raw.len() - groups.len();
    let mut cumulative = 0;
    for (lane, indices) in groups.iter().enumerate() {
        if cancel() {
            return Err("Import cancelled".into());
        }
        let n = indices.len();
        let count = if groups.len() > budget {
            usize::from((lane + 1) * budget / groups.len() > lane * budget / groups.len())
        } else {
            let before = cumulative;
            cumulative += n - 1;
            1 + cumulative * remaining / extra.max(1) - before * remaining / extra.max(1)
        };
        p.coverage.push([n, count]);
        if count == 0 {
            continue;
        }
        if count == n {
            retained.extend(indices.iter().copied());
            continue;
        }
        // Give nonempty time windows a representative before filling by rank.
        let mut chosen = std::collections::BTreeSet::new();
        let mut window = None;
        for &idx in indices {
            let bucket = (((raw[idx].0 - min) / span * count as f64) as usize).min(count - 1);
            if window != Some(bucket) {
                chosen.insert(idx);
                window = Some(bucket);
            }
        }
        let left = count - chosen.len();
        if left > 0 {
            let mut k = 0;
            let avail = n - chosen.len();
            for &idx in indices {
                if !chosen.contains(&idx) {
                    if (k + 1) * left / avail > k * left / avail {
                        chosen.insert(idx);
                    }
                    k += 1;
                }
            }
        }
        retained.extend(chosen);
    }
    retained.sort_unstable();
    for i in retained {
        if cancel() {
            return Err("Import cancelled".into());
        }
        let (start, dur, id, lane, outcome) = raw[i];
        p.outcomes.push(outcome);
        p.trace_threads.push(lane);
        p.local.trace.push(format!(
            "{}{}   ·   PID:TID {}   ·   {:.2} µs + {:.2} µs",
            outcome.label(),
            names[&id],
            p.local.thread_names[lane],
            start - min,
            dur
        ));
        let to = *ops.entry(id).or_insert_with(|| {
            p.modules.push(crate::structure::Module {
                key: id,
                ..Default::default()
            });
            p.modules.len() - 1
        });
        p.modules[to].incoming += 1;
        p.trace.push(Pulse {
            start: ((start - min) / span) as f32,
            duration: (dur / span) as f32,
            from: prev[lane].replace(to).unwrap_or(to),
            to,
            lane: lane % 4,
            strength: 1.0 + ((dur / span) as f32).sqrt(),
            reverse: false,
        });
    }
    if p.outcomes
        .iter()
        .all(|o| *o == crate::live::Outcome::Normal)
    {
        p.outcomes.clear();
    }
    let fingerprint = p
        .modules
        .iter()
        .fold(7389u64, |h, m| h.rotate_left(9) ^ m.key);
    p.local.source_title = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    Ok(Workflow {
        fingerprint,
        files: 1,
        profile: std::sync::Arc::new(p),
        ..Default::default()
    })
}

#[test]
fn streaming_trace_formats_and_cancel() {
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new().unwrap();
    let row = r#"[{"ph":"X","ts":12,"dur":1,"name":"work"}]"#;
    write!(tmp, "{row}").unwrap();
    let bare = trace(tmp.path(), || false).unwrap();
    assert!(bare.profile.local.trace[0].contains("·   0.00 µs + 1.00 µs"));
    fs::write(
        tmp.path(),
        format!(r#"{{"other":[1],"traceEvents":{row}}}"#),
    )
    .unwrap();
    assert_eq!(bare, trace(tmp.path(), || false).unwrap());
    assert!(
        trace(tmp.path(), || true)
            .unwrap_err()
            .contains("cancelled")
    );
}

#[test]
fn ignored_and_end_events_do_not_reserve_operation_names() {
    let mut builder = TraceBuilder::default();
    for (ts, phase, name) in [(0, "C", "counter"), (1, "B", "work"), (2, "E", "end")] {
        builder
            .push(&serde_json::json!({"ts": ts, "ph": phase, "name": name}))
            .unwrap();
    }
    assert_eq!(builder.names.len(), 1);
    assert_eq!(builder.raw.len(), 1);
    assert_eq!(builder.raw[0].2, hash("work"));
}
