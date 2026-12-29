//! The requests of a search of words as numbered "streams", and the cursor that says which of them go on (NBX-018, NBX-019). The
//! cursor holds numbers only and keeps nothing here: `words;open;number:offset[:page];…`.

use super::{BAD_CURSOR, MAX_ASKED, MAX_OFFSET, MAX_REQUESTS};
use crate::custom::MAX_FIELDS;
use crate::kinds::{Kind, KINDS};
use std::collections::BTreeMap;

/// The streams of one sort: one for each asked word and type.
const PER_SORT: usize = MAX_ASKED * KINDS.len();
/// The first stream of a custom field.
const FIRST_FIELD: usize = 2 * PER_SORT;
/// Every stream has a number, and the numbers are the order they are asked in: first the streams inside a site (word by word,
/// type by type), then those by name, then those of custom fields (word by word, type by type, field by field).
pub const STREAMS: usize = FIRST_FIELD + PER_SORT * MAX_FIELDS;
const _: () = assert!(STREAMS <= 256, "the open streams are a set of 256 bits");

/// The highest offset a cursor may name in a stream of a custom field, and the highest page of ids. They are lower than
/// [`MAX_OFFSET`], so that [`MAX_REQUESTS`] begun streams fit the 512 bytes of a cursor.
pub(super) const MAX_FIELD_OFFSET: u64 = 9_999_999;
pub const MAX_PAGE: u64 = 99_999;

pub fn number_of(in_site: bool, word: usize, place: usize) -> usize {
    usize::from(!in_site) * PER_SORT + word * KINDS.len() + place
}

pub fn field_number(word: usize, place: usize, field: usize) -> usize {
    FIRST_FIELD + (word * KINDS.len() + place) * MAX_FIELDS + field
}

/// One stream: the asked word it asks, its type, and whether inside the sites that other words name or in which custom field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stream {
    pub number: usize,
}

impl Stream {
    pub fn in_site(self) -> bool {
        self.number < PER_SORT
    }

    /// The custom field, by its place in the account's names.
    pub fn field(self) -> Option<usize> {
        self.number.checked_sub(FIRST_FIELD).map(|n| n % MAX_FIELDS)
    }

    fn pair(self) -> usize {
        match self.number.checked_sub(FIRST_FIELD) {
            Some(n) => n / MAX_FIELDS,
            None => self.number % PER_SORT,
        }
    }

    pub fn word(self) -> usize {
        self.pair() / KINDS.len()
    }

    pub fn place(self) -> usize {
        self.pair() % KINDS.len()
    }

    pub fn kind(self) -> &'static Kind {
        &KINDS[self.place()]
    }
}

/// Where a begun stream goes on: the rows used of its request and, for ids that are asked in pages, which page.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub rows: u64,
    pub page: u64,
}

/// The streams that are not finished (a bit for each number) and where those go on that have begun.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    open: [u128; 2],
    pub(super) begun: BTreeMap<usize, At>,
}

impl Cursor {
    fn has(&self, number: usize) -> bool {
        self.open[number / 128] >> (number % 128) & 1 == 1
    }

    pub fn open(&mut self, number: usize) {
        self.open[number / 128] |= 1 << (number % 128);
    }

    pub fn streams(&self) -> impl Iterator<Item = Stream> + '_ {
        (0..STREAMS).filter(|&n| self.has(n)).map(|number| Stream { number })
    }

    pub fn close(&mut self, stream: Stream) {
        self.open[stream.number / 128] &= !(1 << (stream.number % 128));
        self.begun.remove(&stream.number);
    }

    pub fn at(&self, stream: Stream) -> At {
        self.begun.get(&stream.number).copied().unwrap_or_default()
    }

    /// Whether the stream may be asked: it has begun, or one more may begin beside the `new` ones of this page. So at most
    /// [`MAX_REQUESTS`] have begun, whatever each page could ask.
    pub fn may_begin(&self, stream: Stream, new: usize) -> bool {
        self.begun.contains_key(&stream.number) || self.begun.len() + new < MAX_REQUESTS
    }

    pub fn has_begun(&self, stream: Stream) -> bool {
        self.begun.contains_key(&stream.number)
    }

    /// The next `used` rows of the stream are used.
    pub fn advance(&mut self, stream: Stream, used: u64) {
        if used == 0 {
            return;
        }
        let at = self.begun.entry(stream.number).or_default();
        at.rows += used;
        let most = if stream.field().is_some() { MAX_FIELD_OFFSET } else { MAX_OFFSET };
        if at.rows > most {
            self.close(stream);
        }
    }

    /// The stream goes on with the next page of ids, from its first row.
    pub fn turn(&mut self, stream: Stream) {
        let page = self.at(stream).page + 1;
        if page > MAX_PAGE {
            self.close(stream);
        } else {
            self.begun.insert(stream.number, At { rows: 0, page });
        }
    }

    /// `words;open;number:offset;…`: how many words were typed, the bits of the streams that are not finished (those from 128 on
    /// after a `.`, when there are any), and where the begun ones go on. None when all are finished.
    pub fn written(&self, words: usize) -> Option<String> {
        let at = |(number, at): (&usize, &At)| if at.page == 0 { format!(";{number}:{}", at.rows) } else { format!(";{number}:{}:{}", at.rows, at.page) };
        let begun: String = self.begun.iter().map(at).collect();
        let [low, high] = self.open;
        let open = if high == 0 { low.to_string() } else { format!("{low}.{high}") };
        (self.open != [0, 0]).then(|| format!("{words};{open}{begun}"))
    }

    /// The cursor of `text`, read strictly: for this number of words, of which `asked` are asked.
    pub fn read(text: &str, words: usize, asked: usize) -> Result<Cursor, String> {
        let mut parts = text.split(';');
        let said = parts.next().and_then(digits).filter(|n| *n == words as u128);
        let open = parts.next().and_then(read_open);
        let (Some(_), Some(open)) = (said, open) else { return Err(BAD_CURSOR.into()) };
        let mut cursor = Cursor { open, begun: BTreeMap::new() };
        let past = |n: usize| n >= STREAMS && cursor.has(n);
        if (STREAMS..256).any(past) || cursor.streams().any(|s| s.word() >= asked || s.in_site() && !(asked > 1 && s.kind().in_site)) {
            return Err(BAD_CURSOR.into());
        }
        for part in parts {
            let (number, at) = read_at(part).filter(|&(n, _)| n < STREAMS && cursor.has(n) && cursor.begun.keys().all(|&last| last < n)).ok_or(BAD_CURSOR)?;
            cursor.begun.insert(number, at);
            if cursor.begun.len() > MAX_REQUESTS {
                return Err(BAD_CURSOR.into());
            }
        }
        Ok(cursor)
    }
}

fn digits(text: &str) -> Option<u128> {
    Some(text).filter(|t| !t.is_empty() && t.len() <= 39 && t.bytes().all(|b| b.is_ascii_digit())).and_then(|t| t.parse().ok())
}

/// The bits of the open streams; none is no cursor.
fn read_open(text: &str) -> Option<[u128; 2]> {
    let (low, high) = match text.split_once('.') {
        Some((low, high)) => (digits(low)?, digits(high).filter(|h| *h != 0)?),
        None => (digits(text)?, 0),
    };
    (low != 0 || high != 0).then_some([low, high])
}

/// `number:offset[:page]`; a page only for a stream of a custom field.
fn read_at(part: &str) -> Option<(usize, At)> {
    let mut all = part.split(':').map(|n| digits(n).and_then(|n| u64::try_from(n).ok()));
    let number = usize::try_from(all.next()??).ok()?;
    let rows = all.next()??;
    let page = all.next();
    if all.next().is_some() {
        return None;
    }
    let field = Stream { number }.field().is_some();
    let page = match page {
        None => 0,
        Some(page) => page.filter(|p| field && (1..=MAX_PAGE).contains(p))?,
    };
    let most = if field { MAX_FIELD_OFFSET } else { MAX_OFFSET };
    (rows <= most && (rows > 0 || page > 0)).then_some((number, At { rows, page }))
}
