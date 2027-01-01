//! What a panel shows of one device, one port or several devices, and what it writes, as plain data (SHAPE-087, SHAPE-088, SHAPE-094). It
//! reads no file and knows no view or drawing: the caller gives the device and writes the [`Change`]s this returns.

use super::device::shown;
use super::{same_opt, vault_specs, At, Change, Device, FieldId, FieldSpec, Item, ObjectUrl, OwnField, PortKey, PortRef, Sort, Value};
use std::collections::BTreeMap;
use std::time::SystemTime;

/// Where a device's details are (SHAPE-094).
#[derive(Clone, Debug)]
pub enum Home {
    Vault,
    Inventory { name: String, object: ObjectUrl, state: State, read_at: Option<SystemTime> },
}

/// What is known of an inventory's values. Only [`State::Read`] values may be the `old` of a change.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Read,
    Kept,
    NoAnswer,
    NotVisible,
    Gone,
    NoAccount,
}

/// One port of a sheet.
#[derive(Clone, Debug)]
pub struct SheetPort {
    pub at: PortRef,
    /// the port of the drawn shape, when it is one
    pub shape: Option<PortKey>,
    pub label: String,
}

/// All a panel needs of one device.
#[derive(Clone, Debug)]
pub struct Sheet {
    pub home: Home,
    pub specs: Vec<FieldSpec>,
    pub values: BTreeMap<At, Value>,
    /// values of the vault's file that the device's inventory did not get (EXT-557)
    pub only_in_vault: BTreeMap<At, Value>,
    pub ports: Vec<SheetPort>,
    /// changes not sent to the inventory yet; a vault's sheet has none
    pub pending: BTreeMap<At, Change>,
    /// ports or values the home did not give
    pub left_out: usize,
}

/// The sheet of a device of the vault. `drawn`: the ports of its shape with their texts. A moved device shows where it went, and what stayed.
pub fn vault_sheet(d: &Device, own: &[OwnField], drawn: &[(PortKey, String)]) -> Sheet {
    let mut specs = vault_specs(own);
    let mut values = BTreeMap::new();
    let mut ports: Vec<SheetPort> = drawn.iter().map(|(key, label)| SheetPort { at: PortRef::Shape(key.clone()), shape: Some(key.clone()), label: label.clone() }).collect();
    // ports with details that the shape no longer has stay reachable
    for key in d.ports() {
        if !drawn.iter().any(|(k, _)| *k == key) {
            ports.push(SheetPort { at: PortRef::Shape(key.clone()), shape: None, label: key.text() });
        }
    }
    // own values whose definition is gone are shown, not written
    for id in d.own_ids() {
        let Some(field) = FieldId::parse(&format!("custom:{id}")) else { continue };
        if !specs.iter().any(|s| s.id == field) {
            specs.push(FieldSpec { id: field, label: Some(id), sort: Sort::Text, choices: Vec::new(), choices_left_out: false, refers: None, may_be_new: true, port: false, editable: false, required: false, unique: false });
        }
    }
    let places = specs.iter().flat_map(|s| {
        let of: Vec<Option<PortRef>> = if s.port { ports.iter().map(|p| Some(p.at.clone())).collect() } else { vec![None] };
        of.into_iter().map(|port| At { port, field: s.id.clone() })
    });
    for at in places {
        if let Some(v) = d.get(&at) {
            values.insert(at, v);
        }
    }
    for port in &mut ports {
        if let Some(Value::Text(label)) = FieldId::parse("label").and_then(|field| values.get(&At { port: Some(port.at.clone()), field })) {
            port.label.clone_from(label);
        }
    }
    let mut sheet = Sheet { home: Home::Vault, specs, values, only_in_vault: BTreeMap::new(), ports, pending: BTreeMap::new(), left_out: 0 };
    if let Some(object) = d.moved_to() {
        sheet.home = Home::Inventory { name: String::new(), object, state: State::NoAccount, read_at: None };
        sheet.only_in_vault = std::mem::take(&mut sheet.values);
        sheet.only_in_vault.retain(|at, _| at.field.as_str() != "moved_to");
    }
    sheet
}

/// The sheet of a device of which the drawing holds only the address: it is shown, nothing else.
pub fn address_sheet(object: ObjectUrl) -> Sheet {
    let home = Home::Inventory { name: String::new(), object, state: State::NoAccount, read_at: None };
    Sheet { home, specs: Vec::new(), values: BTreeMap::new(), only_in_vault: BTreeMap::new(), ports: Vec::new(), pending: BTreeMap::new(), left_out: 0 }
}

/// Where a field stands in the panel. All but the first are folded.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Group {
    Open,
    Place,
    More,
    Own,
}

/// The group of a field. A device with nothing written yet (`new`) shows fewer fields open. `None`: not shown as a field.
fn group_of(field: &FieldId, port: bool, new: bool) -> Option<Group> {
    if field.custom().is_some() {
        return Some(Group::Own);
    }
    Some(match (field.as_str(), port) {
        ("shape" | "article", false) => Group::More,
        ("origin" | "moved_to", _) => return None,
        ("label" | "description" | "mac", true) | ("name" | "status" | "role" | "room", false) => Group::Open,
        ("serial" | "note", false) if !new => Group::Open,
        ("site" | "building" | "floor" | "rack" | "position", false) => Group::Place,
        _ => Group::More,
    })
}

/// The text a list entry shows: one line, without hidden characters.
fn label_of(item: &Item) -> String {
    match item {
        Item::Text(t) => shown(t, false),
        Item::Ref { label, .. } => shown(label, false),
    }
}

/// The text a field shows for a value. It is for reading only: a list is edited by its entries ([`Content::Items`]).
pub fn text_of(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::Text(t)) => shown(t, true),
        Some(Value::Ref { label, .. }) => shown(label, false),
        Some(Value::List(items)) => items.iter().map(label_of).collect::<Vec<_>>().join(", "),
    }
}

fn is_list(sort: Sort) -> bool {
    matches!(sort, Sort::Tags | Sort::Addresses | Sort::Vlans | Sort::Choices)
}

/// One entry of a list being edited.
#[derive(Clone, Debug)]
pub struct ListEntry {
    pub text: String,
    /// what it was: given back exactly while the text is its own
    kept: Option<Item>,
}

impl ListEntry {
    pub fn new(text: &str) -> Self {
        ListEntry { text: text.to_string(), kept: None }
    }

    fn item(&self) -> Option<Item> {
        if let Some(kept) = self.kept.as_ref().filter(|k| label_of(k) == self.text) {
            return Some(kept.clone());
        }
        let text = self.text.trim();
        (!text.is_empty()).then(|| Item::Text(text.to_string()))
    }
}

/// What stands in a field being edited: one text, or the entries of a list, one field each. Entries are never joined and split again, so
/// that a comma or a line break in one, and what a reference refers to, cannot be lost.
#[derive(Clone, Debug)]
pub enum Content {
    Text(String),
    Items(Vec<ListEntry>),
}

impl Content {
    pub fn of(sort: Sort, value: Option<&Value>) -> Self {
        let entry = |item: Item| ListEntry { text: label_of(&item), kept: Some(item) };
        match value {
            Some(Value::List(items)) => Content::Items(items.iter().cloned().map(entry).collect()),
            // a list field written by hand as one text is one entry
            Some(Value::Text(t)) if is_list(sort) => Content::Items(vec![entry(Item::Text(t.clone()))]),
            None if is_list(sort) => Content::Items(Vec::new()),
            _ => Content::Text(text_of(value)),
        }
    }
}

impl Sheet {
    /// What is known of the field.
    pub fn spec(&self, at: &At) -> Option<&FieldSpec> {
        self.specs.iter().find(|s| s.id == at.field && s.port == at.port.is_some())
    }

    /// The value to show: a change not sent yet stands before what the inventory has.
    pub fn value(&self, at: &At) -> Option<&Value> {
        match self.pending.get(at) {
            Some(change) => change.new.as_ref(),
            None => self.values.get(at),
        }
    }

    /// May the field be changed here?
    pub fn writable(&self, at: &At) -> bool {
        let home = matches!(self.home, Home::Vault | Home::Inventory { state: State::Read, .. });
        home && self.spec(at).is_some_and(|s| s.editable)
    }

    /// The fields of the device, or of one port, by group and then as the specs list them.
    pub fn fields(&self, port: Option<&PortRef>) -> Vec<(Group, At)> {
        if matches!(&self.home, Home::Inventory { state: State::NoAccount, .. }) {
            return Vec::new();
        }
        let new = self.values.is_empty();
        let of_kind = self.specs.iter().filter(|s| s.port == port.is_some());
        let mut out: Vec<(Group, At)> = of_kind.filter_map(|s| group_of(&s.id, s.port, new).map(|g| (g, At { port: port.cloned(), field: s.id.clone() }))).collect();
        out.sort_by_key(|(group, _)| *group);
        out
    }

    /// How many fields of a group hold a value, for its folded line.
    pub fn filled(&self, port: Option<&PortRef>, group: Group) -> usize {
        self.fields(port).iter().filter(|(g, at)| *g == group && self.value(at).is_some()).count()
    }

    /// Begin to edit a field; `None` when it is read only.
    pub fn draft(&self, at: &At) -> Option<Draft> {
        let spec = self.spec(at).filter(|_| self.writable(at))?;
        let content = Content::of(spec.sort, self.value(at));
        Some(Draft { at: at.clone(), sort: spec.sort, base: self.values.get(at).cloned(), pending: self.pending.get(at).cloned(), content })
    }
}

/// One field being edited. It is written on Enter or on leaving the field.
#[derive(Clone, Debug)]
pub struct Draft {
    pub at: At,
    sort: Sort,
    /// what the home has: the `old` of a change
    base: Option<Value>,
    /// a change not sent yet: the field opens with it
    pending: Option<Change>,
    pub content: Content,
}

/// What a value from outside did to a draft.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Met {
    Unchanged,
    /// the draft took the new value over, nothing to ask
    Followed,
    /// both changed it: the person says which stays
    Asks,
}

impl Draft {
    /// The value the field was opened with.
    fn opened(&self) -> Option<&Value> {
        self.pending.as_ref().map_or(self.base.as_ref(), |c| c.new.as_ref())
    }

    /// The value the content stands for; `None` empties the field. The text of a value that was there before is that value again, so
    /// that a reference stays one.
    fn value_for(&self, content: &Content) -> Option<Value> {
        match content {
            Content::Items(entries) => {
                let items: Vec<Item> = entries.iter().filter_map(ListEntry::item).collect();
                (!items.is_empty()).then_some(Value::List(items))
            }
            Content::Text(text) => {
                if let Some(known) = [self.opened(), self.base.as_ref()].into_iter().flatten().find(|v| text_of(Some(v)) == *text) {
                    return Some(known.clone());
                }
                let text = if self.sort == Sort::LongText { text.as_str() } else { text.trim() };
                (!text.is_empty()).then(|| Value::Text(text.to_string()))
            }
        }
    }

    fn value(&self) -> Option<Value> {
        self.value_for(&self.content)
    }

    /// Has the person changed what the field was opened with?
    fn typed(&self) -> bool {
        !same_opt(self.sort, self.value().as_ref(), self.value_for(&Content::of(self.sort, self.opened())).as_ref())
    }

    /// The change to write, against what the home has; `None` when the person changed nothing, so that leaving a field writes nothing.
    /// With a change not sent yet, `new` may equal `old`: that change is to be dropped.
    pub fn change(&self) -> Option<Change> {
        self.typed().then(|| Change { at: self.at.clone(), old: self.base.clone(), new: self.value() })
    }

    /// Esc: what the field had when it was opened.
    pub fn restore(&mut self) {
        self.content = Content::of(self.sort, self.opened());
    }

    /// The home has `now`. While it asks, the draft keeps its base, so a write is refused rather than put over it.
    pub fn meet(&mut self, now: Option<&Value>) -> Met {
        if same_opt(self.sort, self.base.as_ref(), now) {
            return Met::Unchanged;
        }
        if !self.typed() {
            // a change not sent yet stays in the field
            self.base = now.cloned();
            self.restore();
        } else if same_opt(self.sort, self.value().as_ref(), now) {
            self.pending = None;
            self.keep_mine(now);
        } else {
            return Met::Asks;
        }
        Met::Followed
    }

    /// The answer "keep mine": what was typed goes over `now`.
    pub fn keep_mine(&mut self, now: Option<&Value>) {
        self.base = now.cloned();
    }

    /// The answer "take theirs".
    pub fn take_theirs(&mut self, now: Option<&Value>) {
        self.pending = None;
        self.base = now.cloned();
        self.restore();
    }
}

/// A field of several devices.
#[derive(Clone, Debug)]
pub enum Shared {
    Empty,
    Same(Value),
    Different,
}

/// Does a field belong to one device only, so that it is not offered for several?
fn of_one_device(spec: &FieldSpec) -> bool {
    spec.unique || matches!(spec.id.as_str(), "name" | "serial" | "asset_tag" | "position" | "primary_address4" | "primary_address6" | "shape")
}

/// The fields offered for several devices at once: those every one of them may change, without those that belong to one device.
pub fn shared_fields(sheets: &[Sheet]) -> Vec<(At, Shared)> {
    let Some(first) = sheets.first() else { return Vec::new() };
    let offered = first.fields(None).into_iter().filter(|(_, at)| sheets.iter().all(|s| s.writable(at) && s.spec(at).is_some_and(|spec| !of_one_device(spec))));
    let shared = |at: At| {
        let value = first.value(&at);
        let sort = first.spec(&at).map_or(Sort::Text, |s| s.sort);
        let shared = if !sheets.iter().all(|s| same_opt(sort, s.value(&at), value)) { Shared::Different } else { value.map_or(Shared::Empty, |v| Shared::Same(v.clone())) };
        (at, shared)
    };
    offered.map(|(_, at)| shared(at)).collect()
}

/// The person entered `content` into a field of several devices: a change for each device that does not have it, by its place in `sheets`.
pub fn shared_changes(sheets: &[Sheet], at: &At, content: &Content) -> Vec<(usize, Change)> {
    if !shared_fields(sheets).iter().any(|(a, _)| a == at) {
        return Vec::new();
    }
    let change = |(i, sheet): (usize, &Sheet)| {
        let mut draft = sheet.draft(at)?;
        draft.content = content.clone();
        draft.change().map(|c| (i, c))
    };
    sheets.iter().enumerate().filter_map(change).collect()
}
