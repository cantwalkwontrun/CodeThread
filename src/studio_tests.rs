use super::*;
use egui_kittest::{Harness, kittest::Queryable};
#[cfg(windows)]
#[test]
fn tray_shortcuts_restore_the_requested_panel() {
    use crate::brand::tray::Action as TrayAction;
    let ctx = Context::default();
    let mut app = Studio::new().unwrap();
    let scene = app.scene.clone();
    for (action, page) in [
        (TrayAction::Library, Page::Library),
        (TrayAction::Queue, Page::Queue),
        (TrayAction::Shortcuts, Page::Shortcuts),
    ] {
        app.cinema = true;
        app.desk.focus = true;
        app.tray_action(&ctx, action);
        assert!(!app.cinema && !app.desk.focus);
        assert_eq!(app.page, page);
        assert!(app.scene == scene);
    }
}
#[test]
fn pending_undo_and_modal_clock() {
    let _guard = crate::gpu::test_adapter();
    let mut a = Studio::new().unwrap();
    a.page = Page::Activity;
    let original = a.scene.clone();
    a.scene.workflow = activity::from_text("A").unwrap();
    a.desk.log(original, &a.scene, false);
    let committed = a.scene.clone();
    a.pending = Some(activity::from_text("B").unwrap());
    a.stamp = Some(a.stamp());
    assert!(a.dirty());
    a.history(false);
    assert!(a.pending.is_none());
    assert_eq!(a.scene, committed);
    a.playing = true;
    a.picker.open = true;
    let mut h = Harness::builder()
        .with_size(vec2(1320., 810.))
        .with_context_setup(theme)
        .build_ui_state(|ui, a: &mut Studio| a.paint(ui), a);
    h.run();
    let time = h.state().time;
    h.state_mut().last = Some(Instant::now() - Duration::from_secs(5));
    h.step();
    assert_eq!(h.state().time, time);
}
#[test]
fn capped_record_readiness() {
    let mut a = Studio::new().unwrap();
    a.preview_pixels = vec2(1600., 1000.);
    let ctx = Context::default();
    a.texture = Some(ctx.load_texture(
        "test",
        ColorImage::filled([1, 1], Color32::BLACK),
        Default::default(),
    ));
    a.presented = Some(a.resize_preview(a.render_scene(), 2048));
    a.displayed = Some((0, [a.scene.width, a.scene.height]));
    assert!(a.camera_ready());
    a.time = 1.;
    assert!(!a.camera_ready());
    a.playing = true;
    assert!(a.camera_ready());
    a.scene.seed += 1;
    assert!(!a.camera_ready());
}
#[test]
fn record_from_focus_shows_review() {
    let mut a = Studio::new().unwrap();
    a.desk.focus = true;
    a.begin_take(false);
    assert!(a.take.is_some() && !a.desk.focus);
}
#[test]
fn escape_leaves_animate_behind_modal() {
    let _guard = crate::gpu::test_adapter();
    let mut a = Studio::new().unwrap();
    a.navigate(Page::Animate);
    a.desk.key_origin = Some((Page::Shape, 0));
    a.desk.focus = true;
    let mut h = Harness::builder()
        .with_size(vec2(1320., 810.))
        .with_context_setup(theme)
        .build_ui_state(|ui, a: &mut Studio| a.paint(ui), a);
    h.run();
    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().desk.focus && h.state().desk.key_origin.is_some());
    h.state_mut().confirm = Some(Action::Exit);
    h.run();
    h.key_press(Key::Escape);
    h.run();
    assert!(h.state().confirm.is_none() && h.state().desk.key_origin.is_some());
    h.key_press(Key::Escape);
    h.run();
    assert!(h.state().desk.key_origin.is_none());
}
#[test]
fn physical_preview_size_and_budget() {
    let mut a = Studio::new().unwrap();
    let original = a.scene.clone();
    let dims = |s: Scene| (s.width, s.height);
    a.preview_pixels = vec2(1600., 1000.);
    assert_eq!(dims(a.preview_scene()), (3200, 1800));
    assert_eq!(dims(a.resize_preview(original.clone(), 2048)), (2048, 1152));
    a.playing = true;
    assert_eq!(dims(a.preview_scene()), (1600, 900));
    a.preview_pixels = vec2(3840., 2160.);
    assert_eq!(dims(a.preview_scene()), (3840, 2160));
    a.desk.adaptive = true;
    a.desk.limit = 640;
    assert_eq!(dims(a.preview_scene()), (640, 360));
    a.playing = false;
    assert_eq!(dims(a.preview_scene()), (3840, 2160));
    a.preview_pixels = vec2(7680., 4320.);
    assert_eq!(dims(a.preview_scene()), (4096, 2304));
    assert_eq!(a.scene, original);
    a.scene.width = 360;
    a.scene.height = 640;
    a.preview_pixels = vec2(1500., 1280.);
    assert_eq!(dims(a.preview_scene()), (1440, 2560));
}
#[test]
fn start_paused_and_keep_launch_preference() {
    let mut studio = Studio::new().unwrap();
    assert!(!studio.playing && !studio.prefs.autoplay());
    studio.advance_clock(15.);
    assert_eq!(studio.frame(), 0);
    studio.toggle_playback();
    studio.advance_clock(1.);
    assert_eq!(studio.frame(), 30);
    assert!(!studio.prefs.autoplay());
    studio.toggle_playback();
    studio.advance_clock(7.);
    assert_eq!(studio.frame(), 30);
    let mut prefs: Preferences = serde_json::from_str("{}").unwrap();
    assert!(!prefs.autoplay());
    prefs.paused = false;
    let mut saved: Preferences =
        serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert!(saved.autoplay());
    saved.reduced = true;
    assert!(!saved.autoplay());
}
#[test]
fn cinema_escape_during_job_and_cancel_hidden_capture() {
    let mut a = Studio::new().unwrap();
    a.playing = false;
    let (_tx, rx) = mpsc::channel();
    a.job = Some(Job {
        cancellable: true,
        rx,
        progress: Arc::new(AtomicU32::new(0)),
        cancel: Arc::new(AtomicBool::new(false)),
        total: 1,
        label: "Test",
    });
    a.cinema = true;
    let mut h = Harness::builder()
        .with_size(vec2(1100., 740.))
        .with_context_setup(theme)
        .build_ui_state(|ui, a: &mut Studio| a.paint(ui), a);
    h.key_press(Key::Escape);
    h.step();
    assert!(!h.state().cinema);
    assert!(h.state().job.is_some());
    let a = h.state_mut();
    a.job = None;
    a.capture = Some(0);
    a.page = Page::Shortcuts;
    a.desk.focus = true;
    h.step();
    assert!(h.state().capture.is_none());
}
#[test]
fn committed_export_survives_late_cancel() {
    let mut studio = Studio::new().unwrap();
    let (tx, rx) = mpsc::channel();
    tx.send(Ok(ResultKind::Saved("done.mp4".into()))).unwrap();
    studio.job = Some(Job {
        cancellable: true,
        rx,
        progress: Arc::new(AtomicU32::new(1)),
        cancel: Arc::new(AtomicBool::new(true)),
        total: 1,
        label: "Test",
    });
    studio.poll(&Context::default());
    assert_eq!(studio.note, "Saved done.mp4");
}
#[test]
fn record_camera_and_replay() {
    let _adapter = crate::gpu::test_adapter();
    let mut studio = Studio::new().unwrap();
    studio.countdown = false;
    studio.begin_take(false);
    studio.time = 9.;
    studio.scene.camera.view = [60., -10., 1.4];
    studio.record_view(false);
    studio.time = 34.;
    studio.record_view(true);
    studio.keep_take();
    assert!(studio.take.is_none());
    assert!(studio.scene.camera.replay);
    let saved = serde_json::to_vec(&studio.scene).unwrap();
    let s: Scene = serde_json::from_slice(&saved).unwrap();
    s.validate().unwrap();
    assert_eq!(s.camera.recorded(0.25), [60., -10., 1.4]);
    let mut r = Renderer::new().unwrap();
    let frame = r.draw(&s, 270).unwrap();
    assert!(frame == r.draw(&s, 270 + s.count()).unwrap());
    assert!(frame != r.draw(&Scene::default(), 270).unwrap());
}

#[test]
fn draft_discard_review_and_retime() {
    let mut a = Studio::new().unwrap();
    a.scene = export::load(std::path::Path::new("examples/Camera-Path.json")).unwrap();
    a.countdown = false;
    a.playing = false;
    a.time = a.scene.period() / 3.;
    let original = a.scene.clone();
    let start = a.time;
    for t in [0.4, 0.98] {
        a.begin_take(false);
        a.scene.camera.view[0] = 73.;
        a.advance_clock(a.scene.period() * t);
        a.record_view(false);
        a.discard_take();
        assert_eq!(a.scene, original);
        assert!(!a.playing);
        assert_eq!(a.time, start);
    }
    a.scene.width += 1;
    a.begin_take(false);
    assert!(a.take.is_none());
    a.scene.width -= 1;
    let before = a.scene.period();
    a.scene.speed *= 2.;
    a.retime(before);
    assert!((a.time / a.scene.period() - 1. / 3.).abs() < 1e-8);
    a.looping = false;
    a.seek_frame(a.scene.count() - 1);
    a.toggle_playback();
    assert_eq!(a.frame(), 0);
    a.advance_clock(1.25);
    assert_eq!(a.time, 1.25);
    for f in 0..a.scene.count() {
        a.seek_frame(f);
        assert_eq!(a.frame(), f);
    }
}
#[test]
fn failed_load_and_import_preserve_current_scene() {
    let ctx = Context::default();
    let mut a = Studio::new().unwrap();
    a.scene.twist = 33;
    a.request(&ctx, Action::Open("Cargo.toml".into()));
    assert!(a.confirm.is_some());
    a.confirm = None;
    a.open(&ctx, "Cargo.toml".into());
    let poll = |a: &mut Studio| {
        for _ in 0..200 {
            a.poll(&ctx);
            if a.job.is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("worker timeout")
    };
    poll(&mut a);
    assert!(a.error);
    assert_eq!(a.scene.twist, 33);
    assert!(a.dirty());
    a.pending = Some(Workflow::default());
    a.stamp = Some(a.stamp());
    a.opt.ignore = true;
    assert!(a.stamp.as_ref() != Some(&a.stamp()));
    a.import(&ctx, |_, _| Err("Failed comparison".into()));
    poll(&mut a);
    assert!(a.pending.is_some());
    assert!(a.stale_import());
    assert!(a.error);
}
#[test]
fn code_preview_matches_applied_scene_and_discards_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.rs"), "fn main(){go()} fn go(){}").unwrap();
    let mut app = Studio::new().unwrap();
    app.page = Page::Activity;
    app.preview_pixels = vec2(800., 450.);
    let original = app.preview_scene();
    app.stamp = Some(app.stamp());
    app.pending = Some(crate::activity::scan(dir.path()).unwrap());
    let preview = app.preview_scene();
    assert_eq!(preview.mode, Mode::Architectural);
    assert!(preview.live.dependencies);
    assert!(preview.visual.auto_frame);
    assert!(!original.visual.auto_frame);
    let mut manual = preview.clone();
    manual.visual.auto_frame = false;
    Studio::map_import(&mut manual, preview.workflow.clone(), true);
    assert!(!manual.visual.auto_frame);
    assert_ne!(preview.layout(0.).knots, original.layout(0.).knots);
    let project = app.pending.take().unwrap();
    assert_eq!(app.preview_scene(), original);
    app.apply_workflow(project);
    assert_eq!(app.preview_scene(), preview);
}
#[test]
fn pending_project_export_matches_visible_frame() {
    let _guard = crate::gpu::test_adapter();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("lib.rs"),
        "fn entry(){dispatch()} fn dispatch(){}",
    )
    .unwrap();
    let mut app = Studio::new().unwrap();
    app.scene.width = 640;
    app.scene.height = 360;
    app.scene.seconds = 1;
    app.scene.fps = 12;
    app.time = 0.5;
    app.playing = false;
    app.preview_pixels = vec2(320., 180.);
    app.page = Page::Activity;
    app.source_tab = 1;
    app.url = "https://github.com/demo/test".into();
    app.stamp = Some(app.stamp());
    app.pending = Some(crate::activity::scan(dir.path()).unwrap());
    let original = app.scene.clone();
    let snapshot = app.render_scene();
    assert_ne!(snapshot, original);
    assert_eq!(app.preview_scene(), snapshot);
    let mut r = Renderer::new().unwrap();
    let frame = app.frame();
    assert_ne!(frame, 0);
    let expected = r.draw_preview(&app.preview_scene(), frame).unwrap();
    assert_ne!(expected, r.draw_preview(&original, frame).unwrap());
    let path = dir.path().join("preview.png");
    export::still(&path, &snapshot, &mut r, frame, &AtomicBool::new(false)).unwrap();
    assert_eq!(image::open(path).unwrap().into_rgba8().as_raw(), &expected);
    if let Some(folder) = std::env::var_os("CT_EXPORT_CHECK") {
        let folder = PathBuf::from(folder);
        export::movie(
            &folder.join("pending.mp4"),
            &snapshot,
            &mut r,
            |_| true,
            &AtomicBool::new(false),
        )
        .unwrap();
        for i in 0..snapshot.count() {
            std::fs::write(
                folder.join(format!("preview-{i}.rgba")),
                r.draw_preview(&app.preview_scene(), i).unwrap(),
            )
            .unwrap();
        }
    }
    app.preview_pixels = vec2(160., 90.);
    for page in [Page::Activity, Page::Output, Page::Queue] {
        app.page = page;
        assert_eq!(app.render_scene(), snapshot);
        assert_eq!(app.preview_scene().width, 320);
        assert_eq!(app.preview_scene().workflow, snapshot.workflow);
    }
    app.url.push('2');
    assert!(app.stale_import());
    assert_eq!(app.render_scene(), snapshot);
    app.edit_import();
    assert_eq!(app.page, Page::Activity);
    assert_eq!(app.scene, original);
    app.url.pop();
    app.pending = None;
    assert_eq!(app.render_scene(), original);
    assert_eq!(app.scene, original);
}
#[test]
fn editing_a_preview_keeps_the_import_and_current_counts() {
    let _guard = crate::gpu::test_adapter();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("main.rs"),
        "fn main(){dispatch()} fn dispatch(){}",
    )
    .unwrap();
    let mut app = Studio::new().unwrap();
    app.page = Page::Activity;
    app.playing = false;
    app.time = 3.25;
    app.scene.twist = 17;
    let original = app.scene.clone();
    app.source_tab = 1;
    app.url = "https://github.com/demo/test".into();
    app.stamp = Some(app.stamp());
    app.pending = Some(crate::activity::scan(dir.path()).unwrap());
    let preview = app.render_scene();
    assert_ne!(preview.counts(), original.counts());
    let mut h = Harness::builder()
        .with_size(vec2(1320., 810.))
        .with_context_setup(theme)
        .with_accessibility_check(true)
        .build_ui_state(|ui, a: &mut Studio| a.paint(ui), app);
    h.run();
    h.get_by_label("Library").click();
    h.run();
    assert!(h.state().pending.is_some());
    assert_eq!(h.state().scene, original);
    h.get_by_label("Shape").click();
    h.run();
    assert_eq!(h.state().page, Page::Shape);
    assert!(h.state().pending.is_none());
    assert_eq!(h.state().scene, preview);
    assert_eq!(h.state().time, 3.25);
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(h.state().scene, original);
    h.get_by_label("Redo").click();
    h.run();
    assert_eq!(h.state().scene, preview);
    h.get_by_label("Size weave from project").click();
    h.run();
    assert!(!h.state().scene.auto_detail);
    assert_eq!(h.state().scene.counts(), preview.counts());
    h.get_by_label("Light").click();
    h.run();
    h.get_by_label("Violet Mint").click();
    h.run();
    let edited = h.state().scene.clone();
    assert_ne!(edited.palette, preview.palette);
    assert_eq!(edited.workflow, preview.workflow);
    for tab in ["Motion", "Output", "Activity", "Animate", "Shape"] {
        h.get_by_label(tab).click();
        h.run();
        assert_eq!(h.state().render_scene(), edited, "{tab}");
    }
    let file = dir.path().join("edited.json");
    export::save(&file, &edited).unwrap();
    assert_eq!(export::load(&file).unwrap(), edited);
}
#[test]
fn scaled_controls_and_camera_keys() {
    let _adapter = crate::gpu::test_adapter();
    for scale in [1., 1.5, 2.] {
        let mut studio = Studio::new().unwrap();
        studio.playing = false;
        studio.page = Page::Motion;
        studio.scene.auto_motion = 3.4;
        let mut h = Harness::builder()
            .with_size(vec2(1100., 740.))
            .with_pixels_per_point(scale)
            .with_context_setup(theme)
            .with_accessibility_check(true)
            .build_ui_state(|ui, a: &mut Studio| a.paint(ui), studio);
        h.run();
        for mute in [true, false] {
            h.get_by_label("Automate motion").click();
            h.run();
            assert_eq!(h.state().scene.mute_motion, mute);
            assert_eq!(h.state().scene.auto_motion, 3.4);
        }
        h.get_by_label("Camera view").click();
        h.run();
        h.get_by_label("Keyframes and easing").click();
        h.run();
        h.get_by_label("Add key at playhead").click();
        h.run();
        assert_eq!(h.state().scene.camera.path.len(), 1);
        h.get_by_label("Linear").click();
        h.run();
        assert_eq!(h.state().scene.camera.ease, crate::camera::Ease::Linear);
        h.get_by_label("Output").click();
        h.run();
        h.get_by_label("Render checks and estimates").scroll_to_me();
        h.run();
        h.get_by_label("Render checks and estimates").click();
        h.run();
        h.get_by_label("Compare ends");
        h.state_mut().confirm = Some(Action::Exit);
        h.run();
        h.get_by_label("Cancel").click();
        h.run();
        assert!(h.state().confirm.is_none());
        assert!(h.state().dirty());
    }
}
#[test]
fn stale_ide_and_wrong_origin_cannot_reload() {
    let mut a = Studio::new().unwrap();
    a.source_tab = 4;
    let stamp = a.stamp();
    a.opt.ignore = true;
    assert!(stamp != a.stamp());
    a.source_tab = 1;
    a.url = "https://github.com/sample/a".into();
    let git = a.stamp();
    a.opt.branch = "main".into();
    assert!(git.matches_origin(&a));
    a.url.push('b');
    assert!(!git.matches_origin(&a));
    a.source_tab = 0;
    a.local_path = Some("folder".into());
    assert!(!git.matches_origin(&a));
    let local = a.stamp();
    a.source_tab = 1;
    assert!(!local.matches_origin(&a));
}
#[test]
fn pending_fps_edit_protects_save_and_capture() {
    let mut a = Studio::new().unwrap();
    a.rate_error = Some("Invalid rate".into());
    assert!(a.dirty());
    a.begin_take(false);
    assert!(a.take.is_none());
    a.save_scene(&Context::default(), Some(Action::Exit));
    assert!(a.confirm.is_some() && a.job.is_none() && !a.committed_exit);
}
#[test]
fn picture_scene_can_load_while_the_editor_processes_input() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("picture.bmp");
    image::RgbImage::new(3840, 2160).save(&path).unwrap();
    let scene = Scene {
        picture: Some(crate::Picture::load(&path).unwrap()),
        background: crate::Background::Picture,
        ..Default::default()
    };
    let saved = tmp.path().join("scene.json");
    export::save(&saved, &scene).unwrap();
    let ctx = Context::default();
    let mut a = Studio::new().unwrap();
    a.open(&ctx, saved);
    assert!(a.job.is_some());
    assert!(a.scene.picture.is_none());
    a.seek_frame(17);
    assert_eq!(a.frame(), 17);
    let started = Instant::now();
    while a.job.is_some() {
        assert!(started.elapsed() < Duration::from_secs(30));
        a.poll(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(a.scene, scene);
    assert!(!a.dirty());
}
#[test]
fn inspector_scroll_left_edge() {
    let _adapter = crate::gpu::test_adapter();
    let mut h = Harness::builder()
        .with_size(vec2(380., 360.))
        .with_context_setup(theme)
        .wgpu()
        .build_ui_state(
            |ui, top: &mut f32| {
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(true, |ui| {
                            inspector_scroll(ui, Page::Shape, |ui| {
                                *top = ui.cursor().top();
                                for i in 0..45 {
                                    ui.label(format!("Setting {i}"));
                                }
                            })
                        });
                    });
            },
            0.,
        );
    h.run();
    let initial = *h.state();
    let start = pos2(13., 30.);
    h.hover_at(start);
    h.run();
    let pixels = h.render().unwrap();
    let at = |x: u32| pixels[(x, 30)][0];
    assert!(at(13) > at(9) && at(13) < 160 && at(13) > at(16));
    h.drag_at(start);
    h.step();
    let end = pos2(13., 170.);
    h.hover_at(end);
    h.run_steps(3);
    h.drop_at(end);
    h.run();
    assert!(*h.state() < initial - 100.);
    let click = pos2(13., 30.);
    h.hover_at(click);
    h.step();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.input_mut()
        .events
        .extend([button(click, true), button(click, false)]);
    h.run();
    assert!((*h.state() - initial).abs() < 1., "quick click");
    h.drag_at(start);
    h.step();
    h.input_mut()
        .events
        .extend([Event::PointerMoved(end), button(end, false)]);
    h.run();
    assert!(*h.state() < initial - 100., "fast release");
    let old = *h.state();
    h.event(Event::MouseWheel {
        source: MouseWheelSource::Unknown,
        phase: TouchPhase::Move,
        unit: MouseWheelUnit::Point,
        delta: vec2(0., 60.),
        modifiers: Modifiers::NONE,
    });
    h.run_steps(6);
    assert!(*h.state() > old, "wheel on thumb");
}
#[test]
fn split_workspace() {
    let _adapter = crate::gpu::test_adapter();
    let mut h = Harness::builder()
        .with_max_steps(10)
        .with_size(vec2(1920., 1080.))
        .with_theme(Theme::Dark)
        .with_context_setup(theme)
        .with_accessibility_check(true)
        .wgpu()
        .build_ui_state(|ui, a: &mut Studio| a.paint(ui), Studio::new().unwrap());
    h.run();
    assert!(h.state().window_title.contains("Untitled"));
    assert!(h.query_by_label_contains("Open scene").is_none());
    assert!(h.get_by_label("Shape").rect().right() < h.get_by_label("Play").rect().left());
    assert!(h.get_by_label("Motion").rect().left() > h.get_by_label("Play").rect().right());
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let mut png = png::Encoder::new(
            std::fs::File::create(PathBuf::from(dir).join("workspace.png")).unwrap(),
            1920,
            1080,
        );
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&h.render().unwrap())
            .unwrap();
    }
    h.get_by_label("File").click();
    h.run();
    h.get_by_label_contains("Open scene");
    h.get_by_label_contains("Save as");
    h.get_by_label_contains("Ctrl+I").click();
    h.run();
    assert_eq!(h.state().page, Page::Activity);
    h.get_by_label("Light").click();
    h.run();
    h.get_by_label("Animate").click();
    h.run();
    h.get_by_label("Colour sets");
    h.get_by_label("Motion director");
    h.get_by_label("Window").click();
    h.run();
    h.get_by_label("Use one inspector").click();
    h.run();
    assert!(h.state().prefs.single_inspector);
    assert!(h.get_by_label("Shape").rect().right() < h.get_by_label("Play").rect().left());
}
#[test]
fn compact_editor() {
    let _adapter = crate::gpu::test_adapter();
    let mut studio = Studio::new().unwrap();
    studio.playing = false;
    studio.page = Page::Activity;
    studio.source_tab = 2;
    studio.import_view = ImportView::Form;
    studio.text = "Long line of input\n".repeat(2500);
    let mut h = Harness::builder()
        .with_size(vec2(920., 595.))
        .with_theme(Theme::Dark)
        .with_context_setup(theme)
        .with_accessibility_check(true)
        .wgpu()
        .build_ui_state(|ui, a: &mut Studio| a.paint(ui), studio);
    h.run();
    h.get_by_label("Analyse text");
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let mut png = png::Encoder::new(
            std::fs::File::create(PathBuf::from(dir).join("compact.png")).unwrap(),
            920,
            595,
        );
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&h.render().unwrap())
            .unwrap();
    }
    h.get_by_label("Motion").click();
    h.run();
    h.get_by_label("Camera view").click();
    h.run();
    h.state_mut().scene.width = 1921;
    h.run();
    assert!(h.state().texture.is_some());
    h.get_by_label("Record camera").click();
    h.run();
    assert!(h.state().take.is_none());
}
#[test]
fn editor() {
    let _adapter = crate::gpu::test_adapter();
    let studio = Studio::new().unwrap();
    let mut h = Harness::builder()
        // Randomising the complete scene can require several asynchronous GPU passes.
        .with_max_steps(48)
        .with_size(vec2(1320., 810.))
        .with_theme(Theme::Dark)
        .with_context_setup(theme)
        .with_accessibility_check(true)
        .wgpu()
        .build_ui_state(|ui, app: &mut Studio| app.paint(ui), studio);
    h.run();
    assert_eq!(h.state().frame(), 0);
    assert!(h.state().texture.is_some());
    assert!(!h.state().playing);
    assert_eq!(h.state().cache.as_ref().unwrap().1, 0);
    let master = h.state().scene.clone();
    h.get_by_label("Random seed").click();
    h.run();
    let mut expected = master.clone();
    expected.seed = h.state().scene.seed;
    assert_ne!(expected.seed, master.seed);
    assert_eq!(expected, h.state().scene);
    h.get_by_label("Reset seed").click();
    h.run();
    assert_eq!(master, h.state().scene);
    h.get_by_label("Lock all").click();
    h.run();
    h.get_by_label("Randomise Filaments").click();
    h.run();
    let mut rolled = master.clone();
    rolled.filaments = h.state().scene.filaments;
    assert_ne!(master.filaments, rolled.filaments);
    assert_eq!(h.state().scene, rolled);
    assert!(h.state().prefs.locks.all_locked());
    h.get_by_label("Undo").focus();
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(h.state().scene, master);
    h.get_by_label("Redo").focus();
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(h.state().scene, rolled);
    h.get_by_label("Undo").click();
    h.run();
    h.get_by_label("Unlock Seed").click();
    h.run();
    h.get_by_label("Randomise all").click();
    h.run();
    let mut only_seed = master.clone();
    only_seed.seed = h.state().scene.seed;
    assert_ne!(only_seed.seed, master.seed);
    assert_eq!(h.state().scene, only_seed);
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(h.state().scene, master);
    h.get_by_label("Unlock all").click();
    h.run();
    h.get_by_label("Lock Filaments").click();
    h.run();
    h.get_by_label("Randomise all").click();
    h.run();
    let variation = h.state().scene.clone();
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let mut png = png::Encoder::new(
            std::fs::File::create(PathBuf::from(dir).join("variation.png")).unwrap(),
            1320,
            810,
        );
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&h.render().unwrap())
            .unwrap();
    }
    assert_eq!(variation.filaments, master.filaments);
    h.get_by_label("Unlock Filaments").click();
    h.run();
    assert_ne!(variation.seed, master.seed);
    assert_ne!(variation.knots, master.knots);
    assert_eq!(variation.palette[0], master.palette[0]);
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(h.state().scene, master);
    h.get_by_label("Redo").click();
    h.run();
    assert_eq!(h.state().scene, variation);
    h.get_by_label("Undo").click();
    h.run();
    h.get_by_label("Next frame").click();
    h.run();
    assert_eq!(h.state().frame(), 1);
    h.get_by_label("Previous frame").click();
    h.run();
    assert_eq!(h.state().frame(), 0);
    h.state_mut().preview_rate = 0.5;
    h.state_mut().toggle_playback();
    h.state_mut().advance_clock(2.);
    assert_eq!(h.state().time, 1.);
    h.state_mut().toggle_playback();
    h.state_mut().preview_rate = 1.;
    h.state_mut().time = 5.;
    h.get_by_label("Play").click();
    h.step();
    h.step();
    assert!(h.state().playing);
    h.get_by_label("Pause").click();
    h.run();
    let held = h.state().frame();
    assert!(held >= 150);
    h.step();
    assert_eq!(h.state().frame(), held);
    h.get_by_label("Play").click();
    h.step();
    h.step();
    h.get_by_label("Stop").click();
    h.run();
    assert!(!h.state().playing);
    assert_eq!(h.state().frame(), 0);
    h.state_mut().time = 5.;
    h.get_by_label("Restart").click();
    h.run();
    assert_eq!(h.state().frame(), 0);
    for (i, name) in [
        "Shape", "Light", "Activity", "Output", "Motion", "Animate", "Library", "Queue", "Find",
    ]
    .iter()
    .enumerate()
    {
        h.get_by_label(name).click();
        h.run();
        assert_eq!(h.state().page as usize, i);
        let im = h.render().unwrap();
        assert_eq!(im.dimensions(), (1320, 810));
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join(format!("tab{i}.png"))).unwrap(),
                1320,
                810,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header().unwrap().write_image_data(&im).unwrap();
        }
    }
    h.get_by_label("Light").click();
    h.run();
    h.get_by_label("Violet Mint").click();
    h.run();
    let violet = crate::palettes::builtins()[1].colours;
    assert_eq!(h.state().scene.palette, violet);
    for (button, expect) in [
        ("Undo colour", Scene::default().palette),
        ("Redo colour", violet),
        ("Next", crate::palettes::builtins()[2].colours),
        ("Prev", violet),
    ] {
        h.get_by_label(button).click();
        h.run();
        assert_eq!(h.state().scene.palette, expect);
    }
    for image in ["sets", "edit"] {
        if image == "edit" {
            h.get_by_label("Edit colours").click();
            h.run();
        }
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            let mut png = png::Encoder::new(
                std::fs::File::create(PathBuf::from(dir).join(format!("{image}.png"))).unwrap(),
                1320,
                810,
            );
            png.set_color(png::ColorType::Rgba);
            png.write_header()
                .unwrap()
                .write_image_data(&h.render().unwrap())
                .unwrap();
        }
    }
    h.query_all_by_value("#AB87FF").next().unwrap().click();
    h.run();
    h.input_mut()
        .events
        .push(egui::Event::Text("#DEFC9A".into()));
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(h.state().scene.palette[1], [222, 252, 154]);
    h.get_by_label("Undo colour").click();
    h.run();
    assert_eq!(h.state().scene.palette, violet);
    h.get_by_label("Restore colours").click();
    h.run();
    assert_eq!(h.state().scene.palette, Scene::default().palette);
    h.get_by_label("Activity").click();
    h.run();
    h.get_by_label("Connect an editor").click();
    h.run();
    h.get_by_label("Copy Neovim setup");
    h.get_by_label("Add IDE").click();
    h.run();
    h.get_by_label("Buffer via stdin").click();
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    for pane in ["Git repository or GitHub profile", "Paste text or code"] {
        h.get_by_label("All sources").click();
        h.run();
        h.get_by_label(pane).click();
        h.run();
    }
    h.get_by_label("All sources").click();
    h.run();
    h.get_by_label("Execution trace");
    h.state_mut()
        .apply_workflow(crate::activity::scan(std::path::Path::new("src")).unwrap());
    h.state_mut().scene.mode = Mode::Obsidian;
    h.run();
    let active_title = h.state().scene.workflow.title().to_owned();
    h.get_by_label("Change…").click();
    h.run();
    h.get_by_label("Project folder");
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(h.state().scene.workflow.title(), active_title);
    h.get_by_label("Choose what drives the visualisation")
        .click();
    h.run();
    h.get_by_label("Architectural").click();
    h.run();
    assert_eq!(h.state().scene.mode, Mode::Architectural);
    h.get_by_label("Analysis details").click();
    h.run();
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let mut png = png::Encoder::new(
            std::fs::File::create(PathBuf::from(dir).join("project.png")).unwrap(),
            1320,
            810,
        );
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&h.render().unwrap())
            .unwrap();
    }
    h.get_by_label("Light").click();
    h.run();
    h.get_by_label("Colour sets").click();
    h.run();
    h.get_by_label("Violet Mint").click();
    h.run();
    assert_eq!(h.state().scene.palette, violet);
    h.get_by_label("Reset").click();
    h.run();
    assert_eq!(h.state().scene.mode, Mode::Architectural);
    assert_eq!(h.state().scene.palette, Scene::default().palette);
    h.state_mut().countdown = false;
    h.get_by_label("Motion").click();
    h.run();
    h.get_by_label("Camera view").click();
    h.run();
    h.get_by_label("Automate camera").click();
    h.run();
    assert!(h.state().scene.camera.automate);
    h.get_by_label("Record camera").click();
    h.step();
    h.step();
    assert!(h.state().take.is_some());
    h.get_by_label("Stop and review").click();
    h.step();
    h.state_mut().playing = false;
    h.run();
    assert!(h.state().scene.camera.replay);
    h.get_by_label("Keep take").click();
    h.run();
    let before = h.state().scene.camera.clone();
    h.get_by_label("Shape").click();
    h.run();
    h.get_by_label("Angular").click();
    h.run();
    h.get_by_label("Reset").click();
    h.run();
    assert_eq!(h.state().scene.square, Scene::default().square);
    assert_eq!(h.state().scene.camera, before);
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(h.state().scene.square, 0.4);
    h.get_by_label("Redo").click();
    h.run();
    assert_eq!(h.state().scene.square, Scene::default().square);
    assert_eq!(h.state().scene.camera, before);
    h.get_by_label("Motion").click();
    h.run();
    h.get_by_label("Reset").click();
    h.run();
    assert_eq!(h.state().scene.camera, crate::camera::Camera::default());
    h.get_by_label("Shape").click();
    h.run();
    h.get_by_label("Angular").click();
    h.run();
    assert_eq!(h.state().scene.square, 0.4);
    h.get_by_label("Light").click();
    h.run();
    h.get_by_label("Transparent").click();
    h.run();
    assert_eq!(h.state().scene.background, crate::Background::Transparent);
    h.get_by_label("Export MOV");
    h.get_by_label("Solid").click();
    h.run();
    h.get_by_label("Export MP4");
    h.get_by_label("Output").click();
    h.run();
    h.get_by_label("16K").click();
    h.run();
    assert_eq!(h.state().scene.width, 15360);
    h.get_by_label("Reset").click();
    h.run();
    assert_eq!(h.state().scene.width, Scene::default().width);
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(h.state().scene.width, 15360);
    h.get_by_label("1080p").click();
    h.run();
    h.get_by_label("Loop").click();
    h.run();
    assert!(!h.state().looping);
    h.get_by_label("Activity").click();
    h.run();
    let trace =
        project::trace(std::path::Path::new("examples/sample-trace.json"), || false).unwrap();
    h.state_mut().stamp = Some(h.state().stamp());
    h.state_mut().pending = Some(trace);
    h.run();
    h.get_by_label("Use project").click();
    h.run();
    assert_eq!(h.state().scene.mode, Mode::Execution);
    h.get_by_label("Event inspector").click();
    h.run();
    assert!(h.state().inspect);
    h.get_by_label("Next event").click();
    h.run();
    assert_eq!(h.state().selected_event, 1);
    if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
        let mut png = png::Encoder::new(
            std::fs::File::create(PathBuf::from(dir).join("inspector.png")).unwrap(),
            1320,
            810,
        );
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&h.render().unwrap())
            .unwrap();
    }
    h.state_mut().cinema = true;
    h.step();
    assert!(h.query_by_label("Export MP4").is_none());
}

#[test]
fn suspended_import_discard_reissues_preview() {
    let _guard = crate::gpu::test_adapter();
    let mut app = Studio::new().unwrap();
    app.playing = false;
    app.desk.suspend = true;
    let ctx = Context::default();
    let render = |app: &mut Studio, focused: bool| {
        let _ = ctx.run_ui(
            RawInput {
                focused,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 270.))),
                ..Default::default()
            },
            |ui| app.preview(ui),
        );
    };
    render(&mut app, true);
    assert!(app.texture.is_some());
    app.stamp = Some(app.stamp());
    app.pending = Some(crate::activity::from_text("new project").unwrap());
    render(&mut app, false);
    assert!(app.texture.is_none() && app.cache.is_none());
    app.discard_import();
    render(&mut app, true);
    assert!(app.texture.is_some());
    app.page = Page::Library;
    app.desk.compare = true;
    app.pending = Some(crate::activity::from_text("a third project").unwrap());
    render(&mut app, true);
    assert!(app.displayed_frame(&app.render_scene()).is_some());
}
#[test]
fn pins_follow_edits_only_in_same_editor_document() {
    let source = |id: &str, code: &str| {
        let mut w = crate::activity::from_buffer(code, "buffer.rs").unwrap();
        Arc::make_mut(&mut w.profile).local.editor_document = Some(id.to_string());
        w
    };
    let mut s = Scene::default();
    let code = "fn main(){}\n";
    Studio::map_import(&mut s, source("a", code), false);
    assert_eq!(s.mode, Mode::Architectural);
    s.finish.labels.enabled = true;
    s.finish.labels.source = s.workflow.fingerprint;
    for function in [None, Some(0)] {
        s.finish.labels.pins.push(crate::finish::Pin {
            module: 0,
            function,
            caption: "Internal A".into(),
            detail: "Detail A".into(),
            side: 0,
            offset: 0.,
        });
    }
    Studio::map_import(&mut s, source("a", "\nfn main(){}\n"), true);
    assert_eq!(s.finish.labels.pins.len(), 2);
    Studio::map_import(&mut s, source("b", "\nfn main(){}\n"), true);
    assert!(s.finish.labels.pins.is_empty());
    assert_eq!(s.finish.labels.unresolved.len(), 2);
    s.validate().unwrap();
}

#[test]
fn custom_columns_and_output_actions() {
    let _adapter = crate::gpu::test_adapter();
    for width in [304, 408] {
        let mut app = Studio::new().unwrap();
        app.scene.visual.family = crate::visual::Family::Custom;
        app.scene.visual.harmonic[0] = -118.994;
        app.scene.visual.frequency[2] = -24;
        app.prefs.output = Some(session::OutputDefaults::capture(&Scene {
            width: 3840,
            height: 2160,
            ..Default::default()
        }));
        let mut h = Harness::builder()
            .with_size(vec2(width as f32, 1240.))
            .with_context_setup(theme)
            .with_accessibility_check(true)
            .wgpu()
            .build_ui_state(
                |ui, app: &mut Studio| {
                    ui.spacing_mut().button_padding = vec2(7., 5.);
                    ui.spacing_mut().item_spacing = vec2(7., 6.);
                    if app.page == Page::Output {
                        app.output(ui)
                    } else {
                        app.shape(ui)
                    }
                },
                app,
            );
        h.run();
        use egui_kittest::kittest::NodeT;
        let cell = |name: &str, role: Role| {
            h.query_all_by_label(name)
                .find(|n| n.accesskit_node().role() == role)
                .unwrap()
                .rect()
        };
        let expected = h.get_by_label("Lock Filaments").rect();
        for axis in ["X", "Y", "Z", "W"] {
            for name in ["Amplitude A", "Frequency", "Phase (°)", "Amplitude B"] {
                let name = format!("{axis} {name}");
                for role in [Role::Slider, Role::SpinButton] {
                    let reference = cell("Filaments", role);
                    let actual = cell(&name, role);
                    assert!(
                        (actual.left() - reference.left()).abs() < 1.
                            && (actual.right() - reference.right()).abs() < 1.,
                        "{width} {name}: {actual:?} vs {reference:?}"
                    );
                }
                let lock = h.get_by_label(&format!("Lock {name}")).rect();
                let dice = h.get_by_label(&format!("Randomise {name}")).rect();
                assert!(
                    (lock.left() - expected.left()).abs() < 1.
                        && dice.left() >= lock.right()
                        && dice.right() <= width as f32,
                    "{name} {lock:?} {dice:?} {expected:?}"
                );
            }
        }
        for page in [Page::Shape, Page::Output] {
            h.state_mut().page = page;
            h.run();
            if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
                let mut png = png::Encoder::new(
                    std::fs::File::create(PathBuf::from(dir).join(format!(
                        "{}-{width}.png",
                        if page == Page::Shape {
                            "shape"
                        } else {
                            "output"
                        }
                    )))
                    .unwrap(),
                    width,
                    1240,
                );
                png.set_color(png::ColorType::Rgba);
                png.write_header()
                    .unwrap()
                    .write_image_data(&h.render().unwrap())
                    .unwrap();
            }
        }
        let save = h.get_by_label("Save as default").rect();
        let clear = h.get_by_label("Clear defaults").rect();
        assert!(
            (save.center().y - clear.center().y).abs() < 2.,
            "{width} {save:?} {clear:?}"
        );
        h.get_by_label("Apply defaults").click();
        h.run();
        assert_eq!(h.state().scene.width, 3840);
        assert_eq!(h.state().scene.visual.harmonic[0], -118.994);
    }
}
