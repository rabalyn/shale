//! EXIF as far as a saved picture needs it: the fields of an original that may go along (EXT-451), and the small new
//! block that holds them. The reader follows the two pointers of the first directory and no chain, so no file can send
//! it in a circle; every offset is checked.

/// Most bytes of a camera or lens name.
const MAX_NAME: usize = 64;
const EXIF_POINTER: u16 = 0x8769;
const GPS_POINTER: u16 = 0x8825;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    Bytes(Vec<u8>),
    /// Text without its closing zero.
    Ascii(Vec<u8>),
    Short(u16),
    Long(u32),
    Rational(Vec<(u32, u32)>),
    Signed(Vec<(i32, i32)>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Entry {
    pub(super) tag: u16,
    pub(super) value: Value,
}

/// What a field may hold to be taken: any other type or count and it is left out.
#[derive(Clone, Copy)]
enum Shape {
    Short,
    Name,
    /// Text of digits, spaces and the given signs only.
    Stamp(&'static [u8]),
    Bytes(usize),
    Rational(usize),
    Signed,
}

const PICTURE: &[(u16, Shape)] = &[(0x010F, Shape::Name), (0x0110, Shape::Name)];

/// Date taken, lens and exposure. No serial number, no maker note, no comment.
const SHOT: &[(u16, Shape)] = &[
    (0x829A, Shape::Rational(1)),
    (0x829D, Shape::Rational(1)),
    (0x8822, Shape::Short),
    (0x8827, Shape::Short),
    (0x9003, Shape::Stamp(b":")),
    (0x9004, Shape::Stamp(b":")),
    (0x9011, Shape::Stamp(b":+-")),
    (0x9201, Shape::Signed),
    (0x9202, Shape::Rational(1)),
    (0x9204, Shape::Signed),
    (0x9207, Shape::Short),
    (0x9209, Shape::Short),
    (0x920A, Shape::Rational(1)),
    (0x9291, Shape::Stamp(b"")),
    (0xA402, Shape::Short),
    (0xA403, Shape::Short),
    (0xA405, Shape::Short),
    (0xA432, Shape::Rational(4)),
    (0xA433, Shape::Name),
    (0xA434, Shape::Name),
];

/// The place, its altitude, time and direction. No free text (processing method, area).
const PLACE: &[(u16, Shape)] = &[
    (0x0000, Shape::Bytes(4)),
    (0x0001, Shape::Stamp(b"NS")),
    (0x0002, Shape::Rational(3)),
    (0x0003, Shape::Stamp(b"EW")),
    (0x0004, Shape::Rational(3)),
    (0x0005, Shape::Bytes(1)),
    (0x0006, Shape::Rational(1)),
    (0x0007, Shape::Rational(3)),
    (0x0010, Shape::Stamp(b"TM")),
    (0x0011, Shape::Rational(1)),
    (0x001D, Shape::Stamp(b":")),
];

/// What an original says that a saved picture may say too.
#[derive(Default)]
pub(super) struct Facts {
    /// 1 to 8.
    pub(super) orientation: Option<u16>,
    camera: Vec<Entry>,
    pub(super) shot: Vec<Entry>,
    /// The fields of a place; empty when the block names none.
    pub(super) place: Vec<Entry>,
    /// The block or its place can't be read.
    pub(super) unreadable: bool,
}

impl Facts {
    /// The fields of the first directory, with the orientation when the picture stays as it lies.
    pub(super) fn picture(&self, with_orientation: bool) -> Vec<Entry> {
        let mut out = self.camera.clone();
        if let Some(turn) = self.orientation.filter(|_| with_orientation) {
            out.push(Entry { tag: 0x0112, value: Value::Short(turn) });
        }
        out
    }
}

/// One entry of a directory; `data` is `None` when its value lies outside the block.
struct Raw<'a> {
    tag: u16,
    kind: u16,
    count: u32,
    data: Option<&'a [u8]>,
}

struct Tiff<'a> {
    data: &'a [u8],
    little: bool,
}

impl<'a> Tiff<'a> {
    fn open(data: &'a [u8]) -> Option<Self> {
        let little = match data.get(0..4)? {
            [b'I', b'I', 42, 0] => true,
            [b'M', b'M', 0, 42] => false,
            _ => return None,
        };
        Some(Tiff { data, little })
    }

    fn u16_at(&self, b: &[u8], at: usize) -> Option<u16> {
        let two = b.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(two) } else { u16::from_be_bytes(two) })
    }

    fn u32_at(&self, b: &[u8], at: usize) -> Option<u32> {
        let four = b.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(four) } else { u32::from_be_bytes(four) })
    }

    fn directory(&self, at: usize) -> Option<Vec<Raw<'a>>> {
        let count = usize::from(self.u16_at(self.data, at)?);
        let entries = self.data.get(at.checked_add(2)?..)?.get(..count * 12)?;
        entries.as_chunks::<12>().0.iter().map(|e| self.entry(e)).collect()
    }

    fn entry(&self, e: &'a [u8]) -> Option<Raw<'a>> {
        let (tag, kind, count) = (self.u16_at(e, 0)?, self.u16_at(e, 2)?, self.u32_at(e, 4)?);
        let size: usize = match kind {
            1 | 2 | 7 => 1,
            3 => 2,
            4 | 9 => 4,
            5 | 10 => 8,
            _ => 0,
        };
        let data = size.checked_mul(count as usize).filter(|_| size > 0).and_then(|len| -> Option<&'a [u8]> {
            if len <= 4 {
                e.get(8..8 + len)
            } else {
                let at = self.u32_at(e, 8)? as usize;
                self.data.get(at..at.checked_add(len)?)
            }
        });
        Some(Raw { tag, kind, count, data })
    }

    fn pairs(&self, data: &[u8]) -> Vec<(u32, u32)> {
        data.as_chunks::<8>().0.iter().filter_map(|c| Some((self.u32_at(c, 0)?, self.u32_at(c, 4)?))).collect()
    }

    fn value(&self, raw: &Raw<'_>, shape: Shape) -> Option<Value> {
        let data = raw.data?;
        let count = raw.count as usize;
        match (shape, raw.kind) {
            (Shape::Short, 3) if count == 1 => Some(Value::Short(self.u16_at(data, 0)?)),
            (Shape::Short, 4) if count == 1 => u16::try_from(self.u32_at(data, 0)?).ok().map(Value::Short),
            (Shape::Name, 2) => {
                let text: Vec<u8> = data.iter().copied().take_while(|&b| b != 0).take(MAX_NAME).filter(|b| (b' '..=b'~').contains(b)).collect();
                (!text.is_empty()).then_some(Value::Ascii(text))
            }
            (Shape::Stamp(signs), 2) if count <= 32 => {
                let text: Vec<u8> = data.iter().copied().take_while(|&b| b != 0).collect();
                let fits = text.iter().all(|b| b.is_ascii_digit() || *b == b' ' || signs.contains(b));
                (fits && !text.is_empty()).then_some(Value::Ascii(text))
            }
            (Shape::Bytes(n), 1) if count == n => Some(Value::Bytes(data.to_vec())),
            (Shape::Rational(n), 5) if count == n => Some(Value::Rational(self.pairs(data))),
            (Shape::Signed, 10) if count == 1 => Some(Value::Signed(self.pairs(data).into_iter().map(|(a, b)| (a as i32, b as i32)).collect())),
            _ => None,
        }
    }

    fn take(&self, raws: &[Raw<'_>], allowed: &[(u16, Shape)]) -> Vec<Entry> {
        let one = |&(tag, shape): &(u16, Shape)| -> Option<Entry> {
            let raw = raws.iter().find(|r| r.tag == tag)?;
            Some(Entry { tag, value: self.value(raw, shape)? })
        };
        allowed.iter().filter_map(one).collect()
    }

    /// The directory that the pointer `tag` of `raws` leads to: `Ok(None)` without a pointer, `Err` when it leads
    /// nowhere.
    fn below(&self, raws: &[Raw<'_>], tag: u16) -> Result<Option<Vec<Raw<'a>>>, ()> {
        let Some(pointer) = raws.iter().find(|r| r.tag == tag) else { return Ok(None) };
        let at = pointer.data.and_then(|d| self.u32_at(d, 0)).ok_or(())?;
        self.directory(at as usize).map(Some).ok_or(())
    }
}

/// The facts of one EXIF block.
fn read(data: &[u8]) -> Option<Facts> {
    let tiff = Tiff::open(data)?;
    let first = tiff.directory(tiff.u32_at(data, 4)? as usize)?;
    let mut facts = Facts { camera: tiff.take(&first, PICTURE), ..Facts::default() };
    if let Some(Value::Short(turn @ 1..=8)) = first.iter().find(|r| r.tag == 0x0112).and_then(|r| tiff.value(r, Shape::Short)) {
        facts.orientation = Some(turn);
    }
    if let Ok(Some(shot)) = tiff.below(&first, EXIF_POINTER) {
        facts.shot = tiff.take(&shot, SHOT);
    }
    match tiff.below(&first, GPS_POINTER) {
        Ok(None) => {}
        Ok(Some(raws)) => {
            let place = tiff.take(&raws, PLACE);
            // some cameras write 0/0 where they had no fix: that is no place
            let empty = place.iter().any(|e| matches!(e.tag, 2 | 4) && matches!(&e.value, Value::Rational(r) if r.iter().any(|p| p.1 == 0)));
            // latitude, longitude and the hemisphere of each, or none of the two coordinates at all
            if !empty {
                if (1..=4).all(|tag| place.iter().any(|e| e.tag == tag)) {
                    facts.place = place;
                } else {
                    facts.unreadable = raws.iter().any(|r| r.tag == 2 || r.tag == 4);
                }
            }
        }
        Err(()) => facts.unreadable = true,
    }
    Some(facts)
}

/// The facts of a picture with these EXIF blocks: orientation, camera and exposure from the first block that reads, the
/// place from the first that names one.
pub(super) fn facts(blocks: &[Vec<u8>]) -> Facts {
    let read: Vec<Option<Facts>> = blocks.iter().map(|b| read(b)).collect();
    let unreadable = read.iter().any(|f| f.as_ref().is_none_or(|f| f.unreadable));
    let mut read = read.into_iter().flatten();
    let mut out = read.next().unwrap_or_default();
    for later in read {
        if out.place.is_empty() {
            out.place = later.place;
        }
    }
    out.unreadable = unreadable;
    out
}

/// One directory at the end of `out`, its long values after it. Returns where the value of each entry stands.
fn directory(out: &mut Vec<u8>, entries: &[Entry]) -> Option<Vec<(u16, usize)>> {
    let mut sorted: Vec<&Entry> = entries.iter().collect();
    sorted.sort_by_key(|e| e.tag);
    out.extend_from_slice(&u16::try_from(sorted.len()).ok()?.to_le_bytes());
    let mut places = Vec::new();
    let mut long = Vec::new();
    let data_at = out.len() + sorted.len() * 12 + 4;
    for e in sorted {
        let (kind, count, bytes): (u16, usize, Vec<u8>) = match &e.value {
            Value::Bytes(b) => (1, b.len(), b.clone()),
            Value::Ascii(t) => (2, t.len() + 1, t.iter().copied().chain([0]).collect()),
            Value::Short(v) => (3, 1, v.to_le_bytes().to_vec()),
            Value::Long(v) => (4, 1, v.to_le_bytes().to_vec()),
            Value::Rational(r) => (5, r.len(), r.iter().flat_map(|(a, b)| [a.to_le_bytes(), b.to_le_bytes()]).flatten().collect()),
            Value::Signed(r) => (10, r.len(), r.iter().flat_map(|(a, b)| [a.to_le_bytes(), b.to_le_bytes()]).flatten().collect()),
        };
        out.extend_from_slice(&e.tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&u32::try_from(count).ok()?.to_le_bytes());
        places.push((e.tag, out.len()));
        if bytes.len() <= 4 {
            let mut inline = [0; 4];
            inline[..bytes.len()].copy_from_slice(&bytes);
            out.extend_from_slice(&inline);
        } else {
            out.extend_from_slice(&u32::try_from(data_at + long.len()).ok()?.to_le_bytes());
            long.extend(bytes);
        }
    }
    // no next directory
    out.extend_from_slice(&[0; 4]);
    out.extend(long);
    Some(places)
}

/// A new EXIF block from its TIFF header, little endian; `None` when there is nothing to say.
pub(super) fn write(picture: &[Entry], shot: &[Entry], place: &[Entry]) -> Option<Vec<u8>> {
    if picture.is_empty() && shot.is_empty() && place.is_empty() {
        return None;
    }
    let below = [(EXIF_POINTER, shot), (GPS_POINTER, place)];
    let mut first = picture.to_vec();
    first.extend(below.iter().filter(|b| !b.1.is_empty()).map(|b| Entry { tag: b.0, value: Value::Long(0) }));
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    let places = directory(&mut out, &first)?;
    for (tag, entries) in below.iter().filter(|b| !b.1.is_empty()) {
        let at = u32::try_from(out.len()).ok()?;
        let value = places.iter().find(|p| p.0 == *tag)?.1;
        out.get_mut(value..value + 4)?.copy_from_slice(&at.to_le_bytes());
        directory(&mut out, entries)?;
    }
    Some(out)
}
