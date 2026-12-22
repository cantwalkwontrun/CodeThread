use crate::studio::Choice as _;
use crate::studio::icons::Icon;
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub type Colours = [[u8; 3]; 9];
const MINT: Color32 = Color32::from_rgb(86, 228, 193);
const GROUPS: [&str; 7] = [
    "Signature",
    "Ocean",
    "Ember",
    "Botanical",
    "Electric",
    "Tonal",
    "Saved",
];
const ROLES: [&str; 9] = [
    "Background",
    "Primary thread",
    "Secondary thread",
    "Shadow thread",
    "Accent light",
    "Convergence",
    "Accent shade",
    "Pulse core",
    "Highlight",
];
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Set {
    pub name: String,
    pub colours: Colours,
    #[serde(skip)]
    group: usize,
}

pub fn parse_colour(value: &str) -> Option<[u8; 3]> {
    let s = value.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    match s.len() {
        3 => Some([
            ((n >> 8) as u8) * 17,
            (((n >> 4) & 15) as u8) * 17,
            ((n & 15) as u8) * 17,
        ]),
        6 => Some([(n >> 16) as u8, (n >> 8) as u8, n as u8]),
        _ => None,
    }
}
fn hex(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}
fn parse_set(text: &str) -> Option<Colours> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(parse_colour)
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}
fn share(c: &Colours) -> String {
    c.map(hex).join(" ")
}
pub fn builtins() -> Vec<Set> {
    include_str!("../assets/palettes.txt")
        .lines()
        .filter(|s| !s.trim().is_empty())
        .map(|line| {
            let mut parts = line.split('|');
            let group = parts.next().unwrap();
            Set {
                name: parts.next().unwrap().to_owned(),
                group: GROUPS.iter().position(|&g| g == group).unwrap(),
                colours: parse_set(parts.next().unwrap()).expect("embedded palette"),
            }
        })
        .collect()
}
fn data_dir() -> Option<PathBuf> {
    crate::data_path("palettes")
}
fn key(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!(
        "{:016x}.json",
        crate::structure::hash(&name.to_lowercase())
    ))
}
fn read_library(dir: Option<&Path>) -> Vec<Set> {
    let mut sets = builtins();
    if let Some(dir) = dir
        && let Ok(entries) = fs::read_dir(dir)
    {
        let start = sets.len();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "json")
                && entry.metadata().is_ok_and(|m| m.len() < 4096)
                && let Ok(data) = fs::read(&path)
                && let Ok(mut set) = serde_json::from_slice::<Set>(&data)
                && key(dir, &set.name) == path
            {
                set.group = 6;
                sets.push(set);
            }
        }
        sets[start..].sort_by_key(|p| p.name.to_lowercase());
    }
    sets
}
pub fn library() -> Vec<Set> {
    read_library(data_dir().as_deref())
}

#[derive(Default)]
struct History {
    undo: Vec<Colours>,
    redo: Vec<Colours>,
    drag: Option<usize>,
}
impl History {
    fn apply(&mut self, current: &mut Colours, next: Colours, drag: Option<usize>) {
        if *current == next {
            return;
        }
        if drag.is_none() || drag != self.drag {
            if self.undo.len() >= 64 {
                self.undo.remove(0);
            }
            self.undo.push(*current);
        }
        self.drag = drag;
        self.redo.clear();
        *current = next;
    }
    fn travel(&mut self, current: &mut Colours, undo: bool) {
        let (source, dest) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(p) = source.pop() {
            dest.push(*current);
            *current = p;
        }
        self.drag = None;
    }
}
pub struct PalettePanel {
    dir: Option<PathBuf>,
    sets: Vec<Set>,
    group: usize,
    editing: bool,
    draft: Option<(usize, String)>,
    save_name: Option<String>,
    paste: Option<String>,
    remove: Option<String>,
    error: String,
    history: History,
}
impl PalettePanel {
    pub fn new() -> Self {
        Self::with_dir(data_dir())
    }
    pub(super) fn with_dir(dir: Option<PathBuf>) -> Self {
        Self {
            sets: read_library(dir.as_deref()),
            dir,
            group: 0,
            editing: false,
            draft: None,
            save_name: None,
            paste: None,
            remove: None,
            error: String::new(),
            history: History::default(),
        }
    }
    pub fn rolled(&mut self, p: &mut Colours, previous: Colours) {
        let next = *p;
        *p = previous;
        self.history.apply(p, next, None);
        self.draft = None;
        self.error.clear();
        self.follow(p);
    }
    pub fn loaded(&mut self, p: &Colours) {
        self.history = History::default();
        self.draft = None;
        self.save_name = None;
        self.paste = None;
        self.remove = None;
        self.error.clear();
        self.follow(p);
    }
    fn follow(&mut self, p: &Colours) {
        if let Some(s) = self.sets.iter().find(|s| s.colours == *p) {
            self.group = s.group;
        }
    }
    fn store(&mut self, name: &str, colours: Colours) -> Result<(), String> {
        let dir = self.dir.as_deref().ok_or("Palette storage unavailable.")?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 32 || name.chars().any(char::is_control) {
            return Err("Enter a name of 1 to 32 characters.".into());
        }
        if self.sets.iter().any(|s| s.name.eq_ignore_ascii_case(name)) {
            return Err("That name is taken. Try another.".into());
        }
        if let Some(s) = self
            .sets
            .iter()
            .find(|s| s.group == 6 && s.colours == colours)
        {
            return Err(format!("Already saved as {}.", s.name));
        }
        let set = Set {
            name: name.into(),
            colours,
            group: 6,
        };
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        serde_json::to_writer_pretty(file.as_file(), &set).map_err(|e| e.to_string())?;
        file.persist_noclobber(key(dir, name))
            .map_err(|e| e.to_string())?;
        self.sets = read_library(Some(dir));
        self.group = 6;
        self.editing = false;
        self.save_name = None;
        self.error.clear();
        Ok(())
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        let dir = self.dir.as_deref().ok_or("Palette storage unavailable.")?;
        let file = key(dir, name);
        let entry = self
            .sets
            .iter()
            .find(|s| s.name == name && s.group == 6)
            .ok_or("No saved palette")?;
        let data = fs::read(&file).map_err(|e| e.to_string())?;
        let stored: Set = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        if stored.name != name || stored.colours != entry.colours {
            return Err("Palette changed in another window.".into());
        }
        fs::remove_file(file).map_err(|e| e.to_string())?;
        self.sets = read_library(Some(dir));
        Ok(())
    }
    fn card(ui: &mut Ui, item: &Set, chosen: bool, width: f32) -> Response {
        let (rect, r) = ui.allocate_exact_size(vec2(width, 51.), Sense::click());
        r.widget_info(|| {
            WidgetInfo::selected(Role::Button, ui.is_enabled(), chosen, item.name.as_str())
        });
        let paint = ui.painter();
        let fill = if chosen {
            Color32::from_gray(62)
        } else if r.hovered() {
            Color32::from_gray(58)
        } else {
            Color32::from_gray(43)
        };
        paint.rect_filled(rect, 6., fill);
        if chosen || r.hovered() {
            paint.rect_stroke(
                rect,
                6.,
                Stroke::new(1., if chosen { MINT } else { Color32::GRAY }),
                StrokeKind::Inside,
            );
        }
        let label = if item.name.chars().count() > 19 {
            format!("{}…", item.name.chars().take(17).collect::<String>())
        } else {
            item.name.clone()
        };
        paint.with_clip_rect(rect.intersect(ui.clip_rect())).text(
            rect.left_top() + vec2(9., 6.),
            Align2::LEFT_TOP,
            label,
            FontId::proportional(13.),
            if chosen {
                MINT
            } else {
                Color32::from_gray(226)
            },
        );
        let w = (rect.width() - 18.) / 9.;
        for (pos, k) in [0, 3, 1, 2, 8, 6, 4, 5, 7].iter().enumerate() {
            let [r, g, b] = item.colours[*k];
            let corner = rect.left_top() + vec2(9. + pos as f32 * w, 27.);
            paint.rect_filled(
                Rect::from_min_size(corner, vec2(w + 0.25, 15.)),
                0.,
                Color32::from_rgb(r, g, b),
            );
        }
        r.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(&item.name)
    }
    fn gallery(&mut self, ui: &mut Ui, p: &mut Colours) {
        ui.horizontal(|ui| {
            let old = self.group;
            ComboBox::from_id_salt("palette-group")
                .width(165.)
                .selected_text(GROUPS[self.group])
                .show_ui(ui, |ui| {
                    for (i, name) in GROUPS.iter().enumerate() {
                        ui.choice(&mut self.group, i, *name)
                            .on_hover_text("Choose a palette category to browse.");
                    }
                })
                .response
                .on_hover_text("Choose which collection of colour sets to browse.");
            if old != self.group {
                self.remove = None;
                if self.group == 6 {
                    self.sets = read_library(self.dir.as_deref());
                }
            }
            let mut step = 0isize;
            if ui
                .add(Icon::Back.action("Prev"))
                .on_hover_text("Previous colour set")
                .clicked()
            {
                step = -1;
            }
            if ui
                .add(Icon::Next.action("Next"))
                .on_hover_text("Next colour set")
                .clicked()
            {
                step = 1;
            }
            if step != 0 {
                let index = self
                    .sets
                    .iter()
                    .position(|s| s.group == self.group && s.colours == *p);
                let i = if let Some(i) = index {
                    (i as isize + step).rem_euclid(self.sets.len() as isize) as usize
                } else {
                    self.sets
                        .iter()
                        .position(|s| s.group == self.group)
                        .unwrap_or(0)
                };
                self.history.apply(p, self.sets[i].colours, None);
                self.group = self.sets[i].group;
                self.remove = None;
            }
        });
        let gap = ui.spacing().item_spacing.x;
        let columns = if ui.available_width() >= 230. + gap {
            2
        } else {
            1
        };
        let width = (ui.available_width() + gap) / columns as f32 - gap;
        let visible = self
            .sets
            .iter()
            .filter(|s| s.group == self.group)
            .collect::<Vec<_>>();
        if visible.is_empty() {
            ui.label("Choose a set or edit the colours, then use Save set to keep a copy here.");
        }
        for row in visible.chunks(columns) {
            ui.horizontal(|ui| {
                for item in row {
                    if Self::card(ui, item, item.colours == *p, width).clicked() {
                        self.history.apply(p, item.colours, None);
                        self.remove = None;
                        self.error.clear();
                    }
                }
            });
        }
        if self.group == 6
            && let Some(s) = visible.iter().find(|s| s.colours == *p)
            && self.remove.is_none()
            && ui
                .small_button("Remove saved set")
                .on_hover_text("Request deletion of this saved colour set.")
                .clicked()
        {
            self.remove = Some(s.name.clone());
        }
        if let Some(name) = self.remove.clone() {
            ui.label(format!("Remove {name} from Saved?"));
            ui.horizontal(|ui| {
                if ui
                    .add(Icon::Trash.action("Remove"))
                    .on_hover_text("Delete this saved palette from the local library.")
                    .clicked()
                {
                    if let Err(e) = self.delete(&name) {
                        self.error = e;
                    }
                    self.remove = None;
                }
                if ui
                    .add(Icon::Check.action("Keep"))
                    .on_hover_text("Cancel deletion and keep the saved palette.")
                    .clicked()
                {
                    self.remove = None;
                }
            });
        }
    }
    pub fn swatch(&mut self, ui: &mut Ui, p: &mut Colours, i: usize) {
        let mut rgb = p[i];
        if ui
            .color_edit_button_srgb(&mut rgb)
            .on_hover_text(format!("Open the colour picker for {}.", ROLES[i]))
            .changed()
        {
            let mut next = *p;
            next[i] = rgb;
            self.history.apply(p, next, Some(i));
            self.error.clear();
        }
    }
    fn editor(&mut self, ui: &mut Ui, p: &mut Colours, locks: &mut crate::locks::Locks) {
        ui.small("Pick a swatch or type a hex value. Enter to apply.");
        Grid::new("colour-editor").spacing([5., 6.]).show(ui, |ui| {
            for (i, role) in ROLES.iter().enumerate() {
                if i > 0 {
                    locks.icon(ui, crate::locks::Field::Colour(i), role);
                } else {
                    ui.allocate_space(vec2(50., 24.));
                }
                self.swatch(ui, p, i);
                let role_label = ui.allocate_ui_with_layout(
                    vec2(117., 25.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(117.);
                        ui.label(*role)
                    },
                );
                let mut text = self
                    .draft
                    .as_ref()
                    .filter(|(n, _)| *n == i)
                    .map(|(_, s)| s.clone())
                    .unwrap_or_else(|| hex(p[i]));
                let mut field = ui
                    .allocate_ui_with_layout(
                        vec2(108., 27.),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_width(108.);
                            TextEdit::singleline(&mut text)
                                .font(TextStyle::Monospace)
                                .desired_width(84.)
                                .id_salt(("hex", i))
                                .show(ui)
                        },
                    )
                    .inner;
                let response = field
                    .response
                    .response
                    .labelled_by(role_label.inner.id)
                    .on_hover_text(format!(
                        "Enter a six-digit hex colour for {role} and press Enter."
                    ));
                if response.gained_focus() {
                    use eframe::egui::text::{CCursor, CCursorRange};
                    field.state.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(0),
                        CCursor::new(text.chars().count()),
                    )));
                    field.state.store(ui.ctx(), response.id);
                }
                if response.has_focus() && response.changed() {
                    self.draft = Some((i, text.clone()));
                }
                if response.lost_focus() {
                    if !ui.input(|i| i.key_pressed(Key::Escape)) {
                        if let Some(c) = parse_colour(&text) {
                            let mut next = *p;
                            next[i] = c;
                            self.history.apply(p, next, None);
                            self.error.clear();
                        } else {
                            self.error = "Use #RGB or #RRGGBB. Previous colour kept.".into();
                        }
                    }
                    if self.draft.as_ref().is_some_and(|(k, _)| *k == i) {
                        self.draft = None;
                    }
                }
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            if ui
                .add(Icon::Copy.action("Copy all"))
                .on_hover_text("Copy nine hex colours")
                .clicked()
            {
                ui.ctx().copy_text(share(p));
            }
            if ui
                .add(Icon::Import.action("Paste set"))
                .on_hover_text("Paste a set of colour values from the clipboard for review.")
                .clicked()
            {
                self.paste = Some(String::new());
                self.save_name = None;
                self.error.clear();
            }
        });
        if let Some(mut text) = self.paste.take() {
            ui.small("Paste nine hex colours in the order above.");
            ui.add(
                TextEdit::multiline(&mut text)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            )
            .on_hover_text("Palette hex values");
            let mut close = false;
            ui.horizontal(|ui| {
                if ui
                    .add(Icon::Check.action("Apply colours"))
                    .on_hover_text("Apply the parsed palette to this scene.")
                    .clicked()
                {
                    if let Some(next) = parse_set(&text) {
                        self.history.apply(p, next, None);
                        close = true;
                        self.error.clear();
                    } else {
                        self.error = "Enter nine hex values separated by spaces or commas.".into();
                    }
                }
                if ui
                    .button("Cancel")
                    .on_hover_text("Close the palette import without applying colours.")
                    .clicked()
                {
                    close = true;
                    self.error.clear();
                }
            });
            if !close {
                self.paste = Some(text);
            }
        }
    }
    pub fn show(&mut self, ui: &mut Ui, p: &mut Colours, locks: &mut crate::locks::Locks) {
        if !ui.input(|i| i.pointer.primary_down()) {
            self.history.drag = None;
        }
        let name = self
            .sets
            .iter()
            .find(|s| s.group == self.group && s.colours == *p)
            .or_else(|| self.sets.iter().find(|s| s.colours == *p))
            .map_or("Custom", |s| s.name.as_str());
        ui.horizontal(|ui| {
            locks.palette(ui);
            crate::studio::reveal(
                &ui.label(RichText::new("PALETTE").color(MINT).size(12.).strong()),
                "Palette and background",
            );
            ui.add(Label::new(RichText::new(name).strong()).truncate());
        });
        ui.horizontal(|ui| {
            if ui
                .choice(&mut self.editing, false, "Colour sets")
                .on_hover_text("Browse built-in and saved palettes.")
                .clicked()
            {
                self.draft = None;
                self.paste = None;
                self.error.clear();
                self.follow(p);
            }
            if ui
                .choice(&mut self.editing, true, "Edit colours")
                .on_hover_text("Edit the individual colours in this palette.")
                .clicked()
            {
                self.remove = None;
            }
            if ui
                .add(Icon::Save.action("Save set"))
                .on_hover_text("Save the current palette under a new name.")
                .clicked()
            {
                self.save_name = Some(String::new());
                self.paste = None;
                self.error.clear();
            }
        });
        if let Some(mut name) = self.save_name.take() {
            let mut close = false;
            ui.horizontal(|ui| {
                let r = ui
                    .add(
                        TextEdit::singleline(&mut name)
                            .hint_text("Name your set")
                            .char_limit(32)
                            .desired_width(148.),
                    )
                    .on_hover_text("Colour set name");
                if ui
                    .add(Icon::Save.action("Save"))
                    .on_hover_text("Store this named set locally.")
                    .clicked()
                    || r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                {
                    match self.store(&name, *p) {
                        Ok(()) => close = true,
                        Err(e) => self.error = e,
                    }
                }
                if ui
                    .button("Cancel")
                    .on_hover_text("Cancel saving the palette.")
                    .clicked()
                {
                    close = true;
                    self.error.clear();
                }
            });
            if !close {
                self.save_name = Some(name);
            }
        }
        if self.editing {
            self.editor(ui, p, locks);
        } else {
            self.gallery(ui, p);
        }
        if !self.error.is_empty() {
            ui.colored_label(Color32::from_rgb(250, 203, 137), &self.error);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().button_padding.x = 6.;
            for (undo, label) in [(true, "Undo colour"), (false, "Redo colour")] {
                let available = if undo {
                    !self.history.undo.is_empty()
                } else {
                    !self.history.redo.is_empty()
                };
                if ui
                    .add_enabled(available, Button::new(label))
                    .on_hover_text("Step backwards or forwards through recent colour changes.")
                    .on_disabled_hover_text(
                        "Step backwards or forwards through recent colour changes.",
                    )
                    .clicked()
                {
                    self.history.travel(p, undo);
                    self.follow(p);
                    self.draft = None;
                    self.remove = None;
                    self.error.clear();
                }
            }
            if ui
                .add(Icon::Reset.action("Restore colours"))
                .on_hover_text("Restore the original Obsidian Weave colours.")
                .clicked()
            {
                self.history.apply(p, self.sets[0].colours, None);
                self.group = 0;
                self.draft = None;
                self.error.clear();
                self.remove = None;
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collection() {
        let sets = builtins();
        assert_eq!(sets[0].colours, crate::scene::Scene::default().palette);
        assert_eq!(sets.len(), 36);
        for i in 0..6 {
            assert_eq!(sets.iter().filter(|s| s.group == i).count(), 6);
        }
        for s in &sets {
            assert_eq!(
                sets.iter()
                    .filter(|o| o.colours == s.colours || o.name == s.name)
                    .count(),
                1
            );
            assert_eq!(parse_set(&share(&s.colours)), Some(s.colours));
        }
        assert_eq!(parse_colour(" #f0A "), Some([255, 0, 170]));
        assert_eq!(parse_colour("Z663BB"), None);
        assert_eq!(parse_set("bad"), None);
    }
    #[test]
    fn local_library() {
        let t = tempfile::tempdir().unwrap();
        let make = || PalettePanel::with_dir(Some(t.path().to_owned()));
        let mut a = make();
        let mut b = make();
        let mut p = [[20; 3]; 9];
        a.store("Dusk", p).unwrap();
        assert!(b.store("dusk", p).is_err());
        b.store("Evening", [[30; 3]; 9]).unwrap();
        assert_eq!(make().sets.len(), 38);
        a.delete("Dusk").unwrap();
        assert_eq!(make().sets.len(), 37);
        assert!(a.delete("Obsidian").is_err());
        let h = &mut a.history;
        let base = p;
        let other = [[100; 3]; 9];
        let last = [[111; 3]; 9];
        h.apply(&mut p, other, Some(3));
        h.apply(&mut p, last, Some(3));
        h.travel(&mut p, true);
        assert_eq!(p, base);
        h.travel(&mut p, false);
        assert_eq!(p, last);
        h.travel(&mut p, true);
        h.apply(&mut p, other, None);
        assert!(h.redo.is_empty());
    }
}

#[test]
fn background_drag_and_palette_share_undo() {
    let mut h = History::default();
    let base = builtins()[0].colours;
    let violet = builtins()[1].colours;
    let mut p = base;
    h.apply(&mut p, violet, None);
    for b in 0..5 {
        let mut next = p;
        next[0] = [b, 20, 33];
        h.apply(&mut p, next, Some(0));
    }
    let changed = p;
    for (undo, want) in [
        (true, violet),
        (true, base),
        (false, violet),
        (false, changed),
    ] {
        h.travel(&mut p, undo);
        assert_eq!(p, want);
    }
}
