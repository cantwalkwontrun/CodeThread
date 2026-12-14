//! GitHub discovery is public and opt-in. Git handles source downloads separately.
use super::*;
use std::process::{Command, Stdio};

pub(super) fn profile(raw: &str) -> Option<String> {
    let path = raw.trim().strip_prefix("https://github.com/")?;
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

fn page<T: serde::de::DeserializeOwned>(path: &str, cancel: &AtomicBool) -> Result<Vec<T>, String> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = tmp.path().join("page.json");
    #[cfg(windows)]
    let mut cmd = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows directory unavailable")?)
            .join("System32/curl.exe"),
    );
    #[cfg(not(windows))]
    let mut cmd = Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .args([
            "--disable",
            "--silent",
            "--globoff",
            "--max-time",
            "30",
            "--max-filesize",
            "16777216",
            "--user-agent",
            "CodeThread",
            "--output",
        ])
        .arg(&file)
        .args(["--write-out", "%{http_code}", "--"])
        .arg(format!("https://api.github.com/{path}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("GitHub listing needs curl. {e}"))?;
    let job = crate::child_job::Job::new(&child);
    loop {
        if cancel.load(Ordering::Relaxed) {
            job.terminate(&mut child);
            let _ = child.wait();
            return Err("Cancelled".into());
        }
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    match output.stdout.as_slice() {
        b"200" if output.status.success() => {}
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
    let data = std::fs::read(file).map_err(|e| e.to_string())?;
    serde_json::from_slice(&data).map_err(|_| "Unexpected GitHub response.".into())
}

fn pages<T: serde::de::DeserializeOwned>(path: &str, stop: &AtomicBool) -> Result<Vec<T>, String> {
    let mut result = Vec::new();
    for i in 1.. {
        let sep = if path.contains('?') { '&' } else { '?' };
        let mut items = page::<T>(&format!("{path}{sep}per_page=100&page={i}"), stop)?;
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
fn releases(owner: String, name: String, stop: &AtomicBool) -> Result<Discovery, String> {
    let tags = pages::<Release>(&format!("repos/{owner}/{name}/releases"), stop)?
        .into_iter()
        .filter(|r| !r.draft && !r.tag_name.is_empty())
        .map(|r| r.tag_name)
        .collect();
    Ok(Discovery::Tags(owner, name, tags))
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
}
impl Picker {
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
    fn show(&mut self, ui: &mut Ui) -> Option<String> {
        let mut request = None;
        if self.repos.is_empty() {
            ui.label("No public repositories found.");
            return None;
        }
        ui.horizontal(|ui| {
            for (m, label) in [
                (Choice::One, "One"),
                (Choice::Several, "Several"),
                (Choice::All, "All"),
            ] {
                ui.selectable_value(&mut self.choice, m, label);
            }
            let n = (0..self.repos.len()).filter(|&i| self.selected(i)).count();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.colored_label(MINT, format!("{n} / {} selected", self.repos.len()));
            });
        });
        ui.add(
            TextEdit::singleline(&mut self.query)
                .hint_text("Filter by repository name")
                .desired_width(f32::INFINITY),
        )
        .on_hover_text("Filter repositories");
        if self.choice == Choice::All {
            ui.small("All includes repositories hidden by the filter.");
        }
        let query = self.query.trim().to_ascii_lowercase();
        let height = (ui.ctx().content_rect().height() - 320.).clamp(110., 420.);
        let name_width = ui.available_width() - 330.;
        let row = |ui: &mut Ui, width: f32, label: &str| {
            ui.allocate_ui_with_layout(
                vec2(width, 24.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_width(width);
                    ui.colored_label(MUTED, label);
                },
            );
        };
        ui.horizontal(|ui| {
            row(ui, name_width, "Repository");
            row(ui, 130., "Last push");
            row(ui, 150., "Source");
        });
        ui.separator();
        ScrollArea::vertical()
            .id_salt("github list")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut any = false;
                for (i, r) in self
                    .repos
                    .iter_mut()
                    .enumerate()
                    .filter(|(_, r)| r.name.to_ascii_lowercase().contains(&query))
                {
                    any = true;
                    ui.push_id(&r.name, |ui| {
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                vec2(name_width, 30.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.set_width(name_width);
                                    ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                                    match self.choice {
                                        Choice::One => {
                                            ui.radio_value(&mut self.one, Some(i), &r.name);
                                        }
                                        Choice::Several => {
                                            ui.checkbox(&mut r.checked, &r.name);
                                        }
                                        Choice::All => {
                                            ui.strong(&r.name);
                                        }
                                    }
                                },
                            );
                            row(
                                ui,
                                130.,
                                r.pushed_at
                                    .as_deref()
                                    .and_then(|s| s.get(..10))
                                    .unwrap_or("—"),
                            );
                            if let Some(tags) = &r.tags {
                                if tags.is_empty() {
                                    ui.small("No releases");
                                } else {
                                    ComboBox::from_id_salt("revision")
                                        .width(150.)
                                        .truncate()
                                        .selected_text(if r.tag.is_empty() {
                                            "Default branch"
                                        } else {
                                            &r.tag
                                        })
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut r.tag,
                                                String::new(),
                                                "Default branch",
                                            );
                                            for tag in tags {
                                                ui.selectable_value(&mut r.tag, tag.clone(), tag);
                                            }
                                        })
                                        .response
                                        .on_hover_text("Release source tag");
                                }
                            } else if ui.small_button("Releases").clicked() {
                                request = Some(r.name.clone());
                            }
                        });
                        ui.separator();
                    });
                }
                if !any {
                    ui.colored_label(MUTED, "No repositories match this filter.");
                }
            });
        request
    }
}
impl Studio {
    pub(super) fn github_result(&mut self, result: Discovery) {
        match result {
            Discovery::List(owner, repos) if profile(&self.url).as_ref() == Some(&owner) => {
                let n = repos.len();
                self.picker = Picker {
                    open: true,
                    owner,
                    repos,
                    ..Default::default()
                };
                self.note(Ok(format!(
                    "{n} public repositories · select a source to import"
                )));
            }
            Discovery::Tags(owner, name, tags) if owner == self.picker.owner => {
                if let Some(r) = self.picker.repos.iter_mut().find(|r| r.name == name) {
                    r.tags = Some(tags);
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
        let selected = self.git_selection();
        let auth = self.auth && profile(&self.url).is_none();
        let opt = self.opt.clone();
        self.pending = None;
        self.stamp = Some(self.stamp());
        self.refresh = false;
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
        let modal = Modal::new(Id::unique("repository picker"))
            .frame(Frame::window(&ctx.global_style()).inner_margin(20))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 100.).clamp(530., 760.));
                ui.horizontal(|ui| {
                    ui.heading("Choose repositories");
                    ui.colored_label(MINT, format!("@{}", self.picker.owner));
                });
                ui.colored_label(
                    MUTED,
                    "Public repositories, newest push first. Choose Releases to use a source tag.",
                );
                ui.separator();
                ui.add_enabled_ui(!busy, |ui| {
                    request = self.picker.show(ui);
                });
                let selection = self.git_selection();
                let comparison =
                    !self.opt.branch.trim().is_empty() || !self.opt.range.trim().is_empty();
                let conflict = comparison
                    && (selection.len() > 1 || selection.iter().any(|(_, tag)| !tag.is_empty()));
                if conflict {
                    ui.colored_label(
                        AMBER,
                        "Clear Git comparison before importing multiple repositories or releases.",
                    );
                } else if self.error && !busy {
                    ui.colored_label(AMBER, &self.note);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    close = ui.button("Close").clicked();
                    if busy {
                        ui.spinner();
                        ui.label("Loading releases…");
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        import = ui
                            .add_enabled(
                                !busy && !selection.is_empty() && !conflict,
                                Button::new(RichText::new("Import selected").color(INK).strong())
                                    .fill(MINT),
                            )
                            .clicked();
                    });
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
                releases(owner, repo, c).map(ResultKind::Discovery)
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
            .labelled_by(label.id);
        let enter = url.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if url.changed() {
            self.picker = Picker::default();
            self.pending = None;
        }
        if let Some(owner) = profile(&self.url) {
            let loaded = self.picker.owner == owner;
            if ui
                .button(if loaded {
                    "Refresh repositories"
                } else {
                    "List repositories"
                })
                .clicked()
                || enter
            {
                self.pending = None;
                self.start(ui.ctx(), "Listing repositories", 0, move |_, c| {
                    list(owner, c).map(ResultKind::Discovery)
                });
                return;
            }
            if loaded {
                if ui.button("Choose repositories…").clicked() {
                    self.picker.open = true;
                }
                let n = self.git_selection().len();
                ui.small(format!("{n} of {} selected", self.picker.repos.len()));
            } else {
                ui.small("List public repositories owned by this account.");
            }
        } else {
            ui.checkbox(&mut self.auth, "Use Git sign-in for private access");
            if ui.button("Import repository").clicked() || enter {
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
    fn picker_layout() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut app = Studio::new().unwrap();
        app.source_tab = 1;
        app.page = 2;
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
        h.get_by_label("All").click();
        h.run();
        assert_eq!(h.state().git_selection().len(), 3);
        h.get_by_label("Close").click();
        h.run();
        assert!(!h.state().picker.open);
        h.get_by_label("Choose repositories…").click();
        h.run();
        assert!(h.state().picker.open);
        assert_eq!(h.state().git_selection().len(), 3);
        h.key_press(Key::Escape);
        h.run();
        assert!(!h.state().picker.open);
    }
    #[test]
    #[ignore = "Requires CT_PUBLIC_REPO, an HTTPS GitHub URL with published releases"]
    fn live_github() {
        let url = std::env::var("CT_PUBLIC_REPO").unwrap();
        let (profile_url, repo) = url.rsplit_once('/').unwrap();
        let owner = profile(profile_url).unwrap();
        let stop = AtomicBool::new(false);
        let Discovery::List(_, rows) = list(owner.clone(), &stop).unwrap() else {
            panic!()
        };
        assert!(rows.iter().all(|r| r.owned(&owner)));
        assert!(rows.iter().any(|r| r.name == repo));
        let Discovery::Tags(_, _, tags) = releases(owner, repo.into(), &stop).unwrap() else {
            panic!()
        };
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
