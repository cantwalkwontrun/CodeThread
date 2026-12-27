//! Workspace visibility is independent of scene and export settings.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Hidden {
    pub left: bool,
    pub right: bool,
    pub timeline: bool,
    pub curves: bool,
    pub playback: bool,
    pub bottom: bool,
    pub status: bool,
}

impl Hidden {
    pub fn bottom_hidden(self) -> bool {
        self.bottom || (self.timeline && self.playback)
    }
    pub fn inspector(self, left: bool) -> bool {
        if left { self.left } else { self.right }
    }
}

// Checkbox rows do not inherit the horizontal padding of menu buttons.
// Match their text inset to the 16-point command icons and six-point gap.
fn menu_check(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    ui.scope(|ui| {
        let spacing = ui.spacing_mut();
        spacing.icon_width = 16.;
        spacing.icon_spacing = 6. + spacing.button_padding.x;
        ui.checkbox(checked, label)
    })
    .inner
}

impl Studio {
    pub(super) fn columns(&self, width: f32) -> usize {
        let h = self.prefs.hidden;
        if h.left && h.right {
            1
        } else if width < 1280. || self.prefs.single_inspector || h.left || h.right {
            2
        } else {
            3
        }
    }

    fn choose_columns(&mut self, n: usize) {
        self.prefs.hidden.left = n == 1;
        self.prefs.hidden.right = n == 1;
        self.prefs.single_inspector = n == 2;
        self.remember_layout();
    }

    pub(super) fn layout_switch(&mut self, ui: &mut Ui, width: f32) {
        let current = self.columns(width);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            for (n, name, tip) in [
                (1, "One column", "Viewer only"),
                (
                    2,
                    "Two columns",
                    "Combine design and animation in one inspector",
                ),
                (
                    3,
                    "Three columns",
                    "Design and animation on opposite sides of the viewer",
                ),
            ] {
                let enabled = n != 3 || width >= 1280.;
                let response = ui
                    .add_enabled_ui(enabled, |ui| {
                        let (r, response) = ui.allocate_exact_size(vec2(28., 28.), Sense::click());
                        response.widget_info(|| {
                            WidgetInfo::selected(Role::Button, enabled, current == n, name)
                        });
                        let v = ui.style().interact(&response);
                        if response.hovered() || response.has_focus() {
                            ui.painter().rect_filled(r, 3., v.weak_bg_fill);
                        }
                        let stroke = Stroke::new(
                            1.4,
                            if current == n {
                                MINT
                            } else {
                                v.fg_stroke.color
                            },
                        );
                        let frame = Rect::from_center_size(r.center(), vec2(18., 14.));
                        ui.painter()
                            .rect_stroke(frame, 1., stroke, StrokeKind::Inside);
                        for i in 1..n {
                            ui.painter().vline(
                                frame.left() + if i == 1 { 5. } else { 13. },
                                frame.y_range(),
                                stroke,
                            );
                        }
                        response
                    })
                    .inner;
                if response
                    .on_hover_text(format!("{name} · {tip}"))
                    .on_disabled_hover_text("Widen the window to show both inspectors")
                    .clicked()
                {
                    self.choose_columns(n);
                }
            }
        });
    }

    fn panel_states(&self) -> [(bool, &'static str); 3] {
        let h = self.prefs.hidden;
        [
            (!h.left, "Design inspector"),
            (!h.bottom_hidden(), "Timeline and playback"),
            (!h.right, "Animation inspector"),
        ]
    }
    fn toggle_panel(&mut self, index: usize) {
        let h = &mut self.prefs.hidden;
        match index {
            0 => h.left = !h.left,
            2 => h.right = !h.right,
            _ => {
                h.bottom = !h.bottom_hidden();
                if !h.bottom && h.timeline && h.playback {
                    h.timeline = false;
                    h.playback = false;
                }
            }
        }
        if index != 1 {
            let left = index == 0;
            if !self.prefs.hidden.inspector(left) {
                self.page = self.active_inspector(left);
            } else if self.page.left() == left && !self.prefs.hidden.inspector(!left) {
                self.page = self.active_inspector(!left);
            }
        }
        self.remember_layout();
    }
    fn panel_buttons(&mut self, ui: &mut Ui) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 1.;
            for (i, (visible, name)) in self.panel_states().into_iter().enumerate().rev() {
                let (rect, response) = ui.allocate_exact_size(vec2(25., 25.), Sense::click());
                let label = format!("{} {name}", if visible { "Collapse" } else { "Show" });
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, visible, &label));
                let c = if response.hovered() || response.has_focus() {
                    MINT
                } else {
                    ui.visuals().text_color()
                };
                let frame = Rect::from_center_size(rect.center(), vec2(17., 14.));
                let mut pane = frame.shrink(2.);
                match i {
                    0 => pane.max.x = pane.min.x + 4.,
                    1 => pane.min.y = pane.max.y - 3.,
                    _ => pane.min.x = pane.max.x - 4.,
                }
                ui.painter()
                    .rect_stroke(frame, 2., Stroke::new(1., c), StrokeKind::Inside);
                if visible {
                    ui.painter().rect_filled(pane, 0., c);
                } else {
                    ui.painter()
                        .rect_stroke(pane, 0., Stroke::new(1., MUTED), StrokeKind::Inside);
                }
                if response.on_hover_text(label).clicked() {
                    self.toggle_panel(i);
                }
            }
        });
    }

    pub(super) fn viewer_bar(&mut self, ui: &mut Ui) {
        let s = self.render_scene();
        let resolution = format!("{} × {}", s.width, s.height);
        let zoom = Id::unique("preview-zoom");
        let mut factor = ui.data(|d| d.get_temp::<u32>(zoom)).unwrap_or(100);
        Frame::new()
            .fill(CHROME)
            .inner_margin(Margin::symmetric(10, 3))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.available_width() > 455. {
                        ui.label("Scene preview");
                    }
                    ui.separator();
                    let label = |n| {
                        if n == 100 {
                            "Fit".to_owned()
                        } else {
                            format!("{n}%")
                        }
                    };
                    ComboBox::from_id_salt("preview-fit")
                        .width(74.)
                        .selected_text(label(factor))
                        .show_ui(ui, |ui| {
                            for n in [50, 75, 100, 125, 150, 200] {
                                ui.selectable_value(&mut factor, n, label(n));
                            }
                        })
                        .response
                        .on_hover_text(
                            "Zoom relative to fit. The export always includes the full frame.",
                        );
                    self.camera_record_button(ui);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(Icon::Expand.compact("Full screen preview"))
                            .on_hover_text("Enter Cinema. Press Esc to return.")
                            .clicked()
                        {
                            self.toggle(ui.ctx());
                        }
                        self.panel_buttons(ui);
                        if ui.available_width() > 110. {
                            ui.small(resolution);
                        }
                    });
                });
            });
        ui.data_mut(|d| d.insert_temp(zoom, factor));
    }

    pub(super) fn remember_layout(&mut self) {
        #[cfg(not(test))]
        if let Err(e) = self.prefs.write() {
            self.note(Err(e));
        }
    }

    // Commands, shortcuts and import review must remain reachable even when
    // the destination inspector has been closed.
    pub(super) fn navigate(&mut self, page: Page) {
        self.page = page;
        let hidden = &mut self.prefs.hidden;
        if hidden.inspector(page.left()) {
            if page.left() {
                hidden.left = false;
            } else {
                hidden.right = false;
            }
            self.remember_layout();
        }
    }

    pub(super) fn active_inspector(&self, left: bool) -> Page {
        if self.page.left() == left {
            self.page
        } else if left {
            self.design
        } else {
            self.movement
        }
    }

    pub(super) fn edit_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Edit", |ui| {
            ui.set_min_width(210.);
            self.history_actions(ui, true);
            ui.separator();
            if ui
                .add(
                    Icon::Search
                        .action("Find settings")
                        .shortcut_text(self.prefs.keys.name(7).to_owned()),
                )
                .clicked()
            {
                self.open_find();
                ui.close();
            }
            if ui
                .add(
                    Icon::Keyboard
                        .action("Keyboard shortcuts")
                        .shortcut_text(self.prefs.keys.name(15).to_owned()),
                )
                .clicked()
            {
                self.navigate(Page::Shortcuts);
                ui.close();
            }
            ui.separator();
            self.preferences(ui);
        })
        .response
        .on_hover_text("Undo, redo, find settings and change preferences.");
    }

    pub(super) fn panel_menu(&mut self, ui: &mut Ui) {
        for (i, (mut shown, label)) in self.panel_states().into_iter().enumerate() {
            if menu_check(ui, &mut shown, label)
                .on_hover_text(format!("Show or hide {label}"))
                .changed()
            {
                self.toggle_panel(i);
                ui.close();
            }
        }
    }
    pub(super) fn view_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("View", |ui| {
            ui.set_min_width(210.);
            if ui
                .add(
                    Icon::Expand
                        .action("Cinema")
                        .shortcut_text(self.prefs.keys.name(4).to_owned()),
                )
                .on_hover_text("Show the animation full screen. Press Esc to return.")
                .clicked()
            {
                ui.close();
                self.toggle(ui.ctx());
            }
            if ui
                .add(
                    Icon::Output
                        .action("Focus preview")
                        .shortcut_text(self.prefs.keys.name(8).to_owned()),
                )
                .on_hover_text("Hide the inspectors until you press Esc.")
                .clicked()
            {
                self.desk.focus = true;
                ui.close();
            }
            ui.separator();
            ui.menu_button(
                format!("Interface zoom  {:.0}%", ui.ctx().zoom_factor() * 100.),
                |ui| {
                    ui.label("Ctrl+wheel to zoom the editor");
                    egui::gui_zoom::zoom_menu_buttons(ui);
                },
            );
            self.panel_menu(ui);
            ui.separator();
            if ui
                .add(Button::new((Icon::Info.atom(), "Status details", Atom::grow())).gap(6.))
                .clicked()
            {
                self.details_open = true;
                ui.close();
            }
        })
        .response
        .on_hover_text("Focus the preview, enter Cinema or inspect status.");
    }

    pub(super) fn window_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Window", |ui| {
            ui.set_min_width(214.);
            let width = ui.ctx().content_rect().width();
            ui.horizontal(|ui| {
                ui.add_space(ui.spacing().button_padding.x + 22.);
                ui.label("Layout");
                self.layout_switch(ui, width);
            });
            ui.separator();
            if menu_check(ui, &mut self.prefs.single_inspector, "Use one inspector")
                .on_hover_text(
                    "Combine design and animation controls. Small windows do this automatically.",
                )
                .changed()
            {
                self.remember_layout();
            }
            if ui
                .add(Button::new((Icon::Reset.atom(), "Show all panels", Atom::grow())).gap(6.))
                .on_hover_text("Show both inspectors, timeline, playback and status.")
                .clicked()
            {
                self.restore_workspace();
                ui.close();
            }
            ui.separator();
            for (page, key) in [(Page::Library, 13), (Page::Queue, 14)] {
                if ui
                    .add(
                        Icon::tab(page)
                            .action(page.title())
                            .shortcut_text(self.prefs.keys.name(key).to_owned()),
                    )
                    .on_hover_text(help::page(page.title()))
                    .clicked()
                {
                    self.navigate(page);
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("Arrange the workspace, open the library or manage the queue.");
    }

    fn inspector_menu(&mut self, ui: &mut Ui, left: bool) {
        let (label, show, pages) = if left {
            ("Design", "Show design inspector", Page::DESIGN)
        } else {
            ("Animation", "Show animation inspector", Page::MOVEMENT)
        };
        ui.menu_button(label, |ui| {
            ui.set_min_width(206.);
            ui.spacing_mut().button_padding = vec2(8., 5.);
            let mut visible = !self.prefs.hidden.inspector(left);
            if menu_check(ui, &mut visible, show)
                .on_hover_text(
                    "Show or hide this group of tabs. Choosing a tab below also reopens it.",
                )
                .changed()
            {
                if left {
                    self.prefs.hidden.left = !visible;
                } else {
                    self.prefs.hidden.right = !visible;
                }
                if visible {
                    self.page = self.active_inspector(left);
                } else if self.page.left() == left && !self.prefs.hidden.inspector(!left) {
                    self.page = self.active_inspector(!left);
                }
                self.remember_layout();
                ui.close();
            }
            {
                ui.separator();
                for page in pages {
                    let selected = visible && self.active_inspector(left) == page;
                    let action =
                        Button::new((Icon::tab(page).atom(), page.title(), Atom::grow())).gap(6.);
                    let action = if selected {
                        action.shortcut_text(Icon::Check.atom())
                    } else {
                        action
                    };
                    let enabled =
                        self.job.is_none() || (page == Page::Queue && self.batch.active());
                    if ui
                        .add_enabled(enabled, action)
                        .on_hover_text(help::page(page.title()))
                        .clicked()
                    {
                        if page == Page::Find {
                            self.open_find();
                        } else {
                            self.navigate(page);
                        }
                        ui.close();
                    }
                }
            }
        })
        .response
        .on_hover_text(if left {
            "Shape, lighting, effects and labels"
        } else {
            "Motion, keyframes, activity and output"
        });
    }

    pub(super) fn workspace_menus(&mut self, ui: &mut Ui) {
        self.inspector_menu(ui, true);
        self.inspector_menu(ui, false);
        ui.menu_button("Playback", |ui| {
            ui.set_width(540.);
            ui.spacing_mut().button_padding = vec2(6., 4.);
            ui.horizontal_wrapped(|ui| {
                let mut next = self.prefs.hidden;
                for (hidden, label, tip) in [
                    (
                        &mut next.timeline,
                        "Show timeline",
                        "Show the time entry and scrubber beneath the preview.",
                    ),
                    (
                        &mut next.curves,
                        "Show animation curves",
                        "Show rotation or keyed channels under the timeline in tall windows.",
                    ),
                    (
                        &mut next.playback,
                        "Show playback controls",
                        "Show frame entry, transport, preview speed and looping.",
                    ),
                    (
                        &mut next.status,
                        "Show status bar",
                        "Show messages and output details. Running jobs always show progress.",
                    ),
                ] {
                    let mut show = !*hidden;
                    if ui.checkbox(&mut show, label).on_hover_text(tip).changed() {
                        *hidden = !show;
                    }
                }
                if next != self.prefs.hidden {
                    if next.timeline != self.prefs.hidden.timeline
                        || next.playback != self.prefs.hidden.playback
                        || next.curves != self.prefs.hidden.curves
                    {
                        next.bottom = false;
                    }
                    self.prefs.hidden = next;
                    self.remember_layout();
                }
            });
            ui.separator();
            self.transport_rows(ui, true, true);
            ui.separator();
            self.status_bar(ui);
        })
        .response
        .on_hover_text("Control playback or choose which rows appear below the preview.");
    }

    pub(super) fn restore_workspace(&mut self) {
        self.prefs.hidden = Hidden::default();
        self.prefs.single_inspector = false;
        self.remember_layout();
    }
}

#[test]
fn top_menus_control_the_workspace() {
    use egui_kittest::{Harness, kittest::Queryable};
    let _adapter = crate::gpu::test_adapter();
    let mut h = Harness::builder()
        .with_size(vec2(1600., 900.))
        .with_max_steps(12)
        .with_context_setup(theme)
        .with_accessibility_check(true)
        .wgpu()
        .build_ui_state(|ui, app: &mut Studio| app.paint(ui), Studio::new().unwrap());
    h.run();
    let menus = [
        "File",
        "Edit",
        "View",
        "Window",
        "Design",
        "Animation",
        "Playback",
    ];
    let positions = menus.map(|label| h.get_by_label(label).rect().left());
    for width in [1180., 1920., 1600.] {
        h.set_size(vec2(width, 900.));
        h.run();
        for (label, x) in menus.into_iter().zip(positions) {
            let actual = h.get_by_label(label).rect().left();
            assert!(
                (actual - x).abs() < 1.,
                "{label} moved from {x} to {actual} at {width}"
            );
        }
    }
    let original = h.state().scene.clone();
    for (n, label) in [(1, "One column"), (2, "Two columns"), (3, "Three columns")] {
        h.get_by_label(label).click();
        h.run();
        assert_eq!(h.state().columns(1600.), n);
        let saved: Preferences =
            serde_json::from_value(serde_json::to_value(&h.state().prefs).unwrap()).unwrap();
        assert_eq!(saved.single_inspector, n == 2);
        assert_eq!(saved.hidden.left, n == 1);
        assert_eq!(saved.hidden.right, n == 1);
        assert_eq!(h.query_by_label("Shape").is_some(), n != 1);
        assert_eq!(h.query_by_label("Motion").is_some(), n != 1);
        assert_eq!(h.state().scene, original);
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            image::save_buffer(
                PathBuf::from(dir).join(format!("layout{n}.png")),
                &h.render().unwrap(),
                1600,
                900,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }
    h.get_by_label("Form").click();
    h.run();
    assert!(h.query_by_label("Lock Straightness").is_none());
    h.get_by_label("Form").click();
    h.run();
    h.get_by_label("Lock Straightness");
    h.get_by_label("Lock shape").click();
    h.run();
    assert!(h.state().prefs.locks.locked(Field::Scale));
    assert!(!h.state().prefs.locks.locked(Field::Drift));
    h.get_by_label("Unlock shape").click();
    h.run();
    h.get_by_label("Seek on curves").click();
    h.run();
    assert!(h.state().frame().abs_diff(original.count() / 2) <= 1);
    h.get_by_label("Stop").click();
    h.run();
    assert_eq!(h.state().frame(), 0);
    for (menu, item) in [
        ("Edit", "Preferences"),
        ("View", "Focus preview"),
        ("Window", "Use one inspector"),
    ] {
        h.get_by_label(menu).click();
        h.run();
        h.get_by_label_contains(item);
        if menu == "View" {
            assert_eq!(h.query_all_by_label_contains("F11").count(), 2);
        }
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            image::save_buffer(
                PathBuf::from(dir).join(format!("{menu}.png")),
                &h.render().unwrap(),
                1600,
                900,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        h.key_press(Key::Escape);
        h.run();
    }
    for (menu, item, absent, file) in [
        ("Design", "Show design inspector", "Shape", "left"),
        ("Animation", "Show animation inspector", "Motion", "right"),
        ("Playback", "Show playback controls", "Play", "bottom"),
        ("Playback", "Show timeline", "Time", "timeline"),
        ("Playback", "Show status bar", "Status", "status"),
    ] {
        h.get_by_label(menu).click();
        h.run();
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            image::save_buffer(
                PathBuf::from(dir).join(format!("{file}.png")),
                &h.render().unwrap(),
                1600,
                900,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        h.get_by_label(item).click();
        h.run();
        if h.query_by_label(item).is_some() {
            h.key_press(Key::Escape);
            h.run();
        }
        assert!(
            h.query_by_label(absent).is_none(),
            "{item} did not hide {absent}"
        );
    }
    h.get_by_label("Animation").click();
    h.run();
    h.get_by_label("Animate").click();
    h.run();
    assert_eq!(h.state().page, Page::Animate);
    assert!(!h.state().prefs.hidden.right);
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Shape").click();
    h.run();
    assert!(!h.state().prefs.hidden.left);
    h.get_by_label("Window").click();
    h.run();
    h.get_by_label("Show all panels").click();
    h.run();
    assert_eq!(h.state().prefs.hidden, Hidden::default());
    assert_eq!(h.state().scene, original);
    h.get_by_label("XW plane").click();
    h.run();
    assert_eq!(h.state().page, Page::Animate);
    assert_eq!(h.state().desk.current_channel(), 26);
    h.state_mut().key_slider(26);
    h.run();
    assert_eq!(h.state().scene.animation.tracks[0].channel, 26);
    assert!(h.query_by_label("XW plane").is_none());
    h.get_by_label("Seek on curves").click();
    h.run();
    assert!(h.state().frame().abs_diff(original.count() / 2) <= 1);
}

#[test]
fn torus_columns_and_live_dividers() {
    use egui_kittest::{Harness, kittest::Queryable};
    let _adapter = crate::gpu::test_adapter();
    for scale in [1., 1.5, 2.] {
        let mut app = Studio::new().unwrap();
        app.scene.visual.family = crate::visual::Family::Torus;
        app.scene.straight = 0.93269;
        app.scene.square = 0.38892;
        app.scene.profile_square = 0.47043;
        app.scene.scale = 0.81839;
        app.scene.volume = 1.17995;
        app.scene.seed = u32::MAX;
        app.scene.rotation[0] = -123.456;
        let mut h = Harness::builder()
            .with_size(vec2(1800., 1050.))
            .with_pixels_per_point(scale)
            .with_max_steps(48)
            .with_context_setup(theme)
            .with_accessibility_check(true)
            .wgpu()
            .build_ui_state(|ui, a: &mut Studio| a.paint(ui), app);
        h.run();
        let original = h.state().scene.clone();
        for left in [true, false] {
            let edge = if left { 344. } else { 1456. };
            let origin = pos2(edge, 430.);
            h.hover_at(origin);
            h.step();
            h.drag_at(origin);
            h.step();
            for delta in [110., 185., 60., 144.] {
                let x = edge + if left { delta } else { -delta };
                h.hover_at(pos2(x, 430.));
                h.run_steps(2);
                let viewer = h.get_by_label("Scene preview").rect().left() - 10.;
                let boundary = if left {
                    viewer
                } else {
                    viewer + h.state().preview_pixels.x / scale
                };
                assert!(
                    (boundary - x).abs() < 3.,
                    "divider {x} viewer {boundary} at {scale}"
                );
                let names: &[&str] = if left {
                    &[
                        "Geometry family",
                        "Outer turns",
                        "Filaments",
                        "Seed",
                        "Straightness",
                        "Squareness",
                        "Volume",
                        "Twist",
                    ]
                } else {
                    &["XW degrees", "Drift", "Bundle spin"]
                };
                let mut first = None;
                for &name in names {
                    let lock = h.get_by_label(&format!("Lock {name}")).rect();
                    let dice = h
                        .get_by_label(
                            if name == "Seed" {
                                "Random seed".to_owned()
                            } else {
                                format!("Randomise {name}")
                            }
                            .as_str(),
                        )
                        .rect();
                    let col = *first.get_or_insert(dice.right());
                    assert!(
                        (dice.right() - col).abs() < 1.
                            && dice.left() >= lock.right()
                            && (dice.left() - lock.right()) <= 3.,
                        "{name} at {scale}, {dice:?} {lock:?} column {col}"
                    );
                    let outer = if left { boundary } else { 1792. };
                    assert!(
                        (outer - dice.right()).abs() < 22. && dice.right() < outer,
                        "{name} {outer} {dice:?}"
                    );
                }
                if scale == 1.
                    && delta == 144.
                    && let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES")
                {
                    image::save_buffer(
                        PathBuf::from(dir).join(if left {
                            "resize-design.png"
                        } else {
                            "resize-animation.png"
                        }),
                        &h.render().unwrap(),
                        1800,
                        1050,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
            h.drop_at(pos2(edge + if left { 144. } else { -144. }, 430.));
            h.run();
        }
        for label in [
            "Design inspector",
            "Animation inspector",
            "Timeline and playback",
        ] {
            h.get_by_label(&format!("Collapse {label}")).click();
            h.run();
            h.get_by_label(&format!("Show {label}"));
            h.get_by_label("View").click();
            h.run();
            h.get_by_label(label).click();
            h.run();
            h.get_by_label(&format!("Collapse {label}"));
        }
        assert_eq!(h.state().scene, original);
        assert_eq!(h.state().prefs.hidden, Hidden::default());
    }
}

#[test]
fn separate_inspector_widths() {
    use egui_kittest::Harness;
    let mut app = Studio::new().unwrap();
    app.prefs.sidebar_width = 400.;
    app.prefs.combined_width = None;
    let mut combined = Harness::builder()
        .with_size(vec2(1600., 900.))
        .with_context_setup(theme)
        .build_ui_state(
            |ui, a: &mut Studio| a.dock(ui, None, ui.available_width()),
            app,
        );
    combined.run();
    let start = pos2(408., 340.);
    let end = pos2(508., 340.);
    combined.hover_at(start);
    combined.step();
    combined.drag_at(start);
    combined.step();
    combined.hover_at(end);
    combined.run_steps(2);
    combined.drop_at(end);
    combined.run();
    let mut restored = Studio::new().unwrap();
    restored.prefs =
        serde_json::from_str(&serde_json::to_string(&combined.state().prefs).unwrap()).unwrap();
    assert_eq!(restored.prefs.sidebar_width, 400.);
    assert_eq!(restored.prefs.combined_width, Some(500.));
}

#[test]
fn sidebar_snap_and_double_click() {
    use egui_kittest::Harness;
    for side in [Some(true), Some(false), None] {
        for reduced in [false, true] {
            let mut app = Studio::new().unwrap();
            app.prefs.design_width = 420.;
            app.prefs.sidebar_width = 420.;
            app.prefs.reduced = reduced;
            let scene = app.scene.clone();
            let mut h = Harness::builder()
                .with_size(vec2(1600., 900.))
                .with_step_dt(0.016)
                .with_max_steps(36)
                .with_context_setup(theme)
                .build_ui_state(
                    |ui, state: &mut (Studio, f32)| {
                        // The harness disables animations after context setup.
                        if !state.0.prefs.reduced && ui.ctx().global_style().animation_time == 0. {
                            state.0.prefs.apply(ui.ctx());
                        }
                        let width = ui.available_width();
                        state.0.dock(ui, side, width);
                        state.1 = width - ui.available_width();
                    },
                    (app, 0.),
                );
            h.run();
            let pos = |width: f32| {
                pos2(
                    if side == Some(false) {
                        1592. - width
                    } else {
                        8. + width
                    },
                    450.,
                )
            };
            assert!((h.state().1 - 420.).abs() < 1.);
            h.hover_at(pos(420.));
            h.step();
            h.drag_at(pos(420.));
            h.step();
            h.hover_at(pos(380.));
            h.run_steps(2);
            assert!((h.state().1 - 380.).abs() < 1.);
            h.hover_at(pos(300.));
            h.run_steps(3);
            if reduced {
                assert_eq!(h.state().1, 0.);
            } else {
                assert!(
                    h.state().1 > 0. && h.state().1 < 362.,
                    "animated width {}",
                    h.state().1
                );
            }
            h.drop_at(pos(300.));
            h.run();
            assert_eq!(h.state().1, 0., "{side:?}");
            for (from, to) in [(1., 420.), (420., 0.), (1., 420.)] {
                h.run_steps(35);
                let point = pos(from);
                h.hover_at(point);
                h.step();
                for _ in 0..2 {
                    h.drag_at(point);
                    h.step();
                    h.event(Event::PointerButton {
                        pos: point,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    });
                    h.step();
                }
                h.run();
                assert!(
                    (h.state().1 - to).abs() < 1.,
                    "{side:?} {from} -> {to}, got {}",
                    h.state().1
                );
            }
            assert_eq!(scene, h.state().0.scene);
        }
    }
}
