//! Update offers use a fixed repository, numeric asset IDs and local package names.
//! Release notes are untrusted plain text, never commands or download URLs.
use super::*;
use std::io::Write;
const RELEASE: &str = "https://github.com/cantwalkwontrun/CodeThread/releases/latest";
const MAX: u64 = 128 * 1024 * 1024;

#[derive(Clone)]
struct Package {
    id: u64,
    digest: String,
    size: u64,
}
pub(in crate::studio) struct Installer(Vec<u8>);
impl Installer {
    pub(in crate::studio) fn launch(self, dir: &std::path::Path) -> std::io::Result<()> {
        use std::io::Error;
        let system = PathBuf::from(
            std::env::var_os("SystemRoot")
                .ok_or_else(|| Error::other("Windows directory unavailable"))?,
        )
        .join("System32");
        let hash = digest(&self.0).map_err(Error::other)?;
        let mut file = std::fs::File::create_new(dir.join("CodeThread.msi"))?;
        file.write_all(&self.0)?;
        file.sync_all()?;
        drop(file);
        let mut command = Command::new(system.join("WindowsPowerShell/v1.0/powershell.exe"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut waiter = command
            .current_dir(&system)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("update_wait.ps1"),
            ])
            .env("CODETHREAD_PARENT_PID", std::process::id().to_string())
            .env("CODETHREAD_UPDATE_PROGRAM", std::env::current_exe()?)
            .env("CODETHREAD_UPDATE_FOLDER", dir)
            .env("CODETHREAD_UPDATE_HASH", hash)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        // Never close on a missing or blocked helper. The helper cannot start
        // installation until the confirmation file exists and this process exits.
        let ready = dir.join("ready");
        let start = Instant::now();
        let result = loop {
            match waiter.try_wait() {
                Ok(Some(_)) => {
                    break Err(Error::other(
                        "The update helper could not verify the package or start.",
                    ));
                }
                Err(e) => break Err(e),
                Ok(None) => {}
            }
            if ready.is_file() {
                break std::fs::write(dir.join("confirmed"), b"yes");
            }
            if start.elapsed() > Duration::from_secs(10) {
                break Err(Error::other("The update helper did not respond."));
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        if result.is_err() {
            let _ = waiter.kill();
            let _ = waiter.wait();
        }
        result
    }
}
#[cfg(windows)]
fn digest(data: &[u8]) -> Result<String, String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut hash = [0u8; 32];
    let length = u32::try_from(data.len()).map_err(|_| "Package too large.")?;
    // The system hash provider reads data and fills the fixed SHA-256 buffer.
    let code = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            length,
            hash.as_mut_ptr(),
            32,
        )
    };
    if code != 0 {
        return Err("Windows could not verify this download.".into());
    }
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(64);
    for byte in hash {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}
#[cfg(not(windows))]
fn digest(_: &[u8]) -> Result<String, String> {
    Err("Use the releases page on this platform.".into())
}

impl Package {
    fn fetch(self, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
        let bytes = download("", Some(self.id), cancel, true)
            .map_err(|_| "Download failed. Check your connection and try again.")?;
        if bytes.len() as u64 != self.size || digest(&bytes)? != self.digest {
            return Err(
                "The download did not match GitHub’s SHA-256 digest. The file was discarded."
                    .into(),
            );
        }
        Ok(bytes)
    }
}
type Transfer = mpsc::Receiver<Result<Vec<u8>, String>>;
pub(super) struct Offer {
    mark: Option<TextureHandle>,
    version: String,
    same: bool,
    notes: Vec<String>,
    portable: bool,
    name: String,
    package: Option<Package>,
    pending: Option<Transfer>,
    verified: Option<Vec<u8>>,
    cancel: Arc<AtomicBool>,
    error: Option<String>,
    saved: bool,
}
impl Drop for Offer {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
fn notes(body: &str) -> Vec<String> {
    let bounded = body
        .chars()
        .take(16000)
        .filter(|c| !c.is_control() || *c == '\n')
        .collect::<String>();
    let lines = bounded.lines().map(str::trim).collect::<Vec<_>>();
    let section = lines.iter().position(|s| {
        matches!(
            s.trim_start_matches('#').trim().to_lowercase().as_str(),
            "what's new" | "what’s new" | "changes" | "highlights"
        )
    });
    let mut out = Vec::new();
    for line in lines.iter().skip(section.map_or(0, |i| i + 1)) {
        if section.is_some() && line.starts_with('#') {
            break;
        }
        let text = line
            .trim_start_matches('#')
            .trim()
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .replace("**", "")
            .replace('`', "");
        if !text.is_empty() {
            out.push(text);
        }
    }
    if out.is_empty() {
        out.push("No release notes were provided. You can review the release on GitHub.".into());
    }
    out
}
// Only the per-user MSI location is replaced by Windows Installer. A
// standalone copy must not launch an MSI then reopen its own old binary.
fn installed_executable(exe: &std::path::Path, local: Option<&std::path::Path>) -> bool {
    if !cfg!(windows) || exe.with_file_name("portable.flag").exists() {
        return false;
    }
    local.is_some_and(|root| {
        let expected = root
            .join("Programs")
            .join("CodeThread")
            .join("CodeThread.exe");
        std::fs::canonicalize(expected)
            .is_ok_and(|path| std::fs::canonicalize(exe).is_ok_and(|p| p == path))
    })
}

#[test]
#[cfg(windows)]
fn only_installed_copy_uses_msi() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path();
    let install = local.join("Programs/CodeThread");
    std::fs::create_dir_all(&install).unwrap();
    let exe = install.join("CodeThread.exe");
    std::fs::write(&exe, []).unwrap();
    let copy = local.join("CodeThread.exe");
    std::fs::copy(&exe, &copy).unwrap();
    assert!(installed_executable(&exe, Some(local)));
    assert!(!installed_executable(&copy, Some(local)));
    assert!(!installed_executable(&exe, None));
    std::fs::write(install.join("portable.flag"), []).unwrap();
    assert!(!installed_executable(&exe, Some(local)));
}

impl Offer {
    pub(super) fn new(release: &Published, v: &str, same: bool) -> Self {
        let portable = std::env::current_exe().ok().is_none_or(|exe| {
            !installed_executable(
                &exe,
                std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .as_deref(),
            )
        });
        let suffix = if portable { "-Portable.zip" } else { ".msi" };
        let name = format!("CodeThread-{v}-Windows-x64{suffix}");
        let package = release
            .assets
            .iter()
            .find(|a| a.name == name && cfg!(windows) && (1..=MAX).contains(&a.size))
            .and_then(|a| {
                let hash = a.digest.as_deref()?.strip_prefix("sha256:")?;
                (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Package {
                    id: a.id,
                    size: a.size,
                    digest: hash.to_ascii_lowercase(),
                })
            });
        Self {
            mark: None,
            version: v.to_owned(),
            same,
            notes: notes(release.body.as_deref().unwrap_or_default()),
            portable,
            name,
            package,
            pending: None,
            verified: None,
            cancel: Arc::default(),
            error: None,
            saved: false,
        }
    }
    fn start(&mut self, ctx: &Context) {
        let Some(pkg) = self.package.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let cancel = self.cancel.clone();
        let wake = ctx.clone();
        self.error = None;
        match std::thread::Builder::new()
            .name("update-download".into())
            .spawn(move || {
                let result = pkg.fetch(&cancel);
                if tx.send(result).is_ok() {
                    wake.request_repaint();
                }
            }) {
            Ok(_) => self.pending = Some(rx),
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        match rx.try_recv() {
            Ok(Ok(bytes)) => self.verified = Some(bytes),
            Ok(Err(e)) => self.error = Some(e),
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => self.error = Some("Download interrupted.".into()),
        }
        self.pending = None;
    }
    fn save_zip(&mut self, bytes: Vec<u8>) {
        let Some(path) = save_dialog("zip", &self.name) else {
            self.verified = Some(bytes);
            return;
        };
        let write = || -> std::io::Result<()> {
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
            {
                return Err(std::io::Error::other("Choose a .zip filename."));
            }
            let mut file = tempfile::NamedTempFile::new_in(
                path.parent()
                    .ok_or_else(|| std::io::Error::other("Choose a destination."))?,
            )?;
            file.write_all(&bytes)?;
            file.persist_noclobber(&path)?;
            Ok(())
        };
        match write() {
            Ok(()) => {
                self.saved = true;
                self.error = None;
            }
            Err(e) => {
                self.error = Some(format!("Choose a new ZIP filename. {e}"));
                self.verified = Some(bytes);
            }
        }
    }
    fn header(&mut self, ui: &mut Ui) {
        let mark = self.mark.get_or_insert_with(|| {
            let image = ::image::load_from_memory(include_bytes!("../assets/CodeThread.png"))
                .expect("Bundled CodeThread icon")
                .thumbnail(144, 144)
                .into_rgba8();
            ui.ctx().load_texture(
                "CodeThread update mark",
                ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                ),
                TextureOptions::LINEAR,
            )
        });
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(60., 60.), Sense::hover());
            let p = ui.painter();
            let tile = Rect::from_min_size(r.min, vec2(54., 54.));
            p.rect_filled(tile, 15, INK);
            p.image(
                mark.id(),
                tile.shrink(3.),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );

            // Keep the arrow clear of the central thread at every display scale.
            let c = r.max - vec2(12., 12.);
            p.circle_filled(c, 12., INK);
            p.circle_filled(c, 10., MINT);
            let stroke = Stroke::new(2., INK);
            p.line_segment([c + vec2(0., 5.), c - vec2(0., 5.)], stroke);
            p.add(Shape::line(
                vec![c + vec2(-5., 0.), c - vec2(0., 5.), c + vec2(5., 0.)],
                stroke,
            ));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                ui.heading(RichText::new("What’s new").size(25.).strong());
                ui.horizontal_wrapped(|ui| {
                    ui.label(concat!("v", env!("CARGO_PKG_VERSION"), " installed"));
                    let (arrow, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
                    let mid = arrow.center();
                    let stroke = Stroke::new(1.5, MUTED);
                    ui.painter()
                        .line_segment([mid - vec2(7., 0.), mid + vec2(6., 0.)], stroke);
                    ui.painter().add(Shape::line(
                        vec![mid + vec2(2., -4.), mid + vec2(6., 0.), mid + vec2(2., 4.)],
                        stroke,
                    ));
                    ui.label(
                        RichText::new(if self.same {
                            "New build available".into()
                        } else {
                            format!("v{} available", self.version)
                        })
                        .color(MINT)
                        .strong(),
                    );
                });
            });
        });
    }
    pub(super) fn show(&mut self, ctx: &Context, busy: bool) -> (bool, Option<Installer>) {
        self.poll();
        let mut close = false;
        let mut install = None;
        let downloading = self.pending.is_some();
        let ready = self.verified.is_some();
        let blocked = busy && !self.portable;
        let modal = dialogue(ctx, Id::unique("update-offer"), 506., |ui| {
            self.header(ui);
            ui.add_space(3.);
            if self.same {
                ui.small(
                    "This build replaces the installed version. Notes cover the full release.",
                );
            }
            ScrollArea::vertical()
                .id_salt("release-text")
                .auto_shrink([false, true])
                .max_height((ctx.content_rect().height() * 0.33).clamp(92., 220.))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width().max(1.));
                    for item in &self.notes {
                        ui.add(
                            Label::new(
                                RichText::new(item)
                                    .size(ui.text_style_height(&TextStyle::Body).max(14.) - 1.),
                            )
                            .wrap(),
                        );
                    }
                });
            ui.separator();
            let message = if self.saved {
                "ZIP saved. Extract it into a new folder and copy your Data folder before switching."
            } else if self.package.is_none() {
                "A verified package is unavailable here. Review the release on GitHub."
            } else if blocked {
                "Finish active jobs, resolve import previews and apply or cancel draft edits before installing."
            } else if self.portable {
                "Save the verified portable ZIP separately. Your current folder stays unchanged."
            } else if ready {
                "Download verified. CodeThread will save a temporary copy of your session, close for installation, then reopen with your scene and settings."
            } else {
                "The MSI is unsigned. CodeThread will verify its SHA-256 against GitHub and ask before closing."
            };
            Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .inner_margin(12)
                .corner_radius(10)
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(16., 18.), Sense::hover());
                        let p = ui.painter();
                        p.circle_stroke(r.center(), 7., Stroke::new(1.2, MUTED));
                        p.circle_filled(r.center() - vec2(0., 3.), 1., MUTED);
                        p.line_segment(
                            [r.center(), r.center() + vec2(0., 4.)],
                            Stroke::new(1.5, MUTED),
                        );
                        ui.add(Label::new(message).wrap());
                    });
                });
            if let Some(error) = &self.error {
                ui.colored_label(AMBER, error);
            }
            if downloading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Downloading and verifying…");
                });
            }
            dialog_footer(ui, |ui| {
                if !self.saved
                    && !downloading
                    && let Some(package) = &self.package
                {
                    let label = match (self.portable, ready) {
                        (true, false) => "Download ZIP",
                        (true, true) => "Save ZIP…",
                        (false, false) => "Download update",
                        (false, true) => "Install and reopen",
                    };
                    if ui
                        .add_enabled(!blocked, dialog_primary(label))
                        .on_hover_text(if ready {
                            if self.portable {
                                "Save the verified archive to a new file."
                            } else {
                                "Continue to Windows Installer after resolving any unsaved changes."
                            }
                            .to_owned()
                        } else {
                            format!(
                                "Download {:.1} MB from GitHub and verify SHA-256.",
                                package.size as f64 / 1_000_000.
                            )
                        })
                        .on_disabled_hover_text(
                            "Wait for the current job and export queue to finish.",
                        )
                        .clicked()
                    {
                        if let Some(bytes) = self.verified.take() {
                            if self.portable {
                                self.save_zip(bytes);
                            } else {
                                install = Some(Installer(bytes));
                                close = true;
                            }
                        } else {
                            self.start(ctx);
                        }
                    }
                }
                let label = if self.saved {
                    "Done"
                } else if downloading {
                    "Cancel"
                } else {
                    "Later"
                };
                if ui
                    .add(dialog_secondary(label))
                    .on_hover_text("Return to the editor. Check for updates again at any time.")
                    .clicked()
                {
                    close = true;
                }
                if ui
                    .link("Release notes")
                    .on_hover_text("View the complete release on GitHub.")
                    .clicked()
                    && let Err(e) = Command::new("explorer.exe").arg(RELEASE).spawn()
                {
                    self.error = Some(e.to_string());
                }
            });
        });
        (close || modal.should_close(), install)
    }
}
