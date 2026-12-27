//! The chooser is transient. Only selecting a source changes the import stamp.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ImportView {
    Overview,
    Choose,
    Form,
}

const SOURCES: [(Icon, &str, &str); 7] = [
    (
        Icon::Folder,
        "Project folder",
        "Local code or a Git checkout",
    ),
    (
        Icon::File,
        "File or ZIP archive",
        "A source file or zipped project",
    ),
    (
        Icon::Library,
        "Workspace or solution",
        "VS Code, Visual Studio and other projects",
    ),
    (
        Icon::Branch,
        "Git repository or GitHub profile",
        "GitHub, GitLab or Bitbucket",
    ),
    (
        Icon::Text,
        "Paste text or code",
        "Plain text, Markdown or source code",
    ),
    (Icon::Activity, "Execution trace", "Chrome Trace Event JSON"),
    (
        Icon::Terminal,
        "Connect an editor",
        "VS Code, Neovim or another IDE",
    ),
];

fn source_row(ui: &mut Ui, icon: Icon, name: &str, hint: &str) -> Response {
    let width = ui.available_width();
    let text_width = (width - 54.).max(1.);
    let fg = ui.visuals().text_color();
    let muted = if ui.visuals().text_color() == Color32::WHITE {
        fg
    } else {
        Color32::from_gray(184)
    };
    let heading = ui.painter().layout(
        name.into(),
        TextStyle::Button.resolve(ui.style()),
        fg,
        text_width,
    );
    let detail = ui.painter().layout(
        hint.into(),
        TextStyle::Small.resolve(ui.style()),
        muted,
        text_width,
    );
    let height = heading.size().y + detail.size().y + 2.;
    let (rect, r) = ui.allocate_exact_size(vec2(width, height + 12.), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), name));
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_description(hint.to_owned()));
    let p = ui.painter();
    if r.hovered() || r.has_focus() {
        p.rect_filled(rect, 3., Color32::from_white_alpha(16));
    }
    icon.draw(
        p,
        Rect::from_center_size(rect.left_center() + vec2(13., 0.), Vec2::splat(16.)),
        fg,
    );
    Icon::Next.draw(
        p,
        Rect::from_center_size(rect.right_center() - vec2(11., 0.), Vec2::splat(16.)),
        muted,
    );
    let start = rect.min + vec2(31., 6.);
    let sub = start + vec2(0., heading.size().y + 2.);
    p.galley(start, heading, fg);
    p.galley(sub, detail, muted);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

impl Studio {
    pub(super) fn choose_import(&mut self) {
        self.navigate(Page::Activity);
        if self.pending.is_none() {
            self.import_view = ImportView::Choose;
        }
    }
    fn source_picker(&mut self, ui: &mut Ui, active: bool) {
        ui.horizontal(|ui| {
            title(ui, "IMPORT FROM");
            if active {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(Icon::Back.action("Cancel"))
                        .on_hover_text("Keep the active source")
                        .clicked()
                    {
                        self.import_view = ImportView::Overview;
                    }
                });
            }
        });
        let compare = !self.opt.branch.is_empty() || !self.opt.range.is_empty();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            for (idx, (icon, name, hint)) in SOURCES.into_iter().enumerate() {
                let enabled = !compare || !matches!(idx, 1 | 2);
                let r = ui
                    .add_enabled_ui(enabled, |ui| source_row(ui, icon, name, hint))
                    .inner
                    .on_disabled_hover_text("Clear Git comparison to import files or workspaces.")
                    .on_hover_text(if idx == 2 {
                        "Choose a trusted workspace. It may reference several folders."
                    } else {
                        hint
                    });
                match idx {
                    0 => reveal(&r, "Local"),
                    5 => reveal(&r, "Trace"),
                    _ => {}
                }
                if !r.clicked() {
                    continue;
                }
                match idx {
                    0..=2 => {
                        let path = match idx {
                            0 => rfd::FileDialog::new().pick_folder(),
                            1 => rfd::FileDialog::new().pick_file(),
                            _ => rfd::FileDialog::new()
                                .add_filter(
                                    "IDE projects",
                                    &[
                                        "code-workspace",
                                        "sublime-project",
                                        "sln",
                                        "slnx",
                                        "csproj",
                                        "fsproj",
                                        "vbproj",
                                        "vcxproj",
                                        "iml",
                                        "uproject",
                                        "project",
                                        "cbp",
                                        "pro",
                                        "toml",
                                        "xml",
                                        "json",
                                        "gradle",
                                        "kts",
                                        "mod",
                                        "txt",
                                    ],
                                )
                                .pick_file(),
                        };
                        if let Some(path) = path {
                            self.source_tab = 0;
                            self.scan_local(ui.ctx(), path);
                        }
                    }
                    5 => {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Chrome Trace Event", &["json"])
                            .pick_file()
                        {
                            self.source_tab = 3;
                            self.import(ui.ctx(), move |_, c| {
                                project::trace(&path, || c.load(Ordering::Relaxed))
                                    .map(ResultKind::Preview)
                            });
                        }
                    }
                    _ => {
                        self.source_tab = match idx {
                            3 => 1,
                            4 => 2,
                            _ => 4,
                        };
                        self.import_view = ImportView::Form;
                    }
                }
            }
        });
        self.import_settings(ui);
    }
    fn import_settings(&mut self, ui: &mut Ui) {
        let compare = !self.opt.branch.is_empty() || !self.opt.range.is_empty();
        CollapsingHeader::new((
            Icon::Branch.atom(),
            if compare {
                "Import options · Git comparison active"
            } else {
                "Import options and Git comparison"
            },
        ))
        .id_salt("import-options")
        .show(ui, |ui| self.git_controls(ui));
    }

    fn source_form(&mut self, ui: &mut Ui) {
        if ui
            .add(Icon::Back.action("All sources"))
            .on_hover_text("Return to the list of import sources")
            .clicked()
        {
            self.import_view = ImportView::Choose;
        }
        let (title_text, tab) = match self.source_tab {
            1 => ("GIT REPOSITORY OR PROFILE", "Git"),
            2 => ("PASTE TEXT OR CODE", "Text"),
            _ => ("CONNECT AN EDITOR", "IDEs"),
        };
        let heading = ui.label(RichText::new(title_text).small().strong());
        reveal(&heading, tab);
        match self.source_tab {
            1 => self.github_panel(ui),
            2 => {
                ScrollArea::vertical()
                    .id_salt("paste")
                    .max_height(120.)
                    .show(ui, |ui| {
                        if ui
                            .add(
                                TextEdit::multiline(&mut self.text)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(4)
                                    .hint_text("Paste text, Markdown or code..."),
                            )
                            .on_hover_text("Text or source code")
                            .changed()
                        {
                            self.text_stamp.take();
                        }
                    });
                const LANGS: [(&str, &str); 13] = [
                    ("Auto", ""),
                    ("Text / Markdown", "txt"),
                    ("Lua", "lua"),
                    ("Rust", "rs"),
                    ("C", "c"),
                    ("C++", "cpp"),
                    ("C#", "cs"),
                    ("Go", "go"),
                    ("Python", "py"),
                    ("Java", "java"),
                    ("JavaScript", "js"),
                    ("TypeScript", "ts"),
                    ("TSX", "tsx"),
                ];
                ui.horizontal_wrapped(|ui| {
                    egui::ComboBox::from_id_salt("text-language")
                        .selected_text(LANGS[self.text_language].0)
                        .width(154.)
                        .show_ui(ui, |ui| {
                            for (i, (label, _)) in LANGS.iter().enumerate() {
                                ui.choice(&mut self.text_language, i, *label)
                                    .on_hover_text("Use this language or text mode for analysis.");
                            }
                        })
                        .response
                        .on_hover_text("Choose how the pasted text should be interpreted.");
                    if ui
                        .add(Icon::Search.action("Analyse text"))
                        .on_hover_text("Generate an editable preview from the supplied text.")
                        .clicked()
                    {
                        let text = self.text.clone();
                        let ext = LANGS[self.text_language].1;
                        self.import(ui.ctx(), move |_, _| {
                            if ext.is_empty() {
                                activity::from_text(&text)
                            } else {
                                activity::from_buffer(&text, &format!("selection.{ext}"))
                            }
                            .map(ResultKind::Preview)
                        });
                    }
                });
            }
            4 => {
                self.connect_ui(ui);
                if let Some(path) = self.editors.panel(ui) {
                    self.scan_local(ui.ctx(), path);
                }
            }
            _ => {}
        }
        if self.source_tab == 1 {
            self.import_settings(ui);
        }
    }
    pub(super) fn source_controls(&mut self, ui: &mut Ui) -> bool {
        if self.pending.is_some() {
            self.import_panel(ui);
            if self.pending.is_some() && self.source_tab <= 1 {
                self.import_settings(ui);
            }
            return false;
        }
        let active = self.scene.workflow.files > 0 || self.scene.workflow.profile.recorded > 0;
        if self.import_view == ImportView::Form {
            self.source_form(ui);
            return false;
        }
        if !active || self.import_view == ImportView::Choose {
            self.source_picker(ui, active);
            return !active;
        }
        ui.horizontal(|ui| {
            title(ui, "ACTIVE SOURCE");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(Icon::Refresh.action("Change…"))
                    .on_hover_text("Choose another source without clearing this one")
                    .clicked()
                {
                    self.import_view = ImportView::Choose;
                }
            });
        });
        let w = &self.scene.workflow;
        let p = &w.profile;
        let local = &p.local;
        let (icon, kind) = if p.recorded > 0 {
            (Icon::Activity, "Execution trace")
        } else if local.editor_document.is_some() {
            (Icon::Terminal, "Editor")
        } else if local.url.is_some() || !local.remote_sources.is_empty() {
            let label = match local
                .url
                .as_deref()
                .or_else(|| local.remote_sources.first().map(String::as_str))
            {
                Some(url) if url.starts_with("https://github.com/") => "GitHub",
                Some(url) if url.starts_with("https://gitlab.com/") => "GitLab",
                Some(url) if url.starts_with("https://bitbucket.org/") => "Bitbucket",
                _ => "Git repository",
            };
            (Icon::Branch, label)
        } else if local.folder.is_some() {
            (Icon::Folder, "Local project")
        } else {
            (Icon::File, "")
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.), Sense::hover());
            icon.draw(ui.painter(), rect, ui.visuals().text_color());
            ui.add(Label::new(RichText::new(w.title()).strong()).truncate())
                .on_hover_text(w.title());
        });
        if local.repositories.len() > 1 {
            ui.small(format!("{} repositories", local.repositories.len()));
        } else if !kind.is_empty() {
            if let Some(repo) = local
                .repositories
                .first()
                .filter(|repo| !repo.revision.is_empty())
            {
                ui.add(
                    Label::new(RichText::new(format!("{kind} · {}", repo.revision)).small())
                        .truncate(),
                )
                .on_hover_text(&repo.revision);
            } else {
                ui.small(kind);
            }
        }
        if p.recorded > 0 {
            ui.label(format!(
                "{} events across {} threads",
                p.recorded, p.threads
            ));
        } else {
            let mut summary = vec![count(w.files as usize, "file")];
            if !p.functions.is_empty() {
                summary.push(count(p.functions.len(), "function"));
            }
            if !p.commits.is_empty() {
                summary.push(count(p.commits.len(), "commit"));
            }
            if summary.len() == 1 {
                summary.push(count(w.tokens as usize, "token"));
            }
            ui.label(summary.join(" · "));
        }
        if w.files > 0 {
            ui.collapsing((Icon::Search.atom(),"Analysis details"), |ui| {
                if p.recorded>0 {
                    ui.label(format!("{} distinct operations, {} sampled events",p.modules.len(),p.trace.len()));
                    ui.small("Thread activity is grouped into four streams. Event times are scaled to one loop.");
                    return;
                }
                ui.label(format!("{} parsed · {} skipped",p.parsed,w.skipped));
                let sum =
                    |f: fn(&crate::structure::Module) -> u32| p.modules.iter().map(f).sum::<u32>();
                ui.label(format!(
                    "{} tokens, {} functions, {} classes or types",
                    w.tokens,
                    p.functions.len(),
                    sum(|m| m.classes)
                ));
                ui.label(format!(
                    "{} imports, {} call sites, {} resolved",
                    sum(|m| m.imports),
                    sum(|m| m.calls),
                    sum(|m| m.incoming)
                ));
                ui.label(format!(
                    "{} branches, {} entry points",
                    sum(|m| m.branches),
                    sum(|m| m.entries)
                ));
                ui.label(format!(
                    "{} recursive functions, {} async markers",
                    sum(|m| m.recursive),
                    sum(|m| m.parallel)
                ));
                ui.label(format!(
                    "{} commits, {} partial parses",
                    p.commits.len(),
                    p.partial
                ));
                if !p.history_note.is_empty() {
                    ui.label(&p.history_note);
                }
                for (lang, count) in &p.languages {
                    ui.label(format!("{lang}   {count}"));
                }
            }).header_response.on_hover_text("Inspect the imported source, analysis coverage and history.");
        }
        if w.files > 0 {
            ui.collapsing(
                (
                    crate::studio::icons::Icon::Folder.atom(),
                    "Source files and links",
                ),
                |ui| {
                    Self::details(ui, &self.scene, &mut self.filter);
                },
            )
            .header_response
            .on_hover_text("Review included files, excluded paths and inferred source links.");
        }
        if local.folder.is_some() || local.url.is_some() || !local.remote_sources.is_empty() {
            self.import_settings(ui);
        }
        true
    }
    pub(super) fn visualisation(&mut self, ui: &mut Ui) {
        title(ui, "VISUALISATION");
        let mode = &mut self.scene.mode;
        let p = &self.scene.workflow.profile;
        ComboBox::from_id_salt("activity-mode")
            .width(ui.available_width())
            .selected_text(mode.label())
            .show_ui(ui, |ui| {
                for m in Mode::ALL {
                    let reason = m.reason(p);
                    ui.add_enabled_ui(reason.is_none(), |ui| {
                        let label = match (m, reason.is_some()) {
                            (Mode::Execution, true) => "Execution · needs a trace",
                            (Mode::Evolution, true) => "Evolution · needs Git history",
                            (Mode::Architectural, true) => "Architectural · needs a source",
                            _ => m.label(),
                        };
                        ui.choice(mode, m, label).on_hover_text(mode_hint(m));
                    })
                    .response
                    .on_disabled_hover_text(reason.unwrap_or(""));
                }
            })
            .response
            .on_hover_text("Choose what drives the visualisation");
        ui.small(mode_hint(*mode));
    }
}
fn count(n: usize, label: &str) -> String {
    format!("{n} {label}{}", if n == 1 { "" } else { "s" })
}
fn mode_hint(mode: Mode) -> &'static str {
    match mode {
        Mode::Obsidian => "Uses simulated pulses on the current shape.",
        Mode::Architectural => "Pulses follow inferred calls and source links.",
        Mode::Execution => "Recorded event timing drives each pulse.",
        Mode::Evolution => "Commits play from oldest to newest. Deletions flow backwards.",
    }
}

#[test]
fn activity_picker_and_summary() {
    use egui_kittest::{Harness, kittest::Queryable};
    let _adapter = crate::gpu::test_adapter();
    let mut h = Harness::builder()
        .with_size(vec2(336., 820.))
        .with_context_setup(theme)
        .with_accessibility_check(true)
        .wgpu()
        .build_ui_state(|ui, a: &mut Studio| a.flow(ui), Studio::new().unwrap());
    h.run();
    for (_, name, _) in SOURCES {
        let r = h.get_by_label(name).rect();
        assert!(r.left() >= 0. && r.right() <= 336. && r.height() >= 36.);
    }
    assert!(h.query_by_label("Simulation").is_none());
    let w = crate::activity::from_text("fn main(){render()} fn render(){}").unwrap();
    h.state_mut().apply_workflow(w);
    h.run();
    h.get_by_label("Change…");
    assert!(h.query_by_label("Project folder").is_none());
    h.state_mut().choose_import();
    h.run();
    h.get_by_label("Paste text or code").click();
    h.run();
    h.get_by_label("Analyse text");
    h.get_by_label("All sources").click();
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(h.state().scene.workflow.title(), "Pasted text");
    h.get_by_label("Event inspector");
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let mut png = png::Encoder::new(
            std::fs::File::create(PathBuf::from(dir).join("summary.png")).unwrap(),
            336,
            820,
        );
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&h.render().unwrap())
            .unwrap();
    }
}
