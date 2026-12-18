use crate::{
    activity::{self, Workflow},
    structure::{Profile, Pulse, hash},
};
use std::{
    collections::HashMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub fn extension(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
pub fn roots(file: &Path) -> Result<Vec<PathBuf>, String> {
    let dir = file.parent().unwrap_or(Path::new("."));
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    if matches!(&*name, ".idea" | ".vscode" | ".vs" | ".project")
        || matches!(extension(file).as_str(), "xcodeproj" | "xcworkspace")
    {
        return Ok(vec![dir.to_owned()]);
    }
    if file.is_dir() {
        return Ok(vec![file.into()]);
    }
    if dir
        .file_name()
        .is_some_and(|v| v == ".idea" || v == ".vscode")
        && let Some(parent) = dir.parent()
    {
        return Ok(vec![parent.into()]);
    }
    let mut paths = vec![];
    match extension(file).as_str() {
        "code-workspace" | "sublime-project" => {
            let data = fs::read_to_string(file).map_err(|e| e.to_string())?;
            let doc: serde_json::Value = json5::from_str(data.trim_start_matches('\u{feff}'))
                .map_err(|_| "Invalid workspace JSON")?;
            for folder in doc["folders"]
                .as_array()
                .ok_or("Missing workspace folders")?
            {
                let p = folder["path"]
                    .as_str()
                    .ok_or("Only local workspace folders are supported")?;
                paths.push(dir.join(p));
            }
        }
        "sln" | "slnx" => {
            let d = fs::read_to_string(file).map_err(|e| e.to_string())?;
            let projects: Vec<String> = if extension(file) == "slnx" {
                let xml = roxmltree::Document::parse(&d).map_err(|e| e.to_string())?;
                xml.descendants()
                    .filter(|n| n.has_tag_name("Project"))
                    .filter_map(|n| n.attribute("Path").map(String::from))
                    .collect()
            } else {
                d.lines()
                    .filter(|l| l.trim().starts_with("Project("))
                    .filter_map(|l| l.split('"').nth(5).map(String::from))
                    .collect()
            };
            for path in projects {
                let path = dir.join(path.replace('\\', "/"));
                if extension(&path).ends_with("proj")
                    && let Some(parent) = path.parent()
                {
                    paths.push(parent.to_owned())
                }
            }
        }
        "csproj" | "vbproj" | "fsproj" | "vcxproj" | "iml" | "uproject" | "pro" | "project"
        | "codelite" | "cbp" => paths.push(dir.into()),
        _ if matches!(
            &*name,
            "Cargo.toml"
                | "CMakeLists.txt"
                | "pom.xml"
                | "build.gradle"
                | "build.gradle.kts"
                | "go.mod"
                | "package.json"
                | "pyproject.toml"
        ) =>
        {
            paths.push(dir.into())
        }
        _ => return Ok(vec![file.into()]),
    }
    if paths.is_empty() {
        return Err("No project roots found. Select the containing folder.".into());
    }
    let mut resolved = Vec::<PathBuf>::new();
    for p in paths {
        if p.to_string_lossy().starts_with(r"\\") && !p.to_string_lossy().starts_with(r"\\?\") {
            return Err("Select a local workspace.".into());
        }
        let p = p
            .canonicalize()
            .map_err(|e| format!("Missing project folder {}. {e}", p.display()))?;
        if !p.is_dir() || p.parent().is_none() {
            return Err("Expected a local project directory.".into());
        }
        if !resolved.iter().any(|r| p.starts_with(r)) {
            resolved.retain(|r| !r.starts_with(&p));
            resolved.push(p);
        }
    }
    Ok(resolved)
}
pub fn checked_url(raw: &str) -> Result<String, String> {
    let u = raw.trim().trim_end_matches('/');
    let mut parts = u
        .strip_prefix("https://")
        .ok_or("Paste an HTTPS repository URL.")?
        .split('/');
    let host = parts.next().unwrap_or("");
    let pieces = parts.collect::<Vec<_>>();
    if !matches!(host, "github.com" | "gitlab.com" | "bitbucket.org")
        || pieces.len() < 2
        || (host != "gitlab.com" && pieces.len() != 2)
        || pieces.iter().any(|s| {
            s.is_empty()
                || matches!(*s, "." | ".." | "-")
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return Err("Use a GitHub, GitLab or Bitbucket HTTPS clone URL without credentials or query parameters.".into());
    }
    Ok(format!("{}.git", u.trim_end_matches(".git")))
}

// Walk only our temporary bare stores, never the user's working tree.
fn scratch_check(path: &Path, cancel: &impl Fn() -> bool) -> Result<(), String> {
    #[cfg(windows)]
    let free = {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(
                path: *const u16,
                available: *mut u64,
                total: *mut u64,
                free: *mut u64,
            ) -> i32;
        }
        let wide = path
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        let mut n = 0;
        if unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut n,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err("Cannot check temporary storage.".into());
        }
        n
    };
    #[cfg(unix)]
    let free = {
        use std::os::unix::ffi::OsStrExt;
        let dir = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        if unsafe { libc::statvfs(dir.as_ptr(), stat.as_mut_ptr()) } != 0 {
            return Err("Cannot check temporary storage.".into());
        }
        let stat = unsafe { stat.assume_init() };
        (stat.f_bavail as u128 * stat.f_frsize as u128).min(u64::MAX as u128) as u64
    };
    if free < 512 * 1024 * 1024 {
        return Err("Less than 512 MiB of temporary space available.".into());
    }
    let mut used = 0u64;
    for entry in walkdir::WalkDir::new(path) {
        if cancel() {
            return Err("Import cancelled".into());
        }
        let entry = match entry {
            Ok(e) => e,
            Err(e)
                if e.io_error()
                    .is_some_and(|e| e.kind() == io::ErrorKind::NotFound) =>
            {
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        if entry.file_type().is_file() {
            match entry.metadata() {
                Ok(m) => used = used.saturating_add(m.len()),
                Err(e)
                    if e.io_error()
                        .is_some_and(|e| e.kind() == io::ErrorKind::NotFound) =>
                {
                    continue;
                }
                Err(e) => return Err(e.to_string()),
            }
            if used > 4 * 1024 * 1024 * 1024 {
                return Err("Git temporary stores exceed 4 GiB. Select fewer repositories.".into());
            }
        }
    }
    Ok(())
}
fn git(
    cwd: &Path,
    args: &[&str],
    dest: &Path,
    auth: bool,
    cancel: &impl Fn() -> bool,
) -> Result<(), String> {
    git_bounded(cwd, args, dest, auth, cancel, None)
}
fn git_bounded(
    cwd: &Path,
    args: &[&str],
    dest: &Path,
    auth: bool,
    cancel: &impl Fn() -> bool,
    scratch: Option<&Path>,
) -> Result<(), String> {
    if let Some(dir) = scratch {
        scratch_check(dir, cancel)?;
    }
    let mut checked = Instant::now();
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "https")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .args([
            "--no-pager",
            "-c",
            "core.hooksPath=NUL",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "log.showSignature=false",
            "-c",
            "http.followRedirects=false",
        ]);
    if !auth {
        cmd.args(["-c", "credential.helper="])
            .env("GCM_INTERACTIVE", "never")
            .env("GIT_ASKPASS", "");
    }
    let out = fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut child = cmd
        .args(args)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Git unavailable. {e}"))?;
    let job = crate::child_job::Job::new(&child);
    let start = Instant::now();
    loop {
        if let Some(dir) = scratch
            && checked.elapsed() >= Duration::from_millis(300)
        {
            if let Err(e) = scratch_check(dir, cancel) {
                job.terminate(&mut child);
                let _ = child.wait();
                return Err(e);
            }
            checked = Instant::now();
        }
        let stop = cancel();
        if stop
            || start.elapsed() > Duration::from_secs(240)
            || fs::metadata(dest).is_ok_and(|v| v.len() > 1_073_741_824)
        {
            job.terminate(&mut child);
            let _ = child.wait();
            return Err(if stop {
                "Import cancelled"
            } else {
                "Git exceeded the time or output limit."
            }
            .into());
        }
        if let Some(status) = child.try_wait().map_err(|e| {
            job.terminate(&mut child);
            let _ = child.wait();
            e.to_string()
        })? {
            if let Some(dir) = scratch {
                scratch_check(dir, cancel)?;
            }
            return if status.success() {
                Ok(())
            } else {
                Err("Git failed. Check the URL, network and Git sign-in for private access.".into())
            };
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub branch: String,
    pub range: String,
    pub ignore: bool,
    pub include_vendor: bool,
}
impl Options {
    pub fn revision(&self) -> Result<(String, String), String> {
        let valid = |s: &str| {
            !s.is_empty()
                && !s.starts_with('-')
                && !s.contains("..")
                && s.chars().all(|c| {
                    c.is_ascii_alphanumeric()
                        || "._/-~^+".contains(c)
                        || (!c.is_ascii() && !c.is_whitespace() && !c.is_control())
                })
        };
        let branch = self.branch.trim();
        if !branch.is_empty() && !valid(branch) {
            return Err("Enter a branch name.".into());
        }
        // A local checkout's HEAD can differ from the branch being previewed.
        // Keep explicit commit IDs and unrelated refs (e.g. HEAD-fix) intact.
        let resolve = |s: &str| -> Result<String, String> {
            if !valid(s) {
                return Err("Enter TO or FROM..TO using commit IDs or refs.".into());
            }
            if !branch.is_empty()
                && let Some(suffix) = s.strip_prefix("HEAD")
                && (suffix.is_empty() || suffix.starts_with(['~', '^']))
            {
                return Ok(format!("{branch}{suffix}"));
            }
            Ok(s.to_owned())
        };
        let range = self.range.trim();
        if let Some((a, b)) = range.split_once("..") {
            let from = resolve(a)?;
            let to = resolve(b)?;
            let history = format!("{from}..{to}");
            Ok((to, history))
        } else {
            let to = resolve(if range.is_empty() { "HEAD" } else { range })?;
            Ok((to.clone(), to))
        }
    }
}
fn clone_remote(
    scratch: &Path,
    path: &Path,
    url: &str,
    branch: &str,
    auth: bool,
    cancel: &impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let mut args = vec![
        "clone",
        "--quiet",
        "--bare",
        "--single-branch",
        "--no-tags",
        "--depth=257",
    ];
    if !branch.is_empty() {
        args.extend(["--branch", branch]);
    }
    args.extend(["--", url, "project.git"]);
    git_bounded(path, &args, &path.join("out"), auth, cancel, Some(scratch))?;
    let repo = path.join("project.git");

    Ok(repo)
}

/// Read each selected repository in an isolated bare store. No checkout or source execution.
pub fn remote_group(
    sources: &[(String, String)],
    auth: bool,
    opt: &Options,
    cancel: &impl Fn() -> bool,
    progress: impl Fn(usize),
) -> Result<Workflow, String> {
    if sources.is_empty() {
        return Err("Choose at least one repository.".into());
    }
    if sources.len() == 1 && sources[0].1.is_empty() {
        return remote(&sources[0].0, auth, opt, cancel);
    }
    if !opt.branch.trim().is_empty() || !opt.range.trim().is_empty() {
        return Err("Clear Git comparison to combine repositories or import a release.".into());
    }
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut roots = Vec::new();
    let mut inputs = Vec::new();
    let mut recordings = Vec::new();
    let mut tags = Vec::new();
    let mut bytes = 0;
    let mut skipped = Vec::new();
    // Push dates can change after a documentation edit. Keep analysis order stable.
    let mut remote_sources = Vec::new();
    let mut ordered = sources.iter().collect::<Vec<_>>();
    ordered.sort();
    for (i, (raw, tag)) in ordered.into_iter().enumerate() {
        if cancel() {
            return Err("Import cancelled".into());
        }
        let url = checked_url(raw)?;
        let name = url.rsplit('/').next().unwrap().trim_end_matches(".git");
        let store = tempfile::tempdir_in(scratch.path()).map_err(|e| e.to_string())?;
        let dir = store.path().to_owned();
        let out = dir.join("out");
        let root = if tag.is_empty() {
            clone_remote(scratch.path(), &dir, &url, "", auth, cancel)
                .map_err(|e| format!("{name}: {e}"))?
        } else {
            let reference = format!("refs/tags/{tag}");
            git(&dir, &["check-ref-format", &reference], &out, false, cancel)
                .map_err(|_| "Unsupported release tag.")?;
            git(&dir, &["init", "--bare", "--quiet"], &out, false, cancel)?;
            git_bounded(
                &dir,
                &[
                    "fetch",
                    "--quiet",
                    "--depth=257",
                    "--no-tags",
                    "--",
                    &url,
                    &reference,
                ],
                &out,
                auth,
                cancel,
                Some(scratch.path()),
            )
            .map_err(|e| format!("{name} @ {tag}: {e}"))?;
            git(
                &dir,
                &["update-ref", "HEAD", "FETCH_HEAD^{commit}"],
                &out,
                false,
                cancel,
            )?;
            dir.clone()
        };
        if sources.len() > 1
            && tag.is_empty()
            && git(
                &root,
                &["rev-parse", "--verify", "HEAD"],
                &out,
                false,
                cancel,
            )
            .is_err()
        {
            if cancel() {
                return Err("Import cancelled".into());
            }
            skipped.push(name.to_string());
            progress(i + 1);
            continue;
        }
        let zip = scratch.path().join(format!("{i}.zip"));
        git_bounded(
            &root,
            &["archive", "--format=zip", "HEAD", "--", "."],
            &zip,
            false,
            cancel,
            Some(scratch.path()),
        )
        .map_err(|e| format!("{name}: {e}"))?;
        bytes += fs::metadata(&zip).map_err(|e| e.to_string())?.len();
        if bytes > 1_073_741_824 {
            return Err("Combined archives exceed 1 GiB. Select fewer repositories.".into());
        }
        // Capture a compact log and release the bare store before the next clone.
        let log = scratch.path().join(format!("{i}.log"));
        let ok = history_log(&root, ".", "HEAD", &log, cancel, Some(scratch.path())).is_ok();
        scratch_check(scratch.path(), cancel)?;
        let shallow = fs::read_to_string(root.join("shallow")).unwrap_or_default();
        tags.push(tag.clone());
        recordings.push(RecordedHistory {
            shallow,
            log: ok.then_some(log),
        });
        store
            .close()
            .map_err(|e| format!("Cannot release temporary repository. {e}"))?;
        roots.push(PathBuf::from(name));
        remote_sources.push(url.clone());
        inputs.push((zip, name.to_string()));
        progress(i + 1);
    }
    if inputs.is_empty() {
        return Err("No repositories with commits were found.".into());
    }
    let title = if sources.len() == 1 {
        format!("{} @ {}", inputs[0].1, sources[0].1)
    } else {
        format!("{} repositories", roots.len())
    };
    let mut w = activity::archives(&inputs, opt, cancel, title)?;
    collect_history(&roots, &mut w, opt, cancel, Some(&recordings))?;
    let p = std::sync::Arc::make_mut(&mut w.profile);
    p.local.remote_sources = remote_sources;
    for (r, tag) in p.local.repositories.iter_mut().zip(tags) {
        if !tag.is_empty() {
            r.revision = format!("{tag} · {}", r.revision);
        }
    }
    p.local.folder = None;
    if !skipped.is_empty() {
        p.history_note.push_str(&format!(
            " Skipped {} repositories without a readable HEAD.",
            skipped.len()
        ));
    }
    Ok(w)
}
pub fn remote(
    raw: &str,
    auth: bool,
    opt: &Options,
    cancel: impl Fn() -> bool,
) -> Result<Workflow, String> {
    let url = checked_url(raw)?;
    opt.revision()?;
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = scratch.path();
    let repo = clone_remote(path, path, &url, opt.branch.trim(), auth, &cancel)?;
    let mut w = snapshot(&repo, opt, &cancel)?;
    let source_title = url
        .rsplit('/')
        .next()
        .unwrap_or("project")
        .trim_end_matches(".git")
        .to_string();
    let local = &mut std::sync::Arc::make_mut(&mut w.profile).local;
    if let Some(r) = local.repositories.first_mut() {
        r.name = source_title.clone();
    }
    local.roots = vec![source_title.clone()];
    local.source_title = source_title;
    local.folder = None;
    local.url = Some(url.clone());
    let refs = path.join("branches");
    if git(
        path,
        &["ls-remote", "--heads", "--", &url],
        &refs,
        auth,
        &cancel,
    )
    .is_ok()
    {
        local.branches = fs::read_to_string(refs)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                l.split_once("refs/heads/")
                    .map(|(_, v)| v.trim().to_string())
            })
            .take(500)
            .collect();
    }
    if cancel() {
        return Err("Import cancelled".into());
    }

    Ok(w)
}
pub fn snapshot(
    root: &Path,
    opt: &Options,
    cancel: &impl Fn() -> bool,
) -> Result<Workflow, String> {
    let (end, _) = opt.revision()?;
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let zip = temp.path().join("snapshot.zip");
    git(
        root,
        &["archive", "--format=zip", &end, "--", "."],
        &zip,
        false,
        cancel,
    )
    .map_err(|e| format!("Cannot read revision {end}. Check branch and available history. {e}"))?;
    let mut w = activity::archive(&zip, opt, cancel)?;
    std::sync::Arc::make_mut(&mut w.profile).local.source_title = format!(
        "{} @ {end}",
        root.file_name().unwrap_or_default().to_string_lossy()
    );
    let profile = std::sync::Arc::make_mut(&mut w.profile);
    if let Some(r) = profile.local.repositories.first_mut() {
        r.name = root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    profile.local.roots = vec![root.display().to_string()];
    histories(&[root.to_owned()], &mut w, opt, cancel)?;
    Ok(w)
}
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

struct RecordedHistory {
    shallow: String,
    log: Option<PathBuf>,
}
fn history_log(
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
fn collect_history(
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
            shallow = record.shallow.clone();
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
            let mut boundary = String::new();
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
                boundary = fs::read_to_string(cwd.join(name.trim())).unwrap_or_default();
            }
            shallow = boundary;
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
        let mut data = vec![];
        fs::File::open(log)
            .and_then(|f| f.take(64 * 1024 * 1024).read_to_end(&mut data))
            .map_err(|e| e.to_string())?;
        if data.len() == 64 * 1024 * 1024 {
            notes.insert(HistoryFact::Truncated);
        }
        let mut rows: Vec<Change> = vec![];
        for line in String::from_utf8_lossy(&data).split('\0') {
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
            if shallow.lines().any(|id| id == row.id) {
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
        let key = format!("{}:{}", r["pid"], r["tid"]);
        if key.len() > 256 {
            return Err("Trace thread identifier exceeds 256 bytes.".into());
        }
        let sym = hash(r["name"].as_str().unwrap_or("operation"));
        if stacks.len() >= 65536 && !stacks.contains_key(&key) && r["ph"] == "B" {
            return Err("Too many open trace threads.".into());
        }
        if names.len() >= 131072 && !names.contains_key(&sym) {
            return Err("Too many distinct trace operations. Export a shorter window.".into());
        }
        names.entry(sym).or_insert_with(|| {
            r["name"]
                .as_str()
                .unwrap_or("operation")
                .chars()
                .take(120)
                .collect::<String>()
        });
        let mut outcome = crate::live::Outcome::read(r);
        let (start, duration, id) = match r["ph"].as_str().unwrap_or("X") {
            "B" => {
                stacks.entry(key).or_default().push((ts, sym, outcome));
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
            "i" | "I" | "X" => (ts, r["dur"].as_f64().unwrap_or(0.), sym),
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
