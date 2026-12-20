#![cfg_attr(windows, windows_subsystem = "windows")]
mod activity;
mod animate;
mod background;
mod batch;
mod brand;
mod bridge;
mod camera;
mod child_job;
mod live;
mod locks;
mod visual;
use background::{Background, Fit, Picture};
mod export;
mod finish;
mod gpu;
mod ides;
mod mapping;
mod palettes;
mod project;
#[cfg(test)]
mod regressions;
mod scene;
mod structure;
mod studio;
use scene::Scene;
use std::path::{Path, PathBuf};
const USAGE: &str = concat!(
    "CodeThread ",
    env!("CARGO_PKG_VERSION"),
    "   •   Obsidian Weave\nRun without options for the editor.\n--scene FILE.json   --input PATH_OR_ZIP   --repo HTTPS_URL   --private   --trace JSON\n--open PATH   --project-file PATH (open parent folder in editor)   --editor-stdin FILENAME (source on stdin)\n--mode obsidian|architectural|execution|evolution   --manual-detail   --text STRING\n--list-palettes   --palette NAME\n--width N   --height N   --seconds N   --fps N   --seed N\n--filaments N   --sections N   --samples N   --cycles N   --crf N\n--save FILE.json   --png FILE.png   --png16 FILE.png   --exr FILE.exr   --family NAME   --pilot 0..1   --react 0..1   --ramp -0.95..0.95   --frame N   --mp4 FILE.mp4\n--background vignette|solid|#RRGGBB|transparent   --picture IMAGE   --fit cover|contain|stretch   --opacity 0..1\n--fps 1..1000 or 60000/1001   --speed 0.125..32   --auto-motion 0..4   --auto-cycles 1..16   --reverse\n--camera YAW,TILT,ZOOM   --camera-sweep DEGREES   --camera-tilt DEGREES   --camera-push 0..0.8   --camera-cycles N   --camera-turns N   --repeat 1..100\n--twist N   --drift N   --rotation XW,YZ,ZW   --spin N   --orbits XW,YZ,ZW   --swings XW,YZ,ZW   --straight 0..1   --square 0..1   --profile-square 0..1\n--fixed-weave   --branch NAME   --range TO|FROM..TO   --ignore   --include-vendor   --refresh CODE --open PATH\n--sequence NEW_FOLDER   --mov ALPHA.mov   --preflight   --check-loop\nExisting output files are protected."
);
fn main() {
    let first = std::env::args_os().nth(1);
    let resume = first.as_deref() == Some(std::ffi::OsStr::new("--resume-update"));
    if first.is_none()
        || resume
        || first.as_deref() == Some(std::ffi::OsStr::new("--open"))
        || first.as_deref() == Some(std::ffi::OsStr::new("--project-file"))
        || first.as_deref() == Some(std::ffi::OsStr::new("--editor-stdin"))
    {
        let marker = first.as_deref() == Some(std::ffi::OsStr::new("--project-file"));
        let input = std::env::args_os().nth(2).map(|path| {
            let path = PathBuf::from(path);
            let path = if marker {
                ides::marker(&path)
            } else {
                Ok(path)
            };
            (path, first.is_some_and(|v| v == "--editor-stdin"))
        });
        let token = if resume {
            std::env::args_os()
                .nth(2)
                .and_then(|s| s.into_string().ok())
        } else {
            None
        };
        if let Err(e) = studio::run(if resume { None } else { input }, token) {
            let _ = rfd::MessageDialog::new()
                .set_title("CodeThread")
                .set_description(e)
                .show();
        }
        return;
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn AttachConsole(pid: u32) -> i32;
        }
        unsafe {
            AttachConsole(u32::MAX);
        }
    }
    if let Err(e) = cli() {
        eprintln!("CodeThread: {e}");
        std::process::exit(1);
    }
}
fn data_path(name: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && dir.join("portable.flag").is_file()
    {
        return Some(dir.join("Data").join(name));
    }
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("CodeThread").join(name))
}
fn cli() -> Result<(), String> {
    run_cli(std::env::args().skip(1).collect())
}
fn run_cli(args: Vec<String>) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--refresh") {
        let [_, token, flag, path] = args.as_slice() else {
            return Err("Use --refresh CODE --open PATH or --editor-stdin NAME.".into());
        };
        let data = match flag.as_str() {
            "--editor-stdin" => Some(bridge::read(
                std::io::stdin(),
                &Default::default(),
                std::time::Duration::from_secs(15),
            )?),
            "--open" => None,
            _ => return Err("Invalid refresh type".into()),
        };
        return bridge::send(
            token,
            &bridge::Snapshot {
                path: path.clone(),
                data,
            },
        );
    }
    let mut scene_path = None;
    let mut frame = 0;
    let mut still = None;
    let mut png16 = None;
    let mut exr = None;
    let mut movie = None;
    let mut mov = false;
    let mut save = None;
    let mut check = false;
    let mut preflight = false;
    let mut sequence = None;
    enum Action<'a> {
        Reverse,
        Set(&'a String, &'a String),
    }
    let mut auth = false;
    let mut mode = None;
    let mut manual = false;
    let mut fixed = false;
    let mut opt = project::Options::default();
    let mut actions = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("Missing value for {arg}"))
        };
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--list-palettes" => {
                for item in palettes::library() {
                    println!("{}", item.name);
                }
                return Ok(());
            }
            "--scene" => {
                if scene_path.replace(Path::new(value()?)).is_some() {
                    return Err("Specify only one base scene.".into());
                }
            }
            "--private" => auth = true,
            "--ignore" => opt.ignore = true,
            "--include-vendor" => opt.include_vendor = true,
            "--branch" => opt.branch = value()?.clone(),
            "--range" => opt.range = value()?.clone(),
            "--manual-detail" => manual = true,
            "--preflight" => preflight = true,
            "--check-loop" => check = true,
            "--fixed-weave" => fixed = true,
            "--reverse" => actions.push(Action::Reverse),
            _ => actions.push(Action::Set(arg, value()?)),
        }
    }
    // Establish the base before applying every override, regardless of argument order.
    let mut s = scene_path
        .map(export::load)
        .transpose()?
        .unwrap_or_default();
    s.fixed_weave |= fixed;
    for action in actions {
        let (arg, v) = match action {
            Action::Reverse => {
                s.reverse = true;
                continue;
            }
            Action::Set(a, v) => (a, v),
        };
        let num = || v.parse::<u32>().map_err(|_| format!("Bad number {v}"));
        match arg.as_str() {
            "--input" if !v.starts_with("https://") => live::import_source(
                &mut s,
                activity::scan_options(Path::new(v), &opt, || false)?,
                false,
            ),
            "--input" | "--repo" => {
                live::import_source(&mut s, project::remote(v, auth, &opt, || false)?, false)
            }
            "--trace" => {
                s.finish.labels.clear();
                live::import_source(&mut s, project::trace(Path::new(v), || false)?, false);
            }
            "--mode" => {
                mode = Some(match v.to_ascii_lowercase().as_str() {
                    "obsidian" => mapping::Mode::Obsidian,
                    "architectural" => mapping::Mode::Architectural,
                    "execution" => mapping::Mode::Execution,
                    "evolution" => mapping::Mode::Evolution,
                    _ => return Err("Unknown mode".into()),
                })
            }
            "--text" => {
                s.finish.labels.clear();
                live::import_source(&mut s, activity::from_text(v)?, false);
            }
            "--palette" => {
                s.palette = palettes::library()
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case(v))
                    .ok_or("Unknown colour set. Use --list-palettes.")?
                    .colours
            }
            "--width" => s.width = num()?,
            "--height" => s.height = num()?,
            "--seed" => s.seed = num()?,
            "--seconds" => s.seconds = num()?,
            "--fps" => s.set_rate(v)?,
            "--sequence" => sequence = Some(PathBuf::from(v)),
            "--repeat" => s.repeats = num()?,
            "--auto-motion" => {
                s.mute_motion = false;
                s.auto_motion = v.parse().map_err(|_| "Bad automation strength")?;
            }
            "--auto-cycles" => s.auto_cycles = v.parse().map_err(|_| "Bad automation cycles")?,
            "--speed" => s.speed = v.parse().map_err(|_| "Bad speed")?,
            "--straight" => s.straight = v.parse().map_err(|_| "Bad straightness")?,
            "--square" => s.square = v.parse().map_err(|_| "Bad squareness")?,
            "--profile-square" => s.profile_square = v.parse().map_err(|_| "Bad cross section")?,
            "--twist" => s.twist = v.parse().map_err(|_| "Bad twist")?,
            "--drift" => s.motion = v.parse().map_err(|_| "Bad drift")?,
            "--camera-sweep" | "--camera-tilt" | "--camera-push" | "--camera-cycles"
            | "--camera-turns" => {
                s.camera.automate = true;
                match arg.as_str() {
                    "--camera-sweep" => s.camera.sweep = v.parse().map_err(|_| "Bad sweep")?,
                    "--camera-tilt" => s.camera.lift = v.parse().map_err(|_| "Bad tilt")?,
                    "--camera-push" => s.camera.push = v.parse().map_err(|_| "Bad zoom amount")?,
                    "--camera-cycles" => s.camera.cycles = num()?,
                    _ => s.camera.turns = v.parse().map_err(|_| "Bad camera turns")?,
                }
            }
            "--rotation" | "--camera" => {
                let triple = v
                    .split(',')
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "Use degrees separated by commas")?
                    .try_into()
                    .map_err(|_| "Expected three values")?;
                if arg == "--camera" {
                    s.camera.view = triple;
                    s.camera.replay = false;
                } else {
                    s.rotation = triple;
                }
            }
            "--spin" => s.spin = v.parse().map_err(|_| "Bad spin")?,
            "--orbits" | "--swings" => {
                let values = v
                    .split(',')
                    .map(str::parse::<i32>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "Use three comma-separated integers")?
                    .try_into()
                    .map_err(|_| "Expected three plane values")?;
                if arg == "--orbits" {
                    s.orbits = values
                } else {
                    s.swings = values
                }
            }
            "--frame" => frame = num()?,
            "--filaments" => {
                s.filaments = num()?;
                manual = true;
            }
            "--samples" => s.samples = num()?,
            "--sections" => {
                s.sections = num()?;
                manual = true;
            }
            "--cycles" => s.cycles = num()?,
            "--crf" => s.crf = num()?,
            "--exr" => exr = Some(PathBuf::from(v)),
            "--png16" => png16 = Some(PathBuf::from(v)),
            "--family" => {
                s.visual.family = visual::Family::ALL
                    .into_iter()
                    .find(|f| format!("{f:?}").eq_ignore_ascii_case(v))
                    .ok_or("Unknown geometry family")?
            }
            "--pilot" => s.animation.pilot = v.parse().map_err(|_| "Invalid pilot intensity")?,
            "--react" => s.animation.react = v.parse().map_err(|_| "Invalid pulse response")?,
            "--ramp" => s.animation.ramp = v.parse().map_err(|_| "Invalid speed ramp")?,
            "--png" => still = Some(PathBuf::from(v)),
            "--mov" | "--mp4" => {
                if movie.is_some() {
                    return Err("Specify one movie output per render.".into());
                }
                mov = arg == "--mov";
                movie = Some(PathBuf::from(v));
            }
            "--background" => {
                s.background = match v.to_lowercase().as_str() {
                    "transparent" => Background::Transparent,
                    "vignette" => Background::Vignette,
                    "solid" => Background::Solid,
                    _ => {
                        s.palette[0] = palettes::parse_colour(v)
                            .ok_or("Use #RRGGBB, solid, vignette or transparent")?;
                        Background::Solid
                    }
                };
                s.picture = None;
            }
            "--picture" => {
                s.picture = Some(Picture::load(Path::new(v))?);
                s.background = Background::Picture;
            }
            "--opacity" => s.picture_opacity = v.parse().map_err(|_| "Bad opacity")?,
            "--fit" => {
                s.fit = match v.as_str() {
                    "cover" => Fit::Cover,
                    "contain" => Fit::Contain,
                    "stretch" => Fit::Stretch,
                    _ => return Err("Use cover, contain or stretch".into()),
                }
            }
            "--save" => save = Some(PathBuf::from(v)),
            _ => return Err(format!("Unknown option {arg}. {USAGE}")),
        }
    }
    if let Some(m) = mode {
        s.mode = m;
    }
    if manual {
        s.auto_detail = false;
    }
    if movie.is_some() && mov != (s.background == Background::Transparent) {
        return Err("Use --mov for transparent video or --mp4 with an opaque background.".into());
    }
    s.validate()?;
    if movie.is_some() {
        s.video_ready()?;
    }
    if let Some(hint) = s.sampling_hint() {
        eprintln!("{hint}");
    }
    let p = &s.workflow.profile;
    let (sections, strands) = s.counts();
    println!(
        "{} | {} files, {} parsed, {} functions, {} resolved calls, {} commits, {} trace events | {} sections, {} filaments",
        s.mode.label(),
        s.workflow.files,
        p.parsed,
        p.functions.len(),
        p.edges.iter().map(|edge| edge.calls as u64).sum::<u64>(),
        p.commits.len(),
        p.recorded,
        sections,
        strands
    );
    if !p.history_note.is_empty() {
        println!("{}", p.history_note);
    }
    for (thread, [count, kept]) in p.coverage.iter().enumerate().take(64) {
        println!("Thread {} · {kept} / {count} events", thread + 1);
    }
    let cancel = &std::sync::atomic::AtomicBool::new(false);
    if let Some(p) = save {
        export::save(&p, &s)?;
    }
    if preflight {
        println!("{}", export::estimate(&s));
        println!("{}", export::preflight(&s, |_| true, cancel)?);
    }
    if png16.is_some()
        || exr.is_some()
        || still.is_some()
        || movie.is_some()
        || check
        || sequence.is_some()
    {
        let mut r = gpu::Renderer::for_adapter(&s.visual.gpu)?;
        if check {
            println!("{}", export::check_loop(&s, &mut r, cancel)?);
        }
        if let Some(path) = sequence {
            export::sequence(&path, &s, &mut r, |_| true, cancel)?;
        }
        if let Some(p) = png16 {
            batch::precision::render(&p, &s, &mut r, frame, cancel, false)?;
        }
        if let Some(p) = exr {
            batch::precision::render(&p, &s, &mut r, frame, cancel, true)?;
        }
        if let Some(p) = still {
            export::still(&p, &s, &mut r, frame, cancel)?;
        }
        if let Some(p) = movie {
            export::movie(
                &p,
                &s,
                &mut r,
                |i| {
                    if i.is_multiple_of(s.rate().round() as u32) {
                        println!("{i}/{}", s.total());
                    }
                    true
                },
                cancel,
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base_scene_precedes_overrides_in_any_order() {
        let root = tempfile::tempdir().unwrap();
        for reverse in [false, true] {
            let target = root.path().join(format!("{reverse}.json"));
            let mut args = vec!["--filaments", "107", "--scene", "Obsidian.json"];
            if reverse {
                args.rotate_left(2);
            }
            args.extend(["--save", target.to_str().unwrap()]);
            run_cli(args.into_iter().map(String::from).collect()).unwrap();
            let saved = export::load(&target).unwrap();
            assert_eq!(saved.filaments, 107);
            assert!(!saved.auto_detail);
        }
        for args in [
            ["--scene", "a", "--scene", "b"],
            ["--mp4", "a", "--mov", "b"],
        ] {
            assert!(
                run_cli(args.into_iter().map(String::from).collect())
                    .unwrap_err()
                    .contains("one")
            );
        }
    }
    #[test]
    fn reference_defaults() {
        let s = Scene::default();
        assert_eq!(s, export::load(Path::new("Obsidian.json")).unwrap());
        assert_eq!(
            (s.seed, s.count(), s.filaments, s.sections),
            (7389, 1080, 164, 12)
        );
        assert_eq!(s.phase(s.count()), s.phase(0));
        assert_ne!(s.phase(s.count() - 1), s.phase(0));
        assert!(s.validate().is_ok());
    }
    #[test]
    fn import_changes_activity() {
        let a = activity::from_text("fn f() { return 99; }").unwrap();
        let b = activity::from_text("if verify then retry retry save").unwrap();
        assert_ne!(a.weights, b.weights);
        assert_eq!(b.repeats, 1);
        assert_eq!(
            b,
            activity::from_text("if verify then retry retry save").unwrap()
        );
        assert!(activity::from_text("   ").is_err());
        assert!(activity::scan(Path::new("src")).unwrap().tokens > 500);
    }
    #[test]
    fn activity_repeats() {
        let w = activity::Workflow::default();
        let mut lanes = [false; 4];
        let mut back = false;
        for i in 0..1080 {
            let p = i as f32 / 1080.;
            let events = w.events(p, 4);
            assert!(!events.is_empty());
            for e in events {
                if (7.0..9.0).contains(&e.position) && !e.reverse {
                    lanes[e.lane] = true;
                }
                back |= e.reverse;
            }
        }
        assert_eq!(lanes, [true; 4]);
        assert!(back);
        for (a, b) in w.events(0., 4).iter().zip(w.events(1., 4)) {
            assert_eq!(a.position, b.position);
            assert_eq!(a.lane, b.lane);
        }
    }
    #[test]
    fn renderer() {
        let _adapter = crate::gpu::test_adapter();
        let mut gpu = gpu::Renderer::new().unwrap();
        let mut s = Scene {
            width: 656,
            height: 368,
            ..Scene::default()
        };
        let first = gpu.draw(&s, 0).unwrap();
        assert_eq!(first, gpu.draw(&s, s.count()).unwrap());
        assert_ne!(first, gpu.draw(&s, 1).unwrap());
        s.workflow = activity::from_text("if x > 7 then retry").unwrap();
        assert_ne!(first, gpu.draw(&s, 0).unwrap());
        s.height = 367;
        assert!(gpu.draw(&s, 0).is_err());
    }
}

#[cfg(test)]
mod project_tests;
