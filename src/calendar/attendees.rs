//! The attendees of an event in the event dialog (CAL-048 to CAL-052, #1306): a row of chips, the field they are typed into, the people
//! the address books offer (given by the app, because a feature does not use another, ADR-0066), and what the row makes of them when the
//! event is saved. Writing the lines is the iCalendar writer's (`ics`, CAL-049); the person notes of the new people are the app's
//! (`app/event_people.rs`, CAL-051).

use super::ics::Event;
use super::meeting::split_person;
use crate::theme;
use eframe::egui::{self, Rect, Ui};
use shale_source_protocol::people::{name_from_email, suggest};

/// How many people the list under the field shows at most.
pub const SUGGESTIONS: usize = 6;

/// The longest name and address a chip takes (a longer text is cut), so a pasted page makes no line of a megabyte.
const MAX_NAME: usize = 200;
const MAX_ADDRESS: usize = 254;

/// Where an attendee comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// on the event as it was loaded: kept exactly as it was written
    Event,
    /// a person of an address book (picked from the list, or typed as an address or name an address book has)
    Known,
    /// typed, and no address book has them: they get a person note when the event is saved (CAL-051)
    New,
}

/// One attendee.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub name: String,
    /// may be empty: a person of an address book who has none, or a name only
    pub address: String,
    pub origin: Origin,
    /// an attendee of the loaded event as the event holds it, written back unchanged
    raw: Option<String>,
}

impl Chip {
    /// The name, else the address: what the chip says.
    pub fn shown(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.address
        } else {
            &self.name
        }
    }

    /// The attendee as the event holds it: `Name <address>`, the address alone, or the name alone.
    fn text(&self) -> String {
        match (self.name.trim(), self.address.trim()) {
            (n, a) if !n.is_empty() && !a.is_empty() => format!("{n} <{a}>"),
            (_, a) if !a.is_empty() => a.to_string(),
            (n, _) => n.to_string(),
        }
    }

    /// Is the attendee a line of the event? A person with no address is no valid `ATTENDEE` (RFC 5545 wants a calendar address), so only one the loaded
    /// event already had is kept (CAL-049).
    fn is_written(&self) -> bool {
        !self.address.trim().is_empty() || self.origin == Origin::Event
    }

    fn same_person(&self, name: &str, address: &str) -> bool {
        if address.is_empty() || self.address.is_empty() {
            self.address.is_empty() == address.is_empty() && self.name.eq_ignore_ascii_case(name)
        } else {
            self.address.eq_ignore_ascii_case(address)
        }
    }
}

/// What the app tells the dialog of the address books (CAL-048).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct People {
    /// name and address of every person of every address book (a person without an address has an empty one)
    pub candidates: Vec<(String, String)>,
    /// is there an own address book that new people can be made in (CAL-052)?
    pub has_book: bool,
}

/// The row of the dialog: the chips and the field.
#[derive(Clone, Debug, Default)]
pub struct AttendeeRow {
    pub chips: Vec<Chip>,
    /// what is typed in the field
    pub typed: String,
    /// the highlighted row of the list
    pub cursor: usize,
    /// None until the app has given them (the dialog then suggests nobody)
    pub people: Option<People>,
}

/// "Name <address>", an address, or a name, as one entry makes them: (name, address) with a name for every address (CAL-050). None for nothing.
pub fn parse_entry(text: &str) -> Option<(String, String)> {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    let (name, address) = split_person(&clean);
    let address = address.trim().trim_start_matches("mailto:").to_lowercase();
    let valid = address.split_once('@').is_some_and(|(l, d)| !l.is_empty() && d.contains('.') && !d.ends_with('.')) && !address.contains(|c: char| c.is_whitespace() || "<>\",;:()".contains(c));
    let (name, address) = if valid { (name, address) } else { (clean.replace(['<', '>', '"'], " "), String::new()) };
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if name.is_empty() && !address.is_empty() {
        let made = name_from_email(&address);
        if made.is_empty() {
            address.clone()
        } else {
            made
        }
    } else {
        name
    };
    let cut = |s: String, n: usize| s.chars().take(n).collect::<String>();
    (!name.is_empty()).then(|| (cut(name, MAX_NAME), cut(address, MAX_ADDRESS)))
}

impl AttendeeRow {
    /// The attendees of a loaded event (CAL-044): each is kept as the event writes it.
    pub fn from_event(e: &Event) -> AttendeeRow {
        let chips = e.attendees.iter().filter(|a| !a.trim().is_empty()).map(|a| {
            let (name, address) = split_person(a);
            Chip { name, address, origin: Origin::Event, raw: Some(a.clone()) }
        });
        AttendeeRow { chips: chips.collect(), ..AttendeeRow::default() }
    }

    /// The attendees the event is written with: the loaded ones as they were (so a line nobody changed is kept as it was read), the others as
    /// `Name <address>` (CAL-049).
    pub fn event_attendees(&self) -> Vec<String> {
        self.chips.iter().filter(|c| c.is_written()).map(|c| c.raw.clone().unwrap_or_else(|| c.text())).collect()
    }

    /// The people no address book has (CAL-051).
    pub fn new_people(&self) -> Vec<Chip> {
        self.chips.iter().filter(|c| c.origin == Origin::New).cloned().collect()
    }

    /// The list under the field (CAL-048): the people of the address books that contain every word typed, those that start with it first, without
    /// the ones who are chips already.
    pub fn suggestions(&self) -> Vec<(String, String)> {
        let Some(people) = &self.people else { return vec![] };
        suggest(&people.candidates, &self.typed, SUGGESTIONS, |(n, a)| self.chips.iter().any(|c| c.same_person(n, a)))
    }

    fn add(&mut self, chip: Chip) {
        if !self.chips.iter().any(|c| c.same_person(&chip.name, &chip.address)) {
            self.chips.push(chip);
        }
    }

    /// Take a person of the list as a chip.
    pub fn pick(&mut self, (name, address): (String, String)) {
        self.add(Chip { name, address, origin: Origin::Known, raw: None });
        self.typed.clear();
        self.cursor = 0;
    }

    /// Take what is typed as one attendee (CAL-050): a person of an address book when the address, else the name, is one, else a new person.
    pub fn add_typed(&mut self, text: &str) {
        let Some((name, address)) = parse_entry(text) else { return };
        let candidates = self.people.as_ref().map(|p| p.candidates.as_slice()).unwrap_or_default();
        let by_address = (!address.is_empty()).then(|| candidates.iter().find(|(_, a)| a.eq_ignore_ascii_case(&address))).flatten();
        let known = by_address.or_else(|| candidates.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)));
        let chip = match known {
            Some((n, a)) => Chip { name: n.clone(), address: if address.is_empty() { a.clone() } else { address }, origin: Origin::Known, raw: None },
            None => Chip { name, address, origin: Origin::New, raw: None },
        };
        self.add(chip);
    }

    /// Enter or Tab (CAL-048): the highlighted row of the list when there is one, else what is typed.
    pub fn commit(&mut self) {
        let list = self.suggestions();
        match list.get(self.cursor) {
            Some(c) => self.pick(c.clone()),
            None => self.take_typed(),
        }
    }

    /// What is typed becomes an attendee as it is typed (Save does it, so a typed address is not lost, CAL-048).
    pub fn take_typed(&mut self) {
        let text = std::mem::take(&mut self.typed);
        self.add_typed(&text);
        self.cursor = 0;
    }
}

fn muted(t: &str) -> egui::RichText {
    egui::RichText::new(t).size(12.0).color(theme::palette().muted)
}

fn hover(c: &Chip) -> String {
    match (c.address.is_empty(), c.origin) {
        (false, _) => c.address.clone(),
        (true, Origin::Event) => "No e-mail address".into(),
        (true, _) => "No e-mail address: the event does not list this person, but they get a note in the address book".into(),
    }
}

/// The attendees row of the event dialog: the chips, the field and the list (CAL-048). Each control is put in `rects` under a key:
/// `attendee-chip:N`, `attendee-del:N`, `attendee-input`, `attendee-suggest:N`.
pub fn show(ui: &mut Ui, row: &mut AttendeeRow, rects: &mut Vec<(String, Rect)>) {
    ui.vertical(|ui| {
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (i, c) in row.chips.iter().enumerate() {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        let label = ui.label(c.shown()).on_hover_text(hover(c));
                        rects.push((format!("attendee-chip:{i}"), label.rect));
                        if c.origin == Origin::New {
                            ui.label(muted("new"));
                        }
                        let del = ui.small_button("✕").on_hover_text("Remove this person");
                        rects.push((format!("attendee-del:{i}"), del.rect));
                        if del.clicked() {
                            remove = Some(i);
                        }
                    });
                });
            }
        });
        if let Some(i) = remove {
            row.chips.remove(i);
        }
        input(ui, row, rects);
        if row.chips.iter().any(|c| c.origin == Origin::New) && row.people.as_ref().is_some_and(|p| !p.has_book) {
            crate::theme::prose(ui, muted("There is no address book to make notes for new people in."));
        }
    });
}

/// The field and its list: ↑ and ↓ move in the list, Enter or Tab take the highlighted row, or what is typed when the list is empty.
fn input(ui: &mut Ui, row: &mut AttendeeRow, rects: &mut Vec<(String, Rect)>) {
    let id = egui::Id::new("event-attendee-input");
    let typing = !row.typed.trim().is_empty();
    if typing && ui.memory(|m| m.has_focus(id)) {
        let last = row.suggestions().len().saturating_sub(1);
        let (enter, tab, up, down) = ui.input_mut(|i| {
            (i.consume_key(egui::Modifiers::NONE, egui::Key::Enter), i.consume_key(egui::Modifiers::NONE, egui::Key::Tab), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
        });
        row.cursor = if up {
            row.cursor.saturating_sub(1)
        } else if down {
            (row.cursor + 1).min(last)
        } else {
            row.cursor
        };
        if enter || tab {
            row.commit();
        }
    }
    // Tab is the field's only while something is typed: else it moves on to the next field
    let filter = egui::EventFilter { tab: typing, horizontal_arrows: true, vertical_arrows: true, escape: false };
    let before = row.typed.clone();
    let field = ui.add(egui::TextEdit::singleline(&mut row.typed).id(id).event_filter(filter).hint_text("Name or e-mail address").desired_width(320.0));
    rects.push(("attendee-input".into(), field.rect));
    if row.typed != before {
        row.cursor = 0;
    }
    let list = row.suggestions();
    row.cursor = row.cursor.min(list.len().saturating_sub(1));
    for (i, (name, address)) in list.iter().enumerate() {
        let text = if address.is_empty() { name.clone() } else { format!("{name}  <{address}>") };
        let r = ui.selectable_label(i == row.cursor, text);
        rects.push((format!("attendee-suggest:{i}"), r.rect));
        if r.clicked() {
            row.pick((name.clone(), address.clone()));
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
}
