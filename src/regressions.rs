use crate::{
    activity,
    mapping::Mode,
    project::{self, Options},
    scene::Scene,
};
use std::{fs, path::Path};
use tempfile::tempdir;
fn git(root: &Path, args: &[&str]) {
    let out = crate::child_job::fixture_command("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=NUL",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
}
#[test]
fn scope_and_refs() {
    let tmp = tempdir().unwrap();
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    for p in [&a, &b] {
        fs::create_dir(p).unwrap();
        git(p, &["init", "-q", "-b", "main"]);
        fs::write(p.join("main.rs"), "fn main() {}").unwrap();
    }
    git(&a, &["add", "."]);
    git(&a, &["commit", "-qm", "first"]);
    git(&a, &["branch", "old"]);
    fs::write(a.join("other.rs"), "fn other(){}").unwrap();
    git(&a, &["add", "."]);
    git(&a, &["commit", "-qm", "second"]);
    let ws = tmp.path().join("demo.code-workspace");
    fs::write(&ws, r#"{"folders":[{"path":"a"},{"path":"b"}]}"#).unwrap();
    let w = activity::scan(&ws).unwrap();
    assert_ne!(w.profile.modules[0].key, w.profile.modules[2].key);
    assert_eq!(w.profile.commits[0].to, 0);
    assert_eq!(
        activity::scan(&a.join("main.rs"))
            .unwrap()
            .profile
            .commits
            .len(),
        1
    );
    git(&b, &["add", "."]);
    git(&b, &["commit", "-qm", "third"]);
    let w = activity::scan(&ws).unwrap();
    assert_eq!(w.profile.commits.len(), 3);
    assert!(w.profile.commits.iter().any(|v| v.to == 2));
    let mut opt = Options {
        branch: "old".into(),
        ..Default::default()
    };
    let old = activity::scan_options(&a, &opt, || false).unwrap();
    assert_eq!(old.files, 1);
    opt.branch.clear();
    opt.range = "old..main".into();
    let current = activity::scan_options(&a, &opt, || false).unwrap();
    assert_eq!(
        (
            current.files,
            current.profile.commits.len(),
            current.profile.commits[0].to
        ),
        (2, 1, 1)
    );
}
#[test]
fn stable_archive_and_ignores() {
    use std::io::Write;
    let tmp = tempdir().unwrap();
    let folder = tmp.path().join("folder");
    fs::create_dir_all(folder.join("sub")).unwrap();
    let path = tmp.path().join("archive.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, data) in [
        ("sub/hidden.rs", "fn ignored(){}"),
        ("src.rs", "fn hi(){}"),
        ("sub/.gitignore", "hidden.rs"),
        ("hide.txt", "ignore me"),
        (".gitignore", "*.txt"),
    ] {
        fs::write(folder.join(name), data).unwrap();
        z.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(data.as_bytes()).unwrap();
    }
    z.finish().unwrap();
    for ignore in [false, true] {
        let opt = Options {
            ignore,
            ..Default::default()
        };
        let local = activity::scan_options(&folder, &opt, || false).unwrap();
        let zip = activity::scan_options(&path, &opt, || false).unwrap();
        assert_eq!(local.files, if ignore { 1 } else { 2 });
        assert_eq!(local.fingerprint, zip.fingerprint);
        assert_eq!(local.profile, zip.profile);
    }
}
#[test]
fn scopes_languages() {
    let mut index = crate::structure::Index::default();
    index.add("test.py", "def main(): print('test')", 25);
    index.add("other.js", "function print() {}", 19);
    index.add("main.rs", "mod nested { fn unrelated(){} }", 31);
    index.add("unrelated.rs", "fn hi() {}", 10);
    assert!(index.finish().edges.is_empty());
}
#[test]
fn trace_stratification() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("t.json");
    let mut data = (0..20000)
        .map(|i| serde_json::json!({"ph":"i","ts":i,"tid":i%2,"name":if i%2==0{"a"}else{"b"}}))
        .collect::<Vec<_>>();
    data.push(serde_json::json!({"ph":"i","ts":500000,"tid":3,"name":"sparse"}));
    fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let p = project::trace(&path, || false).unwrap().profile;
    assert_eq!(p.trace.len(), 16384);
    assert_eq!(p.coverage[2], [1, 1]);
    assert!(p.coverage[1][1] > 8000 && p.coverage[0][1] > 8000);
    let last = p.trace.last().unwrap();
    assert!(last.start > 0.95 && last.start < 0.982);
    assert!(!serde_json::to_string(&p).unwrap().contains("sparse"));
}
#[test]
fn effective_budget() {
    let s = Scene {
        mode: Mode::Architectural,
        workflow: activity::from_buffer("fn main() {}", "input.rs").unwrap(),
        sections: 48,
        filaments: 1024,
        samples: 96,
        ..Default::default()
    };
    assert!(s.validate().is_ok());
    assert!(
        Scene {
            auto_detail: false,
            ..s
        }
        .validate()
        .is_err()
    );
}
#[test]
fn feedback_waits() {
    let mut w = activity::Workflow::default();
    assert!(!w.improved(1, 4));
    assert!(w.improved(2, 4));
    w.weights[7] = 4.;
    w.weights[8] = 4.;
    w.lanes[1] = 4.;
    assert!(!w.improved(1, 4));
}
#[test]
fn high_rate() {
    let mut s = Scene {
        width: 30720,
        height: 17280,
        seconds: 2,
        speed: 2.,
        repeats: 3,
        ..Default::default()
    };
    s.set_rate("60000/1001").unwrap();
    assert_eq!(s.total(), 180);
    assert!(s.validate().is_ok());
    assert!(s.set_rate("1/0").is_err());
    s.set_rate("1000").unwrap();
    assert_eq!(s.total(), 3000);
}
#[test]
fn backgrounds_and_seeds() {
    let _adapter = crate::gpu::test_adapter();
    use crate::{Background, gpu::Renderer};
    let mut r = Renderer::new().unwrap();
    let mut s = Scene {
        width: 640,
        height: 360,
        background: Background::Transparent,
        ..Default::default()
    };
    let raw = r.draw(&s, 0).unwrap();
    assert!(raw.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
    assert!(
        raw.as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 100 && p[3] < 255)
    );
    s.background = Background::Solid;
    s.palette[0] = [77, 0, 155];
    let solid = r.draw(&s, 0).unwrap();
    assert_eq!(&solid[..4], &[77, 0, 155, 255]);
    s.seed = 16777216;
    let one = r.draw(&s, 0).unwrap();
    s.seed += 1;
    assert_ne!(one, r.draw(&s, 0).unwrap());
}

#[test]
fn reverse_lane_and_picture() {
    let _adapter = crate::gpu::test_adapter();
    use crate::{Background, Picture, gpu::Renderer};
    let mut r = Renderer::new().unwrap();
    let mut scene = Scene {
        mode: Mode::Execution,
        width: 480,
        height: 270,
        workflow: project::trace(Path::new("examples/sample-trace.json"), || false).unwrap(),
        ..Default::default()
    };
    let p = std::sync::Arc::make_mut(&mut scene.workflow.profile);
    p.trace.truncate(1);
    p.trace[0].reverse = true;
    p.trace[0].lane = 0;
    p.trace[0].duration = 1.;
    let a = r.draw(&scene, 70).unwrap();
    std::sync::Arc::make_mut(&mut scene.workflow.profile).trace[0].lane = 2;
    assert!(a != r.draw(&scene, 70).unwrap());
    scene.background = Background::Picture;
    scene.picture = Some(Picture::load(Path::new("assets/CodeThread.png")).unwrap());
    let next: Scene = serde_json::from_slice(&serde_json::to_vec(&scene).unwrap()).unwrap();
    assert!(r.draw(&scene, 0).unwrap() == r.draw(&next, 0).unwrap());
}

#[test]
fn automated_motion_preserves_loop_and_precision() {
    let mut s = Scene {
        seconds: 3600,
        fps: 1000,
        speed: 0.125,
        orbits: [32; 3],
        spin: -128,
        ..Default::default()
    };
    assert_eq!(s.count(), 28_800_000);
    assert!(s.phase(s.count() - 1) < 1.);
    assert_ne!(
        s.movement(s.phase(1 << 24)),
        s.movement(s.phase((1 << 24) + 1))
    );
    let manual = s.movement(0.3);
    s.auto_motion = 4.;
    assert_ne!(manual, s.movement(0.3));
    s.auto_cycles = 16;
    s.orbits = [128, -128, 0];
    s.swings = [-128, 0, 128];
    s.twist = -64;
    s.speed = 32.;
    s.rotation = [720., -720., 360.];
    s.motion = 8.;
    s.validate().unwrap();
    let copy: Scene = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert_eq!(copy, s);
    assert_ne!(manual, s.movement(0.3));
    assert_eq!(s.movement(s.phase(0)), s.movement(s.phase(s.count())));
    assert_eq!(
        s.movement(s.phase(333)),
        s.movement(s.phase(s.count() + 333))
    );
    s.auto_motion = 4.1;
    assert!(s.validate().is_err());
}

#[test]
fn reject_overflowing_scene() {
    for field in [
        "scale", "thread", "volume", "facets", "energy", "exposure", "bloom", "split",
    ] {
        let json = format!(r#"{{"{}":1e100}}"#, field);
        if let Ok(s) = serde_json::from_str::<Scene>(&json) {
            assert!(s.validate().is_err());
        }
    }
    let mut scene = Scene::default();
    scene.knots[1][0] = f32::INFINITY;
    assert!(scene.validate().is_err());
}

#[test]
fn workflow_pulses_change_the_render_and_repeat_with_automation() {
    let _adapter = crate::gpu::test_adapter();
    let mut r = crate::gpu::Renderer::new().unwrap();
    let mut s = Scene {
        width: 480,
        height: 270,
        auto_motion: 1.25,
        auto_cycles: 2,
        ..Default::default()
    };
    let frame = 200;
    let lit = r.draw(&s, frame).unwrap();
    assert!(lit == r.draw(&s, frame + s.count()).unwrap());
    s.energy = 0.;
    let unlit = r.draw(&s, frame).unwrap();
    let brighter = lit.iter().zip(&unlit).filter(|(x, y)| x > y).count();
    assert!(brighter > 100);
    assert!(brighter < lit.len() / 2);
}

#[test]
fn accepted_documents_only() {
    use crate::export::{load, save};
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("test.json");
    for json in [
        "{}",
        r#"{"name":"package","version":1}"#,
        r#"{"traceEvents":[]}"#,
        r#"{"format":"CodeThread","version":10}"#,
    ] {
        fs::write(&path, json).unwrap();
        assert!(load(&path).is_err());
    }
    let mut s = load(Path::new("Obsidian.json")).unwrap();
    for item in fs::read_dir("examples").unwrap() {
        let file = item.unwrap().path();
        if file.extension().is_some_and(|e| e == "json") && !file.ends_with("sample-trace.json") {
            let old = load(&file).unwrap();
            if file.ends_with("CodeThread-source.json") {
                assert!(old.workflow.files > 0);
                assert!(old.workflow.profile.local.included.is_empty());
            }
        }
    }
    s.auto_motion = 2.7;
    s.mute_motion = true;
    s.reverse = true;
    s.auto_cycles = 3;
    let path = tmp.path().join("new.json");
    save(&path, &s).unwrap();
    assert!(save(&path, &Scene::default()).is_err());
    let mut loaded = load(&path).unwrap();
    assert_eq!(loaded, s);
    s.mute_motion = false;
    loaded.mute_motion = false;
    assert_eq!(loaded.movement(0.23), s.movement(0.23));
}
#[test]
fn relative_dotted_import_and_self_return() {
    let mut index = crate::structure::Index::default();
    for (file, text) in [
        ("a.js", "import x from './name.test';"),
        ("name.test.js", "export default 1;"),
        ("x/name.test.js", "export default 2;"),
        ("x/a.js", "import x from './name.test';"),
        ("z/b.js", "import x from './name.test';"),
        ("z/i.ts", "import x from './lib';"),
        ("z/lib/index.ts", "export default 1;"),
    ] {
        index.add(file, text, text.len() as u64);
    }
    let mut p = index.finish();
    let imports = p
        .edges
        .iter()
        .filter(|e| e.imports != 0)
        .map(|e| (e.from, e.to))
        .collect::<Vec<_>>();
    assert_eq!(imports, vec![(0, 1), (3, 2), (5, 6)]);
    p.modules[0].recursive = 1;
    let mut s = Scene {
        mode: Mode::Architectural,
        ..Default::default()
    };
    s.workflow.profile = p.into();
    let events = s.traffic(0.11);
    assert!(
        events
            .iter()
            .any(|e| e.reverse && e.source == 0 && e.target == 0)
    );
}
#[test]
fn ignored_deletion_cannot_reverse_git_activity() {
    let tmp = tempdir().unwrap();
    let p = tmp.path();
    git(p, &["init", "-q"]);
    fs::write(p.join("main.rs"), "fn main() {}\n").unwrap();
    fs::write(p.join("skip.rs"), "// remove\n".repeat(100)).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-qm", "base"]);
    fs::write(p.join("main.rs"), "fn main() {}\nfn added() {}\n").unwrap();
    fs::write(p.join("skip.rs"), "// removed\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-qm", "change"]);
    fs::write(p.join(".gitignore"), "skip.rs\n").unwrap();
    let w = activity::scan_options(
        p,
        &Options {
            ignore: true,
            ..Default::default()
        },
        || false,
    )
    .unwrap();
    assert_eq!(w.profile.commits.len(), 2);
    assert!(!w.profile.commits[1].reverse);
}
#[test]
fn timing_aliases_and_extreme_aspects() {
    let mut s = Scene {
        seconds: 1,
        speed: 32.,
        ..Default::default()
    };
    assert_eq!(s.count(), 1);
    assert!(s.video_ready().is_err());
    s.validate().unwrap();
    s.speed = 1.;
    s.twist = 64;
    s.sections = 3;
    s.samples = 24;
    assert!(s.sampling_hint().is_some());
    s.samples = 44;
    assert!(s.sampling_hint().is_none());
    s.spin = 15;
    assert!(s.sampling_hint().is_some());
    s.spin = 1;
    s.camera.automate = true;
    s.camera.turns = 15;
    assert!(s.sampling_hint().is_some());
    for (w, h) in [(4096, 64), (64, 4096), (32768, 64)] {
        s.width = w;
        s.height = h;
        for limit in [640, 1280, 1920] {
            let small = s.preview(limit);
            let short = small.width.min(small.height) as f64;
            assert!((short - 64. * limit as f64 / w.max(h) as f64).abs() <= 0.5);
        }
    }
}
#[test]
fn only_actual_retry_lane_marked() {
    let s = Scene::default();
    let events = s.traffic(s.phase(309) as f32);
    assert_eq!(
        events
            .iter()
            .filter(|e| e.status.contains("retry scheduled"))
            .map(|e| e.lane)
            .collect::<Vec<_>>(),
        vec![1]
    );
}
#[test]
fn both_brief_events_illuminate_forward_and_reverse() {
    let _adapter = crate::gpu::test_adapter();
    use crate::{gpu::Renderer, mapping::locate};
    let mut s = Scene {
        mode: Mode::Execution,
        width: 640,
        height: 360,
        seconds: 1,
        ..Default::default()
    };
    s.workflow = project::trace(Path::new("examples/sample-trace.json"), || false).unwrap();
    let p = std::sync::Arc::make_mut(&mut s.workflow.profile);
    p.trace.truncate(2);
    assert_eq!(p.trace.len(), 2);
    for (i, x) in p.trace.iter_mut().enumerate() {
        x.duration = 0.0001;
        x.start = 0.019 + 0.5 * i as f32;
    }
    let mut r = Renderer::new().unwrap();
    for rate in [24, 30, 60] {
        s.fps = rate;
        for reverse in [true, false] {
            s.reverse = reverse;
            for (i, x) in s.workflow.profile.trace.iter().enumerate() {
                let f = locate(x, &s);
                let events = s.traffic(s.phase(f) as f32);
                assert!(events.iter().any(|e| e.source == i && e.strength > 0.));
                if !reverse {
                    let mut muted = s.clone();
                    std::sync::Arc::make_mut(&mut muted.workflow.profile).trace[i].strength = 0.;
                    assert!(r.draw(&s, f).unwrap() != r.draw(&muted, f).unwrap());
                }
            }
        }
    }
}

#[test]
fn verification_is_relative_to_the_launch() {
    let s = Scene::default();
    let mut wrapped = false;
    for f in 0..s.count() {
        for e in s.traffic(s.phase(f) as f32) {
            if e.source == 0 {
                assert_eq!(e.status, "In progress", "frame {f}");
            }
            if e.source == 10 || e.source == 11 {
                assert_eq!(e.status, "Verified", "frame {f}");
                wrapped |= f < s.count() / s.cycles;
            }
        }
    }
    assert!(wrapped);
}
#[test]
fn exclusion_count_survives_scene_save_without_paths() {
    let d = tempdir().unwrap();
    fs::create_dir(d.path().join("node_modules")).unwrap();
    fs::write(d.path().join("hello.rs"), "fn main() {}").unwrap();
    let scene = Scene {
        workflow: activity::scan(d.path()).unwrap(),
        ..Default::default()
    };
    let saved = d.path().join("scene.json");
    crate::export::save(&saved, &scene).unwrap();
    let loaded = crate::export::load(&saved).unwrap();
    assert_eq!(loaded.workflow.profile.excluded_entries, Some(1));
    assert!(loaded.workflow.profile.local.excluded.is_empty());
}

#[test]
fn only_source_drives_the_project_weave() {
    let dir = tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("README.md"), "fn fake() {}").unwrap();
    assert!(activity::scan(d).is_err());
    fs::write(d.join("main.rs"), "fn main(){worker()}").unwrap();
    fs::write(d.join("lib.rs"), "fn worker(){}").unwrap();
    let scan = || {
        let mut s = Scene::default();
        crate::live::apply(&mut s, activity::scan(d).unwrap());
        s
    };
    let a = scan();
    for file in [
        "README.md",
        "config.json",
        "LICENSE",
        "Cargo.lock",
        "test.min.js",
        "lib.generated.cs",
        "banner.svg",
        ".gitignore",
        "notes.txt",
        "data.csv",
    ] {
        fs::write(d.join(file), "unrelated content").unwrap();
    }
    let b = scan();
    assert_eq!(b.workflow.files, 2);
    assert_eq!(a.workflow.fingerprint, b.workflow.fingerprint);
    assert_eq!(a.layout(0.).knots, b.layout(0.).knots);
    assert_eq!(a.workflow.profile.links.len(), 1);
    fs::write(d.join("main.rs"), "fn main(){absent()}").unwrap();
    let c = scan();
    assert!(c.workflow.profile.links.is_empty());
    assert_ne!(a.layout(0.).knots, c.layout(0.).knots);
    assert!(c.traffic(0.1).iter().all(|e| e.source == e.target));
    assert_eq!(c.layout(0.).knots, c.layout(1.).knots);
}
#[test]
fn separate_repositories_cannot_supply_missing_functions() {
    let mut index = crate::structure::Index::default();
    index.isolate_repositories = true;
    index.add("root-1/main.rs", "fn main(){run()}", 16);
    index.add("root-2/lib.rs", "fn run(){}", 10);
    index.add("root-2/main.rs", "fn main(){run()}", 16);
    let p = index.finish();
    assert_eq!(p.edges.len(), 1);
    assert_eq!((p.edges[0].from, p.edges[0].to), (2, 1));
}
