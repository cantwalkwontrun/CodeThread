//! GitHub discovery is public and opt-in. Git handles source downloads separately.
use super::*;
use crate::studio::Choice as _;
#[path = "whats_new.rs"]
mod whats_new;
use std::process::{Command, Stdio};
pub(super) use whats_new::Installer;
use whats_new::Offer;

pub(super) fn profile(raw: &str) -> Option<String> {
    let path = raw.trim().strip_prefix("https://github.com/")?;
    let path = path.trim_end_matches('/');
    let path = path
        .strip_prefix("orgs/")
        .and_then(|s| s.strip_suffix("/repositories"))
        .unwrap_or(path);
    let name = path
        .strip_suffix("?tab=repositories")
        .unwrap_or(path)
        .trim_end_matches('/');
    if name.is_empty()
        || name.len() > 39
        || name.starts_with('-')
        || name.ends_with('-')
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    Some(name.to_ascii_lowercase())
}

#[derive(serde::Deserialize)]
struct Owner {
    login: String,
}
#[derive(serde::Deserialize)]
pub(super) struct Repo {
    owner: Owner,
    name: String,
    pushed_at: Option<String>,
    #[serde(skip)]
    checked: bool,
    #[serde(skip)]
    tags: Option<Vec<String>>,
    #[serde(skip)]
    tag: String,
}
impl Repo {
    fn missing_tag(&self) -> bool {
        !self.tag.is_empty()
            && self
                .tags
                .as_ref()
                .is_none_or(|tags| !tags.contains(&self.tag))
    }
    fn url(&self) -> String {
        format!("https://github.com/{}/{}", self.owner.login, self.name)
    }
    fn owned(&self, owner: &str) -> bool {
        self.owner.login.eq_ignore_ascii_case(owner)
            && project::checked_url(&self.url()).is_ok()
            && !self.name.contains('/')
    }
}
#[derive(serde::Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
}

fn page<T: serde::de::DeserializeOwned>(path: &str, cancel: &AtomicBool) -> Result<T, String> {
    let data = download(path, None, cancel, false)?;
    serde_json::from_slice(&data).map_err(|_| "Unexpected GitHub response.".into())
}

fn download(
    path: &str,
    asset: Option<u64>,
    cancel: &AtomicBool,
    package: bool,
) -> Result<Vec<u8>, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = tmp.path().join("page.json");
    #[cfg(windows)]
    let mut cmd = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows directory unavailable")?)
            .join("System32/curl.exe"),
    );
    #[cfg(not(windows))]
    let mut cmd = Command::new("curl");
    cmd.arg("--disable");
    let url = if let Some(id) = asset {
        cmd.args([
            "--location",
            "--max-redirs",
            "4",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--header",
            "Accept: application/octet-stream",
        ]);
        format!("https://api.github.com/repos/cantwalkwontrun/CodeThread/releases/assets/{id}")
    } else {
        format!("https://api.github.com/{path}")
    };
    cmd.args([
        "--silent",
        "--globoff",
        "--max-time",
        if package { "180" } else { "30" },
        "--max-filesize",
        if package {
            "134217728"
        } else if asset.is_some() {
            "65536"
        } else {
            "16777216"
        },
        "--user-agent",
        "CodeThread",
        "--output",
    ])
    .arg(&file)
    .args(["--write-out", "%{http_code}", "--"])
    .arg(url)
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .stdout(Stdio::piped());
    let mut child =
        crate::child_job::spawn(cmd).map_err(|e| format!("GitHub listing needs curl. {e}"))?;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    };
    #[cfg(windows)]
    let stdout = child.stdout();
    #[cfg(not(windows))]
    let stdout = &mut child.stdout;
    let mut code = [0; 3];
    if std::io::Read::read_exact(stdout.as_mut().unwrap(), &mut code).is_err() {
        return Err("GitHub request failed before returning an HTTP status.".into());
    }
    match &code {
        b"200" if status.success() => {}
        b"403" | b"429" => {
            return Err(
                "GitHub API limit or access restriction. Try later or paste a repository URL."
                    .into(),
            );
        }
        b"404" => return Err("GitHub could not find that public account or repository.".into()),
        _ => {
            return Err(
                "GitHub request failed. Check the connection or paste a repository URL.".into(),
            );
        }
    }
    if package && std::fs::metadata(&file).map_err(|e| e.to_string())?.len() > 134217728 {
        return Err("The package exceeds the download limit.".into());
    }
    std::fs::read(file).map_err(|e| e.to_string())
}

const LATEST: &str = "repos/cantwalkwontrun/CodeThread/releases/latest";

fn version(tag: &str) -> Option<[u64; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut values = [0; 3];
    for value in &mut values {
        let part = parts.next()?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *value = part.parse().ok()?;
    }
    parts.next().is_none().then_some(values)
}

#[derive(serde::Deserialize)]
struct Published {
    body: Option<String>,
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(serde::Deserialize)]
struct Asset {
    size: u64,
    id: u64,
    name: String,
    digest: Option<String>,
}

fn build_id(text: &str) -> Option<(u64, &str)> {
    let mut markers = text
        .lines()
        .filter_map(|line| line.strip_prefix("# CodeThread-build "));
    let mut fields = markers.next()?.split_whitespace();
    if markers.next().is_some() || fields.next()? != env!("CARGO_PKG_VERSION") {
        return None;
    }
    let time = fields.next()?.parse::<u64>().ok()?;
    let digest = fields.next()?;
    (fields.next().is_none()
        && time > 0
        && digest.len() == 64
        && digest.bytes().all(|b| b.is_ascii_hexdigit()))
    .then_some((time, digest))
}

struct Report {
    offer: Option<Offer>,
    available: bool,
    text: String,
}
fn compare_build(local: &str, remote: &str) -> Result<Report, String> {
    let (installed, ours) =
        build_id(local).ok_or("Installed build information is missing or invalid.")?;
    let (published, theirs) =
        build_id(remote).ok_or("The published build could not be verified. Try again later.")?;
    let available = ours != theirs && published > installed;
    let text = if ours == theirs {
        "You have the latest stable build.".into()
    } else if available {
        format!(
            "An updated build of v{} is available. The version number is unchanged.",
            env!("CARGO_PKG_VERSION")
        )
    } else if installed > published {
        "Your build is newer than the published build.".into()
    } else {
        return Err("Build identifiers disagree. Review the release before updating.".into());
    };
    Ok(Report {
        offer: None,
        available,
        text,
    })
}
fn check_release(cancel: &AtomicBool) -> Result<Report, String> {
    let release: Published = page(LATEST, cancel).map_err(|_| {
        "Could not reach the GitHub releases API. Check your connection or try again later."
            .to_owned()
    })?;
    let latest = version(&release.tag_name)
        .filter(|_| !release.draft && !release.prerelease)
        .ok_or("Could not verify the latest stable version.")?;
    let v = env!("CARGO_PKG_VERSION");
    let current = version(v).ok_or("Unknown application version.")?;
    let [major, minor, patch] = latest;
    if latest < current {
        return Ok(Report {
            offer: None,
            available: false,
            text: format!(
                "Your version is newer than the stable release ({major}.{minor}.{patch})."
            ),
        });
    }
    let target = format!("{major}.{minor}.{patch}");
    let v = target.as_str();
    let offer = || Offer::new(&release, v, latest == current);
    if latest != current {
        return Ok(Report {
            offer: Some(offer()),
            available: true,
            text: format!("Version {v} is available."),
        });
    }
    let Some(local) = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::read_to_string(p.with_file_name("CodeThread-build.txt")).ok())
    else {
        return Ok(Report {
            offer: None,
            available: false,
            text: "Version numbers match. This copy has no package information to compare builds."
                .into(),
        });
    };
    let incomplete = "Release files are missing or changing. Try again later.";
    let find = |name: &str| {
        release
            .assets
            .iter()
            .find(|a| a.name == name)
            .ok_or(incomplete)
    };
    let sums = find(&format!("CodeThread-{v}-SHA256SUMS.txt"))?;
    let data = download("", Some(sums.id), cancel, false)
        .map_err(|_| "Could not download the release checksums. Try again later.")?;
    let remote = std::str::from_utf8(&data).map_err(|_| incomplete)?;
    // During a same-tag upload the previous checksum file may still be visible.
    for suffix in ["msi", "Portable.zip"] {
        let asset = find(&format!(
            "CodeThread-{v}-Windows-x64{}{}",
            if suffix == "msi" { "." } else { "-" },
            suffix
        ))?;
        let digest = asset
            .digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"))
            .ok_or(incomplete)?;
        if !remote
            .lines()
            .any(|line| line == format!("{digest}  {}", asset.name))
        {
            return Err(incomplete.into());
        }
    }
    let mut report = compare_build(&local, remote)?;
    if report.available {
        report.offer = Some(offer());
    }
    Ok(report)
}

#[derive(Default)]
pub(super) struct Updates {
    offer: Option<Offer>,
    pub(super) open: bool,
    pending: Option<mpsc::Receiver<Result<Report, String>>>,
    next_daily: Option<u64>,
    cancel: Arc<AtomicBool>,
    status: Option<Result<String, String>>,
}
impl Drop for Updates {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Updates {
    pub(super) fn start(&mut self, ctx: &Context) {
        self.open = true;
        if self.offer.is_none() {
            self.launch(ctx);
        }
    }
    fn launch(&mut self, ctx: &Context) {
        if self.pending.is_some() || self.offer.is_some() {
            return;
        }
        self.status = None;
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        match std::thread::Builder::new()
            .name("release-check".into())
            .spawn(move || {
                let result = check_release(&cancel);
                if tx.send(result).is_ok() {
                    wake.request_repaint();
                }
            }) {
            Ok(_) => self.pending = Some(rx),
            Err(_) => self.status = Some(Err("Could not start the version check.".into())),
        }
    }

    pub(super) fn tick(&mut self, ctx: &Context, prefs: &mut Preferences) -> Result<(), String> {
        if !prefs.daily_updates {
            self.next_daily = None;
            if !self.open && self.pending.is_some() {
                self.cancel.store(true, Ordering::Relaxed);
                self.pending = None;
            }
        } else {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if self
                .next_daily
                .is_none_or(|due| due <= now || due > now + 86400)
            {
                match prefs.claim_daily(now) {
                    Ok(Some(0)) => {
                        self.next_daily = Some(now + 86400);
                        self.launch(ctx);
                    }
                    Ok(Some(wait)) => self.next_daily = Some(now + wait),
                    Ok(None) => self.next_daily = None,
                    Err(e) => {
                        self.next_daily = Some(now + 3600);
                        ctx.request_repaint_after(Duration::from_secs(3600));
                        return Err(format!("Could not schedule daily update check. {e}"));
                    }
                }
            }
            if let Some(due) = self.next_daily {
                ctx.request_repaint_after(Duration::from_secs(due.saturating_sub(now)));
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.open |= result.as_ref().is_ok_and(|report| report.available);
                    self.status = Some(result.map(|report| {
                        self.offer = report.offer;
                        report.text
                    }));
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.status = Some(Err("Version check interrupted.".into()));
                }
                _ => {}
            }
        }
        Ok(())
    }
    pub(super) fn ready(&self) -> bool {
        self.open && self.offer.is_some()
    }
    pub(super) fn prompt(&mut self, ctx: &Context, busy: bool) -> Option<Installer> {
        let offer = self.offer.as_mut()?;
        let (dismiss, installer) = offer.show(ctx, busy);
        if dismiss {
            self.open = false;
            self.offer = None;
        }
        installer
    }
    pub(super) fn show(&mut self, ctx: &Context) {
        if !self.open {
            return;
        }
        let mut open = true;
        Window::new("CodeThread updates")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(344.)
            .default_pos(ctx.content_rect().center() - vec2(172., 95.))
            .frame(dialog_frame(ctx))
            .show(ctx, |ui| {
                dialogue_spacing(ui);
                ui.strong(concat!("Installed version ", env!("CARGO_PKG_VERSION")));
                match &self.status {
                    Some(Ok(text)) => {
                        ui.label(text);
                    }
                    Some(Err(text)) => {
                        ui.colored_label(AMBER, text);
                    }
                    None => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Checking GitHub…");
                        });
                    }
                }
                ui.small(
                    "Checks include replacement builds. Downloads and installation are manual.",
                );
                dialog_footer(ui, |ui| {
                    if ui
                        .add(dialog_primary("View release"))
                        .on_hover_text(
                            "Open the latest CodeThread release on GitHub in your browser.",
                        )
                        .clicked()
                        && let Err(error) = Command::new("explorer.exe")
                            .arg("https://github.com/cantwalkwontrun/CodeThread/releases/latest")
                            .spawn()
                    {
                        self.status =
                            Some(Err(format!("Could not open the releases page. {error}")));
                    }
                    if self.pending.is_none()
                        && ui
                            .add(dialog_secondary("Check again"))
                            .on_hover_text("Request the latest stable version from GitHub.")
                            .clicked()
                    {
                        self.start(ctx);
                    }
                });
            });
        self.open = open;
        if !open {
            self.cancel.store(true, Ordering::Relaxed);
            self.pending = None;
        }
    }
}

#[test]
fn replacements_need_different_content_and_a_newer_build() {
    let stamp = |n: u64, letter: &str| {
        format!(
            "# CodeThread-build {} {n} {}",
            env!("CARGO_PKG_VERSION"),
            letter.repeat(64)
        )
    };
    let current = stamp(2, "a");
    assert!(compare_build(&current, &stamp(3, "b")).unwrap().available);
    assert!(!compare_build(&current, &stamp(3, "a")).unwrap().available);
    assert!(!compare_build(&current, &stamp(1, "b")).unwrap().available);
    assert!(compare_build(&current, "").is_err());
}
#[test]
fn stable_versions_sort_numerically() {
    assert!(version("v0.10.0") > version("0.9.9"));
    assert_eq!(version("v0.9.0"), Some([0, 9, 0]));
    for bad in ["1.2", "v1.2.3-rc1", "1.2.3.4", "v2..0", "latest"] {
        assert!(version(bad).is_none());
    }
}

fn pages<T: serde::de::DeserializeOwned>(path: &str, stop: &AtomicBool) -> Result<Vec<T>, String> {
    let mut result = Vec::new();
    for i in 1.. {
        let sep = if path.contains('?') { '&' } else { '?' };
        let mut items = page::<Vec<T>>(&format!("{path}{sep}per_page=100&page={i}"), stop)?;
        let last = items.len() < 100;
        result.append(&mut items);
        if last {
            break;
        }
    }
    Ok(result)
}
pub(super) enum Discovery {
    List(String, Vec<Repo>),
    Tags(String, String, Vec<String>),
}
fn list(owner: String, stop: &AtomicBool) -> Result<Discovery, String> {
    let mut rows = pages::<Repo>(
        &format!("users/{owner}/repos?type=owner&sort=pushed&direction=desc"),
        stop,
    )?;
    let mut seen = std::collections::HashSet::new();
    rows.retain(|row| row.owned(&owner) && seen.insert(row.name.to_ascii_lowercase()));
    Ok(Discovery::List(owner, rows))
}
fn releases(owner: &str, name: &str, stop: &AtomicBool) -> Result<Vec<String>, String> {
    Ok(
        pages::<Release>(&format!("repos/{owner}/{name}/releases"), stop)?
            .into_iter()
            .filter(|r| !r.draft && !r.tag_name.is_empty())
            .map(|r| r.tag_name)
            .collect(),
    )
}
fn refresh_pins(
    rows: &mut [Repo],
    pinned: &std::collections::HashSet<String>,
    stop: &AtomicBool,
    mut lookup: impl FnMut(&str) -> Result<Vec<String>, String>,
) -> Result<(), String> {
    for row in rows {
        if stop.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if pinned.contains(&row.name.to_ascii_lowercase()) {
            // Reconciliation preserves the pin. None blocks import until verified.
            row.tags = lookup(&row.name).ok();
            if stop.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
        }
    }
    Ok(())
}
#[derive(Default, PartialEq, Copy, Clone)]
enum Choice {
    #[default]
    One,
    Several,
    All,
}
#[derive(Default)]
pub(super) struct Picker {
    pub(super) open: bool,
    owner: String,
    repos: Vec<Repo>,
    choice: Choice,
    one: Option<usize>,
    query: String,
    visible: Vec<usize>,
    last_query: Option<String>,
    stamp: std::cell::OnceCell<u64>,
    removed: usize,
}
impl Picker {
    fn reconcile(&mut self, owner: String, mut repos: Vec<Repo>) {
        if self.owner != owner {
            *self = Self {
                owner,
                repos,
                open: true,
                ..Default::default()
            };
            return;
        }
        let mut old: std::collections::HashMap<_, _> = self
            .repos
            .drain(..)
            .enumerate()
            .map(|(idx, r)| (r.name.to_ascii_lowercase(), (idx, r)))
            .collect();
        let mut one = None;
        for (idx, r) in repos.iter_mut().enumerate() {
            if let Some((old_idx, prior)) = old.remove(&r.name.to_ascii_lowercase()) {
                if self.one == Some(old_idx) {
                    one = Some(idx);
                }
                r.checked = prior.checked;
                r.tag = prior.tag;
            }
        }
        self.last_query = None;
        self.removed = old.len();
        self.one = one;
        self.open = true;
        self.repos = repos;
        self.stamp.take();
    }
    fn unavailable(&self) -> bool {
        self.repos
            .iter()
            .enumerate()
            .any(|(i, r)| self.selected(i) && r.missing_tag())
    }
    fn selected(&self, idx: usize) -> bool {
        match self.choice {
            Choice::One => self.one == Some(idx),
            Choice::Several => self.repos[idx].checked,
            Choice::All => true,
        }
    }
    fn selection(&self, owner: &str) -> Vec<(String, String)> {
        if self.owner != owner {
            return vec![];
        }
        self.repos
            .iter()
            .enumerate()
            .filter(|(i, r)| self.selected(*i) && r.owned(owner))
            .map(|(_, r)| (r.url(), r.tag.clone()))
            .collect()
    }
    fn filter(&mut self) {
        if self.last_query.as_deref() != Some(self.query.as_str()) {
            let query = self.query.trim().to_ascii_lowercase();
            self.visible = self
                .repos
                .iter()
                .enumerate()
                .filter_map(|(i, r)| {
                    (query.is_empty() || r.name.to_ascii_lowercase().contains(&query)).then_some(i)
                })
                .collect();
            self.last_query = Some(self.query.clone());
        }
    }
    fn several(&mut self) {
        if self.choice != Choice::Several {
            for (i, r) in self.repos.iter_mut().enumerate() {
                r.checked = self.choice == Choice::All || self.one == Some(i);
            }
            self.choice = Choice::Several;
        }
    }
    fn mark_visible(&mut self, on: bool) {
        self.several();
        for &i in &self.visible {
            self.repos[i].checked = on;
        }
        self.stamp.take();
    }
    fn show(&mut self, ui: &mut Ui) -> Option<String> {
        let mut request = None;
        let mut excluded = None;
        let mut changed = false;
        if self.removed > 0 {
            ui.colored_label(
                AMBER,
                format!(
                    "{} repositories no longer listed after refresh.",
                    self.removed
                ),
            );
        }
        if self.repos.is_empty() {
            ui.label("No public repositories found.");
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 8.;
            for (mode, label, hint) in [
                (Choice::One, "One", "Choose a single repository."),
                (
                    Choice::Several,
                    "Several",
                    "Tick individual repositories to combine them in one weave.",
                ),
                (
                    Choice::All,
                    "All repositories",
                    "Include every repository, including hidden rows.",
                ),
            ] {
                let option = ui.add(Button::selectable(self.choice == mode, label));
                if crate::studio::mark_selected(ui, option, self.choice == mode)
                    .on_hover_text(hint)
                    .clicked()
                {
                    changed = true;
                    if mode == Choice::Several {
                        self.several();
                    } else if mode == Choice::One && self.choice != mode {
                        self.one = self.visible.iter().copied().find(|&i| self.selected(i));
                        self.choice = mode;
                    } else {
                        self.choice = mode;
                    }
                }
            }
            if ui
                .button("Clear selection")
                .on_hover_text("Deselect every repository, including rows hidden by the filter.")
                .clicked()
            {
                self.choice = Choice::Several;
                self.one = None;
                for r in &mut self.repos {
                    r.checked = false;
                }
                changed = true;
            }
        });
        ui.add(
            TextEdit::singleline(&mut self.query)
                .hint_text("Filter by repository name")
                .desired_width(f32::INFINITY),
        )
        .on_hover_text("Filter repositories");
        self.filter();
        if !self.query.trim().is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(Icon::Select.action("Select filtered"))
                    .on_hover_text("Add matching repositories while keeping hidden selections.")
                    .clicked()
                {
                    self.mark_visible(true);
                }
                if ui
                    .add(Icon::Clear.action("Deselect filtered"))
                    .on_hover_text("Remove matching repositories while keeping hidden selections.")
                    .clicked()
                {
                    self.mark_visible(false);
                }
            });
        }
        let total = self.repos.len();
        let shown = self.visible.len();
        let selected = (0..total).filter(|&i| self.selected(i)).count();
        let hidden = selected - self.visible.iter().filter(|&&i| self.selected(i)).count();
        ui.colored_label(
            MINT,
            format!(
                "{shown} of {total} shown · {selected} selected · {hidden} selected but hidden"
            ),
        );
        let compact = ui.available_width() < 570.;
        let date_width = if compact {
            (ui.available_width() - 226.).clamp(0., 130.)
        } else {
            130.
        };
        let height = (ui.ctx().content_rect().height() - 405.).clamp(90., 420.);
        let name_width = if compact {
            ui.available_width() - 16.
        } else {
            ui.available_width() - 380.
        };
        let row = |ui: &mut Ui, width: f32, label: &str| {
            ui.allocate_ui_with_layout(
                vec2(width, 24.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_width(width);
                    ui.add(Label::new(RichText::new(label).color(MUTED)).truncate());
                },
            );
        };
        if !compact {
            ui.horizontal(|ui| {
                row(ui, name_width, "Repository");
                row(ui, 130., "Last push");
                row(ui, 200., "Import source");
            });
            ui.separator();
        }
        if self.visible.is_empty() {
            ui.colored_label(MUTED, "No repositories match this filter.");
        }
        let height_per_row = if compact {
            68. + ui.spacing().item_spacing.y
        } else {
            34.
        };
        ScrollArea::vertical()
            .id_salt("github list")
            .max_height(height)
            .auto_shrink([false, true])
            .show_rows(ui,height_per_row,self.visible.len(),|ui,range|{
                for index in range{
                    let i=self.visible[index];
                    let r=&mut self.repos[i];
                    ui.push_id(i, |ui| {
                        let layout=if compact{Layout::top_down(Align::Min)}else{Layout::left_to_right(Align::Center)};
                        ui.allocate_ui_with_layout(vec2(ui.available_width(),height_per_row),layout,|ui|{
                            ui.allocate_ui_with_layout(
                                vec2(name_width, 30.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.set_width(name_width);
                                    ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                                    match self.choice {
                                        Choice::One => {
                                            changed |= ui
                                                .radio_value(&mut self.one, Some(i), &r.name).on_hover_ui(|ui|{ui.strong(&r.name);ui.label("Choose this repository as the only source.");})
                                                .changed();
                                        }
                                        Choice::Several => {
                                            changed |=
                                                ui.checkbox(&mut r.checked, &r.name).on_hover_ui(|ui|{ui.strong(&r.name);ui.label("Include or exclude this repository from the import.");}).changed();
                                        }
                                        Choice::All => {
                                            let mut tick = true;
                                            if ui.checkbox(&mut tick, &r.name).on_hover_ui(|ui|{ui.strong(&r.name);ui.label("Deselect this repository and switch to individual selection.");}).changed() {
                                                excluded = Some(i);
                                            }
                                        }
                                    }
                                },
                            );
                            ui.horizontal(|ui|{
                            row(
                                ui,
                                date_width,
                                r.pushed_at
                                    .as_deref()
                                    .and_then(|s| s.get(..10))
                                    .unwrap_or("—"),
                            );
                            if let Some(tags) = &r.tags {
                                if tags.is_empty() && r.tag.is_empty() {
                                    ui.label("Default branch").on_hover_text("No releases available.");
                                } else {
                                    let missing = r.missing_tag();
                                    ComboBox::from_id_salt("revision")
                                        .width(200.)
                                        .truncate()
                                        .selected_text(if r.tag.is_empty() {
                                            "Default branch".to_owned()
                                        } else {
                                            format!("Release · {}", r.tag)
                                        })
                                        .show_ui(ui, |ui| {
                                            changed |= ui
                                                .choice(
                                                    &mut r.tag,
                                                    String::new(),
                                                    "Default branch",
                                                ).on_hover_text("Read the latest commit on the default branch.")
                                                .changed();
                                            for tag in tags {
                                                changed |= ui
                                                    .choice(&mut r.tag, tag.clone(), tag).on_hover_text("Import the snapshot at this release tag.")
                                                    .changed();
                                            }
                                        })
                                        .response
                                        .on_hover_text(if r.tag.is_empty() {
                                            format!("Choose a release tag for {}", r.name)
                                        } else {
                                            format!("Release tag for {} · {}", r.name, r.tag)
                                        });
                                    if missing {
                                        ui.colored_label(AMBER, "!").on_hover_text(
                                            "Release unavailable. Choose another source.",
                                        );
                                    }
                                }
                            } else if !r.tag.is_empty() {
                                ComboBox::from_id_salt("revision")
                                    .width(105.)
                                    .truncate()
                                    .selected_text(RichText::new(format!("! {}", r.tag)).color(AMBER))
                                    .show_ui(ui, |ui| {
                                        changed |= ui.choice(&mut r.tag, String::new(), "Default branch").changed();
                                    })
                                    .response.on_hover_text(format!("{} is unverified. Verify this release or choose the default branch.", r.tag));
                                if ui.button("Verify").on_hover_text(format!("Reload releases for {}", r.name)).clicked() {
                                    request = Some(r.name.clone());
                                }
                            } else {
                                let source = "Default branch";
                                ui.allocate_ui_with_layout(vec2(105., 30.), Layout::left_to_right(Align::Center), |ui| {
                                    ui.set_width(105.);
                                    ui.add(Label::new(source).truncate()).on_hover_text(source);
                                });
                                ui.spacing_mut().button_padding.x = 8.;
                                let releases = ui
                                    .add_sized([85., 30.], Button::new("Releases…"))
                                    .on_hover_text(format!("Load release tags for {}", r.name));
                                ui.ctx().accesskit_node_builder(releases.id, |n| {
                                    n.set_label(format!("Releases for {}", r.name))
                                });
                                if releases.clicked() {
                                    request = Some(r.name.clone());
                                }
                            }
                            });
                        });
                    });
                }
            });
        if let Some(index) = excluded {
            for (i, r) in self.repos.iter_mut().enumerate() {
                r.checked = i != index;
            }
            self.choice = Choice::Several;
            changed = true;
        }
        if changed {
            self.stamp.take();
        }
        request
    }
}
impl Studio {
    pub(super) fn git_stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        if self.picker.owner.is_empty() {
            return 0;
        }
        *self.picker.stamp.get_or_init(|| {
            let mut sources = self.git_selection();
            sources.sort_unstable();
            let mut hash = std::hash::DefaultHasher::new();
            sources.hash(&mut hash);
            self.picker.unavailable().hash(&mut hash);
            hash.finish()
        })
    }
    pub(super) fn github_result(&mut self, result: Discovery) {
        match result {
            Discovery::List(owner, repos) if profile(&self.url).as_ref() == Some(&owner) => {
                let n = repos.len();
                self.picker.reconcile(owner, repos);
                self.note(Ok(format!(
                    "{n} public repositories · select a source to import"
                )));
            }
            Discovery::Tags(owner, name, tags) if owner == self.picker.owner => {
                if let Some(r) = self.picker.repos.iter_mut().find(|r| r.name == name) {
                    r.tags = Some(tags);
                    self.picker.stamp.take();
                    self.note(Ok(format!("Release list loaded for {name}")));
                }
            }
            _ => {}
        }
    }
    pub(super) fn git_selection(&self) -> Vec<(String, String)> {
        match profile(&self.url) {
            Some(owner) => self.picker.selection(&owner),
            None => vec![(self.url.trim().to_owned(), String::new())],
        }
    }
    pub(super) fn import_git(&mut self, ctx: &Context) {
        if self.review_key() {
            return;
        }
        if self.picker.unavailable() {
            self.note(Err(
                "Choose an available release or the default branch before importing.".into(),
            ));
            self.picker.open = true;
            return;
        }
        let selected = self.git_selection();
        let auth = self.auth && profile(&self.url).is_none();
        let opt = self.opt.clone();
        self.loading_stamp = Some(self.stamp());
        self.loading_refresh = false;
        self.start(
            ctx,
            "Reading repositories",
            if selected.len() > 1 {
                selected.len() as u32
            } else {
                0
            },
            move |progress, c| {
                project::remote_group(&selected, auth, &opt, &|| c.load(Ordering::Relaxed), |n| {
                    progress.store(n as u32, Ordering::Relaxed)
                })
                .map(ResultKind::Preview)
            },
        );
    }
    pub(super) fn repository_dialog(&mut self, ctx: &Context) {
        if !self.picker.open {
            return;
        }
        let mut close = false;
        let mut import = false;
        let mut request = None;
        let busy = self.job.is_some();
        let modal = dialogue(ctx, Id::unique("repository picker"), 760., |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading("Choose repositories");
                ui.colored_label(MINT, format!("@{}", self.picker.owner));
            });
            ui.colored_label(
                MUTED,
                "Public repositories, newest push first. Use the default branch or load Releases to choose a tag.",
            );
            ui.separator();
            ui.add_enabled_ui(!busy, |ui| {
                ui.spacing_mut().item_spacing = vec2(10., 10.);
                request = self.picker.show(ui);
            });
            let mut selected = self
                .picker
                .repos
                .iter()
                .enumerate()
                .filter(|(i, _)| self.picker.selected(*i));
            let count = selected.clone().count();
            let comparison =
                !self.opt.branch.trim().is_empty() || !self.opt.range.trim().is_empty();
            let conflict = comparison && (count > 1 || selected.any(|(_, r)| !r.tag.is_empty()));
            let missing = self.picker.unavailable();
            if missing {
                ui.colored_label(AMBER,"Verify the selected release, choose another source or deselect the repository.");
            } else if conflict {
                ui.colored_label(
                    AMBER,
                    "Clear Git comparison before importing multiple repositories or releases.",
                );
            } else if self.error && !busy {
                ui.colored_label(AMBER, &self.note);
            }
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading releases…");
                });
            }
            dialog_footer(ui, |ui| {
                import = ui
                    .add_enabled(
                        !busy && count > 0 && !conflict && !missing,
                        dialog_primary("Import selected"),
                    )
                    .on_hover_text("Analyse the selected repositories together in one preview.")
                    .on_disabled_hover_text(
                        "Choose an available source and resolve any conflicts first.",
                    )
                    .clicked();
                close = ui
                    .add(dialog_secondary("Close"))
                    .on_hover_text("Close the picker without importing repositories.")
                    .clicked();
            });
        });
        if modal.should_close() || close || import {
            self.picker.open = false;
        }
        if import {
            self.import_git(ctx);
        } else if let Some(repo) = request {
            let owner = self.picker.owner.clone();
            self.start(ctx, "Loading releases", 0, move |_, c| {
                let tags = releases(&owner, &repo, c)?;
                Ok(ResultKind::Discovery(Discovery::Tags(owner, repo, tags)))
            });
        }
    }
    pub(super) fn github_panel(&mut self, ui: &mut Ui) {
        let label = ui.label("GitHub profile, organisation or repository URL");
        let url = ui
            .add(
                TextEdit::singleline(&mut self.url)
                    .desired_width(f32::INFINITY)
                    .hint_text("https://github.com/owner"),
            )
            .on_hover_text(
                "Paste a GitHub user, organisation, orgs/OWNER/repositories or OWNER/REPO URL.",
            )
            .labelled_by(label.id);
        let enter = url.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if url.changed() {
            self.picker = Picker::default();
        }
        if let Some(owner) = profile(&self.url) {
            let loaded = self.picker.owner == owner;
            if ui
                .button(if loaded {
                    "Refresh repositories"
                } else {
                    "List repositories"
                })
                .on_hover_text("Fetch the list of public repositories owned by this account.")
                .clicked()
                || enter
            {
                let pinned: std::collections::HashSet<_> = self
                    .picker
                    .repos
                    .iter()
                    .enumerate()
                    .filter(|(i, r)| self.picker.selected(*i) && !r.tag.is_empty())
                    .map(|(_, r)| r.name.to_ascii_lowercase())
                    .collect();
                self.start(ui.ctx(), "Listing repositories", 0, move |_, c| {
                    let mut result = list(owner.clone(), c)?;
                    if let Discovery::List(_, rows) = &mut result {
                        refresh_pins(rows, &pinned, c, |name| releases(&owner, name, c))?;
                    }
                    Ok(ResultKind::Discovery(result))
                });
                return;
            }
            if loaded {
                if ui
                    .add(Icon::Branch.action("Choose repositories…"))
                    .on_hover_text("Open the repository picker to choose sources and revisions.")
                    .clicked()
                {
                    self.picker.open = true;
                }
                let n = (0..self.picker.repos.len())
                    .filter(|&i| self.picker.selected(i))
                    .count();
                ui.small(format!("{n} of {} selected", self.picker.repos.len()));
            } else {
                ui.small("List public repositories owned by this account.");
            }
        } else {
            ui.checkbox(&mut self.auth, "Use Git sign-in for private access")
                .on_hover_text("Use local Git credentials to access a private repository.");
            if ui
                .add(Icon::Import.action("Import repository"))
                .on_hover_text("Download this repository for local analysis and preview.")
                .clicked()
                || enter
            {
                self.import_git(ui.ctx());
            }
            ui.small("Paste a GitHub profile or a GitHub, GitLab or Bitbucket HTTPS repository link. Never paste tokens.");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn row(owner: &str, name: &str) -> Repo {
        Repo {
            owner: Owner {
                login: owner.into(),
            },
            name: name.into(),
            checked: false,
            tag: String::new(),
            tags: None,
            pushed_at: Some("2026-01-30T00:00:00Z".into()),
        }
    }
    #[test]
    fn scope_and_selection() {
        for url in [
            "https://github.com/Demo/",
            "https://github.com/demo?tab=repositories",
        ] {
            assert_eq!(profile(url).as_deref(), Some("demo"));
        }
        for url in [
            "https://github.com/demo/api",
            "https://github.com/demo?token=secret",
            "https://demo@github.com/user",
            "https://github.com.evil/demo",
            "https://github.com/../",
        ] {
            assert!(profile(url).is_none());
        }
        let mut app = Studio::new().unwrap();
        app.source_tab = 1;
        app.import_view = ImportView::Form;
        app.url = "https://github.com/demo".into();
        app.github_result(Discovery::List(
            "demo".into(),
            vec![
                row("demo", "api"),
                row("Demo", "www"),
                row("another", "fork"),
                row("demo", "bad/name"),
                row("demo", "engine"),
            ],
        ));
        app.picker.one = Some(1);
        assert_eq!(app.git_selection().len(), 1);
        let stamp = app.stamp();
        app.picker.choice = Choice::Several;
        app.picker.repos[0].checked = true;
        app.picker.repos[4].checked = true;
        app.picker.repos[4].tag = "v1".into();
        app.picker.stamp.take();
        assert!(!stamp.matches_origin(&app));
        assert_eq!(app.git_selection().len(), 2);
        assert_eq!(app.git_selection()[1].1, "v1");
        app.picker.choice = Choice::All;
        app.picker.query = "api".into();
        assert_eq!(app.git_selection().len(), 3);
        app.url = "https://github.com/other".into();
        assert!(app.git_selection().is_empty());
        app.url = "https://github.com/demo/api".into();
        assert_eq!(app.git_selection(), vec![(app.url.clone(), String::new())]);
    }
    #[test]
    fn organisation_and_visible_selection() {
        assert_eq!(
            profile("https://github.com/orgs/Demo/repositories/").as_deref(),
            Some("demo")
        );
        let mut picker = Picker::default();
        picker.reconcile("demo".into(), vec![row("demo", "api")]);
        picker.choice = Choice::All;
        picker.reconcile(
            "demo".into(),
            vec![row("demo", "api"), row("demo", "client")],
        );
        picker.several();
        assert_eq!(picker.selection("demo").len(), 2);
        picker.query = "API".into();
        picker.filter();
        picker.mark_visible(false);
        assert_eq!(
            picker.selection("demo"),
            vec![("https://github.com/demo/client".into(), String::new())]
        );
        picker.mark_visible(true);
        assert_eq!(picker.selection("demo").len(), 2);
    }
    #[test]
    fn reconcile_keeps_selection_by_name() {
        let mut app = Studio::new().unwrap();
        app.url = "https://github.com/demo".into();
        app.source_tab = 1;
        app.import_view = ImportView::Form;
        app.github_result(Discovery::List(
            "demo".into(),
            vec![row("demo", "api"), row("demo", "ui")],
        ));
        app.picker.one = Some(1);
        app.picker.repos[1].tag = "v1".into();
        app.picker.repos[1].tags = Some(vec!["v1".into()]);
        app.picker.query = "ui".into();
        let old = app.git_stamp();
        let mut fresh = row("demo", "ui");
        fresh.tags = Some(vec!["v1".into()]);
        app.github_result(Discovery::List(
            "demo".into(),
            vec![fresh, row("demo", "api")],
        ));
        assert_eq!(app.git_stamp(), old);
        assert_eq!(app.picker.one, Some(0));
        assert_eq!(app.picker.query, "ui");
        assert!(!app.picker.unavailable());
        let mut missing = row("demo", "ui");
        missing.tags = Some(vec![]);
        app.github_result(Discovery::List("demo".into(), vec![missing]));
        assert_eq!(app.picker.removed, 1);
        assert!(app.picker.unavailable());
        app.github_result(Discovery::List("demo".into(), vec![row("demo", "api")]));
        assert!(app.git_selection().is_empty());
        assert_ne!(app.git_stamp(), old);
    }
    #[test]
    fn failed_pin_refresh_keeps_list_and_requires_verification() {
        let mut app = Studio::new().unwrap();
        app.url = "https://github.com/demo".into();
        let rows = || vec![row("demo", "api"), row("demo", "ui")];
        app.github_result(Discovery::List("demo".into(), rows()));
        app.picker.choice = Choice::All;
        for repo in &mut app.picker.repos {
            repo.tag = "v1".into();
            repo.tags = Some(vec!["v1".into()]);
        }
        let mut fresh = rows();
        fresh.push(row("demo", "new"));
        let pinned = ["api".into(), "ui".into()].into_iter().collect();
        refresh_pins(
            &mut fresh,
            &pinned,
            &AtomicBool::new(false),
            |name| match name {
                "api" => Err("offline".into()),
                "ui" => Ok(vec!["v1".into()]),
                _ => panic!("unexpected lookup"),
            },
        )
        .unwrap();
        app.github_result(Discovery::List("demo".into(), fresh));
        assert_eq!(app.picker.repos.len(), 3);
        assert_eq!(app.picker.repos[0].tag, "v1");
        assert!(app.picker.repos[0].tags.is_none());
        assert!(app.picker.unavailable());
        let blocked = app.git_stamp();
        app.github_result(Discovery::Tags(
            "demo".into(),
            "api".into(),
            vec!["v1".into()],
        ));
        assert!(!app.picker.unavailable());
        assert_ne!(blocked, app.git_stamp());
    }
    #[test]
    fn pin_refresh_propagates_cancellation_during_last_lookup() {
        let stop = AtomicBool::new(false);
        let pinned = ["api".into()].into_iter().collect();
        let result = refresh_pins(&mut [row("demo", "api")], &pinned, &stop, |_| {
            stop.store(true, Ordering::Relaxed);
            Err("Cancelled".into())
        });
        assert_eq!(result, Err("Cancelled".into()));
    }
    #[test]
    fn compact_picker_stacks_source_under_name() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut app = Studio::new().unwrap();
        app.url = "https://github.com/demo".into();
        app.github_result(Discovery::List("demo".into(), vec![row("demo", "client")]));
        let mut h = Harness::builder()
            .with_size(vec2(480., 360.))
            .with_context_setup(theme)
            .build_ui_state(|ui, a: &mut Studio| a.repository_dialog(ui.ctx()), app);
        h.run();
        let name = h.get_by_label("client").rect();
        let source = h.get_by_label("Releases for client").rect();
        assert!(source.top() >= name.bottom() && source.right() <= 480.);
    }
    #[test]
    fn picker_layout() {
        let _adapter = crate::gpu::test_adapter();
        use egui_kittest::{Harness, kittest::Queryable};
        let mut app = Studio::new().unwrap();
        app.source_tab = 1;
        app.import_view = ImportView::Form;
        app.page = Page::Activity;
        app.url = "https://github.com/demo".into();
        app.github_result(Discovery::List(
            "demo".into(),
            vec![
                row("demo", "client"),
                row("demo", "engine"),
                row("demo", "documentation"),
            ],
        ));
        let mut h = Harness::builder()
            .with_size(vec2(1320., 810.))
            .with_theme(Theme::Dark)
            .with_context_setup(theme)
            .with_accessibility_check(true)
            .wgpu()
            .build_ui_state(|ui, a: &mut Studio| a.paint(ui), app);
        h.run();
        assert!(h.get_by_label("Close").rect().bottom() < 810.);
        assert!(h.get_by_label("Import selected").rect().right() < 1320.);
        h.get_by_label("Several").click();
        h.run();
        h.get_by_label("client").click();
        h.run();
        h.get_by_label("engine").click();
        h.run();
        assert_eq!(h.state().git_selection().len(), 2);
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join("github.png")).unwrap(),
                1320,
                810,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header()
                .unwrap()
                .write_image_data(&h.render().unwrap())
                .unwrap();
        }
        h.get_by_label("All repositories").click();
        h.run();
        assert_eq!(h.state().git_selection().len(), 3);
        h.get_by_label("Close").click();
        h.run();
        assert!(!h.state().picker.open);
        h.get_by_label("Choose repositories…").click();
        h.run();
        assert!(h.state().picker.open);
        assert_eq!(h.state().git_selection().len(), 3);
        let all = h.state().git_stamp();
        h.state_mut().picker.query = "engine".into();
        h.run();
        h.get_by_label("Releases for engine");
        h.get_by_label("Default branch");
        h.get_by_label("1 of 3 shown · 3 selected · 2 selected but hidden");
        h.get_by_label("engine").click();
        h.run();
        assert_eq!(h.state().git_selection().len(), 2);
        assert_ne!(all, h.state().git_stamp());
        assert!(
            h.state()
                .git_selection()
                .iter()
                .all(|r| !r.0.ends_with("/engine"))
        );
        h.get_by_label("1 of 3 shown · 2 selected · 2 selected but hidden");
        h.get_by_label("Clear selection").click();
        h.run();
        assert!(h.state().git_selection().is_empty());
        h.key_press(Key::Escape);
        h.run();
        assert!(!h.state().picker.open);
    }
    #[test]
    #[ignore = "Requires CT_PUBLIC_REPO, an HTTPS GitHub URL with published releases"]
    fn live_github() {
        eprintln!("{}", check_release(&AtomicBool::new(false)).unwrap().text);
        let url = std::env::var("CT_PUBLIC_REPO").unwrap();
        let (profile_url, repo) = url.rsplit_once('/').unwrap();
        let owner = profile(profile_url).unwrap();
        let stop = AtomicBool::new(false);
        let Discovery::List(_, rows) = list(owner.clone(), &stop).unwrap() else {
            panic!()
        };
        assert!(rows.iter().all(|r| r.owned(&owner)));
        assert!(rows.iter().any(|r| r.name == repo));
        let tags = releases(&owner, repo, &stop).unwrap();
        let current = (url.clone(), String::new());
        let release = (url, tags[0].clone());
        let load = |sources: &[(String, String)]| {
            project::remote_group(sources, false, &Default::default(), &|| false, |_| {}).unwrap()
        };
        let a = load(std::slice::from_ref(&current));
        let b = load(std::slice::from_ref(&release));
        assert!(a.files > 0 && b.files > 0);
        let c = load(&[current, release]);
        assert_eq!(c.files, a.files + b.files);
        assert_eq!(c.profile.local.roots.len(), 2);
        assert!(!c.profile.commits.is_empty());
        c.profile.validate().unwrap();
        println!(
            "Verified {} repositories, {} releases and {} combined files",
            rows.len(),
            tags.len(),
            c.files
        );
    }
}
