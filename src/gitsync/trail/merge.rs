//! What the files of the devices say together (SYNC-221 to SYNC-223): the union, the verdict for a
//! note and the trimming. Nothing here goes by the time or the day to order two states.

use super::format::{Kind, Record, Trail, MAX_RECORDS, RECORD};
use super::keys::Id;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The newest records of a note that a device always keeps, whatever their age.
pub const ALWAYS: usize = 5;
/// The most records of a note.
pub const MOST: usize = 20;
/// How long a record above [`ALWAYS`] is kept, in days.
pub const DAYS: u16 = 365;

/// How this device's version of a note stands against another device's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Same,
    /// The other device has the newer version.
    Theirs,
    /// This device has the newer version.
    Mine,
    /// No chain tells.
    Differ,
}

/// The files read, by device: a conflict copy adds what the file of the device does not have.
/// `files` come with the device's own file before its copies.
pub fn union(files: Vec<(String, Trail)>) -> BTreeMap<String, Trail> {
    let mut devices: BTreeMap<String, Trail> = BTreeMap::new();
    let mut seen: HashMap<String, HashSet<[u8; RECORD]>> = HashMap::new();
    for (device, trail) in files {
        let known = seen.entry(device.clone()).or_default();
        let into = devices.entry(device).or_insert_with(|| Trail { computer: trail.computer.clone(), records: Vec::new() });
        into.records.extend(trail.records.into_iter().filter(|r| known.insert(super::format::bytes(r))));
    }
    devices
}

#[cfg(test)]
thread_local! {
    /// Records looked at by [`Index::of_note`] on this thread.
    static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where a device's records are by their IDs, so that asking about every note reads each record
/// once and not all records for every note.
pub struct Index {
    by_note: HashMap<Id, Vec<usize>>,
    by_source: HashMap<Id, Vec<usize>>,
}

impl Index {
    pub fn new(records: &[Record]) -> Index {
        let mut index = Index { by_note: HashMap::new(), by_source: HashMap::new() };
        for (i, r) in records.iter().enumerate() {
            for id in std::iter::once(r.note).chain(r.earlier) {
                index.by_note.entry(id).or_default().push(i);
            }
            if let Some(source) = r.source {
                index.by_source.entry(source).or_default().push(i);
            }
        }
        index
    }

    /// The records about the note with the ID `note` (or the source's ID), the renamed ones too,
    /// in the order of the file. `records` are those the index was made of.
    pub fn of_note<'a>(&self, records: &'a [Record], note: Id, source: Option<Id>) -> Vec<&'a Record> {
        let mut found = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut ids = vec![note];
        let mut next: &[usize] = source.and_then(|s| self.by_source.get(&s)).map_or(&[], Vec::as_slice);
        loop {
            for &i in next {
                #[cfg(test)]
                LOOKED.with(|n| n.set(n.get() + 1));
                if found.insert(i) {
                    ids.push(records[i].note);
                    ids.extend(records[i].earlier);
                }
            }
            let Some(id) = ids.pop() else { break };
            next = if seen.insert(id) { self.by_note.get(&id).map_or(&[], Vec::as_slice) } else { &[] };
        }
        found.into_iter().map(|i| &records[i]).collect()
    }
}

/// Whether the history of a device knows the state `value` (none: the note was deleted there).
fn mentions(records: &[&Record], value: Option<Id>) -> bool {
    match value {
        Some(_) => records.iter().any(|r| r.value == value || r.previous == value),
        None => records.iter().any(|r| r.kind == Kind::Deleted),
    }
}

/// `here` is the value of this device's note now (none: not there), `mine` its records and
/// `theirs` another device's records about the same note. None: the other device says nothing.
pub fn verdict(here: Option<Id>, mine: &[&Record], theirs: &[&Record]) -> Option<Verdict> {
    let there = theirs.last()?.value;
    if there == here {
        return Some(Verdict::Same);
    }
    let they_had_mine = mentions(theirs, here);
    let i_had_theirs = mentions(mine, there);
    Some(match (they_had_mine, i_had_theirs) {
        (true, false) => Verdict::Theirs,
        (false, true) => Verdict::Mine,
        _ => Verdict::Differ,
    })
}

/// Cuts a device's own records to the limits of SYNC-222; the order stays.
pub fn trim(records: &mut Vec<Record>, today: u16) {
    trim_to(records, today, MAX_RECORDS);
}

fn trim_to(records: &mut Vec<Record>, today: u16, most: usize) {
    let mut notes: HashMap<Id, Vec<usize>> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        notes.entry(r.note).or_default().push(i);
    }
    let mut keep = vec![false; records.len()];
    let mut further = Vec::new();
    for at in notes.values() {
        for (from_end, &i) in at.iter().rev().enumerate() {
            let young = records[i].day.saturating_add(DAYS) >= today;
            keep[i] = from_end < ALWAYS || (from_end < MOST && young);
            if keep[i] && from_end >= ALWAYS {
                further.push(i);
            }
        }
    }
    let mut count = keep.iter().filter(|k| **k).count();
    // above the most of one file: the oldest of the further records first
    further.sort_by_key(|&i| (records[i].day, i));
    for i in further {
        if count <= most {
            break;
        }
        keep[i] = false;
        count -= 1;
    }
    // then all records of the notes that are gone longest
    if count > most {
        let renamed: HashSet<Id> = records.iter().filter_map(|r| r.earlier).collect();
        let mut gone: Vec<(u16, usize, &Vec<usize>)> = notes.iter().filter_map(|(id, at)| at.last().filter(|&&i| records[i].kind == Kind::Deleted || renamed.contains(id)).map(|&i| (records[i].day, i, at))).collect();
        gone.sort_by_key(|g| (g.0, g.1));
        for (_, _, at) in gone {
            if count <= most {
                break;
            }
            for &i in at {
                count -= usize::from(std::mem::take(&mut keep[i]));
            }
        }
    }
    // (more live notes than the scan lists cannot happen; the oldest records go if it does)
    for k in keep.iter_mut() {
        if count <= most {
            break;
        }
        count -= usize::from(std::mem::take(k));
    }
    let mut kept = keep.into_iter();
    records.retain(|_| kept.next() == Some(true));
}

#[cfg(test)]
mod tests {
    use super::super::format::tests::record_of;
    use super::*;

    fn changed(note: u8, from: u8, to: u8, day: u16) -> Record {
        Record { previous: Some([from; 16]), kind: Kind::Changed, ..record_of(note, to, day) }
    }

    fn file(computer: &str, records: &[Record]) -> Trail {
        Trail { computer: computer.into(), records: records.to_vec() }
    }

    fn judge(here: u8, mine: &[Record], theirs: &[Record]) -> Option<Verdict> {
        verdict(Some([here; 16]), &mine.iter().collect::<Vec<_>>(), &theirs.iter().collect::<Vec<_>>())
    }

    // spec: SYNC-221
    #[test]
    fn sync_221_the_union_drops_equal_records_and_keeps_what_a_copy_adds() {
        let a = record_of(1, 1, 5);
        let b = changed(1, 1, 2, 6);
        let c = changed(1, 2, 3, 1);
        let got = union(vec![("d1".into(), file("one", &[a.clone(), b.clone()])), ("d1".into(), file("one", &[a.clone(), b.clone(), c.clone()])), ("d2".into(), file("two", std::slice::from_ref(&a)))]);
        assert_eq!(got.len(), 2);
        assert_eq!(got["d1"].records, vec![a.clone(), b, c], "the day of the last one is the oldest: order is not by day");
        assert_eq!(got["d2"].records, vec![a]);
    }

    // spec: SYNC-223
    #[test]
    fn sync_223_each_verdict() {
        let start = [record_of(1, 1, 9)];
        let ahead = [record_of(1, 1, 9), changed(1, 1, 2, 1)];
        assert_eq!(judge(1, &start, &start), Some(Verdict::Same));
        assert_eq!(judge(1, &start, &ahead), Some(Verdict::Theirs), "whatever the days say");
        assert_eq!(judge(2, &ahead, &start), Some(Verdict::Mine));
        assert_eq!(judge(3, &[record_of(1, 1, 9), changed(1, 1, 3, 9)], &ahead), Some(Verdict::Differ));
        assert_eq!(judge(1, &start, &[]), None);
        let deleted = [record_of(1, 1, 9), Record { value: None, previous: Some([1; 16]), kind: Kind::Deleted, ..record_of(1, 0, 10) }];
        assert_eq!(judge(1, &start, &deleted), Some(Verdict::Theirs));
        // there and back again on one side: both chains know the other's state, so nobody can tell
        let back = [record_of(1, 1, 1), changed(1, 1, 2, 2), changed(1, 2, 1, 3)];
        assert_eq!(judge(1, &back, &ahead), Some(Verdict::Differ));
    }

    // spec: SYNC-219, SYNC-223
    #[test]
    fn sync_223_a_rename_and_a_source_id_are_followed() {
        let renamed = Record { earlier: Some([1; 16]), kind: Kind::Renamed, ..record_of(2, 5, 3) };
        let records = vec![record_of(1, 5, 1), renamed, record_of(3, 6, 1), Record { source: Some([7; 16]), ..record_of(4, 8, 2) }];
        assert_eq!(Index::new(&records).of_note(&records, [2; 16], None).len(), 2);
        assert_eq!(Index::new(&records).of_note(&records, [1; 16], None).len(), 2);
        assert_eq!(Index::new(&records).of_note(&records, [9; 16], Some([7; 16])).len(), 1);
        assert_eq!(Index::new(&records).of_note(&records, [9; 16], None).len(), 0);
    }

    // spec: SYNC-222
    #[test]
    fn sync_222_five_of_each_note_stay_whatever_their_age_and_the_rest_for_a_year() {
        let today = 1000;
        let mut records: Vec<Record> = (0..30).map(|i| record_of(1, i, 1)).collect();
        records.extend((0..30).map(|i| record_of(2, i, today)));
        records.extend((0..8).map(|i| record_of(3, i, today - DAYS)));
        trim(&mut records, today);
        let of = |n: u8| records.iter().filter(|r| r.note == [n; 16]).map(|r| r.value.map_or(0, |v| v[0])).collect::<Vec<_>>();
        assert_eq!(of(1), [25, 26, 27, 28, 29], "old, but the newest five");
        assert_eq!(of(2), (10..30).collect::<Vec<u8>>(), "at most twenty");
        assert_eq!(of(3).len(), 8, "a year old is still young enough");
    }

    // spec: SYNC-222
    #[test]
    fn sync_222_above_the_limit_further_records_go_first_then_the_notes_gone_longest() {
        let today = 100;
        let mut records: Vec<Record> = (0..8).map(|i| record_of(1, i, 50)).collect();
        records.push(Record { value: None, kind: Kind::Deleted, ..record_of(2, 0, 10) });
        records.push(Record { value: None, kind: Kind::Deleted, ..record_of(3, 0, 20) });
        let mut some = records.clone();
        trim_to(&mut some, today, 8);
        assert_eq!(some.len(), 8);
        assert_eq!(some.iter().filter(|r| r.note == [1; 16]).count(), 6, "two further records went");
        let mut few = records;
        trim_to(&mut few, today, 6);
        assert_eq!(few.iter().map(|r| r.note[0]).collect::<Vec<_>>(), [1, 1, 1, 1, 1, 3], "then the note gone longest");
    }

    // spec: SYNC-223
    #[test]
    fn sync_223_asking_about_every_note_looks_at_each_record_once() {
        for notes in [100u32, 200] {
            let records: Vec<Record> = (0..notes).map(|n| Record { note: id(n), ..record_of(0, 1, 1) }).collect();
            let index = Index::new(&records);
            LOOKED.with(|l| l.set(0));
            for n in 0..notes {
                assert_eq!(index.of_note(&records, id(n), None).len(), 1);
            }
            // once by the ID asked for, and once more for the note ID that record names
            assert!(LOOKED.with(std::cell::Cell::get) <= 2 * notes as usize, "{notes}: {}", LOOKED.with(std::cell::Cell::get));
        }
    }

    fn id(n: u32) -> Id {
        let mut id = [0; 16];
        id[..4].copy_from_slice(&n.to_le_bytes());
        id
    }
}
