use super::{Options, git, git_bounded};
use crate::{
    activity::{self, Workflow},
    structure::{Pulse, hash},
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Default)]
struct Change {
    time: i64,
    id: String,
    add: u64,
    del: u64,
    peak: u64,
    target: Option<usize>,
    root: usize,
}
// A commit often follows a file save without changing any working-tree
// metadata. Include the checked-out object ID in a watched folder's stamp.
// Ask Git to resolve worktrees, packed refs and detached HEAD consistently.
pub(crate) fn watched_revision(root: &Path, cancel: &impl Fn() -> bool) -> Option<String> {
    if !root.ancestors().any(|p| p.join(".git").exists()) {
        return None;
    }
    let scratch = tempfile::tempdir().ok()?;
    let out = scratch.path().join("head");
    git(
        root,
        &["rev-parse", "--verify", "HEAD"],
        &out,
        false,
        cancel,
    )
    .ok()?;
    fs::read_to_string(out).ok()
}

pub(super) struct RecordedHistory {
    pub(super) shallow: String,
    pub(super) log: Option<PathBuf>,
}
pub(super) fn history_log(
    cwd: &Path,
    scope: &str,
    revision: &str,
    tmp: &Path,
    cancel: &impl Fn() -> bool,
    scratch: Option<&Path>,
) -> Result<(), String> {
    git_bounded(
        cwd,
        &[
            "--literal-pathspecs",
            "-c",
            "core.quotePath=false",
            "log",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "-n",
            "257",
            "--first-parent",
            "--relative",
            "--format=CT-%H %ct",
            "--numstat",
            "-z",
            revision,
            "--",
            scope,
        ],
        tmp,
        false,
        cancel,
        scratch,
    )
}
pub fn histories(
    roots: &[PathBuf],
    w: &mut Workflow,
    opt: &Options,
    cancel: &impl Fn() -> bool,
) -> Result<(), String> {
    collect_history(roots, w, opt, cancel, None)
}
#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
enum HistoryFact {
    Shallow,
    Unavailable,
    Truncated,
    Snapshot,
    Limit,
    Unmatched,
}
impl HistoryFact {
    fn message(self) -> &'static str {
        match self {
            Self::Shallow => "Shallow history. Boundary changes without a parent are omitted.",
            Self::Unavailable => "Git history unavailable for one or more roots.",
            Self::Truncated => "History log truncated at 64 MiB.",
            Self::Snapshot => "History totals exclude files absent from the imported snapshot.",
            Self::Limit => "Showing the latest 256 first-parent commits per root.",
            Self::Unmatched => "Some changes have no matching current file and were omitted.",
        }
    }
}
fn shallow_ids<'a>(text: &'a str, cancel: &impl Fn() -> bool) -> Result<HashSet<&'a str>, String> {
    let mut ids = HashSet::new();
    for (i, id) in text.lines().enumerate() {
        if i % 1024 == 0 && cancel() {
            return Err("Import cancelled".into());
        }
        ids.insert(id);
    }
    Ok(ids)
}

// With --numstat -z a commit ends at the next header or at EOF. A NUL
// alone only proves that a file record is complete. Peek past the cap so
// a header starting exactly there still closes the preceding commit.
fn read_history(input: impl Read, limit: usize) -> Result<(Vec<u8>, bool), String> {
    let mut data = Vec::new();
    input
        .take(limit as u64 + 3)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() <= limit {
        return Ok((data, false));
    }
    let end = data
        .windows(4)
        .rposition(|w| w == b"\0CT-")
        .map_or(0, |pos| pos + 1);
    data.truncate(end);
    Ok((data, true))
}

pub(super) fn collect_history(
    roots: &[PathBuf],
    w: &mut Workflow,
    opt: &Options,
    cancel: &impl Fn() -> bool,
    recordings: Option<&[RecordedHistory]>,
) -> Result<(), String> {
    let (_, revision) = opt.revision()?;
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let tmp = scratch.path().join("log");
    let p = std::sync::Arc::make_mut(&mut w.profile);
    p.local.respects_ignore = opt.ignore;
    p.local.includes_vendor = opt.include_vendor;
    let map: HashMap<_, _> = p
        .modules
        .iter()
        .enumerate()
        .map(|(i, m)| (m.key, i))
        .collect();
    let mut changes = vec![];
    let mut notes = std::collections::BTreeSet::new();
    for (index, r) in roots.iter().enumerate() {
        let prefix = activity::prefix(index, roots.len());
        let shallow;
        let log = if let Some(record) = recordings.and_then(|rs| rs.get(index)) {
            p.local
                .scopes
                .push(format!("{prefix}{} · {revision}", r.display()));
            shallow = std::borrow::Cow::Borrowed(record.shallow.as_str());
            record.log.clone()
        } else {
            let (cwd, scope) = if r.is_dir() {
                (r.as_path(), ".")
            } else {
                (
                    r.parent().unwrap_or(r),
                    r.file_name()
                        .and_then(|x| x.to_str())
                        .ok_or("Invalid filename")?,
                )
            };
            if !cwd.ancestors().any(|d| d.join(".git").exists()) && !cwd.join("HEAD").is_file() {
                continue;
            }
            if roots.len() == 1 && r.is_dir() {
                p.local.folder = Some(r.clone());
                if git(
                    cwd,
                    &[
                        "for-each-ref",
                        "--format=%(refname:short)",
                        "--count=500",
                        "refs/heads",
                        "refs/remotes",
                    ],
                    &tmp,
                    false,
                    cancel,
                )
                .is_ok()
                {
                    p.local.branches = fs::read_to_string(&tmp)
                        .unwrap_or_default()
                        .lines()
                        .map(str::to_string)
                        .collect();
                }
            }
            let label = if scope == "." {
                r.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string()
            } else {
                scope.to_string()
            };
            p.local.scopes.push(format!("{prefix}{label} · {revision}"));
            let mut local_boundary = String::new();
            if git(
                cwd,
                &["rev-parse", "--git-path", "shallow"],
                &tmp,
                false,
                cancel,
            )
            .is_ok()
            {
                let name = fs::read_to_string(&tmp).unwrap_or_default();
                local_boundary = fs::read_to_string(cwd.join(name.trim())).unwrap_or_default();
            }
            shallow = std::borrow::Cow::Owned(local_boundary);
            let res = history_log(cwd, scope, &revision, &tmp, cancel, None);
            res.ok().map(|_| tmp.clone())
        };
        if !shallow.is_empty() {
            notes.insert(HistoryFact::Shallow);
        }
        if cancel() {
            return Err("Import cancelled".into());
        }
        let Some(log) = log else {
            if !opt.range.trim().is_empty() || !opt.branch.trim().is_empty() {
                return Err("Revision unavailable. Check the branch or use a local checkout for older commits.".into());
            }
            notes.insert(HistoryFact::Unavailable);
            continue;
        };
        let boundaries = shallow_ids(&shallow, cancel)?;
        let file = fs::File::open(log).map_err(|e| e.to_string())?;
        let (data, truncated) = read_history(file, 64 * 1024 * 1024)?;
        if truncated {
            notes.insert(HistoryFact::Truncated);
        }
        let mut rows: Vec<Change> = vec![];
        for (i, line) in String::from_utf8_lossy(&data).split('\0').enumerate() {
            if i % 1024 == 0 && cancel() {
                return Err("Import cancelled".into());
            }
            let line = line.trim_start_matches('\n');
            if let Some(header) = line.strip_prefix("CT-")
                && let Some((id, time)) = header.split_once(' ')
            {
                if rows.is_empty()
                    && let Some(&scope) = p.local.root_repository.get(index)
                {
                    p.local.repositories[scope].revision =
                        format!("Latest change {}", id.chars().take(10).collect::<String>());
                }
                rows.push(Change {
                    root: index,
                    id: id.to_owned(),
                    time: time.parse().unwrap_or(0),
                    ..Default::default()
                });
                continue;
            }
            let mut parts = line.splitn(3, '\t');
            if let (Some(row), Some(a), Some(d), Some(path)) =
                (rows.last_mut(), parts.next(), parts.next(), parts.next())
            {
                let a = a.parse::<u64>().unwrap_or(0);
                let d = d.parse::<u64>().unwrap_or(0);
                if let Some(&m) = map.get(&hash(&format!("{prefix}{path}"))) {
                    if row.target.is_none() || a + d > row.peak {
                        row.target = Some(m);
                        row.peak = a + d;
                    }
                    row.add += a;
                    row.del += d;
                } else if a + d > 0 {
                    notes.insert(HistoryFact::Snapshot);
                }
            }
        }
        if rows.len() > 256 {
            notes.insert(HistoryFact::Limit);
            rows.truncate(256);
        }
        for row in rows.into_iter().rev() {
            if boundaries.contains(row.id.as_str()) {
                continue;
            }
            if row.target.is_none() {
                notes.insert(HistoryFact::Unmatched);
                continue;
            }
            changes.push(row)
        }
    }
    if roots.len() > 1 {
        changes.sort_by_key(|r| r.time);
    }
    p.history_note = notes
        .into_iter()
        .map(HistoryFact::message)
        .collect::<Vec<_>>()
        .join(" ");
    let count = changes.len().max(1) as f32;
    let mut last = vec![None; roots.len()];
    for (i, row) in changes.into_iter().enumerate() {
        let to = row.target.unwrap();
        let from = last[row.root].replace(to).unwrap_or(to);
        p.local.revisions.push(row.id.clone());
        p.local.commits.push(format!(
            "{} · +{} / −{} · {}",
            row.id.chars().take(10).collect::<String>(),
            row.add,
            row.del,
            p.local.paths[to]
        ));
        p.commits.push(Pulse {
            start: i as f32 / count,
            duration: (2.4 / count).clamp(0.025, 0.75),
            from,
            to,
            lane: hash(&row.id) as usize % 4,
            strength: (0.45 + ((row.add + row.del) as f32).ln_1p() * 0.22).min(3.),
            reverse: row.del > row.add,
        });
    }
    Ok(())
}
/// Reanalyse immutable commit archives. Sampling includes the first and last
/// matched revisions and preserves each commit's position in the original loop.
pub(crate) fn time_travel(mut w: Workflow, cancel: impl Fn() -> bool) -> Result<Workflow, String> {
    let p = &w.profile;
    let folder = p
        .local
        .folder
        .as_deref()
        .ok_or("Choose a local Git folder.")?;
    let len = p.local.revisions.len();
    if len < 2 || len != p.commits.len() {
        return Err("Need at least two matched revisions.".into());
    }
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let zip = scratch.path().join("epoch.zip");
    let count = len.min(16);
    let mut epochs = Vec::with_capacity(count);
    for i in 0..count {
        if cancel() {
            return Err("Cancelled".into());
        }
        let index = (len - 1) * i / (count - 1);
        let oid = &p.local.revisions[index];
        if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|v| v.is_ascii_hexdigit()) {
            return Err("Invalid Git revision identifier.".into());
        }
        git(
            folder,
            &["archive", "--format=zip", oid, "--", "."],
            &zip,
            false,
            &cancel,
        )?;
        let revision = activity::archive(
            &zip,
            &Options {
                ignore: p.local.respects_ignore,
                include_vendor: p.local.includes_vendor,
                ..Default::default()
            },
            &cancel,
        )
        .map_err(|e| format!("Snapshot {} · {e}", &oid[..10]))?;
        epochs.push(crate::live::Epoch::new(
            &revision.profile,
            p.commits[index].start,
        ));
    }
    std::sync::Arc::make_mut(&mut w.profile).epochs = epochs;
    Ok(w)
}

#[test]
fn truncated_history_keeps_only_whole_commits() {
    let first = b"CT-a 1\0\n2\t1\tone\0";
    let log = [first.as_slice(), b"CT-b 2\0\n3\t0\ttwo\0", b"1\t2\tthree\0"].concat();
    for limit in 0..log.len() {
        let (data, truncated) = read_history(&log[..], limit).unwrap();
        assert!(truncated);
        let expected = if limit < first.len() {
            &[][..]
        } else {
            first.as_slice()
        };
        assert_eq!(data, expected);
    }
    assert_eq!(read_history(&log[..], log.len()).unwrap(), (log, false));
}

#[test]
fn shallow_boundaries_match_whole_ids_and_allow_cancellation() {
    let ids = shallow_ids("ab\r\nabc\nabc\n", &|| false).unwrap();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains("abc"));
    assert!(!ids.contains("a"));
    assert!(shallow_ids("abc\n", &|| true).is_err());
}
