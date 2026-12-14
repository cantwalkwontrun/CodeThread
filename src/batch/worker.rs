use super::*;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    time::Instant,
};

const MANIFEST: &str = "job.json";
const SCENE: &str = "scene.json";

#[derive(Serialize, Deserialize)]
struct Manifest {
    version: String,
    plan: Plan,
    scene_digest: u64,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl State {
    fn wait(&self) -> Result<(), String> {
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err("Checkpoints retained. Start the queue to continue.".into());
            }
            if !self.paused.load(Ordering::Acquire) {
                return Ok(());
            }
            std::thread::park();
        }
    }
    fn update(&self, stage: &str, done: u32, total: u32, interval: f64, bytes: u64) {
        let mut state = self.status.lock().unwrap();
        state.progress = done as f32 / total as f32;
        state.message = format!("{stage} · {done}/{total}");
        if interval > 0. {
            state.message.push_str(&format!(
                " · {:.2} fps · {:.1} min left in stage",
                interval.recip(),
                (total - done) as f64 * interval / 60.
            ));
        }
        if bytes > 0 && done > 0 {
            state.message.push_str(&format!(
                "\nFrames · {:.1} MiB written · {:.1} MiB projected",
                bytes as f64 / 1048576.,
                bytes as f64 / 1048576. * total as f64 / done as f64
            ));
        }
    }
}

fn regular(path: &Path) -> Result<File, String> {
    if !path.symlink_metadata().map_err(err)?.is_file() {
        return Err(format!("Expected a regular file at {}", path.display()));
    }
    File::open(path).map_err(err)
}

// Detect accidental edits to the saved scene before mixing frames from
// different configurations. A checkpoint is user data, not an executable.
fn digest(path: &Path) -> Result<u64, String> {
    let mut f = regular(path)?;
    let mut buf = [0; 65536];
    let mut hash = 0xcbf29ce484222325u64;
    loop {
        let n = f.read(&mut buf).map_err(err)?;
        if n == 0 {
            return Ok(hash);
        }
        for b in &buf[..n] {
            hash = (hash ^ u64::from(*b)).wrapping_mul(0x100000001b3);
        }
    }
}

fn prepare(job: &Job) -> Result<Job, String> {
    let Some((scene, plan)) = &job.new else {
        return Ok(job.clone());
    };
    let staging = tempfile::Builder::new()
        .prefix("CodeThread-")
        .tempdir_in(&job.path)
        .map_err(err)?;
    let path = staging.path();
    export::save(&path.join(SCENE), scene)?;
    let manifest = Manifest {
        version: env!("CARGO_PKG_VERSION").into(),
        plan: *plan,
        scene_digest: digest(&path.join(SCENE))?,
    };
    export::write_new(&path.join(MANIFEST), |file| {
        serde_json::to_writer(file, &manifest).map_err(err)
    })?;
    Ok(Job {
        path: staging.keep(),
        label: job.label.clone(),
        new: None,
    })
}

fn restore(path: &Path) -> Result<(Scene, Plan), String> {
    let file = regular(&path.join(MANIFEST))
        .map_err(|e| format!("Choose a CodeThread job folder containing job.json. {e}"))?;
    if file.metadata().map_err(err)?.len() > 4096 {
        return Err("Invalid job manifest.".into());
    }
    let m: Manifest = serde_json::from_reader(file).map_err(err)?;
    if m.version != env!("CARGO_PKG_VERSION") || digest(&path.join(SCENE))? != m.scene_digest {
        return Err(
            "Checkpoint version or scene changed. Queue a fresh render to avoid mixing frames."
                .into(),
        );
    }
    let scene = export::load(&path.join(SCENE))?;
    m.plan.validate(&scene)?;
    Ok((scene, m.plan))
}

fn frame_path(path: &Path, plan: Plan, i: u32) -> PathBuf {
    path.join(format!(
        "frame-{:010}.{}",
        plan.frame.unwrap_or(i),
        plan.format.suffix()
    ))
}

fn movie_name(scene: &Scene) -> &'static str {
    if scene.background == crate::Background::Transparent {
        "movie.mov"
    } else {
        "movie.mp4"
    }
}

// Completed frames are published atomically by export::write_new. Check
// dimensions and end markers as a guard against subsequent truncation.
fn existing(path: &Path, s: &Scene, format: Format) -> Result<Option<u64>, String> {
    if !path.try_exists().map_err(err)? {
        return Ok(None);
    }
    let mut file = regular(path)?;
    let len = file.metadata().map_err(err)?.len();
    let bytes = 8 * u64::from(s.width) * u64::from(s.height);
    let mut hdr = [0; 26];
    file.read_exact(&mut hdr).map_err(err)?;
    let ok = if format == Format::Exr {
        let expected = precision::header(s.width, s.height);
        let mut actual = vec![0u8; expected.len()];
        file.rewind().map_err(err)?;
        file.read_exact(&mut actual).map_err(err)?;
        len == expected.len() as u64 + 16 * u64::from(s.height) + bytes && actual == expected
    } else {
        let mut tail = [0; 12];
        file.seek(SeekFrom::End(-12)).map_err(err)?;
        file.read_exact(&mut tail).map_err(err)?;
        hdr[..8] == *b"\x89PNG\r\n\x1a\n"
            && hdr[16..20] == s.width.to_be_bytes()
            && hdr[20..24] == s.height.to_be_bytes()
            && hdr[24] == if format == Format::Png16 { 16 } else { 8 }
            && hdr[25] == 6
            && tail == *b"\0\0\0\0IEND\xaeB\x60\x82"
    };
    if !ok {
        return Err(format!(
            "Damaged frame. Move it out of the job folder and retry. {}",
            path.display()
        ));
    }
    Ok(Some(len))
}

fn process(path: &Path, state: &State, settings: Settings) -> Result<(), String> {
    let (s, plan) = restore(path)?;
    let n = plan.count(&s);
    if plan.format == Format::Movie {
        export::destination(&path.join(movie_name(&s)))?;
    }
    let mut renderer = None;
    let mut bytes = 0u64;
    let mut average = 0.;
    for i in 0..n {
        state.wait()?;
        // Verify the selected hardware encoder on the first saved frame.
        // Failed probes leave this checkpoint in place for a CPU retry.
        if i == 1
            && plan.format == Format::Movie
            && settings.codec != "libx264"
            && s.background != crate::Background::Transparent
        {
            encode(path, &s, plan, state, settings, true)?;
        }
        let frame = frame_path(path, plan, i);
        if let Some(size) = existing(&frame, &s, plan.format)? {
            bytes = bytes.saturating_add(size);
            state.update("Reusing", i + 1, n, 0., bytes);
            continue;
        }
        if renderer.is_none() {
            state.update("Starting renderer", i, n, 0., bytes);
            renderer = Some(Renderer::new()?);
        }
        let r = renderer.as_mut().unwrap();
        let started = Instant::now();
        let f = plan.frame.unwrap_or(i);
        match plan.format {
            Format::Png | Format::Movie => export::still(&frame, &s, r, f, &state.cancel),
            Format::Png16 | Format::Exr => {
                precision::render(&frame, &s, r, f, &state.cancel, plan.format == Format::Exr)
            }
        }
        .map_err(|e| format!("Frame {f} failed. {e}"))?;
        bytes = bytes.saturating_add(frame.metadata().map_err(err)?.len());
        let interval = started.elapsed().as_secs_f64() * (100. / settings.duty as f64);
        average = if average == 0. {
            interval
        } else {
            0.85 * average + 0.15 * interval
        };
        state.update("Rendering", i + 1, n, average, bytes);
        if i + 1 < n && settings.duty < 100 {
            let delay = Duration::from_secs_f64(interval);
            while started.elapsed() < delay {
                state.wait()?;
                std::thread::park_timeout(delay.saturating_sub(started.elapsed()));
            }
        }
    }
    drop(renderer);
    if plan.format == Format::Movie {
        encode(path, &s, plan, state, settings, false)?;
    }
    Ok(())
}

fn encode(
    path: &Path,
    s: &Scene,
    plan: Plan,
    state: &State,
    settings: Settings,
    probe: bool,
) -> Result<(), String> {
    // Honour a pause/cancel received during the final frame before
    // starting another process or allocating an encoder.
    state.wait()?;
    let name = movie_name(s);
    let output = path.join(name);
    let dir = tempfile::tempdir_in(export::destination(&output)?).map_err(err)?;
    let tmp = dir.path().join(name);
    let mut cmd = export::encoder_command();
    let threads = settings.threads.to_string();
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-xerror",
        "-n",
        "-nostdin",
        "-filter_threads",
        &threads,
        "-threads",
        &threads,
        "-f",
        "image2pipe",
        "-framerate",
        &s.rate_name(),
        "-c:v",
        "png",
        "-i",
        "pipe:0",
        "-an",
    ]);
    export::configure_encoder(
        &mut cmd,
        s,
        settings.codec,
        Some(settings.threads),
        settings.mbps,
    );
    let n = if probe { 1 } else { s.total() };
    let stage = if probe { "Testing encoder" } else { "Encoding" };
    state.update(stage, 0, n, 0., 0);
    export::run_encoder(cmd.arg(&tmp), &state.cancel, |pipe| {
        let mut elapsed = Duration::ZERO;
        for i in 0..n {
            state.wait()?;
            let start = Instant::now();
            io::copy(&mut regular(&frame_path(path, plan, i))?, pipe).map_err(err)?;
            elapsed += start.elapsed();
            state.update(stage, i + 1, n, elapsed.as_secs_f64() / f64::from(i + 1), 0);
        }
        Ok(())
    })?;
    if probe {
        return Ok(());
    }
    export::commit_film(&output, dir, tmp, true, &state.cancel)
}

pub(super) fn run(state: &State, settings: Settings) -> Result<(), String> {
    // Stage all snapshots before rendering so a restart can recover pending
    // jobs too. Do not hold the queue lock during disk access.
    let count = state.queue.lock().unwrap().len();
    for i in 0..count {
        state.wait()?;
        let job = state.queue.lock().unwrap()[i].clone();
        state.update("Saving jobs", i as u32, count as u32, 0., 0);
        let prepared = prepare(&job)?;
        state.queue.lock().unwrap()[i] = prepared;
    }
    loop {
        state.wait()?;
        let Some(job) = state.queue.lock().unwrap().front().cloned() else {
            return Ok(());
        };
        state.status.lock().unwrap().folder = job.path.clone();
        state.update("Checking scene", 0, 1, 0., 0);
        process(&job.path, state, settings)?;
        state.queue.lock().unwrap().pop_front();
        state.status.lock().unwrap().completed += 1;
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Scene {
        Scene {
            width: 128,
            height: 96,
            fps: 3,
            seconds: 1,
            ..Default::default()
        }
    }

    #[test]
    fn pause_can_resume_or_cancel_without_frames() {
        for stop in [false, true] {
            let state = Arc::new(State::default());
            state.paused.store(true, Ordering::Release);
            let other = state.clone();
            let worker = std::thread::spawn(move || other.wait());
            std::thread::sleep(Duration::from_millis(25));
            assert!(!worker.is_finished());
            state.cancel.store(stop, Ordering::Release);
            if !stop {
                state.paused.store(false, Ordering::Release);
            }
            worker.thread().unpark();
            assert_eq!(worker.join().unwrap().is_err(), stop);
        }
    }

    #[test]
    fn snapshot_mismatch_and_existing_outputs() {
        let tmp = tempfile::tempdir().unwrap();
        let mut queue = Batch::default();
        let mut s = sample();
        queue.enqueue(&s, tmp.path(), 0).unwrap();
        s.seed += 1;
        let first = prepare(queue.state.queue.lock().unwrap().front().unwrap()).unwrap();
        assert_ne!(restore(&first.path).unwrap().0.seed, s.seed);
        let movie = first.path.join(movie_name(&s));
        std::fs::write(&movie, b"existing").unwrap();
        assert!(process(&first.path, &queue.state, Settings::default()).is_err());
        assert_eq!(std::fs::read(&movie).unwrap(), b"existing");
        std::fs::write(first.path.join(SCENE), serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(restore(&first.path).is_err());
    }

    #[test]
    fn queued_variation_preserves_selected_still() {
        let mut queue = Batch::default();
        queue.still = true;
        queue.format = Format::Png16;
        let tmp = tempfile::tempdir().unwrap();
        queue.enqueue(&sample(), tmp.path(), 2).unwrap();
        let job = prepare(queue.state.queue.lock().unwrap().front().unwrap()).unwrap();
        assert_eq!(restore(&job.path).unwrap().1.frame, Some(2));
    }
    #[test]
    fn precision_exports_and_recovery() {
        let _gpu = crate::gpu::test_adapter();
        let tmp = tempfile::tempdir().unwrap();
        let s = sample();
        let mut queue = Batch::default();
        for format in [Format::Png16, Format::Exr] {
            queue
                .add(
                    &s,
                    tmp.path(),
                    Plan {
                        format,
                        frame: Some(1),
                    },
                )
                .unwrap();
        }
        run(&queue.state, Settings::default()).unwrap();
        assert_eq!(queue.state.status.lock().unwrap().completed, 2);
        for item in tmp.path().read_dir().unwrap() {
            let path = item.unwrap().path();
            let (_, plan) = restore(&path).unwrap();
            let f = frame_path(&path, plan, 0);
            let hash = digest(&f).unwrap();
            if plan.format == Format::Png16 {
                let pixels = image::open(&f).unwrap().into_rgba16();
                assert_eq!(pixels.dimensions(), (128, 96));
                assert!(pixels.as_raw().iter().any(|v| v % 257 != 0));
            } else {
                let data = std::fs::read(&f).unwrap();
                assert_eq!(data.len(), 331 + (128 * 8 + 16) * 96);
                // Same byte length as 128×96 but a different frame shape.
                let other = Scene {
                    width: 102,
                    height: 120,
                    ..sample()
                };
                assert!(existing(&f, &other, Format::Exr).is_err());
            }
            process(&path, &queue.state, Settings::default()).unwrap();
            assert_eq!(digest(&f).unwrap(), hash);
            File::options()
                .write(true)
                .open(&f)
                .unwrap()
                .set_len(64)
                .unwrap();
            assert!(process(&path, &queue.state, Settings::default()).is_err());
        }
    }

    #[test]
    #[ignore = "Needs FFmpeg with ProRes and libx264 and ffprobe"]
    fn queue_movie_recovery() {
        let _gpu = crate::gpu::test_adapter();
        let tmp = tempfile::tempdir().unwrap();
        let codec = match std::env::var("CT_TEST_ENCODER").as_deref() {
            Ok("nvidia") => "h264_nvenc",
            Ok("amd") => "h264_amf",
            Ok("intel") => "h264_qsv",
            _ => "libx264",
        };
        let settings = Settings {
            codec,
            ..Default::default()
        };
        for alpha in [false, true] {
            let mut s = sample();
            s.width = 640;
            s.height = 360;
            if alpha {
                s.background = crate::Background::Transparent;
            }
            let mut queue = Batch::default();
            queue.enqueue(&s, tmp.path(), 0).unwrap();
            let first = prepare(queue.state.queue.lock().unwrap().front().unwrap()).unwrap();
            let (_, plan) = restore(&first.path).unwrap();
            let f = frame_path(&first.path, plan, 0);
            export::still(
                &f,
                &s,
                &mut Renderer::new().unwrap(),
                0,
                &queue.state.cancel,
            )
            .unwrap();
            let timestamp = f.metadata().unwrap().modified().unwrap();
            process(&first.path, &queue.state, settings).unwrap();
            assert_eq!(f.metadata().unwrap().modified().unwrap(), timestamp);
            let mut cmd = std::process::Command::new("ffprobe");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            let info = cmd
                .args(["-v", "error", "-of", "json", "-show_streams"])
                .arg(first.path.join(movie_name(&s)))
                .output()
                .unwrap();
            let info: serde_json::Value = serde_json::from_slice(&info.stdout).unwrap();
            let streams = info["streams"].as_array().unwrap();
            assert_eq!(streams.len(), 1);
            let video = &streams[0];
            assert_eq!(video["nb_frames"], "3");
            assert_eq!(video["avg_frame_rate"], "3/1");
            assert_eq!(video["codec_name"], if alpha { "prores" } else { "h264" });
            for format in [Format::Png16, Format::Exr] {
                let file = first.path.join(format!("test.{}", format.suffix()));
                precision::render(
                    &file,
                    &s,
                    &mut Renderer::new().unwrap(),
                    0,
                    &queue.state.cancel,
                    format == Format::Exr,
                )
                .unwrap();
                assert!(
                    export::encoder_command()
                        .args(["-v", "error", "-xerror", "-i"])
                        .arg(&file)
                        .args(["-f", "null", "-"])
                        .status()
                        .unwrap()
                        .success()
                );
            }
        }
    }
}
