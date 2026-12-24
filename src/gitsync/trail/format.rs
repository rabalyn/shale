//! One file of the trail (SYNC-218): a header that anyone may read and one AES-256-GCM cipher text.
//!
//! ```text
//! magic (10, with two NUL) | version (1) | key ID (8) | generation (4) | salt (16) | nonce (12) | cipher text + tag (16)
//! plain: name length (1) | computer name | record count (4) | records (84 each) | zeros
//! ```
//! The plain text is padded to a power of two of at least 4 KiB. No field can hold a text or a path.

use super::keys::{derive, Id, KeyId, Keys};
use crate::git::trail_file::{self, HEADER, MAGIC, MAX_PLAIN, MIN_PLAIN, TAG, VERSION};
use aws_lc_rs::aead;

const SALT: usize = 16;
/// The most bytes of one file.
pub const MAX_FILE: usize = HEADER + MAX_PLAIN + TAG;
/// The most records of one file (SYNC-222).
pub const MAX_RECORDS: usize = 100_000;
/// The most bytes of a computer's name.
pub const MAX_NAME: usize = 255;
pub const RECORD: usize = 1 + 5 * 16 + 2 + 1;

/// What happened to a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    FirstSeen,
    Changed,
    Renamed,
    Deleted,
}

/// One thing that happened to one note on one device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub note: Id,
    /// The ID a source gave (SYNC-219).
    pub source: Option<Id>,
    /// The note ID before a rename.
    pub earlier: Option<Id>,
    /// The value of the version; none for a deleted note.
    pub value: Option<Id>,
    pub previous: Option<Id>,
    /// Days since 1970-01-01, UTC.
    pub day: u16,
    pub kind: Kind,
}

/// What a file holds: the computer's name and its records, the oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trail {
    pub computer: String,
    pub records: Vec<Record>,
}

/// What the header says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub key_id: KeyId,
    pub generation: u32,
}

/// Why a file cannot be used. It is never written over (SYNC-217).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreadable {
    /// Not a file of the trail, of another version, or of an impossible size.
    Format,
    /// Another key.
    Key,
    /// It does not open: damaged, changed, or under the name of another device.
    Damaged,
}

/// The header of a file that has the exact shape of the trail (SYNC-226).
pub fn header(bytes: &[u8]) -> Option<Header> {
    if !trail_file::shaped(bytes) {
        return None;
    }
    let at = MAGIC.len() + 1;
    let key_id = bytes[at..at + 8].try_into().ok()?;
    let generation = u32::from_be_bytes(bytes[at + 8..at + 12].try_into().ok()?);
    Some(Header { key_id, generation })
}

/// The authenticated data: the header and the device ID of the file's name.
fn aad(head: &[u8], device: &str) -> Vec<u8> {
    [head, device.as_bytes()].concat()
}

fn cipher(keys: &Keys, salt: &[u8]) -> Option<aead::LessSafeKey> {
    let key = derive(&keys.file[..], salt, b"one file");
    aead::UnboundKey::new(&aead::AES_256_GCM, &key[..]).ok().map(aead::LessSafeKey::new)
}

fn put_record(out: &mut Vec<u8>, r: &Record) {
    let optional = [r.source, r.earlier, r.value, r.previous];
    let flags = optional.iter().enumerate().fold(0u8, |f, (i, o)| f | (u8::from(o.is_some()) << i));
    out.push(flags);
    out.extend_from_slice(&r.note);
    for o in optional {
        out.extend_from_slice(&o.unwrap_or_default());
    }
    out.extend_from_slice(&r.day.to_be_bytes());
    out.push(match r.kind {
        Kind::FirstSeen => 1,
        Kind::Changed => 2,
        Kind::Renamed => 3,
        Kind::Deleted => 4,
    });
}

/// The bytes of one record, as they lie in a file.
pub fn bytes(r: &Record) -> [u8; RECORD] {
    let mut out = Vec::with_capacity(RECORD);
    put_record(&mut out, r);
    std::array::from_fn(|i| out[i])
}

/// A record of exactly [`RECORD`] bytes, or none when the bytes are not one.
fn record(b: &[u8]) -> Option<Record> {
    let flags = *b.first()?;
    if flags > 0x0f {
        return None;
    }
    let id = |i: usize| -> Option<Id> { b.get(1 + 16 * i..17 + 16 * i)?.try_into().ok() };
    let optional = |i: usize| -> Option<Option<Id>> {
        let v = id(i + 1)?;
        match flags >> i & 1 {
            1 => Some(Some(v)),
            _ => (v == Id::default()).then_some(None),
        }
    };
    let day = u16::from_be_bytes(b.get(81..83)?.try_into().ok()?);
    let kind = match *b.get(83)? {
        1 => Kind::FirstSeen,
        2 => Kind::Changed,
        3 => Kind::Renamed,
        4 => Kind::Deleted,
        _ => return None,
    };
    let r = Record { note: id(0)?, source: optional(0)?, earlier: optional(1)?, value: optional(2)?, previous: optional(3)?, day, kind };
    (r.value.is_none() == (kind == Kind::Deleted)).then_some(r)
}

/// The plain text of a file, padded. None: more than a file may hold.
fn plain(trail: &Trail) -> Option<Vec<u8>> {
    if trail.records.len() > MAX_RECORDS {
        return None;
    }
    let mut end = trail.computer.len().min(MAX_NAME);
    while !trail.computer.is_char_boundary(end) {
        end -= 1;
    }
    let size = (1 + end + 4 + trail.records.len() * RECORD).checked_next_power_of_two()?.max(MIN_PLAIN);
    if size > MAX_PLAIN {
        return None;
    }
    let mut out = Vec::with_capacity(size + TAG);
    out.push(end as u8);
    out.extend_from_slice(&trail.computer.as_bytes()[..end]);
    out.extend_from_slice(&(trail.records.len() as u32).to_be_bytes());
    for r in &trail.records {
        put_record(&mut out, r);
    }
    out.resize(size, 0);
    Some(out)
}

fn unpack(plain: &[u8]) -> Option<Trail> {
    let (&len, rest) = plain.split_first()?;
    let name = rest.get(..usize::from(len))?;
    let rest = rest.get(usize::from(len)..)?;
    let count = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
    if count > MAX_RECORDS {
        return None;
    }
    let body = rest.get(4..)?;
    let records = body.get(..count.checked_mul(RECORD)?)?;
    if body[records.len()..].iter().any(|&b| b != 0) {
        return None;
    }
    let computer = std::str::from_utf8(name).ok()?.to_string();
    let records = records.as_chunks::<RECORD>().0.iter().map(|r| record(r)).collect::<Option<Vec<_>>>()?;
    Some(Trail { computer, records })
}

/// The bytes of the file of `device`. A new salt and nonce each time, from the system's secure random numbers.
pub fn encode(keys: &Keys, device: &str, generation: u32, trail: &Trail) -> Result<Vec<u8>, String> {
    let random = crate::random::random_bytes(SALT + aead::NONCE_LEN)?;
    let (salt, nonce) = random.split_at(SALT);
    let mut body = plain(trail).ok_or("the trail is too big to be written")?;
    let mut out = Vec::with_capacity(HEADER + body.len() + TAG);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&keys.id());
    out.extend_from_slice(&generation.to_be_bytes());
    out.extend_from_slice(salt);
    out.extend_from_slice(nonce);
    let refused = || "the trail could not be encrypted".to_string();
    let nonce = aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| refused())?;
    cipher(keys, salt).ok_or_else(refused)?.seal_in_place_append_tag(nonce, aead::Aad::from(aad(&out, device)), &mut body).map_err(|_| refused())?;
    out.append(&mut body);
    Ok(out)
}

/// The content of the file of `device`, when it is this key's and whole.
pub fn decode(keys: &Keys, device: &str, bytes: &[u8]) -> Result<(Header, Trail), Unreadable> {
    let head = header(bytes).ok_or(Unreadable::Format)?;
    if head.key_id != keys.id() {
        return Err(Unreadable::Key);
    }
    let (clear, sealed) = bytes.split_at(HEADER);
    let salt = &clear[HEADER - aead::NONCE_LEN - SALT..HEADER - aead::NONCE_LEN];
    let nonce = aead::Nonce::try_assume_unique_for_key(&clear[HEADER - aead::NONCE_LEN..]).map_err(|_| Unreadable::Format)?;
    let mut body = sealed.to_vec();
    let opened = cipher(keys, salt).ok_or(Unreadable::Damaged)?.open_in_place(nonce, aead::Aad::from(aad(clear, device)), &mut body).map_err(|_| Unreadable::Damaged)?;
    unpack(opened).map(|t| (head, t)).ok_or(Unreadable::Damaged)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::keys::tests::keys;
    use super::*;

    pub(crate) fn record_of(note: u8, value: u8, day: u16) -> Record {
        Record { note: [note; 16], source: None, earlier: None, value: Some([value; 16]), previous: None, day, kind: Kind::FirstSeen }
    }

    fn sample() -> Trail {
        let changed = Record { source: Some([9; 16]), previous: Some([1; 16]), kind: Kind::Changed, ..record_of(1, 2, 20_000) };
        let renamed = Record { earlier: Some([1; 16]), kind: Kind::Renamed, ..record_of(3, 2, 20_001) };
        let deleted = Record { value: None, previous: Some([2; 16]), kind: Kind::Deleted, ..record_of(3, 0, u16::MAX) };
        Trail { computer: "laptop \u{e9}".into(), records: vec![record_of(1, 1, 0), changed, renamed, deleted] }
    }

    // spec: SYNC-218
    #[test]
    fn sync_218_a_file_reads_back() {
        let k = keys(1);
        let bytes = encode(&k, "0123456789abcdef", 3, &sample()).unwrap();
        assert_eq!(bytes.len(), HEADER + MIN_PLAIN + TAG);
        let (head, trail) = decode(&k, "0123456789abcdef", &bytes).unwrap();
        assert_eq!(head, Header { key_id: k.id(), generation: 3 });
        assert_eq!(trail, sample());
        assert!(bytes[..8000.min(bytes.len())].contains(&0), "git takes it for a binary file");
        assert_ne!(encode(&k, "0123456789abcdef", 3, &sample()).unwrap(), bytes, "a new salt and nonce each time");
    }

    // spec: SYNC-217, SYNC-218
    #[test]
    fn sync_218_a_changed_byte_another_name_or_another_key_does_not_open() {
        let k = keys(1);
        let bytes = encode(&k, "0123456789abcdef", 1, &sample()).unwrap();
        assert_eq!(decode(&keys(2), "0123456789abcdef", &bytes), Err(Unreadable::Key));
        assert_eq!(decode(&k, "1123456789abcdef", &bytes), Err(Unreadable::Damaged));
        for at in [MAGIC.len() + 9, MAGIC.len() + 13, HEADER - 1, HEADER, bytes.len() - 1] {
            let mut bad = bytes.clone();
            bad[at] ^= 1;
            assert_eq!(decode(&k, "0123456789abcdef", &bad), Err(Unreadable::Damaged), "byte {at}");
        }
        let mut newer = bytes.clone();
        newer[MAGIC.len()] = 2;
        assert_eq!(decode(&k, "0123456789abcdef", &newer), Err(Unreadable::Format));
    }

    // spec: SYNC-218
    #[test]
    fn sync_218_short_long_and_random_bytes_are_refused_without_a_panic() {
        let k = keys(1);
        let bytes = encode(&k, "0123456789abcdef", 1, &sample()).unwrap();
        for len in [0, 1, MAGIC.len(), HEADER, HEADER + TAG, bytes.len() - 1] {
            assert_eq!(decode(&k, "d", &bytes[..len]), Err(Unreadable::Format), "{len}");
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(header(&longer), None);
        for seed in 0..64u32 {
            let noise: Vec<u8> = (0..bytes.len()).map(|i| (seed.wrapping_mul(2_654_435_761).wrapping_add(i as u32 * 97) >> 7) as u8).collect();
            assert_eq!(header(&noise), None);
            assert_eq!(unpack(&noise), None, "seed {seed}");
        }
    }

    // spec: SYNC-218
    #[test]
    fn sync_218_the_size_is_a_power_of_two_and_a_name_is_cut_at_a_character() {
        let records: Vec<Record> = (0..100).map(|i| record_of(i, i, 1)).collect();
        let many = Trail { computer: "\u{e9}".repeat(200), records };
        let body = plain(&many).unwrap();
        assert_eq!(body.len(), 16_384);
        assert_eq!(unpack(&body).unwrap().computer.len(), 254);
        let too_many = Trail { computer: String::new(), records: vec![record_of(1, 1, 1); MAX_RECORDS + 1] };
        assert_eq!(plain(&too_many), None);
    }

    // spec: SYNC-218
    #[test]
    fn sync_218_a_record_that_does_not_fit_itself_is_refused() {
        let mut body = plain(&Trail { computer: "x".into(), records: vec![record_of(1, 1, 1)] }).unwrap();
        let at = 1 + 1 + 4;
        let good = body.clone();
        assert!(unpack(&good).is_some());
        body[at] = 0x1f;
        assert_eq!(unpack(&body), None, "unknown flags");
        body = good.clone();
        body[at + RECORD - 1] = 4;
        assert_eq!(unpack(&body), None, "deleted with a value");
        body = good.clone();
        body[at] = 0;
        assert_eq!(unpack(&body), None, "a value without its flag");
        body = good.clone();
        let last = body.len() - 1;
        body[last] = 1;
        assert_eq!(unpack(&body), None, "bytes in the padding");
    }
}
