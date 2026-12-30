#![cfg_attr(windows, windows_subsystem = "windows")]
mod activity;
mod animate;
mod background;
mod batch;
mod brand;
mod bridge;
mod camera;
mod child_job;
mod cli;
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
use std::path::PathBuf;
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
    if let Err(e) = cli::run_cli(std::env::args().skip(1).collect()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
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
