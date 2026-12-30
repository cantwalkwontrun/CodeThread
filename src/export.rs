use crate::{gpu::Renderer, scene::Scene};
use std::{
    fs::File,
    io::{Read, Seek, Write},
    path::Path,
    process::{ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err("Export cancelled".into())
    } else {
        Ok(())
    }
}

pub(crate) fn destination(path: &Path) -> Result<&Path, String> {
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("File exists. Choose a new filename.".into());
    }
    Ok(path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new(".")))
}

// Stage next to the destination so a completed file can be committed in one
// no-overwrite operation. A failed encoder or cancelled write leaves no PNG.
pub(crate) fn write_new(
    path: &Path,
    write: impl FnOnce(&mut File) -> Result<(), String>,
) -> Result<(), String> {
    let mut tmp = tempfile::NamedTempFile::new_in(destination(path)?).map_err(|e| e.to_string())?;
    write(tmp.as_file_mut())?;
    tmp.into_temp_path()
        .persist_noclobber(path)
        .map_err(|e| e.error.to_string())
}

pub fn save(path: &Path, s: &Scene) -> Result<(), String> {
    save_with(path, s, |_| Ok(()))
}

pub(crate) fn save_with(
    path: &Path,
    s: &Scene,
    mut observe: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> Result<(), String> {
    struct Tee<'a, F>(&'a mut File, F);
    impl<F: FnMut(&[u8]) -> std::io::Result<()>> Write for Tee<'_, F> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            (self.1)(buf)?;
            self.0.write_all(buf)?;
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.0.flush()
        }
    }
    s.validate()?;
    s.workflow.profile.validate()?;
    #[derive(serde::Serialize)]
    struct Document<'a> {
        format: &'static str,
        version: u32,
        #[serde(flatten)]
        scene: &'a Scene,
    }
    write_new(path, |out| {
        let mut buf = std::io::BufWriter::new(Tee(out, &mut observe));
        serde_json::to_writer_pretty(
            &mut buf,
            &Document {
                format: "CodeThread",
                version: if s.finish.fx.bypassed.iter().any(|v| *v > 0.) {
                    5
                } else if s.finish.fx.foundation.iter().any(|v| *v > 0.) {
                    4
                } else if s.finish.fx.weights.iter().any(|w| *w > 0.)
                    || s.finish.fx.overrides != 0
                    || s.finish.fx.levels[7..].iter().any(|v| *v > 0.)
                    || s.animation.tracks.iter().any(|t| t.channel >= 152)
                {
                    3
                } else if s.finish.is_default() && s.workflow.edited_weights == 0 {
                    1
                } else {
                    2
                },
                scene: s,
            },
        )
        .map_err(|e| e.to_string())?;
        buf.flush().map_err(|e| e.to_string())
    })
}
#[test]
fn bypassed_stack_requires_new_scene_reader() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bypass.json");
    let mut scene = Scene::default();
    scene.finish.fx.set_weight(5, 0.6);
    scene.finish.fx.toggle_bypass(5);
    save(&path, &scene).unwrap();
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(file["version"], 5);
    assert_eq!(load(&path).unwrap().finish.fx.bypassed[5], 0.6);
}

pub fn load(path: &Path) -> Result<Scene, String> {
    load_reader(File::open(path).map_err(|e| e.to_string())?)
}
pub(crate) fn load_reader(input: impl Read + Seek) -> Result<Scene, String> {
    use serde::Deserializer as _;
    use serde::de::{Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor};
    const TRACE: &str = "This looks like an execution trace. Use Import → Trace.";
    // Inspect only the top-level keys. A trace may contain millions of nested
    // events, and even a genuine scene may carry a large embedded image.
    struct Header;
    impl<'de> Visitor<'de> for Header {
        type Value = ();
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a CodeThread scene")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<(), A::Error> {
            Err(A::Error::custom(TRACE))
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            let mut format = None;
            let mut version = None;
            let needed = [
                "width",
                "height",
                "filaments",
                "knots",
                "palette",
                "samples",
                "sections",
            ];
            let mut missing = [true; 7];
            while let Some(key) = map.next_key::<String>()? {
                match key.as_str() {
                    "traceEvents" => return Err(A::Error::custom(TRACE)),
                    "format" if format.is_none() => format = Some(map.next_value::<String>()?),
                    "version" if version.is_none() => version = Some(map.next_value::<u32>()?),
                    "format" | "version" => {
                        return Err(A::Error::custom("Duplicate scene header."));
                    }
                    _ => {
                        if let Some(i) = needed.iter().position(|&field| field == key) {
                            missing[i] = false;
                        }
                        map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            if !matches!(
                (format.as_deref(), version),
                (None, None) | (Some("CodeThread"), Some(1..=5))
            ) {
                return Err(A::Error::custom("Unrecognised scene format or version."));
            }
            if missing.contains(&true) {
                return Err(A::Error::custom(
                    "Choose a CodeThread scene. Use Import for source files or traces.",
                ));
            }
            Ok(())
        }
    }
    let mut input = std::io::BufReader::new(input);
    serde_json::Deserializer::from_reader(&mut input)
        .deserialize_any(Header)
        .map_err(|e| e.to_string())?;
    input.rewind().map_err(|e| e.to_string())?;
    let s: Scene = serde_json::from_reader(input).map_err(|e| e.to_string())?;
    s.validate()?;
    s.workflow.profile.validate()?;
    Ok(s)
}
pub fn still(
    path: &Path,
    s: &Scene,
    r: &mut Renderer,
    frame: u32,
    cancel: &AtomicBool,
) -> Result<(), String> {
    s.validate()?;
    still_validated(path, s, r, frame, cancel)
}

pub(crate) fn still_validated(
    path: &Path,
    s: &Scene,
    r: &mut Renderer,
    frame: u32,
    cancel: &AtomicBool,
) -> Result<(), String> {
    check(cancel)?;
    write_new(path, |file| {
        let mut enc = png::Encoder::new(file, s.width, s.height);
        enc.set_color(png::ColorType::Rgba);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        {
            let mut stream = w.stream_writer().map_err(|e| e.to_string())?;
            r.stream_validated(s, frame, &mut stream, cancel)?;
            stream.finish().map_err(|e| e.to_string())?;
        }
        w.finish().map_err(|e| e.to_string())?;
        check(cancel)
    })
}

pub fn movie(
    path: &Path,
    s: &Scene,
    r: &mut Renderer,
    progress: impl FnMut(u32) -> bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    s.video_ready()?;
    encode(path, s, r, s.total(), progress, cancel)
}

pub(crate) fn run_encoder(
    mut cmd: Command,
    cancel: &AtomicBool,
    feed: impl FnOnce(&mut ChildStdin) -> Result<(), String>,
) -> Result<(), String> {
    check(cancel)?;
    // Avoid blocking on an inherited stderr pipe or buffering unlimited diagnostics in memory.
    let mut log = tempfile::tempfile().map_err(|e| e.to_string())?;
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(log.try_clone().map_err(|e| e.to_string())?);
    let mut child =
        crate::child_job::spawn(cmd).map_err(|e| format!("FFmpeg is required on PATH. {e}"))?;
    #[cfg(windows)]
    let stdin = child.stdin();
    #[cfg(not(windows))]
    let stdin = &mut child.stdin;
    let mut input = stdin.take().expect("encoder stdin configured as piped");
    // A pipe write can block while the encoder is stalled. Keep cancellation
    // independent of both writing frames and waiting for the final trailer.
    let (result, status) = std::thread::scope(|scope| {
        let (finished, rx) = mpsc::channel::<bool>();
        let watcher = scope.spawn(move || {
            let mut draining = false;
            while !cancel.load(Ordering::Acquire) {
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(true) => draining = true,
                    Ok(false) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                // A launcher may exit while a descendant still holds the pipe.
                // Keep its job handle until the writer has actually finished.
                if draining {
                    match child.try_wait() {
                        Ok(Some(status)) => return Ok(status),
                        Ok(None) => {}
                        Err(e) => {
                            let _ = child.kill();
                            let _ = child.wait();
                            return Err(e.to_string());
                        }
                    }
                }
            }
            let _ = child.kill();
            child.wait().map_err(|e| e.to_string())
        });
        let result = feed(&mut input);
        drop(input);
        let _ = finished.send(result.is_ok());
        let status = watcher
            .join()
            .map_err(|_| "Encoder watcher failed".to_string())
            .and_then(|s| s);
        (result, status)
    });
    check(cancel)?;
    if !status?.success() || result.is_err() {
        let mut details = vec![];
        log.rewind().map_err(|e| e.to_string())?;
        log.take(65536)
            .read_to_end(&mut details)
            .map_err(|e| e.to_string())?;
        if !details.is_empty() {
            return Err(String::from_utf8_lossy(&details).into_owned());
        }
        result?;
        return Err("Encoder failed".into());
    }
    Ok(())
}
pub(crate) fn encoder_command() -> Command {
    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

pub(crate) fn configure_encoder(
    cmd: &mut Command,
    s: &Scene,
    encoder: &str,
    threads: Option<u32>,
    mbps: u32,
) {
    let alpha = s.background == crate::Background::Transparent;
    if alpha {
        cmd.args([
            "-c:v",
            "prores_ks",
            "-profile:v",
            "4",
            "-pix_fmt",
            "yuva444p10le",
            "-alpha_bits",
            "16",
            "-threads",
            &threads.unwrap_or(2).to_string(),
            "-f",
            "mov",
        ]);
    } else {
        cmd.args([
            "-vf",
            "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-c:v",
            encoder,
            "-threads",
            &threads
                .unwrap_or(if u64::from(s.width) * u64::from(s.height) > 16_000_000 {
                    2
                } else {
                    0
                })
                .to_string(),
        ]);
        if encoder == "libx264" {
            cmd.args([
                "-tune",
                "zerolatency",
                "-preset",
                "fast",
                "-crf",
                &s.crf.to_string(),
            ]);
        } else {
            cmd.args(["-b:v", &format!("{mbps}M")]);
        }
        cmd.args(["-movflags", "+faststart", "-f", "mp4"]);
    }
}
pub(crate) fn encode(
    path: &Path,
    s: &Scene,
    r: &mut Renderer,
    count: u32,
    mut progress: impl FnMut(u32) -> bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    s.validate()?;
    check(cancel)?;
    if u64::from(s.width) * u64::from(s.height) * 4 > i32::MAX as u64 {
        return Err("This frame exceeds FFmpeg raw packet size. Export a PNG sequence.".into());
    }
    let dir = tempfile::tempdir_in(destination(path)?).map_err(|e| e.to_string())?;
    let temp = dir
        .path()
        .join(if s.background == crate::Background::Transparent {
            "movie.mov"
        } else {
            "movie.mp4"
        });
    let mut cmd = encoder_command();
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-n",
        "-nostdin",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &format!("{}x{}", s.width, s.height),
        "-framerate",
        &s.rate_name(),
        "-i",
        "pipe:0",
        "-an",
    ]);
    configure_encoder(&mut cmd, s, "libx264", None, 0);
    cmd.arg(&temp);
    run_encoder(cmd, cancel, |input| {
        for frame in 0..count {
            if !progress(frame) {
                return Err("Export cancelled".into());
            }
            r.stream_validated(s, frame, input, cancel)?;
        }
        Ok(())
    })?;
    commit_film(path, dir, temp, progress(count), cancel)
}

pub(crate) fn commit_film(
    path: &Path,
    dir: tempfile::TempDir,
    temp: std::path::PathBuf,
    completed: bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if !completed {
        return Err("Export cancelled".into());
    }
    check(cancel)?;
    let film = tempfile::TempPath::try_from_path(temp).map_err(|e| e.to_string())?;
    if let Err(mut e) = film.persist_noclobber(path) {
        // Preserve expensive completed renders if the destination changed mid-encode.
        e.path.disable_cleanup(true);
        let _ = dir.keep();
        return Err(format!(
            "{}. Film retained in {}",
            e.error,
            e.path.display()
        ));
    }
    Ok(())
}

pub fn estimate(s: &Scene) -> String {
    let (sections, strands) = s.counts();
    let points = sections as u64 * strands as u64 * s.samples as u64;
    // Use the same tile dimensions as the renderer. A horizontal-only
    // split may retain the full tile height in the output strip.
    let (tw, th) = if s.width == 0 || s.height == 0 {
        (0, 0)
    } else {
        crate::gpu::tile_shape(s, 4)
    };
    let tiled = (tw, th) != (s.width, s.height);
    let w = u64::from(tw);
    let h = u64::from(th);
    let rows = if th == s.height {
        th
    } else {
        th.saturating_sub(512)
    };
    let vertices = u64::from(crate::gpu::vertex_capacity(points.min(4_000_000) as u32)) * 32;
    let gpu = (22 * 1048576 + vertices + 19 * w * h).div_ceil(1048576);
    let strip = if tiled {
        4 * u64::from(s.width) * u64::from(s.height.min(rows))
    } else {
        0
    };
    let cpu = (4 * w * h + strip).div_ceil(1048576);
    format!(
        "{sections} sections × {strands} strands × {} samples\n{points} / 4,000,000 points\nRGBA8 estimate {gpu} MiB GPU · {cpu} MiB staging per fresh renderer\n{:.1} MiB per raw frame before encoding\n{}",
        s.samples,
        s.width as f64 * s.height as f64 / 262144.,
        crate::gpu::work_estimate(s)
    )
}
pub const PROBE_FRAMES: u32 = 5;
fn projection(elapsed: f64, remaining: u32, intervals: &[f64]) -> String {
    if remaining == 0 || intervals.is_empty() {
        return format!("Entire clip tested in {elapsed:.2} s.");
    }
    let (min, max) = intervals
        .iter()
        .fold((f64::INFINITY, 0.0_f64), |(lo, hi), &t| {
            (lo.min(t), hi.max(t))
        });
    let low = elapsed + min * f64::from(remaining);
    let high = elapsed + max * f64::from(remaining);
    let span = if low < 60. {
        format!("{low:.1}–{high:.1} s")
    } else {
        format!("{:.1}–{:.1} min", low / 60., high / 60.)
    };
    format!(
        "Test {elapsed:.2} s · rough full render {span}. Startup counted once. Compression and encoder buffering vary."
    )
}
#[test]
fn preflight_counts_startup_only_once() {
    assert!(projection(1., 100, &[0.02, 0.03, 0.01]).contains("2.0–4.0 s"));
    assert!(projection(1., 0, &[]).contains("Entire clip"));
}
#[test]
#[ignore = "manual FFmpeg timing comparison"]
fn timing_benchmark() {
    let _lock = crate::gpu::test_adapter();
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    for seconds in [1, 10] {
        let scene = Scene {
            width: 480,
            height: 270,
            seconds,
            fps: 12,
            ..Default::default()
        };
        let estimate = preflight(&scene, |_| true, &cancel).unwrap();
        let start = std::time::Instant::now();
        movie(
            &dir.path().join(format!("test-{seconds}.mp4")),
            &scene,
            &mut Renderer::for_adapter(&scene.visual.gpu).unwrap(),
            |_| true,
            &cancel,
        )
        .unwrap();
        println!(
            "{estimate} Actual {} frames in {:.2} s",
            scene.total(),
            start.elapsed().as_secs_f64()
        );
    }
}
pub fn preflight(
    s: &Scene,
    mut progress: impl FnMut(u32) -> bool,
    cancel: &AtomicBool,
) -> Result<String, String> {
    s.video_ready()?;
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = temp.path().join("test.mp4");
    let started = std::time::Instant::now();
    let mut r = Renderer::for_adapter(&s.visual.gpu)?;
    let count = s.total().min(PROBE_FRAMES);
    let mut warm = None;
    let mut intervals = Vec::new();
    encode(
        &file,
        s,
        &mut r,
        count,
        |i| {
            if i > 0 && i < count {
                let now = std::time::Instant::now();
                if let Some(prev) = warm.replace(now) {
                    intervals.push(now.duration_since(prev).as_secs_f64());
                }
            }
            progress(i)
        },
        cancel,
    )?;
    // Exclude the cold first frame and final encoder flush from the rate.
    let projected = projection(
        started.elapsed().as_secs_f64(),
        s.total() - count,
        &intervals,
    );
    let bytes = file.metadata().map_err(|e| e.to_string())?.len();
    if bytes < 64 {
        return Err("Empty test encode".into());
    }
    let codec = if s.background == crate::Background::Transparent {
        "ProRes 4444"
    } else {
        "H.264"
    };
    Ok(format!(
        "{codec} passed · {} × {} · {} fps · {count} frames · {bytes} bytes\n{projected}",
        s.width,
        s.height,
        s.rate_name(),
    ))
}
pub fn sequence(
    path: &Path,
    s: &Scene,
    r: &mut Renderer,
    mut progress: impl FnMut(u32) -> bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    s.validate()?;
    check(cancel)?;
    std::fs::create_dir(path).map_err(|e| format!("Choose a new sequence directory. {e}"))?;
    let stopped = |f| {
        format!(
            "Sequence stopped. {f} completed frames retained in {}",
            path.display()
        )
    };
    for f in 0..s.total() {
        if !progress(f) {
            return Err(stopped(f));
        }
        let out = path.join(format!("frame-{f:010}.png"));
        if let Err(e) = still_validated(&out, s, r, f, cancel) {
            if cancel.load(Ordering::Acquire) {
                return Err(stopped(f));
            }
            return Err(format!("Frame {f} failed. {e}"));
        }
    }
    if !progress(s.total()) || cancel.load(Ordering::Acquire) {
        return Err(stopped(s.total()));
    }
    let end = format!("{} fps · {} frames", s.rate_name(), s.total());
    write_new(&path.join("timing.txt"), |out| {
        out.write_all(end.as_bytes()).map_err(|e| e.to_string())
    })
}
// Use the larger delta on black or white so alpha-only changes count.
fn composite_delta(a: &[u8; 4], b: &[u8; 4]) -> u64 {
    let alpha = (a[3] as i32 - b[3] as i32) * 255;
    (0..3)
        .map(|i| {
            let black = a[i] as i32 * a[3] as i32 - b[i] as i32 * b[3] as i32;
            black.unsigned_abs().max((black - alpha).unsigned_abs()) as u64
        })
        .sum()
}

#[test]
fn loop_check_sees_opacity_only_jump() {
    let d = composite_delta(&[0; 4], &[0, 0, 0, 255]) as f64 / (255. * 3.);
    assert_eq!(d, 255.);
    assert!(seam(&[0., d, 0.]).is_err());
    assert_eq!(composite_delta(&[0; 4], &[255, 255, 255, 0]), 0);
}
fn seam(d: &[f64]) -> Result<String, String> {
    let i = d.len() / 2;
    let mut near: Vec<_> = d[..i].iter().chain(&d[i + 1..]).copied().collect();
    near.sort_by(f64::total_cmp);
    let median = near[near.len() / 2];
    let text = format!("RGB delta at seam {:.4}, median nearby {:.4}", d[i], median);
    if d[i] > median * 2.75 + 0.12 && d[i] > near[near.len() - 1] * 1.5 + 0.08 {
        Err(format!("Possible loop jump. {text}"))
    } else {
        Ok(text)
    }
}
pub fn check_loop(s: &Scene, r: &mut Renderer, cancel: &AtomicBool) -> Result<String, String> {
    s.validate()?;
    let t = s.preview(1920);
    let n = t.count();
    if n < 4 {
        return Err("Use at least four frames to check loop continuity.".into());
    }
    let span = 5.min(n / 2 - 1);
    check(cancel)?;
    let mut last = r.draw_cancellable_preview(&t, n - span - 1, cancel)?;
    let mut deltas = vec![];
    for i in (n - span)..=n + span {
        check(cancel)?;
        let next = r.draw_cancellable_preview(&t, i % n, cancel)?;
        if i == n && next != r.draw_cancellable_preview(&t, n, cancel)? {
            return Err("Frame repeat failed".into());
        }
        let diff = last
            .as_chunks::<4>()
            .0
            .iter()
            .zip(next.as_chunks::<4>().0)
            .map(|(a, b)| composite_delta(a, b))
            .sum::<u64>() as f64
            / (255. * (t.width as f64 * t.height as f64 * 3.));
        deltas.push(diff);
        last = next;
    }
    seam(&deltas)
}
#[test]
fn catches_jump() {
    assert!(seam(&[0.9, 1., 15., 1.1, 0.8]).is_err());
    assert!(seam(&[1., 1., 1.01, 1., 1.]).is_ok());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_write_and_destination_race() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("frame.png");
        let result = write_new(&path, |file| {
            file.write_all(b"partial").unwrap();
            Err("interrupted".into())
        });
        assert!(result.is_err());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        let result = write_new(&path, |file| {
            file.write_all(b"new").unwrap();
            std::fs::write(&path, b"existing").unwrap();
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"existing");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn cancelled_film_is_discarded_before_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.mp4");
        for (completed, cancelled) in [(false, false), (true, true)] {
            let stage = tempfile::tempdir_in(dir.path()).unwrap();
            let temp = stage.path().join("movie.mp4");
            std::fs::write(&temp, b"complete").unwrap();
            let err = commit_film(&path, stage, temp, completed, &AtomicBool::new(cancelled))
                .unwrap_err();
            assert_eq!(err, "Export cancelled");
            assert_eq!(dir.path().read_dir().unwrap().count(), 0);
        }
    }

    #[test]
    fn cancel_blocked_encoder() {
        // Re-enter this test in a child that neither reads stdin nor exits on EOF.
        const KEY: &str = "CODETHREAD_TEST_STALLED_ENCODER";
        if std::env::var_os(KEY).is_some() {
            std::thread::sleep(Duration::from_secs(12));
            return;
        }
        for block_write in [false, true] {
            let mut cmd = crate::child_job::fixture_command(std::env::current_exe().unwrap());
            cmd.args(["--exact", "export::tests::cancel_blocked_encoder"])
                .env(KEY, "1");
            let cancel = AtomicBool::new(false);
            let start = std::time::Instant::now();
            let result = std::thread::scope(|scope| {
                run_encoder(cmd, &cancel, |stdin| {
                    scope.spawn(|| {
                        std::thread::sleep(Duration::from_millis(150));
                        cancel.store(true, Ordering::Release);
                    });
                    if block_write {
                        stdin
                            .write_all(&vec![0; 2 * 1024 * 1024])
                            .map_err(|e| e.to_string())?;
                    }
                    Ok(())
                })
            });
            assert_eq!(result.unwrap_err(), "Export cancelled");
            assert!(start.elapsed() < Duration::from_secs(6));
        }
    }
}
