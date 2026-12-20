//! One-use checkpoint for a confirmed Windows update. Normal launches never scan
//! for snapshots or change the user's random-start / reopen-last preference.
use super::*;
use std::path::Path;

#[derive(serde::Serialize, serde::Deserialize)]
struct Session {
    page: Page,
    frame: u32,
    looping: bool,
    playing: bool,
    preview_rate: f64,
    adaptive: bool,
    smooth_playback: bool,
    suspend: bool,
    focus: bool,
    limit: u32,
    current_path: Option<PathBuf>,
    dirty: bool,
}

fn root() -> Result<PathBuf, String> {
    crate::data_path("UpdateSessions").ok_or_else(|| "No local update folder.".into())
}
impl Studio {
    pub(super) fn prepare_update(&mut self, installer: github::Installer) -> Result<(), String> {
        if self.job.is_some() || self.batch.active() || self.take.is_some() || self.closing {
            return Err("Finish the current operation before updating.".into());
        }
        if self.pending.is_some() || self.desk.has_draft() || self.rate_error.is_some() {
            return Err(
                "Resolve the import preview, keyframe draft or frame rate before updating.".into(),
            );
        }
        self.prefs.write()?;
        let parent = root()?;
        std::fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
        let dir = tempfile::Builder::new()
            .prefix("session-")
            .rand_bytes(24)
            .tempdir_in(parent)
            .map_err(|e| e.to_string())?;
        let path = dir.path();
        let snapshot = path.join("scene.json");
        export::save(&snapshot, &self.scene)?;
        // A scene which cannot be reopened must never replace the running window.
        export::load(&snapshot)?;
        let session = Session {
            page: self.page,
            frame: self.frame(),
            looping: self.looping,
            playing: self.playing,
            preview_rate: self.preview_rate,
            adaptive: self.desk.adaptive,
            smooth_playback: self.desk.smooth_playback,
            suspend: self.desk.suspend,
            focus: self.desk.focus,
            limit: self.desk.limit,
            current_path: self.current_path.clone(),
            dirty: self.dirty(),
        };
        export::write_new(&path.join("session.json"), |file| {
            serde_json::to_writer(file, &session).map_err(|e| e.to_string())
        })?;
        installer
            .launch(path)
            .map_err(|e| format!("Could not prepare Windows Installer. {e}"))?;
        let _ = dir.keep();
        Ok(())
    }

    pub(super) fn resume_update(&mut self, token: &str) -> Result<(), String> {
        let id = token
            .strip_prefix("session-")
            .ok_or("Invalid update session.")?;
        if id.len() != 24 || !id.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return Err("Invalid update session.".into());
        }
        let dir = root()?.join(token);
        let metadata = dir.join("session.json");
        let snapshot = dir.join("scene.json");
        let state: Session =
            serde_json::from_slice(&std::fs::read(&metadata).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        let scene = export::load(&snapshot)
            .map_err(|e| format!("Could not restore {}. {e}", snapshot.display()))?;
        self.palettes.loaded(&scene.palette);
        self.rate = scene.rate_name();
        self.scene = scene;
        self.baseline = self.scene.clone();
        self.current_path = state.current_path.filter(|p| p.is_file());
        self.recovered = state.dirty;
        self.page = state.page;
        self.looping = state.looping;
        self.preview_rate = state.preview_rate.clamp(0.25, 2.);
        self.desk.adaptive = state.adaptive;
        self.desk.smooth_playback = state.smooth_playback;
        self.desk.limit = state.limit.clamp(480, 1280);
        self.desk.suspend = state.suspend;
        self.desk.focus = state.focus;
        self.seek_frame(state.frame);
        self.playing = state.playing && !self.prefs.reduced;
        let outcome = std::env::var("CODETHREAD_UPDATE_RESULT").unwrap_or_default();
        let status = match outcome.as_str() {
            "0" => "Update installed. Session restored.",
            "3010" => "Session restored. Restart Windows to finish the update.",
            "1602" => "Installation cancelled. Session restored.",
            _ => "Installation did not finish. Session restored.",
        };
        self.note(Ok(if self.recovered {
            format!("{status} Use Save as to keep your unsaved changes.")
        } else {
            status.into()
        }));
        if let Err(e) = remove_session(&dir) {
            self.note(Err(format!(
                "{status} Temporary files remain in {}. {e}",
                dir.display()
            )));
        }
        Ok(())
    }
}

fn remove_session(dir: &Path) -> std::io::Result<()> {
    for name in [
        "scene.json",
        "session.json",
        "ready",
        "confirmed",
        "CodeThread.msi",
    ] {
        if let Err(e) = std::fs::remove_file(dir.join(name))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e);
        }
    }
    std::fs::remove_dir(dir)
}
