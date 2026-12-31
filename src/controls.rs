use super::*;
#[derive(Clone)]
struct RepositorySelection(std::sync::Weak<crate::structure::Profile>, usize);
#[derive(Clone)]
struct RepositorySamples {
    profile: std::sync::Weak<crate::structure::Profile>,
    key: (bool, u32, crate::live::Live),
    counts: Arc<Vec<usize>>,
}
impl RepositorySamples {
    fn for_scene(ctx: &Context, scene: &Scene) -> Arc<Vec<usize>> {
        let id = Id::unique("sampled repository counts");
        let profile = Arc::downgrade(&scene.workflow.profile);
        let key = (
            scene.mode == Mode::Obsidian || scene.fixed_weave,
            scene.counts().1,
            scene.live,
        );
        if let Some(cache) = ctx.data(|d| d.get_temp::<Self>(id))
            && profile.ptr_eq(&cache.profile)
            && key == cache.key
        {
            return cache.counts;
        }
        let counts = Arc::new(scene.repository_samples());
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                Self {
                    profile,
                    key,
                    counts: counts.clone(),
                },
            )
        });
        counts
    }
}
#[derive(Clone)]
struct ImportFilter {
    profile: std::sync::Weak<crate::structure::Profile>,
    query: String,
    matches: [Vec<usize>; 3],
}
impl ImportFilter {
    fn new(w: &Workflow, q: &str) -> Self {
        let p = &w.profile;
        let local = &p.local;
        let matching = |v: &str| v.to_lowercase().contains(q);
        let files = |paths: &[String]| {
            paths
                .iter()
                .enumerate()
                .filter_map(|(i, v)| matching(v).then_some(i))
                .collect()
        };
        let links = p
            .edges
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                (matching(local.paths.get(e.from)?) || matching(local.paths.get(e.to)?))
                    .then_some(i)
            })
            .take(201)
            .collect();
        Self {
            profile: Arc::downgrade(p),
            query: q.into(),
            matches: [files(&local.included), files(&local.excluded), links],
        }
    }
}
#[derive(PartialEq)]
enum OutputJob {
    Preflight,
    CheckLoop,
    Sequence,
}

impl Studio {
    pub(super) fn repository_highlight(ctx: &Context, w: &Workflow) -> Option<usize> {
        ctx.data(|d| d.get_temp::<RepositorySelection>(Id::unique("preview repository")))
            .filter(|v| v.0.ptr_eq(&Arc::downgrade(&w.profile)))
            .map(|v| v.1)
    }
    fn repository_rows(ui: &mut Ui, scene: &Scene) {
        let w = &scene.workflow;
        let local = &w.profile.local;
        if local.repositories.is_empty() {
            return;
        }
        let id = Id::unique("preview repository");
        let selected = Self::repository_highlight(ui.ctx(), w);
        if selected.is_some()
            && ui
                .button("Clear repository highlight")
                .on_hover_text("Restore normal strand intensity in the preview.")
                .clicked()
        {
            ui.data_mut(|d| d.remove::<RepositorySelection>(id));
        }
        ui.collapsing((crate::studio::icons::Icon::Branch.atom(),"Repository breakdown"),|ui|{
            let counts=RepositorySamples::for_scene(ui.ctx(),scene);
            let disabled=scene.fixed_weave || scene.mode==Mode::Obsidian;
            if disabled {ui.small("Choose a project mode and turn off Fixed geometry to highlight repositories.");}
            else {ui.small("Select a source to highlight its sampled strands. Exports stay unchanged.");}
            ScrollArea::vertical().id_salt("repo-stats").max_height(196.).show(ui,|ui|{
                for (i,r) in local.repositories.iter().enumerate(){
                    let revision=if r.revision.is_empty(){"No recorded revision"}else{&r.revision};
                    let text=format!("{} · {revision}",r.name);
                    let count=counts[i];
                    let reason=if disabled{"Repository highlighting needs project geometry."}else if r.modules==0{"No non-empty source modules to highlight."}else{"This repository has no sampled strands in the current weave."};
                    let option=ui.add_enabled(count>0, Button::selectable(selected==Some(i),text.as_str()).truncate()); if mark_selected(ui,option,selected==Some(i))
                        .on_hover_text(format!("{text}\nToggle preview highlight for strands originating here."))
                        .on_disabled_hover_text(reason).clicked(){
                            ui.data_mut(|d|{if selected==Some(i){d.remove::<RepositorySelection>(id);}else{d.insert_temp(id,RepositorySelection(Arc::downgrade(&w.profile),i));}});
                    }
                    ui.small(format!("{} / {} files parsed · {} functions · {} links · {count} sampled strands",r.parsed,r.included,r.functions,r.links));
                }
            });
        }).header_response.on_hover_text("See files parsed, functions, inferred links and latest recorded changes for each source.");
    }

    pub(super) fn background_controls(
        ui: &mut Ui,
        s: &mut Scene,
        palettes: &mut crate::palettes::PalettePanel,
    ) -> bool {
        use crate::{Background::*, Fit};
        let mut pick = false;
        ui.horizontal_wrapped(|ui| {
            for (kind, name) in [
                (Vignette, "Vignette"),
                (Solid, "Solid"),
                (Picture, "Picture"),
                (Transparent, "Transparent"),
            ] {
                let option = ui.selectable_label(s.background == kind, name);
                if mark_selected(ui, option, s.background == kind)
                    .on_hover_text(match kind {
                        Vignette => "Shade the background towards the edges of the frame.",
                        Solid => "Fill the background with one flat colour.",
                        Picture => "Place an image behind the weave. Scene files embed a copy.",
                        Transparent => "Remove the background for PNG or ProRes 4444 output.",
                    })
                    .clicked()
                {
                    if kind == Picture && s.picture.is_none() {
                        pick = true;
                    } else {
                        s.background = kind;
                        if kind != Picture {
                            s.picture = None;
                        }
                    }
                }
            }
        });
        if s.background != Transparent {
            ui.horizontal(|ui| {
                palettes.swatch(ui, &mut s.palette, 0);
                ui.label("Background colour");
            });
        } else {
            ui.small("Transparent output · PNG or ProRes 4444 MOV");
        }
        if s.background == Picture {
            ui.horizontal(|ui| {
                if ui
                    .add(Icon::Image.action("Change image"))
                    .on_hover_text("Choose a replacement picture for the background.")
                    .clicked()
                {
                    pick = true;
                }
                for (kind, label) in [
                    (Fit::Cover, "Fill"),
                    (Fit::Contain, "Fit"),
                    (Fit::Stretch, "Stretch"),
                ] {
                    ui.choice(&mut s.fit, kind, label)
                        .on_hover_text(match kind {
                            Fit::Cover => "Fill the frame and crop any excess at the edges.",
                            Fit::Contain => {
                                "Show the entire picture without changing its proportions."
                            }
                            Fit::Stretch => "Stretch the picture to match the output dimensions.",
                        });
                }
            });
            value_reset(
                ui,
                "Opacity",
                &mut s.picture_opacity,
                0.0..=1.,
                ORIGINAL.picture_opacity,
            );
            ui.small("Scene saves include the original image and any embedded metadata. Switching away removes it.");
        }
        pick
    }
    pub(super) fn git_controls(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.opt.ignore, "Respect .gitignore files")
            .on_hover_text("Skip files matched by project ignore rules on the next import.");
        ui.checkbox(&mut self.opt.include_vendor, "Include vendored source")
            .on_hover_text("Include third-party source folders normally skipped during analysis.");
        let live = !self.opt.branch.is_empty() || !self.opt.range.is_empty();
        let zip = self.source_tab == 0
            && self.pending.is_some()
            && self
                .local_path
                .as_deref()
                .is_some_and(|p| project::extension(p) == "zip");
        if zip {
            ui.small("ZIPs contain a snapshot. Discard this preview to compare Git revisions.");
            return;
        }
        if live && self.source_tab == 0 {
            ui.small("Use a Git folder or clear comparison to enable ZIP import.");
        }
        CollapsingHeader::new((crate::studio::icons::Icon::Branch.atom(),if live{"Git comparison · active"}else{"Git comparison"})).id_salt("git-compare").show(ui,|ui|{
        ui.small("Choose a Git folder or remote. Leave blank for working files or the remote default branch.");
        let l=ui.label("Branch");
        ui.add(TextEdit::singleline(&mut self.opt.branch).hint_text("e.g. main")).on_hover_text("Choose the Git branch to analyse. Leave blank for the default.").labelled_by(l.id);
        let l=ui.label("Commit range");
        ui.add(TextEdit::singleline(&mut self.opt.range).hint_text("TO or FROM..TO, e.g. HEAD~10..HEAD")).on_hover_text("Enter an ending revision or two revisions separated by two dots to limit history.").labelled_by(l.id);
        ui.small("HEAD follows the selected branch. TO alone includes its full available history. FROM is excluded. Remote refs must be in the branch's recent history.");
        if ui.button("Clear comparison").on_hover_text("Remove the branch and revision filters for the next analysis.").clicked(){self.opt.branch.clear();self.opt.range.clear();}
    }).header_response.on_hover_text("Limit the Git history used to calculate activity.");
    }
    pub(super) fn details(ui: &mut Ui, scene: &Scene, filter: &mut String) {
        let w = &scene.workflow;
        let p = &w.profile;
        let local = &p.local;
        if !p.history_note.is_empty() || !local.scopes.is_empty() {
            ui.collapsing(
                (crate::studio::icons::Icon::Code.atom(), "Git diagnostics"),
                |ui| {
                    ui.small(&p.history_note);
                    for scope in &local.scopes {
                        ui.small(scope);
                    }
                },
            )
            .header_response
            .on_hover_text("Inspect the revisions and history used to calculate activity.");
        }
        if !p.coverage.is_empty() {
            ui.label("Thread · retained / recorded");
            ScrollArea::vertical()
                .max_height(135.)
                .id_salt("thread-list")
                .show_rows(ui, 19., p.coverage.len(), |ui, range| {
                    for i in range {
                        let [total, kept] = p.coverage[i];
                        let label = local
                            .thread_names
                            .get(i)
                            .cloned()
                            .unwrap_or_else(|| format!("Thread {}", i + 1));
                        ui.label(format!("{label}   {kept} / {total}"));
                    }
                });
        }
        if p.recorded > 0 {
            if local.trace.is_empty() {
                ui.small("Reimport the trace to restore event names and thread IDs.");
            }
            return;
        }
        Self::repository_rows(ui, scene);
        let included = if local.included.is_empty() {
            w.files as usize
        } else {
            local.included.len()
        };
        if let Some(excluded) = p.excluded_entries {
            ui.label(format!(
                "{included} included · {excluded} excluded · {} parsed",
                p.parsed
            ));
        } else {
            ui.label(format!(
                "{included} included · {} skipped · {} parsed",
                w.skipped, p.parsed
            ));
            ui.small("Reimport to count exclusions in this older scene.");
        }
        for (lang, n) in &p.languages {
            ui.label(format!("{lang}   {n}"));
        }
        if local.included.is_empty() && local.excluded.is_empty() {
            ui.small("Local lists are unavailable. Reimport the source to see file paths and original labels.");
            return;
        }
        ui.add(TextEdit::singleline(filter).hint_text("Find files or links"))
            .on_hover_text("Filter imported files and links");
        let q = filter.trim().to_lowercase();
        let filtered = (!q.is_empty()).then(|| {
            let id = ui.scope_id().with("analysis results");
            let cached = ui.data(|d| d.get_temp::<Arc<ImportFilter>>(id));
            cached
                .filter(|c| c.query == q && c.profile.ptr_eq(&Arc::downgrade(p)))
                .unwrap_or_else(|| {
                    let cache = Arc::new(ImportFilter::new(w, &q));
                    ui.data_mut(|d| d.insert_temp(id, cache.clone()));
                    cache
                })
        });
        for (slot, (label, paths)) in [
            ("Included files", &local.included),
            ("Excluded files and folders", &local.excluded),
        ]
        .into_iter()
        .enumerate()
        {
            ui.collapsing((crate::studio::icons::Icon::File.atom(), label), |ui| {
                let list = filtered.as_ref().map(|v| &v.matches[slot]);
                ScrollArea::vertical()
                    .max_height(138.)
                    .id_salt(label)
                    .show_rows(ui, 20., list.map_or(paths.len(), Vec::len), |ui, range| {
                        for i in range {
                            let name = &paths[list.map_or(i, |v| v[i])];
                            if slot == 0 && local.empty_sources.contains(name) {
                                let detail = format!("Empty source · {name}");
                                ui.add(Label::new(&detail).truncate()).on_hover_text(detail);
                            } else if let Some(reason) = local.skip_reasons.get(name) {
                                let detail = format!("{reason} · {name}");
                                ui.add(Label::new(&detail).truncate()).on_hover_text(detail);
                            } else {
                                ui.add(Label::new(name.as_str()).truncate())
                                    .on_hover_text(name);
                            }
                        }
                    });
            })
            .header_response
            .on_hover_text("Review file paths and the reasons files were included or skipped.");
        }
        ui.collapsing((crate::studio::icons::Icon::Nodes.atom(),format!("Inferred links · {}",p.edges.len())),|ui|{
        ui.small("Direct import paths and calls in the same file have stronger evidence. Other calls are estimates.");
        ScrollArea::vertical().max_height(170.).id_salt("edges").show(ui,|ui|{

            let indices=filtered.as_ref().map(|v|&v.matches[2]);
            for i in 0..indices.map_or(p.edges.len(),Vec::len){
                if i==200{ui.small("Showing 200 matches. Filter to narrow the list.");break}
                let e=&p.edges[indices.map_or(i,|v|v[i])];
                if let(Some(a),Some(b))=(local.paths.get(e.from),local.paths.get(e.to)){

                    let kind=if local.direct_imports.contains(&(e.from,e.to)){"Relative import"}else if e.imports>0{"Inferred import"}else if e.from==e.to{"Same file"}else{"Inferred"};
                    ui.label(format!("{kind} · {} calls\n{a} → {b}",e.calls));

                }
            }
        });
    }).header_response.on_hover_text("Inspect connections inferred from imports and calls in the source.");
    }
    pub(super) fn import_panel(&mut self, ui: &mut Ui) {
        if let Some(w) = &self.pending {
            title(ui, "IMPORT PREVIEW");
            ui.add(Label::new(w.title()).wrap());
            let project = w.profile.recorded == 0 && !w.profile.local.roots.is_empty();
            if project {
                ui.label(format!(
                    "{} source files · {} functions · {} links",
                    w.files,
                    w.profile.functions.len(),
                    w.profile.edges.len()
                ));
                if self.scene.fixed_weave {
                    ui.small("Fixed geometry is enabled. Only activity will change.");
                } else {
                    ui.small("Open Shape, Motion or Light to edit this project. Undo restores the previous scene.");
                }
            }
            if !project && let Some(stamp) = &self.stamp {
                ui.small(stamp.summary());
            }
            if !project
                && self.stamp.as_ref().is_some_and(|s| s.tab() == 0)
                && let Some(p) = &self.local_path
            {
                ui.add(Label::new(p.display().to_string()).wrap());
            }
            if w.profile.recorded > 0 {
                ui.label(format!(
                    "{} retained / {} recorded events",
                    w.profile.trace.len(),
                    w.profile.recorded
                ));
            }
            let local = &w.profile.local;
            let mut rerun = false;
            let same_origin = self.stamp.as_ref().is_some_and(|s| s.matches_origin(self));
            if same_origin
                && (local.folder.is_some() || local.url.is_some())
                && !(self.source_tab == 0
                    && self
                        .local_path
                        .as_deref()
                        .is_some_and(|p| project::extension(p) == "zip"))
            {
                ui.collapsing((crate::studio::icons::Icon::Branch.atom(),"Compare revisions"),|ui|{
                    ComboBox::from_id_salt("branches").width(250.).selected_text(if self.opt.branch.is_empty(){"Current / default"}else{&self.opt.branch}).show_ui(ui,|ui|{
                        for b in std::iter::once(&String::new()).chain(&local.branches){
                            if ui.choice(&mut self.opt.branch,b.clone(),if b.is_empty(){"Current / default"}else{b}).on_hover_text("Choose the branch used when reloading this comparison.").changed(){self.opt.range.clear();}
                        }
                    }).response.on_hover_text("Comparison branch");
                    let range=self.opt.range.trim();
                    let (a,b)=range.split_once("..").unwrap_or(("",if range.is_empty(){"HEAD"}else{range}));
                    let mut pair=[a.to_string(),b.to_string()];
                    ui.horizontal(|ui|{
                        for (i,label) in ["From (excluded)","To (included)"].iter().enumerate(){
                            ComboBox::from_id_salt(("commit",i)).width(136.).selected_text(if pair[i].is_empty(){*label}else{&pair[i]}).show_ui(ui,|ui|{
                                if i==0{ui.choice(&mut pair[i],String::new(),"Full history").on_hover_text("Remove the revision range filter.");}
                                else{ui.choice(&mut pair[i],"HEAD".into(),"HEAD").on_hover_text("Use the current Git revision as the end of the range.");}
                                for item in local.commits.iter().rev(){
                                    let id=item.split_whitespace().next().unwrap_or("");
                                    ui.choice(&mut pair[i],id.to_owned(),id).on_hover_text(item);
                                }
                            }).response.on_hover_text(*label);
                        }
                    });
                    if pair[0]!=a || pair[1]!=b {
                        self.opt.range=if !pair[0].is_empty(){pair.join("..")}
                            else if pair[1]=="HEAD"{String::new()}
                            else{pair[1].clone()};
                    }
                    ui.small("Reload after choosing a branch to see its commits. Leave From empty for all available history through To.");
                    rerun=ui.add(Icon::Refresh.action("Reload comparison")).on_hover_text("Analyse the selected revisions again and update the preview.").clicked();
                }).header_response.on_hover_text("Compare activity between Git revisions before applying this import.");
            }
            let fresh = self.stamp.as_ref() == Some(&self.stamp());
            if !fresh {
                ui.colored_label(
                    AMBER,
                    "Source changed. Import again or discard this preview.",
                );
            }
            let (accept, discard) = ui
                .horizontal_wrapped(|ui| {
                    let accept = ui
                        .add_enabled(fresh, Icon::Check.action("Use project"))
                        .on_hover_text(
                            "Keep this import and its current edits as the active scene.",
                        )
                        .on_disabled_hover_text(
                            "Keep this import and its current edits as the active scene.",
                        )
                        .clicked();
                    if same_origin
                        && ui
                            .add(Icon::Refresh.action("Reload"))
                            .on_hover_text("Read the source again and refresh this preview.")
                            .clicked()
                    {
                        rerun = true;
                    }
                    (
                        accept,
                        ui.add(Icon::Close.action("Discard"))
                            .on_hover_text("Cancel this import and return to the previous scene.")
                            .clicked(),
                    )
                })
                .inner;
            let preview = self.render_scene();
            if project {
                ui.collapsing(
                    (
                        crate::studio::icons::Icon::Folder.atom(),
                        "Source files and analysis",
                    ),
                    |ui| Self::details(ui, &preview, &mut self.filter),
                )
                .header_response
                .on_hover_text(
                    "Inspect source files, exclusions and inferred connections for the preview.",
                );
            } else {
                Self::details(ui, &preview, &mut self.filter);
            }
            if rerun {
                let refresh = self.refresh;
                if self.source_tab == 1 {
                    self.import_git(ui.ctx());
                } else if let Some(path) =
                    if self.opt.range.is_empty() && self.opt.branch.is_empty() {
                        self.local_path.clone()
                    } else {
                        local.folder.clone().or_else(|| self.local_path.clone())
                    }
                {
                    self.scan_local(ui.ctx(), path);
                }
                self.loading_refresh = refresh;
                return;
            }
            if accept && let Some(w) = self.pending.take() {
                self.apply_workflow(w);
            }
            if discard {
                self.discard_import();
            }
        }
    }
    pub(super) fn copy_code(&mut self) {
        if let Some(r) = &self.receiver {
            let result = arboard::Clipboard::new().and_then(|mut c| {
                #[cfg(windows)]
                {
                    use arboard::SetExtWindows;
                    c.set().exclude_from_monitoring().text(r.token.clone())
                }
                #[cfg(not(windows))]
                {
                    c.set_text(r.token.clone())
                }
            });
            self.note(
                result
                    .map(|_| "Window code copied. Paste it into your editor.".into())
                    .map_err(|_| {
                        "Clipboard unavailable. Select Reveal window code and copy it manually."
                            .into()
                    }),
            );
        }
    }
    pub(super) fn connect_ui(&mut self, ui: &mut Ui) {
        if self.receiver.is_some() {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(Icon::Copy.action("Copy window code"))
                    .on_hover_text(
                        "Copy the private code used to connect an editor to this window.",
                    )
                    .clicked()
                {
                    self.copy_code();
                }
                if ui
                    .button("Disconnect")
                    .on_hover_text("Stop accepting updates from editors connected to this window.")
                    .clicked()
                {
                    self.receiver = None;
                    self.reveal = false;
                }
            });
            ui.checkbox(&mut self.reveal, "Reveal window code")
                .on_hover_text(
                    "Show the private connection code on screen. Keep it out of recordings.",
                );
            if self.reveal
                && let Some(r) = &self.receiver
            {
                ui.add(
                    Label::new(RichText::new(&r.token).monospace())
                        .wrap()
                        .selectable(true),
                );
            }
            ui.small("Keep this code private. Use CodeThreadConnect in Neovim or Connect to window in VS Code.");
        } else if ui
            .add(Icon::Refresh.action("Enable IDE refresh"))
            .on_hover_text("Create a private window code for live updates from a local editor.")
            .clicked()
        {
            match crate::bridge::Receiver::enable(ui.ctx().clone()) {
                Ok(r) => {
                    self.receiver = Some(r);
                    self.copy_code();
                }
                Err(e) => self.note(Err(e)),
            }
        }
    }
    pub(super) fn inspector(&mut self, ctx: &Context) {
        let mut open = true;
        let mut close = false;
        Window::new("Event inspector").frame(dialog_frame(ctx)).open(&mut open).default_pos(pos2((ctx.content_rect().right()-510.).max(8.),84.)).default_height(560.).default_width(440.).min_height(180.).show(ctx,|ui|{dialogue_spacing(ui);
        ScrollArea::vertical().id_salt("inspector-content").max_height((ui.available_height()-72.).max(64.)).auto_shrink([false,false]).show(ui, |ui| {
        let s=&self.desk.with_draft(self.render_scene());
        let p=&s.workflow.profile;

        let period=s.period();
        let (pulses,names)=if s.mode==Mode::Evolution{(&p.commits,&p.local.commits)}else{(&p.trace,&p.local.trace)};
        ui.horizontal_wrapped(|ui|{
            ui.label(match s.mode{Mode::Obsidian=>"Simulated", Mode::Architectural=>"Inferred",Mode::Execution=>"Recorded sample",Mode::Evolution=>"Git history"});
        });
        if matches!(s.mode,Mode::Execution|Mode::Evolution)&& !pulses.is_empty(){
            ui.strong("Selected event");let last=pulses.len()-1;self.selected_event=self.selected_event.min(last);
            let mut seek=false;
            ui.horizontal_wrapped(|ui|{
                if ui.add(Icon::Back.action("Previous event")).on_hover_text("Select the preceding recorded event.").clicked(){self.selected_event=self.selected_event.saturating_sub(1);seek=true;}
                let mut index=self.selected_event+1;
                if ui.dial(&mut index,1..=last+1,1.).on_hover_text("Enter an event number to pause inside its playback interval.").changed(){self.selected_event=index-1;seek=true;}
                ui.label(format!("/ {}",last+1));
                if ui.add(Icon::Next.action("Next event")).on_hover_text("Select the next recorded event.").clicked(){self.selected_event=(self.selected_event+1).min(last);seek=true;}
                if ui.button("Locate").on_hover_text("Jump to the selected event on the timeline.").clicked(){seek=true;}
            });
            let x=&pulses[self.selected_event];
            if seek{self.time=crate::mapping::locate(x,s) as f64/s.rate();self.last=None;self.playing=false;}
            if let Some(name)=names.get(self.selected_event){
                if s.mode==Mode::Execution && let Some((label,meta))=name.rsplit_once("   ·   PID:TID ") {
                    ui.label(label);
                    ui.collapsing((crate::studio::icons::Icon::Timing.atom(),"Recorded timing and identifiers"),|ui|{ui.label(format!("PID:TID {meta}"));}).header_response.on_hover_text("Show the original timestamps and execution identifiers.");
                } else {ui.label(name);}
            }
            let (start, duration) = crate::mapping::playback_interval(s,x.start,crate::mapping::visual_duration(x,s));
            ui.label(format!("Lane {} · Playback start {start:.3} s · duration {duration:.3} s",x.lane+1));
            ui.small(format!("Source start {:.3} s · duration {:.3} s. Locate jumps inside the pulse. Up to 40 active pulses are shown, prioritising distinct threads.",x.start as f64*period,x.duration as f64*period));
        }
        ui.separator();
        ui.label(format!("{} · Loop position {:.3} s",s.mode.label(),s.frame_at(self.time) as f64/s.rate()));
        let phase=s.phase(s.frame_at(self.time));
        let (evaluated,reactive)=crate::animate::evaluate_with_events(s,phase);
        let events=reactive.unwrap_or_else(|| evaluated.traffic(phase as f32));
        if matches!(s.mode,Mode::Execution|Mode::Evolution) && events.len()>=40 && !events.iter().any(|e|e.source==self.selected_event){
            ui.colored_label(AMBER,"The selected event is outside the 40 displayed pulses at this frame.");
        }
        ui.label(format!("{} active {} · frame {}",events.len(),if events.len()==1 {"pulse"}else{"pulses"},s.frame_at(self.time)));
        for e in &events{
            let desc=match s.mode{
                Mode::Obsidian=>format!("{} · {}",s.workflow.stage(e.source%12),e.status),
                Mode::Architectural=>format!("{} → {} · {}",p.local.paths.get(e.source).cloned().unwrap_or_else(||format!("Module {}",e.source+1)),p.local.paths.get(e.target).cloned().unwrap_or_else(||format!("Module {}",e.target+1)),e.status),
                _=>names.get(e.source).cloned().unwrap_or_else(||format!("Event {} · module {}",e.source+1,e.target+1)),
            };
            let desc=desc.rsplit_once("   ·   PID:TID ").map_or(desc.as_str(),|(label,_)|label);
            if ui.selectable_label(false,desc).on_hover_text("Pause playback and select this event for inspection.").clicked(){self.playing=false;self.selected_event=e.source;}
            let lane=if (s.mode==Mode::Obsidian&&(7.0..=9.).contains(&e.position)) || (s.mode==Mode::Architectural && !p.source_lanes.is_empty()){s.workflow.stream(e.lane).to_owned()}else{format!("Lane {}",e.lane+1)};
            let (start,duration)=crate::mapping::playback_interval(s,e.start,e.duration);
            ui.small(format!("{lane} · {} · playback start {start:.3} s · duration {duration:.3} s",if e.reverse!=s.reverse{"return"}else{"forward"}));
        }
        });
        dialog_footer(ui, |ui| {
            if ui.add(dialog_primary(if self.playing {"Freeze"}else{"Resume"})).on_hover_text("Pause or resume playback while inspecting events.").clicked(){self.toggle_playback();}
            close = ui.add(dialog_secondary("Close")).on_hover_text("Close the event inspector.").clicked();
        });
    });
        self.inspect = open && !close;
    }
    pub(super) fn output(&mut self, ui: &mut Ui) {
        let current = session::OutputDefaults::capture(&self.scene);
        let saved = self.prefs.output;
        let ready = self.rate_error.is_none();
        ui.horizontal_wrapped(|ui| {
            let wide = ui.available_width() >= 380. && ui.text_style_height(&TextStyle::Body) <= 16.;
            let compact = ui.available_width() < 320. || ui.text_style_height(&TextStyle::Body) > 16.;
            if ui.add_enabled(ready, Icon::Save.action("Save as default"))
                .on_hover_text("Remember size, frame rate, duration, repeats, speed, direction and H.264 quality for new scenes.")
                .on_disabled_hover_text("Apply or restore the frame rate first.")
                .clicked() {
                let result = self.save_output(Some(current));
                self.note(result);
            }
            if let Some(defaults) = saved {
                let apply = if compact {
                    ui.add_enabled(ready && current != defaults, Icon::Check.compact("Apply defaults"))
                } else {
                    ui.add_enabled(ready && current != defaults, Icon::Check.action("Apply defaults"))
                };
                if apply.on_hover_text("Apply your saved output settings to this scene.")
                    .on_disabled_hover_text(if ready {"This scene already uses your defaults."} else {"Apply or restore the frame rate first."})
                    .clicked() {
                    self.apply_output(defaults);
                    self.note(Ok("Output defaults applied.".into()));
                }
                let clear = if wide {
                    ui.add(Icon::Clear.action("Clear defaults"))
                } else {
                    ui.add(Icon::Clear.compact("Clear defaults"))
                };
                if clear.on_hover_text("Clear defaults for new scenes. Keep the current scene unchanged.").clicked() {
                    let result = self.save_output(None);
                    self.note(result);
                }
            }
        });
        Self::output_size(ui, &mut self.scene);
        self.loop_timing(ui);
        Self::encoding_controls(ui, &mut self.scene);
        self.movie_output(ui);
    }
    fn output_size(ui: &mut Ui, s: &mut Scene) {
        if section(ui, "Output size", true, find_group(ui, "Output").is_some()) {
            ui.horizontal_wrapped(|ui| {
                for (label, w, h) in [
                    ("720p", 1280, 720),
                    ("1080p", 1920, 1080),
                    ("1440p", 2560, 1440),
                    ("4K", 3840, 2160),
                    ("DCI 4K", 4096, 2160),
                    ("5K", 5120, 2880),
                    ("6K", 6144, 3456),
                    ("8K", 7680, 4320),
                    ("12K", 11520, 6480),
                    ("16K", 15360, 8640),
                    ("32K", 30720, 17280),
                ] {
                    if ui
                        .radio(s.width == w && s.height == h, label)
                        .on_hover_text("Set the output dimensions to this resolution.")
                        .clicked()
                    {
                        s.width = w;
                        s.height = h;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                let l = ui.label(crate::studio::controls_index::WIDTH);
                reveal(
                    &ui.dial(&mut s.width, 64..=32768, 2.)
                        .on_hover_text("Set the exported image width in pixels.")
                        .labelled_by(l.id),
                    crate::studio::controls_index::WIDTH,
                );
                let l = ui.label(crate::studio::controls_index::HEIGHT);
                reveal(
                    &ui.dial(&mut s.height, 64..=32768, 2.)
                        .on_hover_text("Set the exported image height in pixels.")
                        .labelled_by(l.id),
                    crate::studio::controls_index::HEIGHT,
                );
                if ui
                    .button("Swap")
                    .on_hover_text("Exchange width and height to switch orientation.")
                    .clicked()
                {
                    std::mem::swap(&mut s.width, &mut s.height);
                }
            });
            if !s.width.is_multiple_of(2) || !s.height.is_multiple_of(2) {
                ui.colored_label(AMBER, "Width and height must be even.");
                if ui
                    .button("Round up to even")
                    .on_hover_text("Increase odd dimensions by one pixel for video encoding.")
                    .clicked()
                {
                    s.width += s.width % 2;
                    s.height += s.height % 2;
                }
            }
        }
    }
    fn loop_timing(&mut self, ui: &mut Ui) {
        let s = &mut self.scene;
        if section(
            ui,
            "Loop timing",
            true,
            self.rate_error.is_some() || find_group(ui, "Output").is_some(),
        ) {
            ui.horizontal(|ui| {
                let l = ui.label(crate::studio::controls_index::FPS);
                ui.spacing_mut().item_spacing.x = 3.;
                let edit = ui
                    .add(TextEdit::singleline(&mut self.rate).desired_width(116.))
                    .on_hover_text(
                        "Enter frames per second as a number or fraction, then choose Apply.",
                    )
                    .labelled_by(l.id)
                    .on_hover_text("Enter a rate or fraction such as 30000/1001");
                reveal(&edit, crate::studio::controls_index::FPS);
                if self.rate_error.is_none() && !edit.changed() {
                    let ticks = wheel::steps(ui, &edit, false);
                    if ticks != 0. {
                        let fps = if ticks > 0. {
                            s.rate().floor()
                        } else {
                            s.rate().ceil()
                        };
                        self.rate = (fps + ticks).clamp(1., 1000.).to_string();
                        self.rate_error = s.set_rate(&self.rate).err();
                        ui.ctx().request_repaint();
                    }
                }
                ComboBox::from_id_salt("rates")
                    .width(38.)
                    .selected_text("")
                    .show_ui(ui, |ui| {
                        for r in [
                            "24",
                            "25",
                            "30",
                            "48",
                            "50",
                            "60",
                            "90",
                            "120",
                            "144",
                            "165",
                            "200",
                            "240",
                            "360",
                            "480",
                            "500",
                            "600",
                            "960",
                            "1000",
                            "24000/1001",
                            "30000/1001",
                            "60000/1001",
                            "120000/1001",
                        ] {
                            if ui
                                .radio(s.rate_name() == r, r)
                                .on_hover_text("Set the output frame rate to this preset.")
                                .clicked()
                            {
                                s.set_rate(r).unwrap();
                                self.rate = r.into();
                                self.rate_error = None;
                            }
                        }
                    })
                    .response
                    .labelled_by(l.id)
                    .on_hover_text("Choose a standard or fractional frame rate.");

                if edit.changed() {
                    self.rate_error = Some("Apply the new frame rate.".into());
                }
                if ui
                    .add(Icon::Check.action("Apply"))
                    .on_hover_text("Apply the typed frame rate to the scene timeline.")
                    .clicked()
                    || (edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                {
                    self.rate_error = s.set_rate(&self.rate).err();
                }
            });
            if let Some(e) = self.rate_error.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(AMBER, e);
                    if ui
                        .small_button(format!("Restore {} fps", s.rate_name()))
                        .on_hover_text("Discard the typed value and keep the last applied rate.")
                        .clicked()
                    {
                        self.rate = s.rate_name();
                        self.rate_error = None;
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                let l = ui.label(crate::studio::controls_index::SECONDS);
                reveal(
                    &ui.dial(&mut s.seconds, 1..=3600, 1.)
                        .on_hover_text("Set the duration of one animation cycle in seconds.")
                        .labelled_by(l.id),
                    crate::studio::controls_index::SECONDS,
                );
                let l = ui.label(crate::studio::controls_index::LOOPS);
                reveal(
                    &ui.dial(&mut s.repeats, 1..=100, 1.)
                        .on_hover_text(
                            "Repeat the same cycle this many times in the exported movie.",
                        )
                        .labelled_by(l.id),
                    crate::studio::controls_index::LOOPS,
                );
            });
            motion::speed(ui, s);
        }
    }
    fn encoding_controls(ui: &mut Ui, s: &mut Scene) {
        if section(ui, "Encoding", true, find_group(ui, "Output").is_some()) {
            if s.background != crate::Background::Transparent {
                value_reset(
                    ui,
                    crate::studio::controls_index::QUALITY,
                    &mut s.crf,
                    0..=51,
                    ORIGINAL.crf,
                );
                ui.small("CodeThread.mp4 · H.264 · lower CRF gives higher quality");
            } else {
                ui.small("CodeThread.mov · ProRes 4444 preserves transparency.");
                if ui
                .button("Use solid background for MP4")
                .on_hover_text(
                    "Replace transparency with the background colour so the movie can be encoded.",
                )
                .clicked()
            {
                s.background = crate::Background::Solid;
            }
            }
        }
    }
    fn render_results(&self, ui: &mut Ui, s: &Scene) {
        for (i, result) in self.checks.iter().enumerate() {
            if let Some((old, msg)) = result {
                let stale = old != s || self.rate_error.is_some();
                let format = if old.background == crate::Background::Transparent {
                    "MOV"
                } else {
                    "MP4"
                };
                ui.colored_label(
                    if stale { AMBER } else { MUTED },
                    format!(
                        "{}{} · {} × {} · {} fps · {format}",
                        if i == 0 { "Encoder" } else { "Loop" },
                        if stale { " (out of date)" } else { "" },
                        old.width,
                        old.height,
                        old.rate_name()
                    ),
                );
                ui.label(msg);
            }
        }
        if let Some((old, images)) = &self.ends {
            if old != s || self.rate_error.is_some() {
                ui.colored_label(AMBER, "Comparison out of date");
            }
            ui.columns(2, |cols| {
                for (i, col) in cols.iter_mut().enumerate() {
                    col.label(if i == 0 { "Last frame" } else { "First frame" });
                    col.add(
                        Image::new(&images[i])
                            .max_width(col.available_width())
                            .max_height(170.),
                    );
                }
            });
        }
    }
    fn movie_output(&mut self, ui: &mut Ui) {
        let source = self.render_scene();
        let s = &source;
        title(ui, "MOVIE OUTPUT");
        if self.batch.active() {
            ui.label("Finish or stop the render queue before starting another export.");
            if ui
                .add(Icon::Queue.action("Show queue"))
                .on_hover_text("Open the render queue to manage jobs and resume interrupted work.")
                .clicked()
            {
                self.navigate(Page::Queue);
            }
            return;
        }
        if let Some(reason) = self.export_blocker() {
            ui.colored_label(AMBER, reason);
            return;
        }
        if let Some(frame) = self.displayed_frame(s) {
            ui.small(format!("Displayed frame {frame}"));
        }
        self.sharing(ui, s);
        let video = s.video_ready();
        let ready = video.is_ok();
        if let Err(e) = video {
            ui.colored_label(AMBER, e);
        }
        let mut test = false;
        let mut check = false;
        let mut ends = false;
        let mut sample = false;
        let sequence = ui
            .add_enabled(s.validate().is_ok(), Icon::Image.action("PNG sequence"))
            .on_hover_text("Save each frame as a separate PNG image.")
            .on_disabled_hover_text("Save each frame as a separate PNG image.")
            .clicked();
        self.proof_ui(ui, s);
        ui.small("Test large settings first. PNG sequences bypass video limits.");
        ui.collapsing(
            (
                crate::studio::icons::Icon::Check.atom(),
                "Render checks and estimates",
            ),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    test = ui
                        .add_enabled(ready, Icon::Video.action("Test encode"))
                        .on_hover_text(
                            "Encode a short sample to check FFmpeg and estimate export time.",
                        )
                        .on_disabled_hover_text(
                            "Encode a short sample to check FFmpeg and estimate export time.",
                        )
                        .clicked();
                    check = ui
                        .add_enabled(ready && s.count() >= 4, Icon::Refresh.action("Check loop"))
                        .on_hover_text("Check the motion at the end and beginning of the loop.")
                        .on_disabled_hover_text(
                            "Check the motion at the end and beginning of the loop.",
                        )
                        .clicked();
                    ends = ui
                        .add_enabled(ready, Icon::Expand.action("Compare ends"))
                        .on_hover_text(
                            "Render the beginning and end of the loop for visual comparison.",
                        )
                        .on_disabled_hover_text(
                            "Render the beginning and end of the loop for visual comparison.",
                        )
                        .clicked();
                    sample = ui
                        .add_enabled(ready, Icon::Play.action("Render up to 2 s"))
                        .on_hover_text("Render a short sample using the current output settings.")
                        .on_disabled_hover_text(
                            "Render a short sample using the current output settings.",
                        )
                        .clicked();
                });
                ui.label(export::estimate(s));
                ui.small("Estimates exclude encoder and driver memory.");
            },
        )
        .header_response
        .on_hover_text("Test encoding, inspect the loop and estimate memory use.");
        self.render_results(ui, s);
        if ends {
            let scene = s.preview(640);
            self.start(ui.ctx(), "Comparing ends", 2, move |p, c| {
                let mut r = Renderer::for_adapter(&scene.visual.gpu)?;
                let mut image = |f| {
                    if c.load(Ordering::Relaxed) {
                        return Err("Cancelled".to_owned());
                    }
                    let data = r.draw_cancellable_preview(&scene, f, c)?;
                    p.fetch_add(1, Ordering::Relaxed);
                    Ok(ColorImage::from_rgba_unmultiplied(
                        [scene.width as usize, scene.height as usize],
                        &data,
                    ))
                };
                Ok(ResultKind::Ends(
                    [image(scene.count() - 1)?, image(0)?],
                    Box::new(source),
                ))
            });
            return;
        }
        if sample {
            let ext = if s.background == crate::Background::Transparent {
                "mov"
            } else {
                "mp4"
            };
            if let Some(path) = save_dialog(ext, &format!("CodeThread-test.{ext}")) {
                let s = source;
                let count = s.total().min((2. * s.rate()).floor() as u32);
                self.start(ui.ctx(), "Rendering test", count, move |p, c| {
                    export::encode(
                        &path,
                        &s,
                        &mut Renderer::for_adapter(&s.visual.gpu)?,
                        count,
                        |i| {
                            p.store(i, Ordering::Relaxed);
                            !c.load(Ordering::Relaxed)
                        },
                        c,
                    )?;
                    Ok(ResultKind::Saved(path))
                });
            }
            return;
        }
        if test || check || sequence {
            self.start_output_job(
                ui.ctx(),
                source,
                if test {
                    OutputJob::Preflight
                } else if check {
                    OutputJob::CheckLoop
                } else {
                    OutputJob::Sequence
                },
            );
        }
    }
    fn start_output_job(&mut self, ctx: &Context, s: Scene, action: OutputJob) {
        if let Err(e) = s.validate() {
            self.note(Err(e));
            return;
        }

        if action == OutputJob::Preflight {
            self.checks[0] = None;
            self.start(
                ctx,
                "Testing encoder",
                s.total().min(export::PROBE_FRAMES),
                move |p, c| {
                    Ok(ResultKind::Check(
                        0,
                        export::preflight(
                            &s,
                            |i| {
                                p.store(i, Ordering::Relaxed);
                                !c.load(Ordering::Relaxed)
                            },
                            c,
                        ),
                        Box::new(s),
                    ))
                },
            );
        } else if action == OutputJob::CheckLoop {
            self.checks[1] = None;
            self.start(ctx, "Checking loop", 0, move |_, c| {
                Ok(ResultKind::Check(
                    1,
                    export::check_loop(&s, &mut Renderer::for_adapter(&s.visual.gpu)?, c),
                    Box::new(s),
                ))
            });
        } else if let Some(folder) = rfd::FileDialog::new()
            .set_title("Choose parent for a new sequence folder")
            .pick_folder()
        {
            self.start(ctx, "PNG sequence", s.total(), move |p, c| {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let path = folder.join(format!("CodeThread-{stamp}"));
                export::sequence(
                    &path,
                    &s,
                    &mut Renderer::for_adapter(&s.visual.gpu)?,
                    |i| {
                        p.store(i, Ordering::Relaxed);
                        !c.load(Ordering::Relaxed)
                    },
                    c,
                )?;
                Ok(ResultKind::Saved(path))
            });
        }
    }
}

#[test]
fn trace_details_offer_reimport_only_for_restored_scenes() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut w = project::trace_rows(
        std::path::Path::new("events.json"),
        &[serde_json::json!({"ts": 1, "pid": 1, "tid": 1, "name": "work"})],
        || false,
    )
    .unwrap();
    for restored in [false, true] {
        if restored {
            std::sync::Arc::make_mut(&mut w.profile).local = Default::default();
        }
        let mut h = Harness::builder().build_ui_state(
            |ui, scene: &mut Scene| Studio::details(ui, scene, &mut String::new()),
            Scene {
                workflow: w.clone(),
                ..Default::default()
            },
        );
        h.run();
        h.get_by_label("Thread · retained / recorded");
        assert_eq!(
            h.query_by_label("Reimport the trace to restore event names and thread IDs.")
                .is_some(),
            restored
        );
        assert!(h.query_by_label("Local lists are unavailable. Reimport the source to see file paths and original labels.").is_none());
    }
}
