//! Text encodings every part of Shale shares: base64 (standard and URL alphabet), the percent and
//! form encoding of OAuth requests, and the character sets of text (UTF-8, UTF-16, Windows-1252, ISO-8859-1, -2 and -15, Windows-1250 and
//! -1251, KOI8-R) with the detector that finds which one a file is in (ADR-0079, VAULT-062, EDIT-315). Core service, EXT-040: mail, the clipper, update checks and the
//! sign-ins use them, and none of them belongs to a source.

use std::sync::OnceLock;
use zeroize::Zeroizing;

/// Base64 decoder that skips line breaks and other stray characters and takes both alphabets
/// (standard and URL).
pub fn base64_decode(s: &[u8]) -> Vec<u8> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in s {
        if c == b'=' {
            break;
        }
        let Some(v) = val(c) else { continue };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

/// Base64 with the standard alphabet and padding.
pub fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Base64 with the URL alphabet and no padding (RFC 4648 §5), as PKCE wants it.
pub fn base64url(data: &[u8]) -> String {
    base64_encode(data).trim_end_matches('=').replace('+', "-").replace('/', "_")
}

/// Append `s` percent-encoded. No intermediate strings: `out` can be a wiped one.
fn pct_push(out: &mut String, s: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
}

/// `s` as a path in a URL: every byte that is not unreserved (`A-Z a-z 0-9 - . _ ~`) is `%XX`, the `/` between the parts stays (SITE-019, DOCX-026).
pub fn percent_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, part) in s.split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        pct_push(&mut out, part);
    }
    out
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match (char::from(b[i + 1]).to_digit(16), char::from(b[i + 2]).to_digit(16)) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `a=b&c=d`, every part percent-encoded. The form can hold a client secret or a token, so it is
/// built in one buffer of the largest possible size (it never reallocates) that is wiped on drop.
pub fn form_body(params: &[(&str, &str)]) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(params.iter().map(|(k, v)| 3 * (k.len() + v.len()) + 2).sum()));
    for (i, (k, v)) in params.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        pct_push(&mut out, k);
        out.push('=');
        pct_push(&mut out, v);
    }
    out
}

/// The parts of a query or form (`a=b&c=d`), percent-decoded.
pub fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').map(|(k, v)| (pct_decode(k), pct_decode(v))).unwrap_or((pct_decode(p), String::new()))).collect()
}

// ---- character sets (ADR-0079) ----

/// A character set of a text file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charset {
    Utf8,
    Utf16Le,
    Utf16Be,
    Windows1252,
    Latin1,
    Latin9,
    Windows1250,
    Latin2,
    Windows1251,
    Koi8R,
}

/// The single-byte sets, in the order that decides a tie of the detector: Windows-1252 first.
const SINGLE: [Charset; 7] = [Charset::Windows1252, Charset::Latin9, Charset::Latin1, Charset::Windows1250, Charset::Latin2, Charset::Windows1251, Charset::Koi8R];

/// Every set, as the menu of the status line lists them.
pub const ALL: [Charset; 10] = [Charset::Utf8, Charset::Utf16Le, Charset::Utf16Be, Charset::Windows1252, Charset::Latin1, Charset::Latin9, Charset::Windows1250, Charset::Latin2, Charset::Windows1251, Charset::Koi8R];

/// How much of a file the detector looks at.
const SAMPLE: usize = 64 << 10;
/// How much of the start a NUL byte means a binary file in (VAULT-062).
const NUL_SNIFF: usize = 8 << 10;

/// Windows-1252 at 0x80 to 0x9F; the five holes stay the control characters of the same number, as browsers read them.
const WIN_HIGH: [char; 32] = ['€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ'];

/// ISO-8859-15 differs from ISO-8859-1 in eight places: the byte and the character it has instead of Latin-1's.
const LATIN9: [(u8, char); 8] = [(0xA4, '€'), (0xA6, 'Š'), (0xA8, 'š'), (0xB4, 'Ž'), (0xB8, 'ž'), (0xBC, 'Œ'), (0xBD, 'œ'), (0xBE, 'Ÿ')];

/// The upper halves of the sets that are not Latin-1 variants (the holes are the control characters of the same number).
const W1250: &str = "\u{20ac}\u{81}\u{201a}\u{83}\u{201e}\u{2026}\u{2020}\u{2021}\u{88}\u{2030}\u{160}\u{2039}\u{15a}\u{164}\u{17d}\u{179}\u{90}\u{2018}\u{2019}\u{201c}\u{201d}\u{2022}\u{2013}\u{2014}\u{98}\u{2122}\u{161}\u{203a}\u{15b}\u{165}\u{17e}\u{17a}\u{a0}\u{2c7}\u{2d8}\u{141}\u{a4}\u{104}\u{a6}\u{a7}\u{a8}\u{a9}\u{15e}\u{ab}\u{ac}\u{ad}\u{ae}\u{17b}\u{b0}\u{b1}\u{2db}\u{142}\u{b4}\u{b5}\u{b6}\u{b7}\u{b8}\u{105}\u{15f}\u{bb}\u{13d}\u{2dd}\u{13e}\u{17c}\u{154}\u{c1}\u{c2}\u{102}\u{c4}\u{139}\u{106}\u{c7}\u{10c}\u{c9}\u{118}\u{cb}\u{11a}\u{cd}\u{ce}\u{10e}\u{110}\u{143}\u{147}\u{d3}\u{d4}\u{150}\u{d6}\u{d7}\u{158}\u{16e}\u{da}\u{170}\u{dc}\u{dd}\u{162}\u{df}\u{155}\u{e1}\u{e2}\u{103}\u{e4}\u{13a}\u{107}\u{e7}\u{10d}\u{e9}\u{119}\u{eb}\u{11b}\u{ed}\u{ee}\u{10f}\u{111}\u{144}\u{148}\u{f3}\u{f4}\u{151}\u{f6}\u{f7}\u{159}\u{16f}\u{fa}\u{171}\u{fc}\u{fd}\u{163}\u{2d9}";
const LATIN2: &str = "\u{80}\u{81}\u{82}\u{83}\u{84}\u{85}\u{86}\u{87}\u{88}\u{89}\u{8a}\u{8b}\u{8c}\u{8d}\u{8e}\u{8f}\u{90}\u{91}\u{92}\u{93}\u{94}\u{95}\u{96}\u{97}\u{98}\u{99}\u{9a}\u{9b}\u{9c}\u{9d}\u{9e}\u{9f}\u{a0}\u{104}\u{2d8}\u{141}\u{a4}\u{13d}\u{15a}\u{a7}\u{a8}\u{160}\u{15e}\u{164}\u{179}\u{ad}\u{17d}\u{17b}\u{b0}\u{105}\u{2db}\u{142}\u{b4}\u{13e}\u{15b}\u{2c7}\u{b8}\u{161}\u{15f}\u{165}\u{17a}\u{2dd}\u{17e}\u{17c}\u{154}\u{c1}\u{c2}\u{102}\u{c4}\u{139}\u{106}\u{c7}\u{10c}\u{c9}\u{118}\u{cb}\u{11a}\u{cd}\u{ce}\u{10e}\u{110}\u{143}\u{147}\u{d3}\u{d4}\u{150}\u{d6}\u{d7}\u{158}\u{16e}\u{da}\u{170}\u{dc}\u{dd}\u{162}\u{df}\u{155}\u{e1}\u{e2}\u{103}\u{e4}\u{13a}\u{107}\u{e7}\u{10d}\u{e9}\u{119}\u{eb}\u{11b}\u{ed}\u{ee}\u{10f}\u{111}\u{144}\u{148}\u{f3}\u{f4}\u{151}\u{f6}\u{f7}\u{159}\u{16f}\u{fa}\u{171}\u{fc}\u{fd}\u{163}\u{2d9}";
const W1251: &str = "\u{402}\u{403}\u{201a}\u{453}\u{201e}\u{2026}\u{2020}\u{2021}\u{20ac}\u{2030}\u{409}\u{2039}\u{40a}\u{40c}\u{40b}\u{40f}\u{452}\u{2018}\u{2019}\u{201c}\u{201d}\u{2022}\u{2013}\u{2014}\u{98}\u{2122}\u{459}\u{203a}\u{45a}\u{45c}\u{45b}\u{45f}\u{a0}\u{40e}\u{45e}\u{408}\u{a4}\u{490}\u{a6}\u{a7}\u{401}\u{a9}\u{404}\u{ab}\u{ac}\u{ad}\u{ae}\u{407}\u{b0}\u{b1}\u{406}\u{456}\u{491}\u{b5}\u{b6}\u{b7}\u{451}\u{2116}\u{454}\u{bb}\u{458}\u{405}\u{455}\u{457}\u{410}\u{411}\u{412}\u{413}\u{414}\u{415}\u{416}\u{417}\u{418}\u{419}\u{41a}\u{41b}\u{41c}\u{41d}\u{41e}\u{41f}\u{420}\u{421}\u{422}\u{423}\u{424}\u{425}\u{426}\u{427}\u{428}\u{429}\u{42a}\u{42b}\u{42c}\u{42d}\u{42e}\u{42f}\u{430}\u{431}\u{432}\u{433}\u{434}\u{435}\u{436}\u{437}\u{438}\u{439}\u{43a}\u{43b}\u{43c}\u{43d}\u{43e}\u{43f}\u{440}\u{441}\u{442}\u{443}\u{444}\u{445}\u{446}\u{447}\u{448}\u{449}\u{44a}\u{44b}\u{44c}\u{44d}\u{44e}\u{44f}";
const KOI8R: &str = "\u{2500}\u{2502}\u{250c}\u{2510}\u{2514}\u{2518}\u{251c}\u{2524}\u{252c}\u{2534}\u{253c}\u{2580}\u{2584}\u{2588}\u{258c}\u{2590}\u{2591}\u{2592}\u{2593}\u{2320}\u{25a0}\u{2219}\u{221a}\u{2248}\u{2264}\u{2265}\u{a0}\u{2321}\u{b0}\u{b2}\u{b7}\u{f7}\u{2550}\u{2551}\u{2552}\u{451}\u{2553}\u{2554}\u{2555}\u{2556}\u{2557}\u{2558}\u{2559}\u{255a}\u{255b}\u{255c}\u{255d}\u{255e}\u{255f}\u{2560}\u{2561}\u{401}\u{2562}\u{2563}\u{2564}\u{2565}\u{2566}\u{2567}\u{2568}\u{2569}\u{256a}\u{256b}\u{256c}\u{a9}\u{44e}\u{430}\u{431}\u{446}\u{434}\u{435}\u{444}\u{433}\u{445}\u{438}\u{439}\u{43a}\u{43b}\u{43c}\u{43d}\u{43e}\u{43f}\u{44f}\u{440}\u{441}\u{442}\u{443}\u{436}\u{432}\u{44c}\u{44b}\u{437}\u{448}\u{44d}\u{449}\u{447}\u{44a}\u{42e}\u{410}\u{411}\u{426}\u{414}\u{415}\u{424}\u{413}\u{425}\u{418}\u{419}\u{41a}\u{41b}\u{41c}\u{41d}\u{41e}\u{41f}\u{42f}\u{420}\u{421}\u{422}\u{423}\u{416}\u{412}\u{42c}\u{42b}\u{417}\u{428}\u{42d}\u{429}\u{427}\u{42a}";

/// The letters a text in a Western set (French, German, Swedish, Spanish…) uses.
const LIKE_WEST: &str = "ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõöøùúûüýþÿŒœŸ";
/// What ISO-8859-15 has besides them.
const LIKE_LATIN9: &str = "ŠšŽž€";
/// The letters a text in Polish, Czech, Slovak, Hungarian or Romanian uses.
const LIKE_CENTRAL: &str = "ĄąĆćĘęŁłŃńÓóŚśŹźŻżČčĎďĚěŇňŘřŠšŤťŮůŽžĽľĹĺŔŕŐőŰűĂăŞşŢţÁÉÍÓÚÝáéíóúýÄäÖöÜüßËëÂâÎîÇçĐđôÔ";
/// Typographic and common signs that are no fault in a text of any set.
const COMMON: &str = "“”‘’„‚–—…•€™‹›·«»©®°§£¥\u{a0}\u{ad}";

fn tables() -> &'static [[char; 128]; 7] {
    static T: OnceLock<[[char; 128]; 7]> = OnceLock::new();
    T.get_or_init(|| {
        let latin1: [char; 128] = std::array::from_fn(|i| char::from(0x80 + i as u8));
        let mut win = latin1;
        win[..32].copy_from_slice(&WIN_HIGH);
        let mut latin9 = latin1;
        for (b, c) in LATIN9 {
            latin9[usize::from(b - 0x80)] = c;
        }
        let from = |s: &str| -> [char; 128] { s.chars().collect::<Vec<_>>().try_into().unwrap_or(latin1) };
        [win, latin9, latin1, from(W1250), from(LATIN2), from(W1251), from(KOI8R)]
    })
}

// How often the detector (`detect_single`) and the single-byte encoder ran on this thread (DEV-130: counted work, never time): a UTF-8 note must
// cost neither.
#[cfg(test)]
thread_local! {
    static CALLS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// The detections and the encodes of this thread since the last [`reset_calls`].
#[cfg(test)]
pub(crate) fn calls() -> (usize, usize) {
    CALLS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn reset_calls() {
    CALLS.with(|c| c.set((0, 0)));
}

impl Charset {
    /// The single-byte or UTF set a charset label of a mail or page names (`iso-8859-2`, `cp1251`, …), in any case.
    pub fn from_label(label: &str) -> Option<Charset> {
        Some(match label.trim().to_ascii_lowercase().as_str() {
            "iso-8859-1" | "latin1" | "latin-1" | "iso8859-1" | "l1" => Charset::Latin1,
            "iso-8859-15" | "latin9" | "iso8859-15" => Charset::Latin9,
            "windows-1252" | "cp1252" | "x-cp1252" => Charset::Windows1252,
            "windows-1250" | "cp1250" | "x-cp1250" => Charset::Windows1250,
            "iso-8859-2" | "latin2" | "iso8859-2" | "l2" => Charset::Latin2,
            "windows-1251" | "cp1251" | "x-cp1251" => Charset::Windows1251,
            "koi8-r" | "koi8r" => Charset::Koi8R,
            _ => return None,
        })
    }

    /// The name shown in the status line.
    pub fn name(self) -> &'static str {
        match self {
            Charset::Utf8 => "UTF-8",
            Charset::Utf16Le => "UTF-16 LE",
            Charset::Utf16Be => "UTF-16 BE",
            Charset::Windows1252 => "Windows-1252",
            Charset::Latin1 => "ISO-8859-1",
            Charset::Latin9 => "ISO-8859-15",
            Charset::Windows1250 => "Windows-1250",
            Charset::Latin2 => "ISO-8859-2",
            Charset::Windows1251 => "Windows-1251",
            Charset::Koi8R => "KOI8-R",
        }
    }

    /// The set with this name (as stored for a file).
    pub fn from_name(name: &str) -> Option<Charset> {
        ALL.into_iter().find(|c| c.name() == name)
    }

    /// One byte for each character.
    pub fn is_single_byte(self) -> bool {
        SINGLE.contains(&self)
    }

    /// The upper half of a single-byte set.
    fn high(self) -> &'static [char; 128] {
        &tables()[SINGLE.iter().position(|c| *c == self).unwrap_or(0)]
    }

    /// The text of `bytes` in a single-byte set (any other set: as Windows-1252); never fails.
    pub fn decode_single(self, bytes: &[u8]) -> String {
        let high = if self.is_single_byte() { self.high() } else { Charset::Windows1252.high() };
        bytes.iter().map(|&b| if b < 0x80 { char::from(b) } else { high[usize::from(b - 0x80)] }).collect()
    }

    /// The bytes of `text` in a single-byte set, or the first character the set cannot hold.
    pub fn encode_single(self, text: &str) -> Result<Vec<u8>, char> {
        #[cfg(test)]
        CALLS.with(|c| c.set((c.get().0, c.get().1 + 1)));
        let high = if self.is_single_byte() { self.high() } else { Charset::Windows1252.high() };
        text.chars().map(|c| if c.is_ascii() { Ok(c as u8) } else { high.iter().position(|h| *h == c).map(|i| 0x80 + i as u8).ok_or(c) }).collect()
    }

    /// The text of UTF-16 `bytes` without their byte order mark; `None` for an odd length or a lone surrogate.
    pub fn decode_utf16(bytes: &[u8], le: bool) -> Option<String> {
        if bytes.len() & 1 == 1 {
            return None;
        }
        let units = bytes.as_chunks::<2>().0.iter().map(|p| if le { u16::from_le_bytes(*p) } else { u16::from_be_bytes(*p) });
        char::decode_utf16(units).collect::<Result<String, _>>().ok()
    }

    /// `text` as UTF-16, with its byte order mark when `bom`.
    pub fn encode_utf16(text: &str, le: bool, bom: bool) -> Vec<u8> {
        let mut out = match (bom, le) {
            (false, _) => vec![],
            (true, true) => vec![0xff, 0xfe],
            (true, false) => vec![0xfe, 0xff],
        };
        for u in text.encode_utf16() {
            out.extend(if le { u.to_le_bytes() } else { u.to_be_bytes() });
        }
        out
    }

    /// The set a file is in, or `None` when it is no text (NUL bytes in its start, or UTF-32). In order: a byte order mark; UTF-16
    /// without one, by its pattern of NUL bytes; NUL bytes; valid UTF-8; the best score of the single-byte sets.
    pub fn detect(bytes: &[u8]) -> Option<Charset> {
        match bytes {
            [0xff, 0xfe, 0, 0, ..] => return None,
            [0xff, 0xfe, ..] => return Some(Charset::Utf16Le),
            [0xfe, 0xff, ..] => return Some(Charset::Utf16Be),
            [0xef, 0xbb, 0xbf, ..] => return Some(Charset::Utf8),
            _ => {}
        }
        let head = &bytes[..bytes.len().min(NUL_SNIFF)];
        if let Some(le) = utf16_pattern(head) {
            return Some(if le { Charset::Utf16Le } else { Charset::Utf16Be });
        }
        if head.contains(&0) {
            return None;
        }
        Some(if std::str::from_utf8(bytes).is_ok() { Charset::Utf8 } else { Charset::detect_single(bytes) })
    }

    /// The single-byte set that reads `bytes` best: each set is scored over the first 64 KiB, and Windows-1252 wins a tie.
    pub fn detect_single(bytes: &[u8]) -> Charset {
        #[cfg(test)]
        CALLS.with(|c| c.set((c.get().0 + 1, c.get().1)));
        let sample = &bytes[..bytes.len().min(SAMPLE)];
        let mut best = (Charset::Windows1252, i64::MIN);
        for set in SINGLE {
            let score = set.score(&set.decode_single(sample));
            if score > best.1 {
                best = (set, score);
            }
        }
        best.0
    }

    /// Is `bytes` damaged UTF-8 rather than a single-byte text: it is not valid UTF-8, but valid multi-byte sequences are in it and cover most of
    /// its non-ASCII bytes (a few bad bytes in a text with umlauts)? Read as Windows-1252 such a file shows “Ã¤” for “ä”, and converting it would
    /// make that into real UTF-8 text and destroy it, so it is never read as a single-byte set. The place of the first bad byte.
    pub fn damaged_utf8(bytes: &[u8]) -> Option<usize> {
        let (mut at, mut good, mut non_ascii, mut first_bad) = (0, 0, 0, None);
        for chunk in bytes.utf8_chunks() {
            let multi = chunk.valid().bytes().filter(|b| *b >= 0x80).count();
            (good, non_ascii, at) = (good + multi, non_ascii + multi, at + chunk.valid().len());
            if !chunk.invalid().is_empty() {
                first_bad.get_or_insert(at);
                non_ascii += chunk.invalid().len();
                at += chunk.invalid().len();
            }
        }
        first_bad.filter(|_| good > 0 && good * 2 > non_ascii)
    }

    /// Does a character belong to the text this set is for?
    fn likes(self, c: char) -> bool {
        match self {
            Charset::Windows1251 | Charset::Koi8R => ('\u{400}'..='\u{4ff}').contains(&c),
            Charset::Windows1250 | Charset::Latin2 => LIKE_CENTRAL.contains(c),
            Charset::Latin9 => LIKE_WEST.contains(c) || LIKE_LATIN9.contains(c),
            _ => LIKE_WEST.contains(c),
        }
    }

    /// How well `text`, the bytes read in this set, reads: a letter of the set's languages counts for, a control character, a strange
    /// sign, a letter that is not of the set's languages, a capital in the middle of a word and (for the Cyrillic sets) a letter between
    /// Latin ones count against it; for the other sets a run of accented letters does.
    fn score(self, text: &str) -> i64 {
        let cyrillic = matches!(self, Charset::Windows1251 | Charset::Koi8R);
        let chars: Vec<char> = text.chars().collect();
        let mut score = 0;
        for (i, &c) in chars.iter().enumerate().filter(|(_, c)| !c.is_ascii()) {
            let prev = i.checked_sub(1).map(|j| chars[j]).unwrap_or(' ');
            let next = chars.get(i + 1).copied().unwrap_or(' ');
            score += match c {
                c if c.is_control() => -10,
                c if c.is_alphabetic() => {
                    let mut s = if self.likes(c) { 2 } else { -1 };
                    if c.is_uppercase() && prev.is_lowercase() {
                        s -= 3;
                    }
                    if cyrillic && (prev.is_ascii_alphabetic() || next.is_ascii_alphabetic()) {
                        s -= 3;
                    }
                    if !cyrillic && !prev.is_ascii() && prev.is_alphabetic() {
                        s -= 2;
                    }
                    s
                }
                c if COMMON.contains(c) => 0,
                _ => -2,
            };
        }
        score
    }
}

/// Is `head` UTF-16 without a byte order mark? Latin text in it has a NUL as the high byte of most of its units: the bytes at the odd
/// places (LE) or at the even ones (BE) are NUL in a third of the pairs or more, and the others hardly ever. `Some(true)` for LE.
fn utf16_pattern(head: &[u8]) -> Option<bool> {
    let pairs = head.len() / 2;
    if pairs < 4 {
        return None;
    }
    let zeros = |from: usize| head.iter().skip(from).step_by(2).filter(|b| **b == 0).count();
    let (even, odd) = (zeros(0), zeros(1));
    if odd * 3 >= pairs && even * 50 <= pairs {
        Some(true)
    } else if even * 3 >= pairs && odd * 50 <= pairs {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-040
    #[test]
    fn base64_goes_both_ways_in_both_alphabets() {
        assert_eq!(base64_decode(b"SGFsbG8g\r\nV2VsdA=="), b"Hallo Welt");
        assert_eq!(base64_encode(b"Hallo Welt"), "SGFsbG8gV2VsdA==");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        assert_eq!(base64url(&[0xfb, 0xff, 0xfe]), "-__-", "no padding, - and _");
        assert_eq!(base64_decode(b"-__-"), [0xfb, 0xff, 0xfe]);
    }

    // spec: EXT-040, DOCX-026
    #[test]
    fn a_path_is_percent_encoded_except_its_slashes() {
        assert_eq!(percent_path("C# no (1)/ä 50%.png"), "C%23%20no%20%281%29/%C3%A4%2050%25.png");
        assert_eq!(percent_path("a?b<c>d/e.png"), "a%3Fb%3Cc%3Ed/e.png");
        assert_eq!(percent_path("plain-name_1.~x/y.png"), "plain-name_1.~x/y.png");
    }

    // spec: EXT-040
    #[test]
    fn a_form_is_percent_encoded_and_read_back() {
        assert_eq!(form_body(&[("a b", "c&d=e"), ("x", "ü")]).as_str(), "a%20b=c%26d%3De&x=%C3%BC");
        assert_eq!(parse_query("a%20b=c%26d%3De&x=%C3%BC&flag&p=1+2"), vec![("a b".into(), "c&d=e".into()), ("x".into(), "ü".into()), ("flag".into(), String::new()), ("p".into(), "1 2".into())]);
    }
}

#[cfg(test)]
pub(crate) mod charset_tests {
    use super::Charset::{self, *};
    use super::{ALL, SINGLE};

    // spec: VAULT-062, EDIT-315
    #[test]
    fn edit_315_every_byte_of_a_single_byte_set_is_a_character_and_comes_back_as_the_same_byte() {
        let all: Vec<u8> = (0..=255).collect();
        for set in SINGLE {
            let text = set.decode_single(&all);
            assert_eq!(text.chars().count(), 256, "{}", set.name());
            assert_eq!(text.chars().collect::<std::collections::HashSet<_>>().len(), 256, "{}: no character twice", set.name());
            assert_eq!(set.encode_single(&text).unwrap(), all, "{}: byte for byte", set.name());
        }
        assert_eq!(Windows1252.decode_single(&[0x80, 0x93, 0x94, 0x96, 0xE9]), "€“”–é");
        assert_eq!(Latin9.decode_single(&[0xA4, 0xA6, 0xE9]), "€Šé");
        assert_eq!(Latin1.decode_single(&[0xA4, 0xE9]), "\u{a4}é");
        assert_eq!(Windows1250.decode_single(&[0xB3, 0xB9, 0x9C, 0x9F]), "łąśź");
        assert_eq!(Latin2.decode_single(&[0xB3, 0xB1, 0xB6, 0xBC]), "łąśź");
        assert_eq!(Windows1251.decode_single(&[0xCF, 0xF0, 0xB8]), "Прё");
        assert_eq!(Koi8R.decode_single(&[0xF0, 0xD2, 0xA3]), "Прё");
        for set in ALL {
            assert_eq!(Charset::from_name(set.name()), Some(set));
        }
    }

    // spec: EDIT-315
    #[test]
    fn edit_315_a_character_the_set_cannot_hold_is_named() {
        assert_eq!(Latin1.encode_single("a€b"), Err('€'));
        assert_eq!(Windows1252.encode_single("ok “x” 日"), Err('日'));
        assert_eq!(Latin9.encode_single("€é"), Ok(vec![0xA4, 0xE9]));
        assert_eq!(Latin9.encode_single("\u{a4}"), Err('\u{a4}'), "the currency sign is not in ISO-8859-15");
        assert_eq!(Windows1252.encode_single("\u{80}"), Err('\u{80}'));
        assert_eq!(Windows1251.encode_single("Привет é"), Err('é'));
    }

    // spec: VAULT-062, EDIT-315
    #[test]
    fn edit_315_utf16_round_trips_in_both_orders_and_refuses_a_lone_surrogate_or_an_odd_length() {
        for le in [true, false] {
            let bytes = Charset::encode_utf16("hi \u{1f600}\n", le, true);
            assert_eq!(&bytes[..2], if le { &[0xff, 0xfe] } else { &[0xfe, 0xff] });
            assert_eq!(Charset::decode_utf16(&bytes[2..], le).as_deref(), Some("hi \u{1f600}\n"));
            assert_eq!(Charset::encode_utf16("hi", le, false).len(), 4, "no mark");
        }
        assert_eq!(Charset::decode_utf16(&[0x00, 0xd8, 0x61, 0x00], true), None);
        assert_eq!(Charset::decode_utf16(&[0x61], true), None);
    }

    /// The bytes of a sample in a set, made with the tables of the module and no fixture file.
    pub(crate) fn bytes(set: Charset, text: &str) -> Vec<u8> {
        match set {
            Utf8 => text.as_bytes().to_vec(),
            Utf16Le | Utf16Be => Charset::encode_utf16(text, set == Utf16Le, false),
            single => single.encode_single(text).unwrap_or_else(|c| panic!("{}: {c:?} is not in it", set.name())),
        }
    }

    // spec: VAULT-062, DATA-008, EDIT-315
    #[test]
    fn data_008_utf8_with_a_few_bad_bytes_is_damaged_utf8_and_a_single_byte_text_is_not() {
        let damaged = ["Größe, Übergröße, Äpfel ".as_bytes(), &[0xff][..], " und mehr".as_bytes()].concat();
        assert_eq!(Charset::damaged_utf8(&damaged), Some("Größe, Übergröße, Äpfel ".len()));
        for text in ["Café, naïve, déjà vu, “quotes” – 5 €", "Größe Äpfel Übermut", "plain ascii"] {
            assert_eq!(Charset::damaged_utf8(&Windows1252.encode_single(text).unwrap()), None, "{text:?} is Windows-1252");
        }
        assert_eq!(Charset::damaged_utf8("Größe".as_bytes()), None, "valid UTF-8 is not damaged");
        assert_eq!(Charset::damaged_utf8(&bytes(Windows1250, "Zażółć gęślą jaźń. Wielkie żółwie łączą się")), None);
        assert_eq!(Charset::damaged_utf8(&bytes(Windows1251, "Съешь ещё этих мягких французских булок")), None);
    }

    // spec: VAULT-062, EDIT-315
    #[test]
    fn edit_315_a_sample_text_of_each_set_is_detected_as_its_set() {
        let polish = "Zażółć gęślą jaźń. Wielkie żółwie łączą się w ósemki.";
        let czech = "Příliš žluťoučký kůň úpěl ďábelské ódy.";
        let russian = "Съешь ещё этих мягких французских булок, да выпей чаю.";
        let samples: [(Charset, &[&str]); 9] = [
            (Windows1252, &["Größe, Straße und Übermut: “Köln” kostet 5 € – für Äpfel.", "Où est l’œuvre de Cœur? Très bien, « merci »…", "Räksmörgås på Östermalm, Åsa säger “tack” – ä, ö, å."]),
            (Latin9, &["Cœur de bœuf: ça coûte 5 € à Noël, Œuvre.", "Räksmörgås kostar 5 € på Östermalm, Åsa säger tack.", "Größe: 5 € für Äpfel."]),
            (Windows1250, &[polish, czech]),
            (Latin2, &[polish, czech]),
            (Windows1251, &[russian]),
            (Koi8R, &[russian]),
            (Utf8, &["Plain ASCII text.\nOnly letters and digits 123.\n", "Größe und Übergröße, “Köln”, Привет, 日本語\n"]),
            (Utf16Le, &["Größe und Übergröße\nzweite Zeile mit Äpfeln\n"]),
            (Utf16Be, &["Größe und Übergröße\nzweite Zeile mit Äpfeln\n"]),
        ];
        for (set, texts) in samples {
            for text in texts {
                assert_eq!(Charset::detect(&bytes(set, text)), Some(set), "{}: {text:?}", set.name());
            }
        }
        // ISO-8859-1 reads as Windows-1252 (the same letters), and binary data is no text
        assert_eq!(Charset::detect(&bytes(Latin1, "Größe, Straße")), Some(Windows1252));
        assert_eq!(Charset::detect(b"a\0b"), None);
        assert_eq!(Charset::detect(b"\xff\xfe\0\0a\0\0\0"), None, "UTF-32");
        assert_eq!(Charset::detect(b"\xef\xbb\xbfabc"), Some(Utf8));
        assert_eq!(Charset::detect(b""), Some(Utf8));
    }
}
