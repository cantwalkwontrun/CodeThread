use eframe::egui::{self, Ui};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Input {
    #[default]
    Folder,
    File,
    Marker,
    Buffer,
}
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Profile {
    #[serde(default)]
    id: String,
    name: String,
    input: Input,
    variable: String,
    extension: String,
}
impl Profile {
    fn args(&self) -> String {
        let flag = match self.input {
            Input::Buffer => "--editor-stdin",
            Input::Marker => "--project-file",
            _ => "--open",
        };
        format!(r#"{flag} "{}""#, self.variable.trim())
    }
    fn checked(&self) -> Result<Self, String> {
        let mut p = self.clone();
        p.name = p.name.trim().into();
        p.variable = p.variable.trim().into();
        p.extension = p
            .extension
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        if p.name.is_empty() || p.variable.is_empty() || p.variable.contains(['"', '\r', '\n']) {
            return Err("Enter an IDE name and path variable without quotes.".into());
        }
        if matches!(p.input, Input::Buffer | Input::Folder) {
            p.extension.clear();
        }
        if !p
            .extension
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("Use one extension, e.g. myproj, or leave it blank.".into());
        }
        Ok(p)
    }
}
fn save(path: &Path, profiles: &[Profile]) -> Result<(), String> {
    let dir = path.parent().ok_or("No profile directory")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(temp.as_file(), profiles).map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
fn read(path: &Path) -> Result<Vec<Profile>, String> {
    match fs::read(path) {
        Ok(data) => {
            let mut list: Vec<Profile> = serde_json::from_slice(&data)
                .map_err(|e| format!("Cannot load IDE profiles. {e}"))?;
            for p in &mut list {
                if p.id.is_empty() {
                    p.id = format!("legacy-{:x}", crate::structure::hash(&p.name))
                }
            }
            Ok(list)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.to_string()),
    }
}
pub fn marker(path: &Path) -> Result<PathBuf, String> {
    let file = path.canonicalize().map_err(|e| e.to_string())?;
    let dir = file
        .parent()
        .filter(|p| p.parent().is_some() && file.is_file())
        .ok_or("Choose a project file inside a project directory.")?;
    Ok(dir.to_owned())
}
const BUILTINS: [&str; 4] = ["Neovim", "VS Code", "Visual Studio", "JetBrains"];
pub struct Editors {
    profiles: Vec<Profile>,
    path: Option<PathBuf>,
    selected: usize,
    draft: Option<Profile>,
    editing: Option<usize>,
    error: String,
}
impl Editors {
    fn copy(&mut self, text: String) {
        self.error = if arboard::Clipboard::new()
            .and_then(|mut c| c.set_text(text))
            .is_err()
        {
            "Unable to access the Windows clipboard. Try copying again.".into()
        } else {
            String::new()
        };
    }
    pub fn new() -> Self {
        let path = crate::data_path("ides.json");
        let mut s = Self {
            profiles: vec![],
            path,
            selected: 0,
            draft: None,
            editing: None,
            error: String::new(),
        };
        if let Some(path) = &s.path {
            match read(path) {
                Ok(list) => s.profiles = list,
                Err(err) => {
                    s.error = err;
                    s.path = None;
                }
            }
        }
        s
    }
    fn update(&mut self, next: Vec<Profile>, selected: usize) -> Result<(), String> {
        let path = self
            .path
            .as_ref()
            .ok_or("IDE profile storage unavailable.")?;
        let parent = path.parent().ok_or("Missing settings directory")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .read(true)
            .open(path.with_extension("lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Settings are being saved. Try again.")?;
        let mut disk = read(path)?;
        let mut next = next;
        for old in &self.profiles {
            let new = next.iter().find(|p| p.id == old.id);
            if new == Some(old) {
                continue;
            }
            let Some(index) = disk.iter().position(|p| p == old) else {
                return Err(
                    "Another window edited this profile. Reopen before editing it again.".into(),
                );
            };
            if let Some(p) = new {
                disk[index] = p.clone()
            } else {
                disk.remove(index);
            }
        }
        for p in &mut next {
            if p.id.is_empty() {
                p.id = format!(
                    "{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos()
                );
                disk.push(p.clone());
            }
        }
        let mut names = std::collections::HashSet::new();
        if !disk.iter().all(|p| names.insert(p.name.to_lowercase())) {
            return Err("Profile name already saved in another window.".into());
        }
        save(path, &disk)?;
        self.selected = selected
            .checked_sub(BUILTINS.len())
            .and_then(|i| next.get(i))
            .and_then(|n| disk.iter().position(|p| p.id == n.id))
            .map_or(selected, |i| BUILTINS.len() + i);
        self.profiles = disk;
        self.error.clear();
        self.draft = None;
        Ok(())
    }
    fn commit(&mut self, profile: &Profile) -> Result<(), String> {
        let profile = profile.checked()?;
        let mut next = self.profiles.clone();
        let index = self.editing.unwrap_or(next.len());
        if BUILTINS
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&profile.name))
            || next
                .iter()
                .enumerate()
                .any(|(i, p)| i != index && p.name.eq_ignore_ascii_case(&profile.name))
        {
            return Err("Choose a different profile name.".into());
        }
        if index == next.len() {
            next.push(profile);
        } else {
            let mut profile = profile;
            profile.id = next[index].id.clone();
            next[index] = profile;
        }
        self.update(next, BUILTINS.len() + index)
    }
    fn form(&mut self, ui: &mut Ui, mut p: Profile) {
        let l = ui.label("IDE name");
        ui.add(
            egui::TextEdit::singleline(&mut p.name)
                .hint_text("e.g. Zed")
                .char_limit(48),
        )
        .on_hover_text("Set the name displayed in the IDE list.")
        .labelled_by(l.id);
        ui.horizontal_wrapped(|ui| {
            for (kind, label) in [
                (Input::Folder, "Project folder"),
                (Input::File, "File or workspace"),
                (Input::Marker, "Folder of project file"),
                (Input::Buffer, "Buffer via stdin"),
            ] {
                ui.selectable_value(&mut p.input, kind, label)
                    .on_hover_text(
                        "Choose how the editor supplies a project or buffer to CodeThread.",
                    );
            }
        });
        let l = ui.label("IDE path variable");
        ui.add(
            egui::TextEdit::singleline(&mut p.variable)
                .hint_text("e.g. $ProjectFileDir$")
                .char_limit(256),
        )
        .on_hover_text("Enter the editor variable that expands to the source path.")
        .labelled_by(l.id);
        match p.input {
            Input::Marker | Input::File => {
                let l = ui.label("File picker extension (optional)");
                ui.add(
                    egui::TextEdit::singleline(&mut p.extension)
                        .hint_text("e.g. myproj")
                        .char_limit(32),
                )
                .on_hover_text(
                    "Enter the project file extension used to identify this IDE’s projects.",
                )
                .labelled_by(l.id);
            }
            Input::Buffer => {
                ui.small(
                    "Use a filename variable. The IDE must pipe UTF-8 text to standard input.",
                );
            }
            Input::Folder => {
                ui.small("Use the editor's variable for the project directory.");
            }
        }
        ui.monospace(p.args());
        self.draft = Some(p.clone());
        ui.horizontal(|ui| {
            if ui
                .button("Save IDE")
                .on_hover_text("Save this local integration profile.")
                .clicked()
                && let Err(e) = self.commit(&p)
            {
                self.error = e;
            }
            if ui
                .button("Cancel")
                .on_hover_text("Discard changes to this integration profile.")
                .clicked()
            {
                self.draft = None;
                self.error.clear();
            }
        });
    }
    pub fn panel(&mut self, ui: &mut Ui) -> Option<PathBuf> {
        if !self.error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, &self.error);
        }
        if let Some(p) = self.draft.clone() {
            self.form(ui, p);
            return None;
        }
        let names: Vec<_> = BUILTINS
            .iter()
            .copied()
            .chain(self.profiles.iter().map(|p| p.name.as_str()))
            .collect();
        ui.horizontal(|ui| {
            let label = ui.label("IDE");
            egui::ComboBox::from_id_salt("ide")
                .width(190.)
                .selected_text(names[self.selected])
                .show_ui(ui, |ui| {
                    for (id, name) in names.iter().enumerate() {
                        ui.selectable_value(&mut self.selected, id, *name)
                            .on_hover_text("Show setup steps and commands for this IDE.");
                    }
                })
                .response
                .on_hover_text("Choose an editor to see its setup instructions.")
                .labelled_by(label.id);
            if ui
                .add_enabled(self.path.is_some(), egui::Button::new("Add IDE"))
                .on_hover_text("Create a local profile for another editor.")
                .on_disabled_hover_text("Create a local profile for another editor.")
                .clicked()
            {
                self.editing = None;
                self.draft = Some(Profile::default());
            }
        });
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        let mut chosen = None;
        let profile = match self.selected {
            0 => {
                ui.small("Paste the setup line into init.lua, then restart Neovim.");
                if ui
                    .button("Copy Neovim setup")
                    .on_hover_text(
                        "Copy the Lua setup command for loading the bundled Neovim plugin.",
                    )
                    .clicked()
                {
                    let plugin = dir.join("ide/neovim/plugin/codethread.lua");
                    if plugin.is_file() {
                        let name = plugin
                            .to_string_lossy()
                            .replace('\\', "/")
                            .replace('\'', "\\'");
                        self.copy(format!("dofile('{name}')"));
                    } else {
                        self.error = "Keep the ide folder alongside CodeThread.exe.".into();
                    }
                }
                ui.monospace(":CodeThreadBuffer\n:CodeThreadSelection\n:CodeThreadProject");
                return None;
            }
            1 => {
                ui.small("In VS Code, use Extensions → Install from VSIX, then run CodeThread: Choose CodeThread.exe.");
                if ui
                    .button("Copy VSIX path")
                    .on_hover_text("Copy the location of the VS Code extension installer.")
                    .clicked()
                {
                    let path = dir.join(concat!(
                        "CodeThread-VSCode-",
                        env!("CARGO_PKG_VERSION"),
                        ".vsix"
                    ));
                    if path.is_file() {
                        self.copy(path.display().to_string());
                    } else {
                        self.error = "Keep the packaged VSIX alongside CodeThread.exe.".into();
                    }
                }
                ui.small("Visualise the active file, selection or saved project from the Command Palette.");
                return None;
            }
            2 => Profile {
                variable: "$(SolutionDir).".into(),
                ..Default::default()
            },
            3 => Profile {
                variable: "$ProjectFileDir$".into(),
                ..Default::default()
            },
            i => self.profiles[i - BUILTINS.len()].clone(),
        };
        ui.small("Create an external tool in the IDE using these values.");
        ui.horizontal(|ui| {
            if ui
                .button("Copy program")
                .on_hover_text("Copy the CodeThread executable path for an external tool.")
                .clicked()
            {
                self.copy(exe.display().to_string());
            }
            if ui
                .button("Copy arguments")
                .on_hover_text("Copy the command arguments for the selected IDE.")
                .clicked()
            {
                self.copy(profile.args());
            }
        });
        ui.monospace(profile.args());
        if profile.input == Input::Buffer {
            ui.small("Pipe the editor's UTF-8 buffer to standard input.");
        } else if ui
            .button(match profile.input {
                Input::Folder => "Open folder",
                Input::Marker => "Open project file",
                _ => "Open file",
            })
            .on_hover_text("Choose a local project to preview using this profile.")
            .clicked()
        {
            let mut pick = rfd::FileDialog::new();
            if !profile.extension.is_empty() {
                pick = pick.add_filter(&profile.name, &[&profile.extension]);
            }
            chosen = match profile.input {
                Input::Folder => pick.pick_folder(),
                Input::Marker => pick.pick_file().and_then(|path| match marker(&path) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        self.error = e;
                        None
                    }
                }),
                _ => pick.pick_file(),
            }
        }
        if let Some(i) = self.selected.checked_sub(BUILTINS.len()) {
            ui.horizontal(|ui| {
                if ui
                    .button("Edit IDE")
                    .on_hover_text("Change the selected custom editor profile.")
                    .clicked()
                {
                    self.editing = Some(i);
                    self.draft = Some(profile);
                }
                let remove_id = ui.scope_id().with(("remove-profile", i));
                let asking = ui.data(|d| d.get_temp::<bool>(remove_id).unwrap_or(false));
                if !asking
                    && ui
                        .button("Remove profile")
                        .on_hover_text(
                            "Request removal of this custom profile without uninstalling the IDE.",
                        )
                        .clicked()
                {
                    ui.data_mut(|d| d.insert_temp(remove_id, true));
                }
                if asking
                    && ui
                        .button("Cancel")
                        .on_hover_text("Keep the selected profile.")
                        .clicked()
                {
                    ui.data_mut(|d| d.remove::<bool>(remove_id));
                }
                if asking
                    && ui
                        .button("Confirm removal")
                        .on_hover_text("Delete the local integration profile.")
                        .clicked()
                {
                    ui.data_mut(|d| d.remove::<bool>(remove_id));
                    let mut next = self.profiles.clone();
                    next.remove(i);
                    if let Err(e) = self.update(next, 0) {
                        self.error = e;
                    }
                }
            });
        }
        chosen
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_ide() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ides.json");
        let mut ui = Editors {
            profiles: vec![],
            path: Some(path.clone()),
            selected: 0,
            draft: None,
            editing: None,
            error: String::new(),
        };
        let mut p = Profile {
            id: String::new(),
            name: "My editor".into(),
            variable: "$ProjectFile$".into(),
            input: Input::Marker,
            extension: ".myproj".into(),
        };
        ui.commit(&p).unwrap();
        assert_eq!(
            read(&path).unwrap()[0].args(),
            r#"--project-file "$ProjectFile$""#
        );
        assert!(ui.commit(&p).is_err());
        assert_eq!(marker(&path).unwrap(), tmp.path().canonicalize().unwrap());
        ui.editing = Some(0);
        p.input = Input::Buffer;
        ui.commit(&p).unwrap();
        assert_eq!(
            read(&path).unwrap()[0].args(),
            r#"--editor-stdin "$ProjectFile$""#
        );
        ui.update(vec![], 0).unwrap();
        assert!(read(&path).unwrap().is_empty());
    }

    #[test]
    fn parallel_windows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ides.json");
        let make = || Editors {
            path: Some(path.clone()),
            profiles: read(&path).unwrap(),
            selected: 0,
            draft: None,
            editing: None,
            error: String::new(),
        };
        let mut a = make();
        let mut b = make();
        let profile = |name: &str| Profile {
            name: name.into(),
            variable: "$DIR".into(),
            ..Default::default()
        };
        a.commit(&profile("A")).unwrap();
        b.commit(&profile("B")).unwrap();
        assert_eq!(read(&path).unwrap().len(), 2);
        a.editing = Some(0);
        b.editing = Some(0);
        a.commit(&profile("Changed A")).unwrap();
        assert!(b.commit(&profile("Stale A")).is_err());
        assert_eq!(read(&path).unwrap()[1].name, "B");
    }
}

#[test]
fn irrelevant_extension_is_removed() {
    let mut p = Profile {
        name: "Editor".into(),
        variable: "$Project$".into(),
        input: Input::Folder,
        extension: "*.rs".into(),
        ..Default::default()
    };
    assert!(p.checked().unwrap().extension.is_empty());
    p.input = Input::File;
    assert!(p.checked().is_err());
}
