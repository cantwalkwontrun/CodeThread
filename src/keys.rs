use super::*;
fn dialog_action(i: usize) -> bool {
    matches!(i, SAVE | SAVE_CURRENT | KEEP | DISCARD)
}
pub(super) const SAVE: usize = 17;
pub(super) const DISCARD: usize = 18;
pub(super) const SAVE_CURRENT: usize = 19;
pub(super) const KEEP: usize = 20;
const ACTIONS: [(&str, &str); 21] = [
    ("Play or pause", "Space"),
    ("Stop", "Home"),
    ("Previous frame", "Left"),
    ("Next frame", "Right"),
    ("Cinema", "F11"),
    ("Undo", "Ctrl+Z"),
    ("Redo", "Ctrl+Y"),
    ("Find settings", "Ctrl+F"),
    ("Focus editor", "F9"),
    ("Open scene", "Ctrl+O"),
    ("Save as", "Ctrl+Shift+S"),
    ("Import", "Ctrl+I"),
    ("Animate", "Ctrl+T"),
    ("Library", "Ctrl+L"),
    ("Queue", "Ctrl+Q"),
    ("Shortcuts", "F1"),
    ("Toggle effects", "Ctrl+E"),
    ("Save scene or preview", "Alt+S"),
    ("Discard changes", "Alt+D"),
    ("Save current scene", "Alt+U"),
    ("Keep for restart", "Alt+K"),
];
// IDs are persisted independently of labels and command order.
const IDS: [&str; ACTIONS.len()] = [
    "play",
    "stop",
    "previous",
    "next",
    "cinema",
    "undo",
    "redo",
    "find",
    "focus",
    "open",
    "save_as",
    "import",
    "animate",
    "library",
    "queue",
    "shortcuts",
    "effects",
    "confirm_save",
    "confirm_discard",
    "confirm_current",
    "confirm_keep",
];
#[derive(Clone)]
pub(super) struct Keys([String; ACTIONS.len()]);
impl serde::Serialize for Keys {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(IDS.into_iter().zip(&self.0))
    }
}
impl<'de> serde::Deserialize<'de> for Keys {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::Deserialize;
        use std::collections::BTreeMap;
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Named(BTreeMap<String, String>),
            Legacy(Vec<String>),
        }
        let values = match Saved::deserialize(deserializer)? {
            Saved::Named(values) => values,
            Saved::Legacy(keys) => {
                const ORIGINAL: [&str; 16] = [
                    "play",
                    "stop",
                    "previous",
                    "next",
                    "cinema",
                    "undo",
                    "redo",
                    "find",
                    "focus",
                    "open",
                    "save_as",
                    "import",
                    "animate",
                    "library",
                    "queue",
                    "shortcuts",
                ];
                ORIGINAL.into_iter().map(String::from).zip(keys).collect()
            }
        };
        let mut result = Self::default();
        for (idx, id) in IDS.iter().enumerate() {
            if let Some(value) = values.get(*id) {
                result.0[idx] = value.clone();
            } else if IDS
                .iter()
                .filter_map(|id| values.get(*id))
                .any(|k| k == &result.0[idx])
            {
                result.0[idx].clear();
            }
        }
        Ok(result)
    }
}
impl Default for Keys {
    fn default() -> Self {
        Self(ACTIONS.map(|(_, k)| k.to_owned()))
    }
}
fn chord(key: Key, m: Modifiers) -> String {
    format!(
        "{}{}{}{}",
        if m.ctrl || m.command { "Ctrl+" } else { "" },
        if m.alt { "Alt+" } else { "" },
        if m.shift { "Shift+" } else { "" },
        key.name()
    )
}
impl Keys {
    pub fn effects_hint(&self) -> &str {
        match self.name(16) {
            "" => "Effects → Enable effects",
            key => key,
        }
    }
    pub fn name(&self, i: usize) -> &str {
        &self.0[i]
    }
    fn assign(&mut self, id: usize, ch: String) -> Result<(), String> {
        if let Some(index) = self.0.iter().position(|k| *k == ch)
            && index != id
            && !ch.is_empty()
        {
            return Err(format!(
                "{ch} already controls {}. Clear that binding first.",
                ACTIONS[index].0
            ));
        }
        self.0[id] = ch;
        Ok(())
    }
    pub(super) fn action(&self, key: Key, m: Modifiers) -> Option<usize> {
        let ch = chord(key, m);
        self.0.iter().position(|c| *c == ch)
    }
}
// A focused slider, combo or button owns its navigation keys. Global
// shortcuts remain available while tabbing between these controls.
fn local_key(key: Key, modifiers: Modifiers) -> bool {
    matches!(
        key,
        Key::ArrowLeft
            | Key::ArrowRight
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::Space
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::Enter
            | Key::Escape
            | Key::Tab
            | Key::Backspace
            | Key::Delete
    ) || !(modifiers.command
        || modifiers.ctrl
        || modifiers.alt
        || matches!(
            key,
            Key::F1
                | Key::F2
                | Key::F3
                | Key::F4
                | Key::F5
                | Key::F6
                | Key::F7
                | Key::F8
                | Key::F9
                | Key::F10
                | Key::F11
                | Key::F12
        ))
}
impl Studio {
    pub(super) fn shortcuts(&mut self, ui: &mut Ui) {
        title(ui, "Keyboard shortcuts");
        ui.small("Choose a command, then press the new combination. Esc cancels. Tab navigates and Enter activates. Changes are saved locally.");
        if ui
            .button("Restore standard shortcuts")
            .on_hover_text("Reset all keyboard bindings to their original keys.")
            .clicked()
        {
            self.prefs.keys = Default::default();
            self.capture = None;
            self.save_keys();
        }
        for (i, (name, _)) in ACTIONS.iter().enumerate() {
            if i == SAVE {
                ui.separator();
                ui.strong("Unsaved changes dialog");
                ui.label("Esc cancels. Use Tab or arrow keys to move, then Enter or Space to choose. Use Alt or Ctrl for dialog shortcuts.");
            }
            ui.push_id(i, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let command = ui.label(*name);
                    let label = if self.capture == Some(i) {
                        "Press keys…"
                    } else if self.prefs.keys.name(i).is_empty() {
                        "Unassigned"
                    } else {
                        self.prefs.keys.name(i)
                    };
                    if ui
                        .add_enabled(!self.updates.open, Button::new(label))
                        .on_disabled_hover_text(
                            "Close CodeThread updates before assigning a shortcut.",
                        )
                        .labelled_by(command.id)
                        .on_hover_text(format!(
                            "Click and press a new shortcut for {name}. Esc cancels."
                        ))
                        .clicked()
                    {
                        self.details_open = false;
                        self.inspect = false;
                        self.capture = Some(i);
                        self.note(Ok(format!("Press a shortcut for {name}. Esc cancels.")));
                    }
                    if ui
                        .small_button(format!("Clear {name}"))
                        .on_hover_text("Remove the binding for this command.")
                        .clicked()
                    {
                        self.capture = None;
                        let _ = self.prefs.keys.assign(i, String::new());
                        self.save_keys();
                    }
                });
            });
        }
    }
    fn save_keys(&mut self) {
        let result = self
            .prefs
            .write()
            .map(|_| "Keyboard shortcuts saved".into());
        self.note(result);
    }
    pub(super) fn key_event(&mut self, ctx: &Context) {
        if let Some(i) = self.capture {
            let pressed = ctx.input_mut(|input| {
                let mut choice = None;
                input.events.retain(|ev| match ev {
                    Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } => {
                        choice = Some((*key, *modifiers));
                        false
                    }
                    Event::Text(_) => false,
                    _ => true,
                });
                choice
            });
            if let Some((k, m)) = pressed {
                self.capture = None;
                if k == Key::Escape {
                    self.note(Ok("Shortcut unchanged".into()));
                    return;
                }
                if dialog_action(i)
                    && (!(m.alt || m.ctrl || m.command) || local_key(k, m) || (m.alt && m.ctrl))
                {
                    self.note(Err(
                        "For a dialog shortcut, use Alt or Ctrl with a letter or function key."
                            .into(),
                    ));
                    return;
                }
                if matches!(k, Key::Tab | Key::Enter)
                    || m.alt && matches!(k, Key::F4 | Key::Backspace)
                    || m.mac_cmd
                {
                    self.note(Err("Choose a different shortcut. This key is reserved for navigation or Windows.".into()));
                    return;
                }
                match self.prefs.keys.assign(i, chord(k, m)) {
                    Ok(()) => self.save_keys(),
                    Err(e) => self.note(Err(e)),
                }
            }
            return;
        }
        let focused = !self.cinema && ctx.egui_wants_keyboard_input();
        if !self.cinema && (ctx.text_edit_focused() || Popup::is_any_open(ctx)) {
            return;
        }
        let which = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat,
                    ..
                } = e
                {
                    if focused && local_key(*key, *modifiers) {
                        return None;
                    }
                    self.prefs
                        .keys
                        .action(*key, *modifiers)
                        .filter(|a| !dialog_action(*a) && (!repeat || matches!(a, 2 | 3)))
                } else {
                    None
                }
            })
        });
        if self.cinema && !matches!(which, Some(0..=4)) {
            return;
        }
        let Some(action) = which else { return };
        if action >= 7 && action != 8 {
            self.desk.focus = false;
        }
        match action {
            0 => self.toggle_playback(),
            1 => {
                self.playing = false;
                self.time = 0.;
                self.last = None;
            }
            2 => self.seek_frame(self.frame().saturating_sub(1)),
            3 => self.seek_frame(self.frame() + 1),
            4 => self.toggle(ctx),
            5 | 6 => self.history(action == 6),
            7 => self.open_find(),
            8 => self.desk.focus = !self.desk.focus,
            9 => {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("Scene", &["json"])
                    .pick_file()
                {
                    self.request(ctx, Action::Open(p))
                }
            }
            10 => self.save_scene(ctx, None),
            11 => self.choose_import(),
            12 => self.navigate(Page::Animate),
            13 => self.navigate(Page::Library),
            14 => self.navigate(Page::Queue),
            15 => self.navigate(Page::Shortcuts),
            16 => {
                if self.require_review() {
                    return;
                }
                self.edit_import();
                self.scene.finish.fx.toggle_enabled();
                self.note(Ok(if self.scene.finish.fx.enabled {
                    "Effects enabled"
                } else {
                    "Effects bypassed"
                }
                .into()));
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focused_controls_keep_navigation_and_allow_global_chords() {
        for key in [Key::Home, Key::ArrowRight, Key::Space, Key::Delete, Key::A] {
            assert!(local_key(key, Modifiers::NONE));
        }
        assert!(local_key(Key::ArrowLeft, Modifiers::CTRL));
        assert!(!local_key(Key::F, Modifiers::CTRL));
        assert!(!local_key(Key::F1, Modifiers::NONE));
    }
    #[test]
    fn stable_commands_accept_legacy_and_missing_bindings() {
        let old: Keys = serde_json::from_str(r#"["Home","Ctrl+J",""]"#).unwrap();
        assert_eq!(old.name(0), "Home");
        assert_eq!(old.name(2), "");
        let saved = serde_json::to_value(&old).unwrap();
        assert_eq!(saved["stop"], "Ctrl+J");
        let named: Keys = serde_json::from_str(r#"{"future":"X","play":"F11"}"#).unwrap();
        assert_eq!(named.name(0), "F11");
        assert_eq!(named.name(4), "");
        assert_eq!(named.name(1), "Home");
    }
    #[test]
    fn conflicts_and_round_trip() {
        let mut k = Keys::default();
        assert_eq!(k.action(Key::ArrowLeft, Modifiers::NONE), Some(2));
        assert!(k.assign(2, "Space".into()).is_err());
        k.assign(2, "Ctrl+R".into()).unwrap();
        let copy: Keys = serde_json::from_str(&serde_json::to_string(&k).unwrap()).unwrap();
        assert_eq!(copy.action(Key::R, Modifiers::CTRL), Some(2));
        assert_eq!(copy.action(Key::R, Modifiers::NONE), None);
    }
}
