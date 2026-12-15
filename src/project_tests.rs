use crate::{activity, mapping::Mode, project, scene::Scene, structure::Index};
use std::fs;
use tempfile::tempdir;

#[test]
fn eleven_grammars() {
    for (filename, text) in [
        ("a.lua", "local function main() run() end"),
        ("a.rs", "fn main(){ run(); }"),
        ("a.js", "function main(){run()}"),
        ("a.ts", "function main(): void {run()}"),
        ("a.tsx", "function main(){return run()}"),
        ("a.py", "def main():\n    run()\n"),
        ("a.go", "package main\nfunc main(){run()}\n"),
        ("A.java", "class A { void main(){run();} }"),
        ("A.cs", "class A { void Main(){run();} }"),
        ("a.c", "void main(){run();}"),
        ("a.cpp", "int main(){return run();}"),
    ] {
        let w = activity::from_buffer(text, filename).unwrap();
        assert_eq!(w.profile.parsed, 1, "{filename}");
        assert_eq!(w.profile.partial, 0, "{filename}");
        let m = &w.profile.modules[0];
        assert_eq!((m.functions, m.entries, m.calls), (1, 1, 1), "{filename}");
    }
}

#[test]
fn editor_buffer_parse_limit() {
    let text = format!("fn main() {{}}{}", " ".repeat(4 * 1024 * 1024));
    let w = activity::from_buffer(&text, "buffer.rs").unwrap();
    assert_eq!((w.profile.parsed, w.profile.partial), (0, 1));
    assert_eq!(w.profile.modules[0].bytes, text.len() as u64);
    assert_eq!(w.tokens, 2);
}

#[test]
fn selected_branch_endpoints() {
    let mut opt = project::Options {
        branch: "révision/改".into(),
        ..Default::default()
    };
    for (range, end, history) in [
        ("", "révision/改", "révision/改"),
        ("HEAD~1..HEAD", "révision/改", "révision/改~1..révision/改"),
        (
            "HEAD^..HEAD~1",
            "révision/改~1",
            "révision/改^..révision/改~1",
        ),
        ("HEAD-fix..abc123", "abc123", "HEAD-fix..abc123"),
        ("abc123", "abc123", "abc123"),
    ] {
        opt.range = range.into();
        assert_eq!(opt.revision().unwrap(), (end.into(), history.into()));
    }
    for range in ["--all", "HEAD..-a", "..HEAD", "abc..", "a..b..c", "a b"] {
        opt.range = range.into();
        assert!(opt.revision().is_err(), "{range}");
    }
}

#[test]
fn project_links_and_recursion() {
    let mut index = Index::default();
    index.add(
        "entry.py",
        "from lib import work\ndef main():\n    work()\n",
        42,
    );
    index.add("lib.py","class Queue:\n    pass\ndef work():\n    if True:\n        next_step()\ndef next_step():\n    work()\n",96);
    let p = index.finish();
    assert!(
        p.edges
            .iter()
            .any(|e| e.from == 0 && e.to == 1 && e.calls == 1 && e.imports == 1)
    );
    assert_eq!(p.functions.len(), 3);
    assert_eq!(p.modules[1].recursive, 2);
    assert_eq!(p.modules[1].classes, 1);
    assert_eq!(p.modules[1].branches, 1);
    assert_eq!(p.links.len(), 3);
    p.validate().unwrap();
    let mut index = Index::default();
    index.add("a.rs", "fn main() { foo(); }", 20);
    index.add("b.rs", "fn foo() {}", 11);
    index.add("c.rs", "fn foo() {}", 11);
    assert!(index.finish().links.is_empty());
}

#[test]
fn workspace_projects() {
    let root = tempdir().unwrap();
    let d = root.path();
    for name in ["first", "second"] {
        fs::create_dir(d.join(name)).unwrap();
        fs::write(d.join(name).join("p.csproj"), "<Project/>").unwrap();
        fs::write(d.join(name).join("p.cs"), "class A { void Main(){} }").unwrap();
    }
    for (name, data) in [
        (
            "mixed.code-workspace",
            "{// saved workspace\n \"folders\": [{\"path\":\"first\"},{\"path\":\"second\"},],}",
        ),
        (
            "all.sln",
            "Project(\"{type}\") = \"One\", \"first\\p.csproj\", \"{id}\"\nProject(\"{type}\") = \"Two\", \"second\\p.csproj\", \"{id}\"",
        ),
        (
            "all.slnx",
            "<Solution><Project Path=\"first/p.csproj\"/><Project Path=\"second/p.csproj\"/></Solution>",
        ),
    ] {
        fs::write(d.join(name), data).unwrap();
        let w = activity::scan(&d.join(name)).unwrap();
        assert_eq!((w.files, w.profile.parsed), (2, 2), "{name}");
    }
    assert_eq!(activity::scan(&d.join("first/p.csproj")).unwrap().files, 1);
}

#[test]
fn hosts_and_auth() {
    for url in [
        "https://github.com/dev/app",
        "https://gitlab.com/org/team/app.git",
        "https://bitbucket.org/org/app/",
    ] {
        assert!(project::checked_url(url).unwrap().ends_with(".git"));
    }
    for url in [
        "http://github.com/org/app",
        "https://secret@github.com/org/repo",
        "https://github.com/org/app?key=secret",
        "file:///path",
        "https://example.com/org/app",
        "--upload-pack=something",
    ] {
        assert!(project::checked_url(url).is_err());
    }
}

#[test]
fn traces_and_replay() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("trace.json");
    fs::write(&path,r#"{"traceEvents":[{"name":"a","ph":"B","ts":100,"tid":7},{"name":"b","ph":"X","ts":125,"dur":20,"tid":8},{"ph":"E","ts":200,"tid":7},{"name":"i","ph":"i","ts":150,"tid":7}]}"#).unwrap();
    let w = project::trace(&path, || false).unwrap();
    assert_eq!((w.profile.threads, w.profile.recorded), (2, 3));
    assert_eq!(w.profile.trace[1].start, 0.25);
    assert_eq!(w.profile.trace[1].duration, 0.2);
    let pulses = &w.profile.trace;
    assert_eq!(pulses[1].from, pulses[1].to);
    assert_eq!(pulses[2].from, pulses[0].to);
    let scene = Scene {
        workflow: w,
        mode: Mode::Execution,
        ..Scene::default()
    };
    assert_eq!(scene.traffic(0.35).len(), 2);
    let saved = dir.path().join("saved.json");
    crate::export::save(&saved, &scene).unwrap();
    assert_eq!(scene, crate::export::load(&saved).unwrap());
    assert!(Mode::Evolution.reason(&scene.workflow.profile).is_some());
    assert!(project::trace(&path, || true).is_err());
}

#[test]
fn zip_is_streamed() {
    use std::io::Write;
    let dir = tempdir().unwrap();
    let path = dir.path().join("project.zip");
    let mut z = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for item in ["src/main.rs", "node_modules/skip.rs", "../escape.rs"] {
        z.start_file(item, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"fn main() { main(); }").unwrap();
    }
    z.finish().unwrap();
    let w = activity::scan(&path).unwrap();
    assert_eq!(w.profile.parsed, 1);
    assert_eq!(w.profile.modules[0].recursive, 1);
    assert!(!dir.path().join("escape.rs").exists());
}

#[test]
fn ignored_directories_cannot_be_reopened_by_descendants() {
    use std::io::Write;
    let tmp = tempdir().unwrap();
    let folder = tmp.path().join("folder");
    let archive = tmp.path().join("fixture.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
    for (name, content) in [
        ("skip/private.rs", "fn excluded() {}"),
        ("skip/.gitignore", "{foo"),
        ("hidden/private.rs", "fn excluded() {}"),
        ("allowed/keep.rs", "fn included() {}"),
        ("allowed/skip.rs", "fn excluded() {}"),
        ("nested/.gitignore", "!keep.rs"),
        ("nested/keep.rs", "fn included() {}"),
        ("nested/skip.rs", "fn excluded() {}"),
        (
            ".gitignore",
            "skip/\nhidden/\n!hidden/private.rs\nallowed/*\n!allowed/keep.rs\nnested/*.rs",
        ),
    ] {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let opt = project::Options {
        ignore: true,
        ..Default::default()
    };
    assert!(
        activity::scan_options(
            &archive,
            &project::Options {
                branch: "main".into(),
                ..Default::default()
            },
            || false
        )
        .is_err()
    );
    for input in [&folder, &archive] {
        let w = activity::scan_options(input, &opt, || false).unwrap();
        let files: Vec<_> = w
            .profile
            .local
            .included
            .iter()
            .map(String::as_str)
            .filter(|p| p.ends_with(".rs"))
            .collect();
        assert_eq!(files, ["allowed/keep.rs", "nested/keep.rs"]);
    }
}

#[test]
fn git_history() {
    let folder = tempdir().unwrap();
    let d = folder.path();
    let git = |args: &[&str]| {
        let status = crate::child_job::fixture_command("git")
            .current_dir(d)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=NUL",
                "-c",
                "core.autocrlf=false",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success())
    };
    git(&["init", "-q"]);
    for src in ["fn main() {}\nfn b(){}\n", "fn main() {}\n"] {
        fs::write(d.join("main.rs"), src).unwrap();
        git(&["add", "main.rs"]);
        git(&["commit", "-q", "-m", "test"]);
    }
    let w = activity::scan(d).unwrap();
    assert_eq!(w.profile.commits.len(), 2, "{}", w.profile.history_note);
    assert!(w.profile.commits[1].reverse);
    let s = Scene {
        mode: Mode::Evolution,
        workflow: w,
        ..Scene::default()
    };
    assert_ne!(s.layout(0.2).knots, s.layout(0.7).knots);

    git(&["branch", "révision"]);
    fs::write(d.join("later.rs"), "fn later(){}").unwrap();
    git(&["add", "later.rs"]);
    git(&["commit", "-q", "-m", "unrelated"]);
    let opt = project::Options {
        branch: "révision".into(),
        range: "HEAD~1..HEAD".into(),
        ..Default::default()
    };
    let earlier = activity::scan_options(d, &opt, || false).unwrap();
    assert_eq!(earlier.files, 1);
    assert_eq!(earlier.profile.commits.len(), 1);
    assert!(earlier.profile.commits[0].reverse);
}
