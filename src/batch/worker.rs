use super::*;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    time::Instant,
};

const MANIFEST: &str = "job.json";
const SCENE: &str = "scene.json";

#[derive(Serialize, Deserialize)]
struct Manifest {
    nonce: Option<[u8; 16]>,
    version: String,
    plan: Plan,
    scene_digest: u64,
    font_digest: Option<u64>,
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

// Detect accidental edits and substitutions, not deliberate forgery.
const OFFSET: u64 = 0xcbf29ce484222325;
fn extend(hash: u64, bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(hash, |v, b| (v ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

fn transfer(mut input: impl Read, mut out: impl Write, cancel: &AtomicBool) -> Result<u64, String> {
    let mut buf = [0; 65536];
    let mut hash = OFFSET;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Checkpoint verification cancelled.".into());
        }
        let n = input.read(&mut buf).map_err(err)?;
        if n == 0 {
            return Ok(hash);
        }
        hash = extend(hash, &buf[..n]);
        out.write_all(&buf[..n]).map_err(err)?;
    }
}

#[cfg(test)]
fn digest(path: &Path) -> Result<u64, String> {
    transfer(regular(path)?, io::sink(), &AtomicBool::new(false))
}

fn font_digest(scene: &Scene) -> Option<u64> {
    let l = &scene.finish.labels;
    if !l.enabled || l.layout == 3 || l.pins.is_empty() {
        return None;
    }
    // A single caption can use multiple fallback faces.
    static DIGEST: std::sync::LazyLock<u64> = std::sync::LazyLock::new(|| {
        (0..crate::finish::FONTS.len()).fold(0xcbf29ce484222325u64, |h, i| {
            crate::finish::face(i)
                .unwrap_or_default()
                .iter()
                .fold(h ^ i as u64, |v, b| {
                    (v ^ u64::from(*b)).wrapping_mul(0x100000001b3)
                })
        })
    });
    Some(*DIGEST ^ l.font as u64)
}
#[cfg(test)]
pub(super) fn prepare(folder: &Path, scene: &Scene, plan: Plan) -> Result<Job, String> {
    prepare_checked(folder, scene, plan, &AtomicBool::new(false))
}
fn checkpoint(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(io::Error::other("Queue preparation cancelled."))
    } else {
        Ok(())
    }
}
pub(super) fn prepare_checked(
    folder: &Path,
    scene: &Scene,
    plan: Plan,
    cancel: &AtomicBool,
) -> Result<Job, String> {
    checkpoint(cancel).map_err(err)?;
    plan.validate(scene)?;
    let staging = tempfile::Builder::new()
        .prefix("CodeThread-")
        .tempdir_in(folder)
        .map_err(err)?;
    let path = staging.path();
    let mut scene_digest = OFFSET;
    export::save_with(&path.join(SCENE), scene, |bytes| {
        checkpoint(cancel)?;
        scene_digest = extend(scene_digest, bytes);
        Ok(())
    })?;
    checkpoint(cancel).map_err(err)?;
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).map_err(err)?;
    let manifest = Manifest {
        nonce: Some(nonce),
        version: env!("CARGO_PKG_VERSION").into(),
        plan,
        font_digest: font_digest(scene),
        scene_digest,
    };
    let bytes = serde_json::to_vec(&manifest).map_err(err)?;
    export::write_new(&path.join(MANIFEST), |file| {
        file.write_all(&bytes).map_err(err)
    })?;
    checkpoint(cancel).map_err(err)?;
    Ok(Job {
        identity: extend(OFFSET, &bytes),
        path: staging.keep(),
        label: plan.label(scene),
    })
}

// The scene loader rewinds after checking the header. Hash the actual
// deserialisation pass on the same handle, without retaining the scene bytes.
struct CheckedScene<'a> {
    file: File,
    hash: u64,
    cancel: Option<&'a AtomicBool>,
}
impl Read for CheckedScene<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
            return Err(io::Error::other("Scene verification cancelled."));
        }
        let n = self.file.read(buf)?;
        self.hash = extend(self.hash, &buf[..n]);
        Ok(n)
    }
}
impl Seek for CheckedScene<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let offset = self.file.seek(pos)?;
        if offset == 0 {
            self.hash = OFFSET;
        }
        Ok(offset)
    }
}

pub(super) fn restore(
    path: &Path,
    queued: Option<(&Job, &AtomicBool)>,
) -> Result<(Scene, Plan, u64), String> {
    let (scene, manifest, identity) =
        snapshot(path, queued.map(|(j, _)| j), queued.map(|(_, c)| c))?;
    compatible(&manifest, &scene)?;
    Ok((scene, manifest.plan, identity))
}
fn compatible(m: &Manifest, scene: &Scene) -> Result<(), String> {
    if m.version != env!("CARGO_PKG_VERSION") {
        return Err("Different render version. Use Requeue as new to preserve the original job and render a fresh copy.".into());
    }
    if m.font_digest != font_digest(scene) {
        return Err(
            "Checkpoint typeface differs. Restore the original font or use Requeue as new.".into(),
        );
    }
    Ok(())
}
fn snapshot(
    path: &Path,
    queued: Option<&Job>,
    cancel: Option<&AtomicBool>,
) -> Result<(Scene, Manifest, u64), String> {
    let file = regular(&path.join(MANIFEST))
        .map_err(|e| format!("Choose a CodeThread job folder containing job.json. {e}"))?;
    if file.metadata().map_err(err)?.len() > 4096 {
        return Err("Invalid job manifest.".into());
    }
    let mut bytes = Vec::new();
    file.take(4097).read_to_end(&mut bytes).map_err(err)?;
    let identity = extend(OFFSET, &bytes);
    if bytes.len() > 4096 || queued.is_some_and(|j| j.identity != identity) {
        return Err(
            "Job manifest changed after queueing. Remove and recover the job again.".into(),
        );
    }
    let m: Manifest = serde_json::from_slice(&bytes).map_err(err)?;
    let mut reader = CheckedScene {
        file: regular(&path.join(SCENE))?,
        hash: OFFSET,
        cancel,
    };
    let scene = export::load_reader(&mut reader)?;
    if reader.hash != m.scene_digest {
        return Err(
            "Checkpoint scene changed. Open the saved scene separately to review it.".into(),
        );
    }
    m.plan.validate(&scene)?;
    Ok((scene, m, identity))
}

fn completed_movie(path: &Path, plan: Plan, scene: &Scene) -> Result<Option<PathBuf>, String> {
    let movie = path.join(movie_name(scene));
    Ok((plan.format == Format::Movie && movie.try_exists().map_err(err)?).then_some(movie))
}

fn available(path: &Path, plan: Plan, scene: &Scene) -> Result<(), String> {
    if completed_movie(path, plan, scene)?.is_some() {
        return Err("Movie present. Open the job folder or use Requeue as new.".into());
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn recover_job(path: PathBuf, fresh: bool) -> Result<Job, String> {
    recover_checked(path, fresh, &AtomicBool::new(false))
}
pub(super) fn recover_checked(
    path: PathBuf,
    fresh: bool,
    cancel: &AtomicBool,
) -> Result<Job, String> {
    let (s, m, identity) = snapshot(&path, None, Some(cancel))?;
    checkpoint(cancel).map_err(err)?;
    if fresh {
        return prepare_checked(
            path.parent().ok_or("Missing parent folder")?,
            &s,
            m.plan,
            cancel,
        );
    }
    compatible(&m, &s)?;
    available(&path, m.plan, &s)?;
    checkpoint(cancel).map_err(err)?;
    Ok(Job {
        identity,
        path,
        label: format!("Recovered · {}", m.plan.label(&s)),
    })
}

fn frame_path(path: &Path, plan: Plan, i: u32) -> PathBuf {
    path.join(format!(
        "frame-{:010}.{}",
        plan.frame.unwrap_or(i),
        plan.format.suffix()
    ))
}

pub(super) fn discover(folder: &Path) -> Result<Vec<SavedJob>, String> {
    let mut jobs = vec![];
    for entry in folder.read_dir().map_err(err)? {
        let entry = entry.map_err(err)?;
        if !entry.file_type().map_err(err)?.is_dir()
            || !entry
                .file_name()
                .to_string_lossy()
                .starts_with("CodeThread-")
        {
            continue;
        }
        let path = entry.path();
        if !path.join(MANIFEST).is_file() {
            continue;
        }
        if jobs.len() >= 128 {
            return Err("More than 128 job folders. Recover individual jobs instead.".into());
        }
        let mut resumable = false;
        let mut requeue = false;
        let mut movie = None;
        let label = match snapshot(&path, None, None) {
            Err(msg) => format!("Unavailable · {msg}"),
            Ok((scene, m, _)) => {
                requeue = true;
                let plan = m.plan;
                movie = completed_movie(&path, plan, &scene).ok().flatten();
                let issue = compatible(&m, &scene).and_then(|_| available(&path, plan, &scene));
                resumable = issue.is_ok();
                let status = if let Err(ref reason) = issue {
                    reason.as_str()
                } else if frame_path(&path, plan, plan.checkpoint_count(&scene) - 1).exists() {
                    "Last checkpoint present"
                } else if frame_path(&path, plan, 0).exists() {
                    "Interrupted"
                } else {
                    "Pending"
                };
                format!("{status} · {}", plan.label(&scene))
            }
        };
        jobs.push(SavedJob {
            path,
            label,
            resumable,
            requeue,
            movie,
        });
    }
    jobs.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(jobs)
}
#[cfg(windows)]
fn free_mib(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // The NUL-terminated directory and output live until this call returns.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available / 1048576)
}
#[cfg(not(windows))]
fn free_mib(_: &Path) -> Option<u64> {
    None
}

fn codecs(cancel: &AtomicBool) -> Result<String, String> {
    use std::process::Stdio;
    let mut log = tempfile::tempfile().map_err(err)?;
    let mut cmd = export::encoder_command();
    cmd.args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(log.try_clone().map_err(err)?);
    let mut child =
        crate::child_job::spawn(cmd).map_err(|e| format!("Cannot start FFmpeg. {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err("FFmpeg encoder list unavailable".into()),
            Ok(None)
                if !cancel.load(Ordering::Acquire)
                    && started.elapsed() < Duration::from_secs(8) =>
            {
                std::thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("FFmpeg check interrupted or timed out".into());
            }
        }
    }
    log.rewind().map_err(err)?;
    let mut data = String::new();
    log.take(1024 * 1024)
        .read_to_string(&mut data)
        .map_err(err)?;
    Ok(data)
}

pub(super) fn preflight(state: &State, codec: &str) -> Result<String, String> {
    let jobs = state.queue.lock().unwrap().clone();
    let mut report = String::from(
        "Snapshot check · free space at check time, per job. Raw size excludes the final movie. Frame checks and hardware tests run at Start.",
    );
    let mut encoders = None;
    for (index, job) in jobs.iter().enumerate() {
        if state.cancel.load(Ordering::Acquire) {
            return Err("Queue check cancelled".into());
        }
        report.push_str(&format!(
            "\n\n{}. {}\n{}",
            index + 1,
            job.label,
            job.path.display()
        ));
        let result = restore(&job.path, Some((job, &state.cancel))).and_then(|(s, p, _)| {
            available(&job.path, p, &s)?;
            Ok((s, p))
        });
        let (scene, plan) = match result {
            Ok(pair) => pair,
            Err(e) => {
                report.push_str(&format!("\nBlocked · {e}"));
                continue;
            }
        };
        match free_mib(&job.path) {
            Some(free) => {
                report.push_str(&format!("\n{free} MiB free"));
                if (free as f64) < plan.raw_mib(&scene) {
                    report.push_str(" · less than raw frame estimate");
                }
            }
            None => report.push_str("\nFree space unknown"),
        }
        if plan.format == Format::Movie {
            let target = if scene.background == crate::Background::Transparent {
                "prores_ks"
            } else {
                codec
            };
            let status = match encoders.get_or_insert_with(|| codecs(&state.cancel)) {
                Ok(list)
                    if list
                        .lines()
                        .any(|line| line.split_whitespace().nth(1) == Some(target)) =>
                {
                    "listed by FFmpeg"
                }
                Ok(_) => "missing from FFmpeg",
                Err(e) => e.as_str(),
            };
            report.push_str(&format!("\n{target} · {status}"));
        }
    }
    // Stop may have arrived while reading the final scene or listing codecs.
    if state.cancel.load(Ordering::Acquire) {
        return Err("Queue check cancelled".into());
    }
    Ok(report)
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
fn existing(
    path: &Path,
    s: &Scene,
    format: Format,
    key: FrameKey,
    cancel: &AtomicBool,
) -> Result<Option<(u64, u64)>, String> {
    if !path.try_exists().map_err(err)? {
        if path.with_extension("digest").try_exists().map_err(err)? {
            return Err(
                "Frame missing. Enable Rebuild damaged checkpoints to regenerate it.".into(),
            );
        }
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
    file.rewind().map_err(err)?;
    let hash = key.verify(path, file, io::sink(), cancel)?;
    Ok(Some((len, hash)))
}

// A legacy content-only checksum cannot establish which frame it belongs
// to. Treat it as unverified and preserve it in the normal repair flow.
#[derive(Clone, Copy)]
struct FrameKey {
    job: u64,
    frame: u32,
}
impl FrameKey {
    fn marker(self, hash: u64) -> [u8; 20] {
        let mut data = [0; 20];
        data[..8].copy_from_slice(&self.job.to_le_bytes());
        data[8..12].copy_from_slice(&self.frame.to_le_bytes());
        data[12..].copy_from_slice(&hash.to_le_bytes());
        data
    }
    // Cancelling the checksum must leave no half-published frame. A crash
    // between the two publications still requires explicit checkpoint repair.
    fn publish(self, staged: &Path, path: &Path, cancel: &AtomicBool) -> Result<u64, String> {
        let hash = transfer(regular(staged)?, io::sink(), cancel)?;
        tempfile::TempPath::try_from_path(staged.to_owned())
            .map_err(err)?
            .persist_noclobber(path)
            .map_err(err)?;
        export::write_new(&path.with_extension("digest"), |out| {
            out.write_all(&self.marker(hash)).map_err(err)
        })?;
        Ok(hash)
    }
    fn verify(
        self,
        path: &Path,
        input: File,
        out: impl Write,
        cancel: &AtomicBool,
    ) -> Result<u64, String> {
        let mut actual = [0; 20];
        if let Ok(mut file) = regular(&path.with_extension("digest"))
            && file.metadata().map_err(err)?.len() == 20
            && file.read_exact(&mut actual).is_ok()
            && actual[..12] == self.marker(0)[..12]
        {
            let hash = transfer(input, out, cancel)?;
            if actual == self.marker(hash) {
                return Ok(hash);
            }
        }
        Err(format!(
            "Frame identity or checksum missing or changed. {}",
            path.display()
        ))
    }
}
// Only move regular files with known frame names into a new, empty sibling
// directory. Never replace existing backup files or follow reparse points.
fn preserve_damaged(path: &Path, backup: &mut Option<PathBuf>) -> Result<(), String> {
    let marker = path.with_extension("digest");
    let mut inputs = vec![];
    for file in [path, marker.as_path()] {
        if file.try_exists().map_err(err)? {
            regular(file)?;
            inputs.push(file);
        }
    }
    if backup.is_none() {
        *backup = Some(
            tempfile::Builder::new()
                .prefix("damaged-")
                .tempdir_in(path.parent().ok_or("Missing parent folder")?)
                .map_err(err)?
                .keep(),
        );
    }
    let dest = backup.as_ref().unwrap();
    for file in inputs {
        let out = dest.join(file.file_name().ok_or("Missing filename")?);
        if out.try_exists().map_err(err)? {
            return Err("Backup already exists".into());
        }
        std::fs::rename(file, out).map_err(err)?;
    }
    Ok(())
}
fn process(
    job: &Job,
    state: &State,
    settings: Settings,
    renderer: &mut Option<Renderer>,
) -> Result<(), String> {
    let path = &job.path;
    let (s, plan, identity) = restore(path, Some((job, &state.cancel)))?;
    // Keep a constant-size fingerprint of the exact sequence checked here,
    // even for many millions of frames or if both image and marker change.
    let mut sequence = OFFSET;
    let n = plan.checkpoint_count(&s);
    if plan.format == Format::Movie {
        export::destination(&path.join(movie_name(&s)))?;
    }

    let mut bytes = 0u64;
    let mut backup = None;
    let mut staging = None;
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
            encode(job, &s, plan, state, settings, true, sequence)?;
        }
        let frame = frame_path(path, plan, i);
        let f = plan.frame.unwrap_or(i);
        let key = FrameKey {
            job: identity,
            frame: f,
        };
        let reusable = match existing(&frame, &s, plan.format, key, &state.cancel) {
            Ok(value) => value,
            Err(msg) if state.cancel.load(Ordering::Acquire) => return Err(msg),
            Err(_) if settings.repair => {
                state.wait()?;
                preserve_damaged(&frame, &mut backup)?;
                None
            }
            Err(msg) => {
                return Err(format!(
                    "{msg} Enable Rebuild damaged checkpoints to keep the originals and try again."
                ));
            }
        };
        if let Some((size, hash)) = reusable {
            sequence = extend(sequence, &hash.to_le_bytes());
            bytes = bytes.saturating_add(size);
            state.update("Reusing", i + 1, n, 0., bytes);
            continue;
        }
        if renderer.is_none() {
            state.update("Starting renderer", i, n, 0., bytes);
            *renderer = Some(Renderer::for_adapter(&s.visual.gpu)?);
        }
        let r = renderer.as_mut().unwrap();
        let started = Instant::now();
        if staging.is_none() {
            staging = Some(tempfile::tempdir_in(path).map_err(err)?);
        }
        let staged = staging.as_ref().unwrap().path().join("frame");
        match plan.format {
            Format::Png | Format::Movie => {
                export::still_validated(&staged, &s, r, f, &state.cancel)
            }
            Format::Png16 | Format::Exr => precision::render_validated(
                &staged,
                &s,
                r,
                f,
                &state.cancel,
                plan.format == Format::Exr,
            ),
        }
        .map_err(|e| format!("Frame {f} failed. {e}"))?;
        let hash = key.publish(&staged, &frame, &state.cancel)?;
        sequence = extend(sequence, &hash.to_le_bytes());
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
    // Release GPU memory during the potentially long encoding phase.
    if plan.format == Format::Movie {
        *renderer = None;
        encode(job, &s, plan, state, settings, false, sequence)?;
    }
    Ok(())
}

fn encode(
    job: &Job,
    s: &Scene,
    plan: Plan,
    state: &State,
    settings: Settings,
    probe: bool,
    expected: u64,
) -> Result<(), String> {
    let path = &job.path;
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
    cmd.arg(&tmp);
    export::run_encoder(cmd, &state.cancel, |pipe| {
        let mut elapsed = Duration::ZERO;
        let mut sequence = OFFSET;
        for i in 0..n {
            state.wait()?;
            let start = Instant::now();
            let frame = i % s.count();
            let file = frame_path(path, plan, frame);
            let key = FrameKey {
                job: job.identity,
                frame,
            };
            let hash = key.verify(&file, regular(&file)?, &mut *pipe, &state.cancel)?;
            sequence = extend(sequence, &hash.to_le_bytes());
            if probe || frame + 1 == s.count() {
                if sequence != expected {
                    return Err("Checkpoints changed during encoding. Restart the queue.".into());
                }
                sequence = OFFSET;
            }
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
    let mut renderer = None;
    loop {
        state.wait()?;
        let Some(job) = state.queue.lock().unwrap().front().cloned() else {
            return Ok(());
        };
        state.status.lock().unwrap().folder = job.path.clone();
        state.update("Checking scene", 0, 1, 0., 0);
        process(&job, state, settings, &mut renderer)?;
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
    fn old_job_requeues_without_reusing_or_changing_originals() {
        let tmp = tempfile::tempdir().unwrap();
        let s = sample();
        let plan = Plan {
            format: Format::Png,
            frame: Some(1),
        };
        let original = prepare(tmp.path(), &s, plan).unwrap();
        let path = &original.path;
        let manifest = path.join(MANIFEST);
        let mut m: Manifest = serde_json::from_reader(File::open(&manifest).unwrap()).unwrap();
        m.version = "0.6.1".into();
        // Historical manifests omitted both optional fields entirely.
        let old = serde_json::to_vec(&serde_json::json!({
            "version":m.version,
            "plan":m.plan,
            "scene_digest":m.scene_digest
        }))
        .unwrap();
        std::fs::write(&manifest, &old).unwrap();
        let frame = frame_path(path, plan, 0);
        std::fs::write(&frame, b"legacy").unwrap();
        assert!(recover_job(path.clone(), false).is_err());
        let list = discover(tmp.path()).unwrap();
        assert!(!list[0].resumable && list[0].requeue);
        let new = recover_job(path.clone(), true).unwrap();
        assert_ne!(&new.path, path);
        assert_eq!(restore(&new.path, None).unwrap().1.frame, Some(1));
        assert!(!frame_path(&new.path, plan, 0).exists());
        assert_eq!(std::fs::read(&frame).unwrap(), b"legacy");
        assert_eq!(std::fs::read(&manifest).unwrap(), old);
        let state = State::default();
        state.insert(new).unwrap();
        let report = preflight(&state, "libx264").unwrap();
        assert!(report.contains("Frame 1 only") && !report.contains("Blocked"));
        std::fs::write(path.join(SCENE), b"changed").unwrap();
        assert!(recover_job(path.clone(), true).is_err());
    }

    #[test]
    fn stale_and_cancelled_checks_are_not_reported_as_current() {
        let mut queue = Batch::default();
        queue
            .background(&egui::Context::default(), "Checking", |_| {
                Ok("Old encoder available".into())
            })
            .unwrap();
        queue.checking = true;
        queue.worker.take().unwrap().join().unwrap();
        queue.invalidate_preflight();
        assert!(!queue.checking);
        assert!(queue.state.status.lock().unwrap().message.is_empty());
        queue.cancel();
        assert!(preflight(&queue.state, "libx264").is_err());
    }

    #[test]
    fn cancelled_preparation_never_publishes_a_job() {
        let tmp = tempfile::tempdir().unwrap();
        let s = sample();
        let plan = Batch::default().plan(0);
        let cancel = AtomicBool::new(true);
        assert!(prepare_checked(tmp.path(), &s, plan, &cancel).is_err());
        let file = tmp.path().join("partial.json");
        let mut writes = 0;
        assert!(
            export::save_with(&file, &s, |_| {
                writes += 1;
                checkpoint(&cancel)
            })
            .is_err()
        );
        assert!(writes > 0); // BufWriter can retry the failed flush on drop.
        assert!(!file.exists());
        assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
        let job = prepare(tmp.path(), &s, plan).unwrap();
        for fresh in [true, false] {
            assert!(recover_checked(job.path.clone(), fresh, &cancel).is_err());
        }
        assert_eq!(tmp.path().read_dir().unwrap().count(), 1);
        assert!(restore(&job.path, None).is_ok());
    }

    #[test]
    fn queue_finishes_without_panel_polling_and_refreshes_saved_movies() {
        let tmp = tempfile::tempdir().unwrap();
        let mut queue = Batch::default();
        let job = prepare(tmp.path(), &sample(), queue.plan(0)).unwrap();
        queue.scan_folder = Some(tmp.path().to_owned());
        queue.discovered = discover(tmp.path()).unwrap();
        assert!(queue.discovered[0].resumable);
        let movie = job.path.join("movie.mp4");
        std::fs::write(&movie, b"present").unwrap();
        // Completing an empty run models the state after a movie is published.
        // A stale saved list must refresh when next viewed, even off the Queue tab.
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run_ui(Default::default(), |_| {});
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let state = queue.state.clone();
        ctx.set_request_repaint_callback(move |_| {
            let _ = tx.send(state.finished.load(Ordering::Acquire));
        });
        queue.start(&ctx);
        assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap());
        assert!(!queue.active());
        queue.worker.take().unwrap().join().unwrap();
        queue.refresh_if_needed(&ctx);
        assert!(queue.discovered.is_empty());
        let list = queue
            .scanning
            .take()
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(list[0].movie.as_ref(), Some(&movie));
        assert!(!list[0].resumable);
    }
    #[test]
    fn background_enqueue_saves_the_submitted_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let mut queue = Batch::default();
        let mut s = sample();
        queue
            .enqueue_async(&egui::Context::default(), &s, tmp.path(), 0)
            .unwrap();
        s.seed += 1;
        queue.worker.take().unwrap().join().unwrap();
        let job = queue.state.queue.lock().unwrap().front().unwrap().clone();
        assert_ne!(restore(&job.path, None).unwrap().0.seed, s.seed);
    }

    #[test]
    fn snapshot_mismatch_and_existing_outputs() {
        let tmp = tempfile::tempdir().unwrap();
        let mut queue = Batch::default();
        let mut s = sample();
        queue.enqueue(&s, tmp.path(), 0).unwrap();
        s.seed += 1;
        let first = queue.state.queue.lock().unwrap().front().unwrap().clone();
        assert_ne!(restore(&first.path, None).unwrap().0.seed, s.seed);
        let movie = first.path.join(movie_name(&s));
        std::fs::write(&movie, b"existing").unwrap();
        assert!(recover_job(first.path.clone(), false).is_err());
        assert_eq!(
            discover(tmp.path()).unwrap()[0].movie.as_ref(),
            Some(&movie)
        );
        assert!(
            preflight(&queue.state, "libx264")
                .unwrap()
                .contains("Blocked · Movie present")
        );
        assert!(process(&first, &queue.state, Settings::default(), &mut None).is_err());
        assert_eq!(std::fs::read(&movie).unwrap(), b"existing");
        std::fs::write(first.path.join(SCENE), serde_json::to_vec(&s).unwrap()).unwrap();
        assert!(restore(&first.path, None).is_err());
    }

    #[test]
    fn recover_unstarted_job_and_detect_same_length_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = sample();
        s.repeats = 5;
        let mut first = Batch::default();
        first.enqueue(&s, tmp.path(), 0).unwrap();
        drop(first);
        let path = tmp
            .path()
            .read_dir()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let saved = discover(tmp.path()).unwrap();
        assert_eq!(saved.len(), 1);
        assert!(saved[0].label.starts_with("Pending"));
        let recovered = Batch::default();
        recovered.recover(path.clone()).unwrap();
        assert!(recovered.recover(path.clone()).is_err());
        let (_, plan, identity) = restore(&path, None).unwrap();
        assert_eq!(plan.checkpoint_count(&s), 3);
        assert_eq!(plan.count(&s), 15);
        let file = frame_path(&path, plan, 0);
        let key = FrameKey {
            job: identity,
            frame: 0,
        };
        let cancel = &recovered.state.cancel;
        let verify = || key.verify(&file, regular(&file).unwrap(), io::sink(), cancel);
        std::fs::write(&file, b"original").unwrap();
        assert!(verify().is_err());
        let staged = file.with_extension("stage");
        std::fs::rename(&file, &staged).unwrap();
        key.publish(&staged, &file, cancel).unwrap();
        verify().unwrap();
        std::fs::write(&file, b"replaced").unwrap();
        assert!(verify().is_err());
        let manifest = path.join(MANIFEST);
        let mut m: Manifest = serde_json::from_reader(File::open(&manifest).unwrap()).unwrap();
        m.font_digest = Some(123);
        std::fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(restore(&path, None).is_err());
    }
    #[test]
    fn reject_replaced_job_before_repair() {
        let tmp = tempfile::tempdir().unwrap();
        let s = sample();
        let plan = Plan {
            format: Format::Movie,
            frame: None,
        };
        let a = prepare(tmp.path(), &s, plan).unwrap();
        let b = prepare(
            tmp.path(),
            &Scene {
                seed: s.seed.wrapping_add(1),
                ..s
            },
            plan,
        )
        .unwrap();
        for file in [MANIFEST, SCENE] {
            std::fs::copy(b.path.join(file), a.path.join(file)).unwrap();
        }
        let frame = frame_path(&a.path, plan, 0);
        std::fs::write(&frame, b"preserve").unwrap();
        let error = process(
            &a,
            &State::default(),
            Settings {
                repair: true,
                ..Default::default()
            },
            &mut None,
        )
        .unwrap_err();
        assert!(error.contains("manifest changed"));
        assert_eq!(std::fs::read(frame).unwrap(), b"preserve");
    }
    #[test]
    fn checkpoints_require_matching_job_frame_and_stream_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("frame.png");
        let key = FrameKey { job: 7, frame: 2 };
        let cancel = &AtomicBool::new(false);
        std::fs::write(&file, b"original").unwrap();
        let staged = file.with_extension("stage");
        std::fs::rename(&file, &staged).unwrap();
        key.publish(&staged, &file, cancel).unwrap();
        let verify = |candidate: FrameKey, out: &mut Vec<u8>| {
            candidate.verify(&file, regular(&file).unwrap(), out, cancel)
        };
        assert!(verify(FrameKey { job: 8, ..key }, &mut Vec::new()).is_err());
        assert!(verify(FrameKey { frame: 3, ..key }, &mut Vec::new()).is_err());
        verify(key, &mut Vec::new()).unwrap();
        std::fs::write(&file, b"replaced").unwrap();
        let mut pipe = Vec::new();
        assert!(verify(key, &mut pipe).is_err());
        assert_eq!(pipe, b"replaced");
        std::fs::write(
            file.with_extension("digest"),
            digest(&file).unwrap().to_le_bytes(),
        )
        .unwrap();
        assert!(verify(key, &mut Vec::new()).is_err());
    }
    #[test]
    fn cancelled_checksum_does_not_publish_a_partial_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path().join("stage");
        let dest = dir.path().join("frame.png");
        std::fs::write(&staged, b"pending").unwrap();
        let key = FrameKey { job: 1, frame: 0 };
        assert!(key.publish(&staged, &dest, &AtomicBool::new(true)).is_err());
        assert!(!dest.exists());
        assert!(!dest.with_extension("digest").exists());
        std::fs::write(&dest, b"existing").unwrap();
        assert!(
            key.publish(&staged, &dest, &AtomicBool::new(false))
                .is_err()
        );
        assert_eq!(std::fs::read(dest).unwrap(), b"existing");
    }
    #[test]
    fn checksum_stops_between_chunks() {
        let cancel = AtomicBool::new(false);
        let mut reads = 0;
        struct Source<'a>(&'a AtomicBool, &'a mut usize);
        impl Read for Source<'_> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                *self.1 += 1;
                assert_eq!(*self.1, 1);
                self.0.store(true, Ordering::Release);
                Ok(buf.len())
            }
        }
        assert!(
            transfer(Source(&cancel, &mut reads), io::sink(), &cancel)
                .unwrap_err()
                .contains("cancelled")
        );
        assert_eq!(reads, 1);
    }
    #[test]
    fn queued_variation_preserves_selected_still() {
        let mut queue = Batch::default();
        queue.still = true;
        queue.format = Format::Png16;
        let tmp = tempfile::tempdir().unwrap();
        queue.enqueue(&sample(), tmp.path(), 2).unwrap();
        let job = queue.state.queue.lock().unwrap().front().unwrap().clone();
        assert_eq!(restore(&job.path, None).unwrap().1.frame, Some(2));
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
            let (_, plan, identity) = restore(&path, None).unwrap();
            let f = frame_path(&path, plan, 0);
            let hash = digest(&f).unwrap();
            let job = Job {
                path: path.clone(),
                identity,
                label: plan.label(&s),
            };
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
                assert!(
                    existing(
                        &f,
                        &other,
                        Format::Exr,
                        FrameKey {
                            job: identity,
                            frame: 1
                        },
                        &queue.state.cancel
                    )
                    .is_err()
                );
            }
            process(&job, &queue.state, Settings::default(), &mut None).unwrap();
            assert_eq!(digest(&f).unwrap(), hash);
            File::options()
                .write(true)
                .open(&f)
                .unwrap()
                .set_len(64)
                .unwrap();
            assert!(process(&job, &queue.state, Settings::default(), &mut None).is_err());
            process(
                &job,
                &queue.state,
                Settings {
                    repair: true,
                    ..Default::default()
                },
                &mut None,
            )
            .unwrap();
            assert_eq!(digest(&f).unwrap(), hash);
            let preserved = path
                .read_dir()
                .unwrap()
                .flatten()
                .find(|e| e.file_name().to_string_lossy().starts_with("damaged-"))
                .unwrap();
            assert_eq!(
                preserved
                    .path()
                    .join(f.file_name().unwrap())
                    .metadata()
                    .unwrap()
                    .len(),
                64
            );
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
            s.repeats = 2;
            s.width = 640;
            s.height = 360;
            if alpha {
                s.background = crate::Background::Transparent;
            }
            let mut queue = Batch::default();
            queue.enqueue(&s, tmp.path(), 0).unwrap();
            let first = queue.state.queue.lock().unwrap().front().unwrap().clone();
            let (_, plan, identity) = restore(&first.path, None).unwrap();
            let f = frame_path(&first.path, plan, 0);
            let staged = f.with_extension("stage");
            export::still(
                &staged,
                &s,
                &mut Renderer::new().unwrap(),
                0,
                &queue.state.cancel,
            )
            .unwrap();
            FrameKey {
                job: identity,
                frame: 0,
            }
            .publish(&staged, &f, &queue.state.cancel)
            .unwrap();
            let timestamp = f.metadata().unwrap().modified().unwrap();
            process(&first, &queue.state, settings, &mut None).unwrap();
            assert!(!frame_path(&first.path, plan, s.count()).exists());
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
            assert_eq!(video["nb_frames"], "6");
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
