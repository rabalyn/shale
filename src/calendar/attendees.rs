//! The attendees of an event in the event dialog (CAL-048 to CAL-052, #1306): a row of chips, the field they are typed into, the people
//! the address books offer (given by the app, because a feature does not use another, ADR-0066), and what the row makes of them when the
//! event is saved. Writing the lines is the iCalendar writer's (`ics`, CAL-049); the person notes of the new people are the app's
//! (`app/event_people.rs`, CAL-051).

use super::ics::Event;
use super::meeting::split_person;
use crate::i18n::{tr_args, tr_count};
use crate::theme;
use eframe::egui::{self, Rect, Ui};
use shale_people::{enough_to_suggest, name_from_email, suggest};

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
    /// the contact of a chip that a group made ([`Member::id`])
    id: Option<String>,
    /// [`Member::apart`] of that contact, else empty
    apart: String,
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
            // a name says nothing of the contact a group made a chip of (CAL-060)
            self.id.is_none() && self.address.is_empty() == address.is_empty() && self.name.eq_ignore_ascii_case(name)
        } else {
            self.address.eq_ignore_ascii_case(address)
        }
    }
}

/// One member of a group: a contact of an address book, told from every other by `id` and never by the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// the contact, as the app names it; the dialog only compares it
    pub id: String,
    pub name: String,
    /// the contact's own addresses, the first is the one written
    pub addresses: Vec<String>,
    /// other addresses the note has: none is written, as it can be somebody else's; beside the same name the contact is known by it
    pub mentioned: Vec<String>,
    /// what tells this contact from another of the same name: the address book, or more
    pub apart: String,
}

/// A contact group the field offers (CAL-060).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupOffer {
    /// the label the group is picked by, its own (PPL-041)
    pub name: String,
    pub members: Vec<Member>,
}

/// What the app tells the dialog of the address books (CAL-048).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct People {
    /// name and address of every person of every address book (a person without an address has an empty one)
    pub candidates: Vec<(String, String)>,
    /// the contact groups that have a member, sorted by name (CAL-060)
    pub groups: Vec<GroupOffer>,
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
    /// members of a picked group that were not added because a chip of another name holds an address of theirs: (name, that address)
    pub(super) same_address: Vec<(String, String)>,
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
            Chip { name, address, origin: Origin::Event, raw: Some(a.clone()), id: None, apart: String::new() }
        });
        AttendeeRow { chips: chips.collect(), ..AttendeeRow::default() }
    }

    /// The attendees the event is written with: the loaded ones as they were (so a line nobody changed is kept as it was read), the others as
    /// `Name <address>` (CAL-049). Two contacts of a group that share an address are both chips, and the address is written once.
    pub fn event_attendees(&self) -> Vec<String> {
        let mut written: Vec<String> = Vec::new();
        let once = |c: &&Chip| {
            let address = c.address.to_lowercase();
            let again = c.id.is_some() && written.contains(&address);
            written.push(address);
            !again
        };
        self.chips.iter().filter(|c| c.is_written()).filter(once).map(|c| c.raw.clone().unwrap_or_else(|| c.text())).collect()
    }

    /// The people no address book has (CAL-051).
    pub fn new_people(&self) -> Vec<Chip> {
        self.chips.iter().filter(|c| c.origin == Origin::New).cloned().collect()
    }

    /// The list under the field (CAL-048, CAL-060): the people of the address books that contain every word typed, those that start with it first,
    /// without the ones who are chips already, then the groups whose name matches in the same way and that would add somebody. Together at most
    /// [`SUGGESTIONS`] rows, with a place for a group that matches.
    pub fn offered(&self) -> (Vec<(String, String)>, Vec<&GroupOffer>) {
        // asked every frame: nothing is looked at before the text can offer anybody
        let Some(people) = self.people.as_ref().filter(|_| enough_to_suggest(&self.typed)) else { return (vec![], vec![]) };
        let mut found = suggest(&people.candidates, &self.typed, SUGGESTIONS, |(n, a)| self.chips.iter().any(|c| c.same_person(n, a)));
        let start = self.typed.trim().to_lowercase();
        let matches = |g: &&GroupOffer| !suggest(&[(g.name.clone(), String::new())], &self.typed, 1, |_| false).is_empty();
        let adds_something = |g: &&GroupOffer| g.members.iter().any(|m| self.adds(m));
        let mut groups: Vec<&GroupOffer> = people.groups.iter().filter(matches).filter(adds_something).collect();
        groups.sort_by_key(|g| !g.name.to_lowercase().starts_with(&start));
        // the people give up at most one row to the groups
        if !groups.is_empty() {
            found.truncate(SUGGESTIONS - 1);
        }
        groups.truncate(SUGGESTIONS - found.len());
        (found, groups)
    }

    /// The people of the list under the field.
    #[cfg(test)]
    pub fn suggestions(&self) -> Vec<(String, String)> {
        self.offered().0
    }

    /// The chip that is this member already: the chip of the same contact, or a chip of no known contact with one of their addresses, or with
    /// their name and an address that their note mentions.
    fn holder(&self, m: &Member) -> Option<&Chip> {
        let has = |list: &[String], c: &Chip| list.iter().any(|a| a.eq_ignore_ascii_case(&c.address));
        self.chips.iter().find(|c| match &c.id {
            Some(id) => *id == m.id,
            None => has(&m.addresses, c) || (has(&m.mentioned, c) && c.name.to_lowercase() == m.name.to_lowercase()),
        })
    }

    /// The address of the chip that holds this member under another name, which the row has to say.
    fn held_as_another(&self, m: &Member) -> Option<String> {
        let c = self.holder(m)?;
        (c.id.is_none() && c.name.to_lowercase() != m.name.to_lowercase()).then(|| c.address.clone())
    }

    /// Would picking a group with this member change the row?
    fn adds(&self, m: &Member) -> bool {
        self.holder(m).is_none() || self.held_as_another(m).is_some_and(|a| !self.same_address.contains(&(m.name.clone(), a)))
    }

    fn add(&mut self, chip: Chip) {
        if !self.chips.iter().any(|c| c.same_person(&chip.name, &chip.address)) {
            self.chips.push(chip);
        }
    }

    /// Take a person of the list as a chip.
    pub fn pick(&mut self, (name, address): (String, String)) {
        self.add(Chip { name, address, origin: Origin::Known, raw: None, id: None, apart: String::new() });
        self.typed.clear();
        self.cursor = 0;
    }

    /// Take a group of the list: each member is a chip, but one who is there already ([`AttendeeRow::holder`]). A shared name drops
    /// nobody, and a member whose address a chip of another name holds is named under the chips (CAL-060).
    pub fn pick_group(&mut self, group: &GroupOffer) {
        for m in &group.members {
            if self.holder(m).is_some() {
                if let Some(address) = self.held_as_another(m).filter(|_| self.adds(m)) {
                    self.same_address.push((m.name.clone(), address));
                }
                continue;
            }
            // an address no chip has yet, when the contact has one
            let free = m.addresses.iter().find(|a| !self.chips.iter().any(|c| c.address.eq_ignore_ascii_case(a)));
            let address = free.or(m.addresses.first()).cloned().unwrap_or_default();
            self.chips.push(Chip { name: m.name.clone(), address, origin: Origin::Known, raw: None, id: Some(m.id.clone()), apart: m.apart.clone() });
        }
        self.typed.clear();
        self.cursor = 0;
    }

    /// How many rows the list under the field has.
    fn rows(&self) -> usize {
        let (people, groups) = self.offered();
        people.len() + groups.len()
    }

    /// Take row `i` of the list, a person or a group; false when there is no such row.
    pub fn take_row(&mut self, i: usize) -> bool {
        let (mut people, groups) = self.offered();
        let group = i.checked_sub(people.len()).and_then(|g| groups.get(g)).map(|g| (*g).clone());
        if i < people.len() {
            self.pick(people.swap_remove(i));
            return true;
        }
        let Some(group) = group else { return false };
        self.pick_group(&group);
        true
    }

    /// What a chip says: its name; its address too when a group made the chip (nobody has seen it yet) or another chip has the same name, else
    /// there what tells the contact apart (CAL-060).
    pub fn label(&self, chip: &Chip) -> String {
        let name = chip.shown().to_lowercase();
        let shared = self.chips.iter().filter(|c| c.shown().to_lowercase() == name).count() > 1;
        let tell = if chip.address.is_empty() { &chip.apart } else { &chip.address };
        if (shared && !tell.is_empty()) || (chip.id.is_some() && !chip.address.is_empty()) {
            format!("{} ({tell})", chip.shown())
        } else {
            chip.shown().to_string()
        }
    }

    /// The chips that are not written to the event because they have no address, one entry for each person (CAL-049, CAL-060).
    pub fn not_written(&self) -> Vec<String> {
        self.chips.iter().filter(|c| !c.is_written()).map(|c| self.label(c)).collect()
    }

    /// What the row says about the members a chip of another name stands for by their address, while that chip is there (CAL-060).
    pub fn same_address_text(&self) -> Option<String> {
        let held = self.same_address.iter().filter(|(_, address)| self.chips.iter().any(|c| c.address.eq_ignore_ascii_case(address)));
        let names: Vec<String> = held.map(|(name, address)| format!("{name} ({address})")).collect();
        (!names.is_empty()).then(|| tr_args("event-attendees-same-address", &[("names", names.join(", ").as_str())]))
    }

    /// Take what is typed as one attendee (CAL-050): a person of an address book when the address, else the name, is one, else a new person.
    pub fn add_typed(&mut self, text: &str) {
        let Some((name, address)) = parse_entry(text) else { return };
        let candidates = self.people.as_ref().map(|p| p.candidates.as_slice()).unwrap_or_default();
        let by_address = (!address.is_empty()).then(|| candidates.iter().find(|(_, a)| a.eq_ignore_ascii_case(&address))).flatten();
        let known = by_address.or_else(|| candidates.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)));
        let chip = match known {
            Some((n, a)) => Chip { name: n.clone(), address: if address.is_empty() { a.clone() } else { address }, origin: Origin::Known, raw: None, id: None, apart: String::new() },
            None => Chip { name, address, origin: Origin::New, raw: None, id: None, apart: String::new() },
        };
        self.add(chip);
    }

    /// Enter or Tab (CAL-048): the highlighted row of the list when there is one, else what is typed.
    pub fn commit(&mut self) {
        if !self.take_row(self.cursor) {
            self.take_typed();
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
    egui::RichText::new(t).color(theme::palette().muted)
}

/// What the row says about the people without an address: their names, at most 5, then how many more (CAL-060).
pub fn no_address_text<S: AsRef<str>>(names: &[S]) -> String {
    let mut shown = names.iter().take(5).map(AsRef::as_ref).collect::<Vec<&str>>().join(", ");
    if names.len() > 5 {
        shown = format!("{shown} {}", tr_args("event-attendees-more", &[("n", (names.len() - 5).to_string().as_str())]));
    }
    tr_args("event-attendees-no-address", &[("names", shown.as_str())])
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
                        let label = ui.label(row.label(c)).on_hover_text(hover(c));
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
        let without = row.not_written();
        if !without.is_empty() {
            crate::theme::prose(ui, muted(&no_address_text(&without)));
        }
        if let Some(text) = row.same_address_text() {
            crate::theme::prose(ui, muted(&text));
        }
        if row.chips.iter().any(|c| c.origin == Origin::New) && row.people.as_ref().is_some_and(|p| !p.has_book) {
            crate::theme::prose(ui, muted("There is no address book to make notes for new people in."));
        }
    });
}

/// The field and its list: ↑ and ↓ move in the list, Enter or Tab take the highlighted row, or what is typed when the list is empty.
fn input(ui: &mut Ui, row: &mut AttendeeRow, rects: &mut Vec<(String, Rect)>) {
    let id = egui::Id::unique("event-attendee-input");
    let typing = !row.typed.trim().is_empty();
    if typing && ui.memory(|m| m.has_focus(id)) {
        let last = row.rows().saturating_sub(1);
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
    list(ui, row, id, rects);
}

/// The rows under the field: the people, then the groups, marked as groups with how many members they have (CAL-060).
fn list(ui: &mut Ui, row: &mut AttendeeRow, id: egui::Id, rects: &mut Vec<(String, Rect)>) {
    let (people, groups) = row.offered();
    let person = |(name, address): &(String, String)| if address.is_empty() { name.clone() } else { format!("{name}  <{address}>") };
    let group = |g: &&GroupOffer| tr_args("attendees-group-row", &[("name", g.name.as_str()), ("people", tr_count("attendees-group-people", g.members.len()).as_str())]);
    let texts: Vec<String> = people.iter().map(person).chain(groups.iter().map(group)).collect();
    row.cursor = row.cursor.min(texts.len().saturating_sub(1));
    for (i, text) in texts.into_iter().enumerate() {
        let r = ui.selectable_label(i == row.cursor, text);
        rects.push((format!("attendee-suggest:{i}"), r.rect));
        if r.clicked() {
            row.take_row(i);
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
}
