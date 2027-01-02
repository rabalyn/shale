//! The files of a vault's device details, over [`Disk`]: what is read, what is written and what is never touched.
//! A write replaces only what was read, a new file never replaces one, and a delete moves to the trash.

use super::{format, is_hidden_char, is_open_id, Broken, Change, DetailsId, Device, OwnField, Refusal, Sort, MAX_CHOICES, MAX_COPIES, MAX_DEVICES, MAX_FILE_BYTES, MAX_OWN_FIELDS, MAX_TEXT};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::io;
use std::time::SystemTime;
use toml::{Table, Value as Toml};

/// One file of the store.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum File {
    Device(DetailsId),
    /// another file of a device: a conflict copy of a sync program, by its name
    Copy(DetailsId, String),
    Fields,
    FieldsCopy(String),
}

impl File {
    pub fn name(&self) -> String {
        match self {
            File::Device(id) => format!("{}.toml", id.as_hex()),
            File::Fields => "device-fields.toml".to_string(),
            File::Copy(_, name) | File::FieldsCopy(name) => name.clone(),
        }
    }

    /// What a name in `.shale/devices/` is. A name that starts with an id and goes on is a copy of that device, never a device.
    pub fn of_device_name(name: &str) -> Option<File> {
        let stem = name.strip_suffix(".toml")?;
        if name.starts_with('.') || name.contains(['/', '\\']) {
            return None;
        }
        if let Some(id) = DetailsId::parse(stem) {
            return Some(File::Device(id));
        }
        DetailsId::parse(stem.get(..32)?).map(|id| File::Copy(id, name.to_string()))
    }

    /// What a name in `.shale/` is.
    pub fn of_state_name(name: &str) -> Option<File> {
        if name == "device-fields.toml" {
            return Some(File::Fields);
        }
        let copy = name.starts_with("device-fields") && name.ends_with(".toml") && !name.contains(['/', '\\']);
        copy.then(|| File::FieldsCopy(name.to_string()))
    }
}

/// A file as the listing sees it, without opening it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub file: File,
    pub len: u64,
    pub modified: Option<SystemTime>,
    /// a regular file, no link
    pub plain: bool,
}

/// What a write did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wrote {
    Done,
    /// another content than expected was there: nothing of ours was written
    Changed,
}

/// The place the files are in.
pub trait Disk {
    fn list(&self) -> io::Result<Vec<Entry>>;
    /// At most `max + 1` bytes; `None`: not there. No link is followed.
    fn read(&self, file: &File, max: u64) -> io::Result<Option<Vec<u8>>>;
    /// Make a new file; never replaces one.
    fn create(&mut self, file: &File, new: &[u8]) -> io::Result<Wrote>;
    /// Replace the file only if it holds `read`. A deleted file is an error `NotFound`, it is not made again.
    fn replace(&mut self, file: &File, read: &[u8], new: &[u8]) -> io::Result<Wrote>;
    /// Keep `bytes`, an old content of `file`, in the trash.
    fn keep(&mut self, file: &File, bytes: &[u8]) -> io::Result<()>;
    /// Move the file into the trash if it holds `read`. A deleted file is an error `NotFound`.
    fn trash(&mut self, file: &File, read: &[u8]) -> io::Result<Wrote>;
}

/// A device as it was read, with the bytes a later write is checked against.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub device: Device,
    pub bytes: Vec<u8>,
}

/// One device in the list of the vault.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: DetailsId,
    pub state: Result<Device, Broken>,
    /// the names of its conflict copies
    pub copies: Vec<String>,
    /// `false`: only copies are there
    pub main: bool,
    /// length and time of the file that was read, to read it again only when they changed
    seen: Option<(u64, SystemTime)>,
}

/// The devices of a vault, sorted by id.
#[derive(Clone, Debug)]
pub struct Index {
    pub rows: Vec<Row>,
    /// files over the limits, not looked at
    pub left_out: usize,
    pub stamp: u64,
}

fn io_refusal(e: io::Error) -> Refusal {
    match e.kind() {
        io::ErrorKind::NotFound => Refusal::Gone,
        kind => Refusal::Io(kind),
    }
}

fn read_file(d: &dyn Disk, file: &File) -> Result<Option<Vec<u8>>, Refusal> {
    d.read(file, MAX_FILE_BYTES as u64).map_err(|e| Refusal::Io(e.kind()))
}

fn stamp_of(entries: &[Entry]) -> u64 {
    let mut parts: Vec<_> = entries.iter().map(|e| (e.file.name(), e.len, e.modified, e.plain)).collect();
    parts.sort();
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hash);
    hash.finish()
}

/// A number that changes when a file is added, removed or changed from outside.
pub fn stamp(d: &dyn Disk) -> io::Result<u64> {
    Ok(stamp_of(&d.list()?))
}

/// The row of one device from its listed files.
fn row_of(d: &dyn Disk, id: DetailsId, main: Option<&Entry>, copies: Vec<String>, old: Option<&Row>) -> Option<Row> {
    let row = |state, main, seen| Some(Row { id, state, copies: copies.clone(), main, seen });
    let parse = |file: &File| match d.read(file, MAX_FILE_BYTES as u64) {
        Ok(Some(bytes)) => Some(Device::from_bytes(&bytes)),
        Ok(None) => None,
        Err(e) => Some(Err(Broken::Unreadable(e.kind()))),
    };
    let Some(entry) = main else {
        let state = parse(&File::Copy(id, copies.first()?.clone()))?;
        return row(state, false, None);
    };
    if !entry.plain {
        return row(Err(Broken::NotAFile), true, None);
    }
    if entry.len > MAX_FILE_BYTES as u64 {
        return row(Err(Broken::TooBig), true, None);
    }
    let seen = entry.modified.map(|m| (entry.len, m));
    if let Some(old) = old.filter(|o| o.main && seen.is_some() && o.seen == seen) {
        return row(old.state.clone(), true, seen);
    }
    let state = parse(&File::Device(id))?;
    let seen = seen.filter(|_| !matches!(state, Err(Broken::Unreadable(_))));
    row(state, true, seen)
}

/// List the devices; a file whose length and time did not change since `old` is not read again.
pub fn scan(d: &dyn Disk, old: Option<&Index>) -> io::Result<Index> {
    let mut entries = d.list()?;
    let stamp = stamp_of(&entries);
    entries.sort_by_key(|e| e.file.name());
    let mut mains: BTreeMap<DetailsId, &Entry> = BTreeMap::new();
    let mut copies: BTreeMap<DetailsId, Vec<String>> = BTreeMap::new();
    let mut left_out = 0;
    for entry in &entries {
        match &entry.file {
            File::Device(id) => {
                mains.insert(*id, entry);
            }
            File::Copy(id, name) => {
                let of_id = copies.entry(*id).or_default();
                if of_id.len() < MAX_COPIES {
                    of_id.push(name.clone());
                } else {
                    left_out += 1;
                }
            }
            File::Fields | File::FieldsCopy(_) => {}
        }
    }
    let ids: BTreeSet<DetailsId> = mains.keys().chain(copies.keys()).copied().collect();
    left_out += ids.len().saturating_sub(MAX_DEVICES);
    let before: BTreeMap<DetailsId, &Row> = old.map(|o| o.rows.iter().map(|r| (r.id, r)).collect()).unwrap_or_default();
    let rows = ids.into_iter().take(MAX_DEVICES).filter_map(|id| row_of(d, id, mains.get(&id).copied(), copies.remove(&id).unwrap_or_default(), before.get(&id).copied())).collect();
    Ok(Index { rows, left_out, stamp })
}

/// Read one device. `None`: there is no file of it here.
pub fn load(d: &dyn Disk, id: &DetailsId) -> Result<Option<Loaded>, Refusal> {
    let Some(bytes) = read_file(d, &File::Device(*id))? else { return Ok(None) };
    let device = Device::from_bytes(&bytes).map_err(Refusal::Broken)?;
    Ok(Some(Loaded { device, bytes }))
}

/// Make the file of a new device. It never replaces one; the same bytes already there count as done.
pub fn create(d: &mut dyn Disk, id: &DetailsId, device: &Device) -> Result<(), Refusal> {
    let file = File::Device(*id);
    let bytes = device.to_bytes()?;
    let entries = d.list().map_err(|e| Refusal::Io(e.kind()))?;
    let devices = entries.iter().filter(|e| matches!(e.file, File::Device(_))).count();
    if devices >= MAX_DEVICES && !entries.iter().any(|e| e.file == file) {
        return Err(Refusal::Full);
    }
    match d.create(&file, &bytes).map_err(|e| Refusal::Io(e.kind()))? {
        Wrote::Done => Ok(()),
        Wrote::Changed if read_file(d, &file)?.as_deref() == Some(bytes.as_slice()) => Ok(()),
        Wrote::Changed => Err(Refusal::Exists),
    }
}

/// How often a write reads again when the file changed under it.
const TRIES: usize = 3;

/// Change values of a device. A file that changed outside is read again and the change applied to it; when the value itself changed, nothing is
/// written and [`Refusal::Changed`] says what is there. A file with comments or its own formatting is kept in the trash before it is rewritten.
pub fn write(d: &mut dyn Disk, id: &DetailsId, changes: &[Change]) -> Result<Loaded, Refusal> {
    write_from(d, id, changes, &[])
}

fn write_from(d: &mut dyn Disk, id: &DetailsId, changes: &[Change], others: &[Device]) -> Result<Loaded, Refusal> {
    let file = File::Device(*id);
    for _ in 0..TRIES {
        let Some(loaded) = load(d, id)? else { return Err(Refusal::Gone) };
        let mut next = loaded.device.clone();
        if !next.apply_from(changes, others)? {
            return Ok(loaded);
        }
        let new = next.to_bytes()?;
        if !loaded.device.to_bytes().is_ok_and(|b| b == loaded.bytes) {
            d.keep(&file, &loaded.bytes).map_err(|e| Refusal::Io(e.kind()))?;
        }
        match d.replace(&file, &loaded.bytes, &new).map_err(io_refusal)? {
            Wrote::Done => return Ok(Loaded { device: next, bytes: new }),
            Wrote::Changed => {}
        }
    }
    Err(Refusal::Busy)
}

/// "Delete details": the file moves to the trash, if it still is what the person saw.
pub fn remove(d: &mut dyn Disk, id: &DetailsId, seen: &Loaded) -> Result<(), Refusal> {
    match d.trash(&File::Device(*id), &seen.bytes).map_err(io_refusal)? {
        Wrote::Done => Ok(()),
        Wrote::Changed => Err(Refusal::Changed(Vec::new())),
    }
}

/// One file of a device that has two versions, as it reads.
pub type Version = (File, Result<Loaded, Broken>);

/// Every file of a device: its own one and the copies.
pub fn versions(d: &dyn Disk, id: &DetailsId) -> Result<Vec<Version>, Refusal> {
    let mut files: Vec<File> = d.list().map_err(|e| Refusal::Io(e.kind()))?.into_iter().map(|e| e.file).filter(|f| matches!(f, File::Device(i) | File::Copy(i, _) if i == id)).collect();
    files.sort_by_key(|f| (matches!(f, File::Copy(..)), f.name()));
    let mut out = Vec::new();
    for file in files {
        if let Some(bytes) = read_file(d, &file)? {
            let loaded = Device::from_bytes(&bytes).map(|device| Loaded { device, bytes });
            out.push((file, loaded));
        }
    }
    Ok(out)
}

/// Settle two versions: the picked values are written first, then each copy the person saw moves to the trash. `seen` is what [`versions`] gave.
/// A copy that changed since stays.
pub fn settle(d: &mut dyn Disk, id: &DetailsId, picks: &[Change], seen: &[(File, Vec<u8>)]) -> Result<Loaded, Refusal> {
    let is_main = |f: &File| *f == File::Device(*id);
    let copies = || seen.iter().filter(|(f, _)| matches!(f, File::Copy(i, _) if i == id));
    let others: Vec<Device> = copies().filter_map(|(_, bytes)| Device::from_bytes(bytes).ok()).collect();
    let main = if seen.iter().any(|(f, _)| is_main(f)) {
        write_from(d, id, picks, &others)?
    } else {
        let Some((_, bytes)) = copies().next() else { return Err(Refusal::Gone) };
        let mut device = Device::from_bytes(bytes).map_err(Refusal::Broken)?;
        device.apply_from(picks, &others)?;
        create(d, id, &device)?;
        load(d, id)?.ok_or(Refusal::Gone)?
    };
    let mut left = false;
    for (file, bytes) in copies() {
        match d.trash(file, bytes) {
            Ok(Wrote::Done) => {}
            Ok(Wrote::Changed) => left = true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(Refusal::Io(e.kind())),
        }
    }
    if left {
        return Err(Refusal::Changed(Vec::new()));
    }
    Ok(main)
}

const KINDS: [(&str, Sort); 10] = [
    ("text", Sort::Text),
    ("long-text", Sort::LongText),
    ("integer", Sort::Integer),
    ("decimal", Sort::Decimal),
    ("yes-no", Sort::YesNo),
    ("date", Sort::Date),
    ("date-time", Sort::DateTime),
    ("url", Sort::Url),
    ("choice", Sort::Choice),
    ("choices", Sort::Choices),
];

/// The definitions Shale understands, with the place of each in the `field` list; a second one of an id is not understood.
fn understood(table: &Table) -> Vec<(usize, OwnField)> {
    let Some(Toml::Array(list)) = table.get("field") else { return Vec::new() };
    let mut ids = BTreeSet::new();
    let mut out = Vec::new();
    for (n, entry) in list.iter().enumerate() {
        let text = |k: &str| entry.get(k).and_then(Toml::as_str);
        let (Some(id), Some(label), Some(kind)) = (text("id"), text("label"), text("kind")) else { continue };
        let Some((_, sort)) = KINDS.iter().find(|(k, _)| *k == kind) else { continue };
        if out.len() >= MAX_OWN_FIELDS || !is_open_id(id, 100) || !ids.insert(id.to_string()) {
            continue;
        }
        let choices = entry.get("choices").and_then(Toml::as_array).map(|c| c.iter().filter_map(Toml::as_str).take(MAX_CHOICES).map(str::to_string).collect()).unwrap_or_default();
        let unique = entry.get("unique").and_then(Toml::as_bool).unwrap_or(false);
        out.push((n, OwnField { id: id.to_string(), label: label.to_string(), sort: *sort, choices, unique }));
    }
    out
}

/// The own fields of the vault, and the bytes of their file for the next save.
pub fn load_fields(d: &dyn Disk) -> Result<(Vec<OwnField>, Option<Vec<u8>>), Refusal> {
    let Some(bytes) = read_file(d, &File::Fields)? else { return Ok((Vec::new(), None)) };
    let table = format::parse(&bytes).map_err(Refusal::Broken)?;
    Ok((understood(&table).into_iter().map(|(_, f)| f).collect(), Some(bytes)))
}

/// Refuse definitions that could not be read back as they are.
fn check_fields(fields: &[OwnField]) -> Result<(), Refusal> {
    if fields.len() > MAX_OWN_FIELDS {
        return Err(Refusal::Full);
    }
    let mut ids = BTreeSet::new();
    for field in fields {
        let at = || super::FieldId::parse(&format!("custom:{}", field.id)).map(|f| super::At { port: None, field: f });
        let Some(at) = at() else { return Err(Refusal::Io(io::ErrorKind::InvalidInput)) };
        if !ids.insert(field.id.as_str()) || !KINDS.iter().any(|(_, s)| *s == field.sort) {
            return Err(Refusal::BadField(at));
        }
        if field.choices.len() > MAX_CHOICES {
            return Err(Refusal::TooBig);
        }
        for text in field.choices.iter().chain([&field.label]) {
            if text.chars().any(|c| c.is_control() || is_hidden_char(c)) {
                return Err(Refusal::NotPlain(at));
            }
            if text.chars().count() > MAX_TEXT {
                return Err(Refusal::TooBig);
            }
        }
    }
    Ok(())
}

/// The new table of the fields file: unknown keys of the file and of each field stay, and so does every entry Shale does not understand.
fn fields_table(old: &Table, fields: &[OwnField]) -> Table {
    let before = understood(old);
    let list = old.get("field").and_then(Toml::as_array).cloned().unwrap_or_default();
    let mut out = Vec::new();
    for field in fields {
        let same_id = before.iter().find(|(_, f)| f.id == field.id);
        let mut entry = same_id.and_then(|(n, _)| list[*n].as_table().cloned()).unwrap_or_default();
        let kind = KINDS.iter().find(|(_, s)| *s == field.sort).map_or("text", |(k, _)| *k);
        for (k, v) in [("id", field.id.as_str()), ("label", field.label.as_str()), ("kind", kind)] {
            entry.insert(k.to_string(), Toml::String(v.to_string()));
        }
        if field.choices.is_empty() {
            entry.remove("choices");
        } else {
            entry.insert("choices".to_string(), Toml::Array(field.choices.iter().cloned().map(Toml::String).collect()));
        }
        entry.insert("unique".to_string(), Toml::Boolean(field.unique));
        out.push(Toml::Table(entry));
    }
    let taken: BTreeSet<usize> = before.iter().map(|(n, _)| *n).collect();
    out.extend(list.iter().enumerate().filter(|(n, _)| !taken.contains(n)).map(|(_, v)| v.clone()));
    let mut table = old.clone();
    table.insert("format".to_string(), Toml::Integer(format::FORMAT));
    if out.is_empty() {
        table.remove("field");
    } else {
        table.insert("field".to_string(), Toml::Array(out));
    }
    table
}

/// Save the own fields. `seen` is what [`load_fields`] gave: a file that changed since is not replaced.
pub fn save_fields(d: &mut dyn Disk, seen: Option<&[u8]>, fields: &[OwnField]) -> Result<(), Refusal> {
    check_fields(fields)?;
    let old = seen.map(format::parse).transpose().map_err(Refusal::Broken)?.unwrap_or_default();
    let current: Vec<OwnField> = understood(&old).into_iter().map(|(_, f)| f).collect();
    if current == fields {
        return Ok(());
    }
    let new = format::fields_text(&fields_table(&old, fields)).into_bytes();
    if new.len() > MAX_FILE_BYTES {
        return Err(Refusal::TooBig);
    }
    let wrote = match seen {
        None => d.create(&File::Fields, &new),
        Some(read) => {
            if format::fields_text(&old).as_bytes() != read {
                d.keep(&File::Fields, read).map_err(|e| Refusal::Io(e.kind()))?;
            }
            d.replace(&File::Fields, read, &new)
        }
    };
    match wrote.map_err(io_refusal)? {
        Wrote::Done => Ok(()),
        Wrote::Changed => Err(Refusal::Changed(Vec::new())),
    }
}
