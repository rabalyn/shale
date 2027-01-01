//! Settings → Vault → Callout types (EDIT-162): the table of the vault's own callout types, one row
//! for each with the name, the colour (and the bar it comes out as in this theme), the icon, the
//! aliases and Remove, and the button that adds a type. A change is applied at once (the frame
//! sets the list, `callout::custom::set`) and saved with the vault settings.

use super::anchor::anchor;
use crate::app::ShaleApp;
use crate::callout::attendees;
use crate::callout::custom::{check, parse_colour, CustomType};
use crate::callout::{icons, palette, Kind};
use crate::clickable::ComboBoxPointer;
use eframe::egui::{self, Color32, Ui};
use serde_json::Value;

/// The names of the shapes the icon can be: the built-in types.
pub(crate) const SHAPES: [(&str, Kind); 14] = [
    ("note", Kind::Note),
    ("abstract", Kind::Abstract),
    ("info", Kind::Info),
    ("todo", Kind::Todo),
    ("tip", Kind::Tip),
    ("success", Kind::Success),
    ("question", Kind::Question),
    ("warning", Kind::Warning),
    ("failure", Kind::Failure),
    ("danger", Kind::Danger),
    ("bug", Kind::Bug),
    ("example", Kind::Example),
    ("quote", Kind::Quote),
    ("carousel", Kind::Carousel),
];

/// The aliases as a person types them, and back.
fn aliases_text(a: &[String]) -> String {
    a.join(", ")
}

fn aliases_of(text: &str) -> Vec<String> {
    text.split(',').map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect()
}

/// The name for a new type: `type1`, `type2`, … the first that no entry has.
pub(crate) fn free_name(entries: &[CustomType]) -> String {
    (1..).map(|n| format!("type{n}")).find(|n| !entries.iter().any(|e| e.name.eq_ignore_ascii_case(n))).unwrap_or_default()
}

impl ShaleApp {
    /// The table; true when an entry changed.
    pub(super) fn callout_types_ui(&mut self, ui: &mut Ui) -> bool {
        crate::theme::section(ui, "Callout types");
        let mut changed = false;
        anchor(ui, "vault.callout_types", |ui| {
            let checked = check(&self.vdata.settings.callout_types);
            let pal = crate::theme::palette();
            let mut remove = None;
            for (i, entry) in self.vdata.settings.callout_types.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    changed |= ui.add(egui::TextEdit::singleline(&mut entry.name).hint_text("name").desired_width(90.0)).on_hover_text("The word of the marker: > [!name]").changed();
                    changed |= ui.add(egui::TextEdit::singleline(&mut entry.colour).hint_text("#rrggbb").desired_width(70.0)).on_hover_text("The colour of the type, #rrggbb. It is adjusted in every theme until it reads.").changed();
                    let hue = parse_colour(&entry.colour).map_or(pal.link, |c| Color32::from_rgb(c[0], c[1], c[2]));
                    let bar = palette::tokens_of_hue(&pal, hue).bar;
                    let (swatch, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                    ui.painter().rect_filled(swatch, 3.0, bar);
                    let shown = if entry.icon.trim().is_empty() { "note".to_string() } else { entry.icon.clone() };
                    egui::ComboBox::from_id_salt(("callout-icon", i)).selected_text(shown).width(100.0).show_pointer(ui, |ui| {
                        for (name, _) in SHAPES {
                            changed |= ui.selectable_value(&mut entry.icon, name.to_string(), name).changed();
                        }
                    });
                    let shape = SHAPES.iter().find(|(n, _)| entry.icon.trim().eq_ignore_ascii_case(n)).map_or(Kind::Note, |(_, k)| *k);
                    let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    icons::paint(ui.painter(), r, shape, bar);
                    let id = ui.make_persistent_id(("callout-aliases", i));
                    let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).filter(|t| aliases_of(t) == entry.aliases).unwrap_or_else(|| aliases_text(&entry.aliases));
                    if ui.add(egui::TextEdit::singleline(&mut text).hint_text("aliases, separated by commas").desired_width(190.0)).changed() {
                        entry.aliases = aliases_of(&text);
                        changed = true;
                    }
                    ui.data_mut(|d| d.insert_temp(id, text));
                    if ui.button("Remove").on_hover_text("Remove this type; its callouts are drawn as notes").clicked() {
                        remove = Some(i);
                    }
                });
                for line in checked.problems.get(i).into_iter().flatten() {
                    crate::theme::problem(ui, line);
                }
            }
            if let Some(i) = remove {
                self.vdata.settings.callout_types.remove(i);
                changed = true;
            }
            if ui.button("Add a type").clicked() {
                let name = free_name(&self.vdata.settings.callout_types);
                let c = pal.link;
                self.vdata.settings.callout_types.push(CustomType { name, colour: format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()), icon: "note".into(), aliases: Vec::new() });
                changed = true;
            }
        });
        crate::theme::hint(
            ui,
            "Your own kinds of callout, such as > [!idea]: a name, a colour, the shape of a built-in type and more words that name it. A word of a built-in type cannot be used. Stored in the vault's .shale/settings.json.",
        );
        changed
    }

    /// The vault's own words for attendee lists and the one Shale writes (CFG-097); true when the person changed one. The setting is
    /// written only by an edit here, so a hand-edited value that does not read stays as it is.
    pub(super) fn attendee_words_ui(&mut self, ui: &mut Ui) -> bool {
        crate::theme::section(ui, "Words for attendee lists");
        let mut changed = false;
        anchor(ui, "vault.attendee_words", |ui| {
            let stored = attendees::words_of(&self.vdata.settings.attendee_words);
            let id = ui.make_persistent_id("attendee-words");
            let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).filter(|t| aliases_of(t) == stored).unwrap_or_else(|| aliases_text(&stored));
            if ui.add(egui::TextEdit::singleline(&mut text).hint_text("presence, anwesend").desired_width(300.0)).changed() {
                let words = aliases_of(&text);
                self.vdata.settings.attendee_words = if words.is_empty() { Value::Null } else { words.into_iter().map(Value::String).collect() };
                changed = true;
            }
            ui.data_mut(|d| d.insert_temp(id, text));
            let checked = attendees::check(&attendees::words_of(&self.vdata.settings.attendee_words), &self.vdata.settings.callout_types);
            for line in &checked.problems {
                crate::theme::problem(ui, line);
            }
            changed |= self.attendee_word_ui(ui, &checked.words);
        });
        crate::theme::hint(
            ui,
            "More words for the attendee list, separated by commas: > [!presence] then works as > [!attendees] does, which always works. Removing a word only changes how such lists look (an ordinary callout with ordinary tick boxes); no note is rewritten. Stored in the vault's .shale/settings.json.",
        );
        changed
    }

    /// Which of the words a new attendee list is written with.
    fn attendee_word_ui(&mut self, ui: &mut Ui, own: &[String]) -> bool {
        let set = self.vdata.settings.attendee_word.as_str().map(str::to_lowercase);
        let mut word = set.filter(|w| own.contains(w)).unwrap_or_else(|| attendees::WORD.to_string());
        let mut picked = false;
        ui.horizontal(|ui| {
            ui.label("Word for new lists");
            egui::ComboBox::from_id_salt("attendee-word").selected_text(word.clone()).width(160.0).show_pointer(ui, |ui| {
                for w in std::iter::once(attendees::WORD).chain(own.iter().map(String::as_str)) {
                    picked |= ui.selectable_value(&mut word, w.to_string(), w).changed();
                }
            });
        });
        if picked {
            self.vdata.settings.attendee_word = if word == attendees::WORD { Value::Null } else { Value::String(word) };
        }
        picked
    }
}
