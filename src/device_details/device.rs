//! One device's values: the parsed table of its file, so that keys and types Shale does not know stay as they are.

use super::{
    format, is_hidden_char, is_open_id, same_opt, At, Broken, Change, Conflict, FieldId, Item, ObjectUrl, OwnField, PortKey, PortRef, Refusal, Sort, Value, DEVICE_FIELDS, MAX_FILE_BYTES, MAX_LIST, MAX_LONG_TEXT, MAX_OWN_FIELDS, MAX_PORTS,
    MAX_TEXT, PORT_FIELDS,
};
use std::collections::BTreeSet;
use toml::{Table, Value as Toml};

/// The details of one device.
#[derive(Clone, Debug)]
pub struct Device {
    table: Table,
}

/// The sort of the value at `at`, when the vault's file has a place for it. Own fields are compared in order.
fn place_of(at: &At) -> Result<Sort, Refusal> {
    let bad = || Refusal::BadField(at.clone());
    let name = at.field.as_str();
    let known = |list: &[(&str, Sort)]| list.iter().find(|(n, _)| *n == name).map(|(_, s)| *s).ok_or_else(bad);
    match &at.port {
        None => match at.field.custom() {
            Some(_) => Ok(Sort::Text),
            None => known(&DEVICE_FIELDS),
        },
        Some(PortRef::Shape(key)) if key.is_valid() => known(&PORT_FIELDS),
        Some(_) => Err(bad()),
    }
}

/// Does the field hold lines?
fn has_lines(at: &At) -> bool {
    matches!(at.field.as_str(), "note" | "description") || at.field.custom().is_some()
}

/// The table and key of a value: `[own] id`, `[ports."slot/port"] key`, or a key of the device.
fn path_of(at: &At) -> (Vec<String>, String) {
    match (&at.port, at.field.custom()) {
        (Some(PortRef::Shape(key)), _) => (vec!["ports".to_string(), key.text()], at.field.as_str().to_string()),
        (_, Some(id)) => (vec!["own".to_string()], id.to_string()),
        _ => (Vec::new(), at.field.as_str().to_string()),
    }
}

/// A value of a file as text: a number, a boolean or a date written by hand reads as one.
fn scalar(v: &Toml) -> Option<String> {
    match v {
        Toml::String(s) => Some(s.clone()),
        Toml::Integer(n) => Some(n.to_string()),
        Toml::Float(n) => Some(n.to_string()),
        Toml::Boolean(b) => Some(b.to_string()),
        Toml::Datetime(d) => Some(d.to_string()),
        Toml::Array(_) | Toml::Table(_) => None,
    }
}

/// Can the value be read, and so be changed without losing something that is not shown?
fn readable(v: &Toml) -> bool {
    match v {
        Toml::Array(items) => items.iter().all(|i| scalar(i).is_some()),
        other => scalar(other).is_some(),
    }
}

/// For the display: hidden and control characters are removed; line ends and tabs stay only where the field holds lines. The file keeps its own.
pub(super) fn shown(text: &str, lines: bool) -> String {
    let spaced = text.chars().map(|c| if !lines && matches!(c, '\n' | '\r' | '\t') { ' ' } else { c });
    spaced.filter(|c| (matches!(c, '\n' | '\t') || !c.is_control()) && !is_hidden_char(*c)).collect()
}

fn read_value(v: &Toml, lines: bool) -> Option<Value> {
    match v {
        // the entries of a list are as the file has them: an entry the person does not touch is written back unchanged
        Toml::Array(items) => {
            let list: Option<Vec<Item>> = items.iter().map(|i| scalar(i).map(Item::Text)).collect();
            list.filter(|l| !l.is_empty()).map(Value::List)
        }
        other => scalar(other).map(|t| shown(&t, lines)).filter(|t| !t.is_empty()).map(Value::Text),
    }
}

/// A typed text: plain, and not longer than its field takes.
fn check_text(at: &At, text: &str, lines: bool) -> Result<(), Refusal> {
    if text.chars().any(|c| (c.is_control() && !(lines && matches!(c, '\n' | '\t'))) || is_hidden_char(c)) {
        return Err(Refusal::NotPlain(at.clone()));
    }
    if text.chars().count() > if lines { MAX_LONG_TEXT } else { MAX_TEXT } {
        return Err(Refusal::TooBig);
    }
    Ok(())
}

/// The new value as the file takes it; `None` empties the field. An entry of a list that is among `kept` is taken as it is there, each
/// one once: it is not typed, so it is neither checked nor rewritten.
fn file_value(at: &At, sort: Sort, new: Option<&Value>, mut kept: Vec<&Toml>) -> Result<Option<Toml>, Refusal> {
    let bad = || Refusal::BadField(at.clone());
    let list_field = matches!(sort, Sort::Tags | Sort::Addresses | Sort::Vlans);
    match new {
        None => Ok(None),
        Some(Value::Text(t)) if t.is_empty() => Ok(None),
        Some(Value::Text(t)) => {
            if list_field || (at.field.as_str() == "moved_to" && ObjectUrl::parse(t).is_none()) {
                return Err(bad());
            }
            check_text(at, t, has_lines(at))?;
            Ok(Some(Toml::String(t.clone())))
        }
        Some(Value::List(items)) => {
            if !list_field && at.field.custom().is_none() {
                return Err(bad());
            }
            if items.len() > MAX_LIST {
                return Err(Refusal::TooBig);
            }
            let mut out = Vec::new();
            for item in items {
                let Item::Text(t) = item else { return Err(bad()) };
                if let Some(n) = kept.iter().position(|k| scalar(k).as_ref() == Some(t)) {
                    out.push(kept.remove(n).clone());
                    continue;
                }
                check_text(at, t, false)?;
                if !t.is_empty() {
                    out.push(Toml::String(t.clone()));
                }
            }
            Ok((!out.is_empty()).then_some(Toml::Array(out)))
        }
        Some(Value::Ref { .. }) => Err(bad()),
    }
}

/// Put `value` (or nothing) at `tables`/`key`. A table that this empties is removed. `false`: something that is no table is in the way.
fn put(table: &mut Table, tables: &[String], key: &str, value: Option<Toml>) -> bool {
    let Some((first, rest)) = tables.split_first() else {
        match value {
            Some(v) => drop(table.insert(key.to_string(), v)),
            None => drop(table.remove(key)),
        }
        return true;
    };
    if value.is_none() && !table.contains_key(first) {
        return true;
    }
    let Toml::Table(inner) = table.entry(first.clone()).or_insert_with(|| Toml::Table(Table::new())) else { return false };
    let removing = value.is_none();
    let done = put(inner, rest, key, value);
    if removing && inner.is_empty() {
        table.remove(first);
    }
    done
}

impl Device {
    /// A device with nothing but the format.
    pub fn empty() -> Self {
        let mut table = Table::new();
        table.insert("format".to_string(), Toml::Integer(format::FORMAT));
        Device { table }
    }

    /// The raw value at `at`. `Err`: a part of the way is no table.
    fn raw(&self, at: &At) -> Result<Option<&Toml>, Refusal> {
        let (tables, key) = path_of(at);
        let mut table = &self.table;
        for name in &tables {
            table = match table.get(name) {
                None => return Ok(None),
                Some(Toml::Table(inner)) => inner,
                Some(_) => return Err(Refusal::BadField(at.clone())),
            };
        }
        Ok(table.get(&key))
    }

    /// The value at `at`; `None` when it is empty, has no place in the vault or is of a type Shale cannot show.
    pub fn get(&self, at: &At) -> Option<Value> {
        place_of(at).ok()?;
        read_value(self.raw(at).ok()??, has_lines(at))
    }

    /// The ports that have a table and an id that can be.
    pub fn ports(&self) -> Vec<PortKey> {
        let Some(Toml::Table(ports)) = self.table.get("ports") else { return Vec::new() };
        let mut keys: Vec<PortKey> = ports.iter().filter(|(_, v)| v.is_table()).filter_map(|(k, _)| PortKey::parse(k)).collect();
        keys.sort();
        keys
    }

    /// The ids of the own values it holds.
    pub fn own_ids(&self) -> Vec<String> {
        self.table.get("own").and_then(Toml::as_table).map_or_else(Vec::new, |own| own.keys().cloned().collect())
    }

    /// The inventory's object the details were moved to: then the inventory is their home.
    pub fn moved_to(&self) -> Option<ObjectUrl> {
        self.table.get("moved_to").and_then(Toml::as_str).and_then(ObjectUrl::parse)
    }

    /// Make all changes or none. `Ok(false)`: the values are what is wanted already.
    pub fn apply(&mut self, changes: &[Change]) -> Result<bool, Refusal> {
        self.apply_from(changes, &[])
    }

    /// [`Device::apply`] where the new values may be entries of lists of `others`, other versions of this device.
    pub fn apply_from(&mut self, changes: &[Change], others: &[Device]) -> Result<bool, Refusal> {
        let mut next = self.clone();
        let mut conflicts = Vec::new();
        let mut changed = false;
        for change in changes {
            let at = &change.at;
            let sort = place_of(at)?;
            let entries = |d| Device::raw(d, at).ok().flatten().and_then(Toml::as_array).into_iter().flatten();
            let kept = std::iter::once(&*self).chain(others).flat_map(entries).collect();
            let value = file_value(at, sort, change.new.as_ref(), kept)?;
            if next.raw(at)?.is_some_and(|v| !readable(v)) {
                return Err(Refusal::BadField(at.clone()));
            }
            let now = next.get(at);
            let wanted = value.as_ref().and_then(|v| read_value(v, true));
            if same_opt(sort, now.as_ref(), wanted.as_ref()) {
                continue;
            }
            let old = change.old.as_ref().filter(|v| !matches!(v, Value::Text(t) if t.is_empty()) && !matches!(v, Value::List(l) if l.is_empty()));
            if !same_opt(sort, now.as_ref(), old) {
                conflicts.push(Conflict { change: change.clone(), now });
                continue;
            }
            next.set(at, value)?;
            changed = true;
        }
        if !conflicts.is_empty() {
            return Err(Refusal::Changed(conflicts));
        }
        *self = next;
        Ok(changed)
    }

    /// Write one value, refusing a new port or own value over the limit.
    fn set(&mut self, at: &At, value: Option<Toml>) -> Result<(), Refusal> {
        let (tables, key) = path_of(at);
        let count = |name: &str| self.table.get(name).and_then(Toml::as_table).map_or(0, Table::len);
        let new_entry = value.is_some() && self.raw(at)?.is_none();
        let new_port = tables.len() == 2 && value.is_some() && !self.table.get("ports").and_then(Toml::as_table).is_some_and(|p| p.contains_key(&tables[1]));
        if (new_port && count("ports") >= MAX_PORTS) || (at.field.custom().is_some() && new_entry && count("own") >= MAX_OWN_FIELDS) {
            return Err(Refusal::TooBig);
        }
        if put(&mut self.table, &tables, &key, value) {
            Ok(())
        } else {
            Err(Refusal::BadField(at.clone()))
        }
    }

    /// What a copy of this device keeps (SHAPE-089): the role, the place, tags, description, the shape it is and the own fields that are not
    /// unique; the status is "planned". No name, serial number, asset tag, rack, note, address, port or unique value.
    pub fn copy_of(&self, own: &[OwnField]) -> Device {
        let mut copy = Device::empty();
        for key in ["role", "site", "building", "floor", "room", "tags", "description", "shape", "article", "origin"] {
            if let Some(v) = self.table.get(key) {
                copy.table.insert(key.to_string(), v.clone());
            }
        }
        copy.table.insert("status".to_string(), Toml::String("planned".to_string()));
        for field in own.iter().filter(|f| !f.unique && is_open_id(&f.id, 100)) {
            if let Some(v) = self.table.get("own").and_then(|o| o.get(&field.id)) {
                put(&mut copy.table, &["own".to_string()], &field.id, Some(v.clone()));
            }
        }
        copy
    }

    /// The file. `TooBig` over the limit.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Refusal> {
        let bytes = format::device_text(&self.table).into_bytes();
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Refusal::TooBig);
        }
        Ok(bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Device, Broken> {
        let mut table = format::parse(bytes)?;
        table.insert("format".to_string(), Toml::Integer(format::FORMAT));
        Ok(Device { table })
    }

    /// Every value the vault has a place for, on this device.
    fn places(&self) -> BTreeSet<At> {
        let at = |port: Option<&PortKey>, name: &str| FieldId::parse(name).map(|field| At { port: port.cloned().map(PortRef::Shape), field });
        let mut out: BTreeSet<At> = DEVICE_FIELDS.iter().filter_map(|(n, _)| at(None, n)).collect();
        if let Some(Toml::Table(own)) = self.table.get("own") {
            out.extend(own.keys().filter_map(|id| at(None, &format!("custom:{id}"))));
        }
        for port in self.ports() {
            out.extend(PORT_FIELDS.iter().filter_map(|(n, _)| at(Some(&port), n)));
        }
        out
    }
}

/// The values in which two versions of a device differ: `old` is the value of `main`, `new` that of `other`.
pub fn differences(main: &Device, other: &Device) -> Vec<Change> {
    let mut places = main.places();
    places.extend(other.places());
    let differ = |at: At| {
        let (old, new) = (main.get(&at), other.get(&at));
        let sort = place_of(&at).ok()?;
        (!same_opt(sort, old.as_ref(), new.as_ref())).then_some(Change { at, old, new })
    };
    places.into_iter().filter_map(differ).collect()
}
