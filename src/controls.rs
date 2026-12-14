impl Studio {
    fn background_controls(ui: &mut Ui, s: &mut Scene) -> bool {
        use crate::{Background::*, Fit};
        title(ui, "BACKGROUND");
        let mut pick = false;
        ui.horizontal_wrapped(|ui| {
            for (kind, name) in [
                (Vignette, "Vignette"),
                (Solid, "Solid"),
                (Picture, "Picture"),
                (Transparent, "Transparent"),
            ] {
                if ui.selectable_label(s.background == kind, name).clicked() {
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
                ui.color_edit_button_srgb(&mut s.palette[0]);
                ui.label("Background colour");
            });
        } else {
            ui.small("Transparent output · PNG or ProRes 4444 MOV");
        }
        if s.background == Picture {
            ui.horizontal(|ui| {
                if ui.button("Change image").clicked() {
                    pick = true;
                }
                for (kind, label) in [
                    (Fit::Cover, "Fill"),
                    (Fit::Contain, "Fit"),
                    (Fit::Stretch, "Stretch"),
                ] {
                    ui.selectable_value(&mut s.fit, kind, label);
                }
            });
            value(ui, "Opacity", &mut s.picture_opacity, 0.0..=1.);
            ui.small("Scene saves include the original image. Switching away removes it.");
        }
        pick
    }
    fn git_controls(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.opt.ignore, "Respect .gitignore files");
        let live = !self.opt.branch.is_empty() || !self.opt.range.is_empty();
        CollapsingHeader::new(if live{"Git comparison · active"}else{"Git comparison"}).id_salt("git-compare").show(ui,|ui|{
        ui.small("Choose a Git folder or remote. Leave blank for working files or the remote default branch.");
        ui.label("Branch");
        ui.add(TextEdit::singleline(&mut self.opt.branch).hint_text("e.g. main"));
        ui.label("Commit range");
        ui.add(TextEdit::singleline(&mut self.opt.range).hint_text("TO or FROM..TO, e.g. HEAD~10..HEAD"));
        ui.small("HEAD follows the selected branch. TO alone includes its full available history. FROM is excluded. Remote refs must be in the branch's recent history.");
        if ui.button("Clear comparison").clicked(){self.opt.branch.clear();self.opt.range.clear();}
    });
    }
    fn details(ui: &mut Ui, w: &Workflow, filter: &mut String) {
        let p = &w.profile;
        let local = &p.local;
        for root in &local.roots {
            ui.label(root);
        }
        for scope in &local.scopes {
            ui.label(format!("Git scope · {scope}"));
        }
        if !p.history_note.is_empty() {
            ui.colored_label(AMBER, &p.history_note);
        }
        ui.label(format!(
            "{} included · {} excluded · {} parsed",
            local.included.len(),
            local.excluded.len(),
            p.parsed
        ));
        for (lang, n) in &p.languages {
            ui.label(format!("{lang}   {n}"));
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
        if local.included.is_empty() && local.excluded.is_empty() {
            return;
        }
        ui.add(TextEdit::singleline(filter).hint_text("Find files or links"));
        let q = filter.trim().to_lowercase();
        for (label, paths) in [
            ("Included files", &local.included),
            ("Excluded files and folders", &local.excluded),
        ] {
            ui.collapsing(label, |ui| {
                let list = paths
                    .iter()
                    .filter(|v| q.is_empty() || v.to_lowercase().contains(&q))
                    .collect::<Vec<_>>();
                ScrollArea::vertical()
                    .max_height(138.)
                    .id_salt(label)
                    .show_rows(ui, 20., list.len(), |ui, range| {
                        for i in range {
                            ui.add(Label::new(list[i].as_str()).truncate())
                                .on_hover_text(list[i]);
                        }
                    });
            });
        }
        ui.collapsing(format!("Inferred links · {}",p.edges.len()),|ui|{
        ui.small("Direct import paths and calls in the same file have stronger evidence. Other calls are estimates.");
        ScrollArea::vertical().max_height(170.).id_salt("edges").show(ui,|ui|{
            let mut shown=0;
            for e in &p.edges{
                if let(Some(a),Some(b))=(local.paths.get(e.from),local.paths.get(e.to)){
                    if !q.is_empty()&&!a.to_lowercase().contains(&q)&&!b.to_lowercase().contains(&q){continue}
                    let kind=if e.imports>0{"Import path"}else if e.from==e.to{"Same file"}else{"Inferred"};
                    ui.label(format!("{kind} · {} calls\n{a} → {b}",e.calls));
                    shown+=1;if shown>=200{ui.small("Showing 200 matches. Filter to narrow the list.");break}
                }
            }
        });
    });
    }
    fn import_panel(&mut self, ui: &mut Ui) {
        if let Some(w) = &self.pending {
            title(ui, "IMPORT PREVIEW");
            ui.label(&w.name);
            let mut accept = false;
            let mut discard = false;
            ui.horizontal(|ui| {
                accept = ui.button("Use project").clicked();
                discard = ui.button("Discard").clicked();
            });
            let local = &w.profile.local;
            let mut rerun = false;
            if local.folder.is_some() || local.url.is_some() {
                ui.collapsing("Compare revisions",|ui|{
                    ComboBox::from_id_salt("branches").width(250.).selected_text(if self.opt.branch.is_empty(){"Current / default"}else{&self.opt.branch}).show_ui(ui,|ui|{
                        for b in std::iter::once(&String::new()).chain(&local.branches){
                            if ui.selectable_value(&mut self.opt.branch,b.clone(),if b.is_empty(){"Current / default"}else{b}).changed(){self.opt.range.clear();}
                        }
                    });
                    let range=self.opt.range.trim();
                    let (a,b)=range.split_once("..").unwrap_or(("",if range.is_empty(){"HEAD"}else{range}));
                    let mut pair=[a.to_string(),b.to_string()];
                    ui.horizontal(|ui|{
                        for (i,label) in ["From (excluded)","To (included)"].iter().enumerate(){
                            ComboBox::from_id_salt(("commit",i)).width(136.).selected_text(if pair[i].is_empty(){*label}else{&pair[i]}).show_ui(ui,|ui|{
                                if i==0{ui.selectable_value(&mut pair[i],String::new(),"Full history");}
                                else{ui.selectable_value(&mut pair[i],"HEAD".into(),"HEAD");}
                                for item in local.commits.iter().rev(){
                                    let id=item.split_whitespace().next().unwrap_or("");
                                    ui.selectable_value(&mut pair[i],id.to_owned(),id).on_hover_text(item);
                                }
                            });
                        }
                    });
                    if pair[0]!=a || pair[1]!=b {
                        self.opt.range=if !pair[0].is_empty(){pair.join("..")}
                            else if pair[1]=="HEAD"{String::new()}
                            else{pair[1].clone()};
                    }
                    ui.small("Reload after choosing a branch to see its commits. Leave From empty for all available history through To.");
                    rerun=ui.button("Reload comparison").clicked();
                });
            }
            Self::details(ui, w, &mut self.filter);
            if rerun {
                if let Some(url) = local.url.clone() {
                    let opt = self.opt.clone();
                    let auth = self.auth;
                    self.start(ui.ctx(), "Reading source", 0, move |_, c| {
                        project::remote(&url, auth, &opt, || c.load(Ordering::Relaxed))
                            .map(ResultKind::Preview)
                    });
                } else if let Some(path) = local.folder.clone() {
                    self.scan_local(ui.ctx(), path, true);
                }
                return;
            }
            if accept && let Some(w) = self.pending.take() {
                self.apply_workflow(w);
            }
            if discard {
                self.pending = None;
                self.note(Ok("Preview discarded".into()));
            }
        }
    }
    fn connect_ui(&mut self, ui: &mut Ui) {
        if self.receiver.is_some() {
            ui.horizontal(|ui| {
                if ui.button("Copy window code").clicked() {
                    ui.ctx()
                        .copy_text(self.receiver.as_ref().unwrap().token.clone());
                }
                if ui.button("Disconnect").clicked() {
                    self.receiver = None;
                }
            });
            ui.small("Local refresh enabled. Use CodeThreadConnect in Neovim or Connect to window in VS Code.");
        } else if ui.button("Enable IDE refresh").clicked() {
            match crate::bridge::Receiver::enable(ui.ctx().clone()) {
                Ok(r) => {
                    ui.ctx().copy_text(r.token.clone());
                    self.receiver = Some(r);
                    self.note(Ok("Window code copied. Paste it into your editor.".into()));
                }
                Err(e) => self.note(Err(e)),
            }
        }
    }
    fn inspector(&mut self, ctx: &Context) {
        let mut open = true;
        Window::new("Event inspector").open(&mut open).default_pos(pos2(18.,76.)).default_height(220.).default_width(397.).vscroll(true).max_height(500.).show(ctx,|ui|{
        let s=&self.scene;
        let p=&s.workflow.profile;

        let period=s.period();
        let (pulses,names)=if s.mode==Mode::Evolution{(&p.commits,&p.local.commits)}else{(&p.trace,&p.local.trace)};
        ui.horizontal(|ui|{
            ui.label(format!("{}   ·   {:.3} s",s.mode.label(),self.time));
            if ui.button(if self.playing{"Freeze"}else{"Resume"}).clicked(){self.playing = !self.playing;}
        });
        if matches!(s.mode,Mode::Execution|Mode::Evolution)&& !pulses.is_empty(){
            let last=pulses.len()-1;self.selected_event=self.selected_event.min(last);
            let mut seek=false;
            ui.horizontal(|ui|{
                if ui.button("Previous").clicked(){self.selected_event=self.selected_event.saturating_sub(1);seek=true;}
                let mut index=self.selected_event+1;
                if ui.add(DragValue::new(&mut index).range(1..=last+1)).changed(){self.selected_event=index-1;seek=true;}
                ui.label(format!("/ {}",last+1));
                if ui.button("Next").clicked(){self.selected_event=(self.selected_event+1).min(last);seek=true;}
                if ui.button("Locate").clicked(){seek=true;}
            });
            let x=&pulses[self.selected_event];
            if seek{self.time=(x.start as f64+0.5*x.duration.clamp(0.018,1.)as f64).rem_euclid(1.)*period;self.playing=false;}
            if let Some(name)=names.get(self.selected_event){ui.label(name);}
            ui.label(format!("Lane {} · start {:.3} s · duration {:.3} s",x.lane+1,x.start as f64*period,x.duration as f64*period));
            ui.small("Retry and verification are reported only by the simulation. Recorded labels are available during the original import.");
        }
        ui.separator();
        let events=s.traffic(s.phase((self.time*s.rate())as u32) as f32);
        ui.label(format!("{} active pulses",events.len()));
        for e in &events{
            let desc=match s.mode{
                Mode::Obsidian=>format!("{} · {}",activity::STAGES[e.source%12],e.status),
                Mode::Architectural=>format!("{} → {} · {}",p.local.paths.get(e.source).cloned().unwrap_or_else(||format!("Module {}",e.source+1)),p.local.paths.get(e.target).cloned().unwrap_or_else(||format!("Module {}",e.target+1)),e.status),
                _=>names.get(e.source).cloned().unwrap_or_else(||format!("Event {} · module {}",e.source+1,e.target+1)),
            };
            if ui.selectable_label(false,desc).clicked(){self.playing=false;self.selected_event=e.source;}
            let lane=if s.mode==Mode::Obsidian&&(7.0..=9.).contains(&e.position){activity::LANES[e.lane].into()}else{format!("Lane {}",e.lane+1)};
            ui.small(format!("{lane} · {} · {:.3} s + {:.3} s",if e.reverse{"return"}else{"forward"},e.start as f64*period,e.duration as f64*period));
        }
    });
        self.inspect = open;
    }
    fn output(&mut self, ui: &mut Ui) {
        let s = &mut self.scene;
        title(ui, "OUTPUT SIZE");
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
                    .selectable_label(s.width == w && s.height == h, label)
                    .clicked()
                {
                    s.width = w;
                    s.height = h;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Width");
            ui.add(DragValue::new(&mut s.width).range(64..=32768).speed(2.));
            ui.label("Height");
            ui.add(DragValue::new(&mut s.height).range(64..=32768).speed(2.));
            if ui.button("Swap").clicked() {
                std::mem::swap(&mut s.width, &mut s.height);
            }
        });
        title(ui, "TIME AND MOTION");
        ui.horizontal(|ui| {
            ui.label("FPS");
            ComboBox::from_id_salt("rates")
                .width(100.)
                .selected_text(s.rate_name())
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
                        if ui.selectable_label(s.rate_name() == r, r).clicked() {
                            s.set_rate(r).unwrap();
                            self.rate = r.into();
                        }
                    }
                });
            let edit = ui.add(TextEdit::singleline(&mut self.rate).desired_width(85.));
            if (ui.button("Apply").clicked() || edit.lost_focus())
                && let Err(e) = s.set_rate(&self.rate)
            {
                self.rate = s.rate_name();
                self.note = e;
                self.error = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Seconds");
            ui.add(DragValue::new(&mut s.seconds).range(1..=3600));
            ui.label("Export loops");
            ui.add(DragValue::new(&mut s.repeats).range(1..=100));
        });
        value(ui, "Speed ×", &mut s.speed, 0.125..=32.);
        ui.label(
            RichText::new(format!(
                "{} frames · {:.3} s · {:.3} fps",
                s.total(),
                s.period() * s.repeats as f64,
                s.rate()
            ))
            .color(AMBER),
        );
        if s.background != crate::Background::Transparent {
            value(ui, "Quality (CRF)", &mut s.crf, 0..=51);
            ui.small("H.264 MP4 · lower CRF gives higher quality");
        } else {
            ui.small("ProRes 4444 MOV · transparent background");
        }
        title(ui, "EXPORT PREFLIGHT");
        ui.label(export::estimate(s));
        ui.small("Excludes encoder and driver memory. Test large settings first. PNG sequences bypass video limits.");
        if !self.preflight.is_empty() {
            ui.small("Last test result");
            ui.label(&self.preflight);
        }
        let mut test = false;
        let mut sequence = false;
        let mut check = false;
        ui.horizontal_wrapped(|ui| {
            test = ui.button("Test encode").clicked();
            check = ui.button("Check loop").clicked();
            sequence = ui.button("PNG sequence").clicked();
        });
        if test || check || sequence {
            if let Err(e) = s.validate() {
                self.note(Err(e));
                return;
            }
            let s = s.clone();
            if test {
                self.preflight.clear();
                self.start(
                    ui.ctx(),
                    "Testing encoder",
                    s.total().min(3),
                    move |p, c| {
                        export::preflight(
                            &s,
                            |i| {
                                p.store(i, Ordering::Relaxed);
                                !c.load(Ordering::Relaxed)
                            },
                            c,
                        )
                        .map(ResultKind::Check)
                    },
                );
            } else if check {
                self.start(ui.ctx(), "Checking loop", 0, move |_, c| {
                    export::check_loop(&s, &mut Renderer::new()?, c).map(ResultKind::Check)
                });
            } else if let Some(folder) = rfd::FileDialog::new()
                .set_title("Choose parent for a new sequence folder")
                .pick_folder()
            {
                self.start(ui.ctx(), "PNG sequence", s.total(), move |p, c| {
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let path = folder.join(format!("CodeThread-{stamp}"));
                    export::sequence(
                        &path,
                        &s,
                        &mut Renderer::new()?,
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
}
