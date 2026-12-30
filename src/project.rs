mod history;
mod trace;

pub use history::histories;
use history::{RecordedHistory, collect_history, history_log};
pub(crate) use history::{time_travel, watched_revision};
pub use trace::trace;
pub(crate) use trace::trace_rows;

use crate::activity::{self, Workflow};
use std::{
    fs, io,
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
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(Stdio::null());
    let mut child = crate::child_job::spawn(cmd).map_err(|e| format!("Git unavailable. {e}"))?;
    let start = Instant::now();
    loop {
        if let Some(dir) = scratch
            && checked.elapsed() >= Duration::from_millis(300)
        {
            if let Err(e) = scratch_check(dir, cancel) {
                let _ = child.kill();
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
            let _ = child.kill();
            let _ = child.wait();
            return Err(if stop {
                "Import cancelled"
            } else {
                "Git exceeded the time or output limit."
            }
            .into());
        }
        if let Some(status) = child.try_wait().map_err(|e| {
            let _ = child.kill();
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
