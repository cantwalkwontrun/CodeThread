use super::*;
const ACTIONS: [(&str, &str); 16] = [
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
];
#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(super) struct Keys([String; 16]);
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
    fn action(&self, key: Key, m: Modifiers) -> Option<usize> {
        let ch = chord(key, m);
        self.0.iter().position(|c| *c == ch)
    }
}
impl Studio {
    pub(super) fn shortcuts(&mut self, ui: &mut Ui) {
        title(ui, "Keyboard shortcuts");
        ui.small("Choose a command, then press the new combination. Esc cancels. Tab navigates and Enter activates. Changes are saved locally.");
        if ui.button("Restore standard shortcuts").clicked() {
            self.prefs.keys = Default::default();
            self.capture = None;
            self.save_keys();
        }
        for (i, (name, _)) in ACTIONS.iter().enumerate() {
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
                        .button(label)
                        .labelled_by(command.id)
                        .on_hover_text(format!("Change {name}"))
                        .clicked()
                    {
                        self.capture = Some(i);
                        self.note(Ok(format!("Press a shortcut for {name}. Esc cancels.")));
                    }
                    if ui.small_button(format!("Clear {name}")).clicked() {
                        self.capture = None;
                        let _ = self.prefs.keys.assign(i, String::new());
                        self.save_keys();
                    }
                });
            });
        }
    }
    fn save_keys(&mut self) {
        self.note(
            self.prefs
                .write()
                .map(|_| "Keyboard shortcuts saved".into()),
        );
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
                if matches!(k, Key::Tab | Key::Enter) || m.alt && k == Key::F4 || m.mac_cmd {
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
        if ctx.egui_wants_keyboard_input() && !self.cinema {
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
                    self.prefs
                        .keys
                        .action(*key, *modifiers)
                        .filter(|a| !repeat || matches!(a, 2 | 3))
                } else {
                    None
                }
            })
        });
        if self.cinema && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.toggle(ctx);
            return;
        }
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
            7 => self.page = 8,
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
            11 => self.page = 2,
            12 => self.page = 5,
            13 => self.page = 6,
            14 => self.page = 7,
            15 => self.page = 9,
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
