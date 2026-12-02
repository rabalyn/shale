//! What the desktops of the three systems keep about the active keyboard layout, as text to parse
//! (KEY-068, rabalyn/shale#899): the parts of the lookup of `default_layout.rs` that read a format of their own.
//! Nothing here reads the machine; the callers hand in the bytes.
//!
//! * a Windows keyboard layout id (`00000407`, the value of `HKCU\Keyboard Layout\Preload`);
//! * the property list `com.apple.HIToolbox.plist` of macOS (binary or XML) and the names of Mac layouts;
//! * the user's dconf file of GNOME (a GVDB table of GVariants), read for its `input-sources` settings (KEY-072).

use super::layouts::Layout;

/// The layout of a Windows keyboard layout id (`00000407`, `00020409`, `d0010409`): the low 16 bits are the
/// language, the high ones the variant (`0002` with US is United States-International).
pub fn from_klid(klid: &str) -> Option<Layout> {
    let id = u32::from_str_radix(klid.trim(), 16).ok()?;
    let (variant, lang) = (id >> 16, id & 0xFFFF);
    Some(match lang {
        0x0409 if variant == 0x0002 => Layout::UsIntl,
        0x0809 | 0x1809 => Layout::Uk,
        0x100C => Layout::German, // Swiss French: the Swiss keyboard (KEY-066)
        0x080A | 0x540A => Layout::Us,
        _ => match lang & 0x3FF {
            0x09 => Layout::Us,
            0x07 => Layout::German,
            0x0C => Layout::French,
            0x0A => Layout::Spanish,
            0x10 => Layout::Italian,
            0x1D | 0x0B | 0x14 | 0x06 => Layout::Nordic,
            _ => return None,
        },
    })
}

/// The layout of a Mac layout name (`German`, `com.apple.keylayout.USInternational-PC`, `Swedish - Pro`): the
/// PC layout it is nearest to (a Mac layout of its own is not drawn).
pub fn from_mac(name: &str) -> Option<Layout> {
    let name = name.trim().strip_prefix("com.apple.keylayout.").unwrap_or(name.trim());
    let n: String = name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let starts = |p: &str| n.starts_with(p);
    Some(if starts("usinternational") {
        Layout::UsIntl
    } else if n == "us" || starts("abc") || starts("australian") || starts("latinamerican") {
        Layout::Us
    } else if starts("british") || starts("irish") {
        Layout::Uk
    } else if starts("german") || starts("austrian") || starts("swiss") {
        Layout::German
    } else if starts("french") || starts("belgian") {
        Layout::French
    } else if starts("spanish") {
        Layout::Spanish
    } else if starts("italian") {
        Layout::Italian
    } else if starts("swedish") || starts("finnish") || starts("norwegian") || starts("danish") {
        Layout::Nordic
    } else {
        return None;
    })
}

/// What `com.apple.HIToolbox.plist` says the active layout is: the id `AppleCurrentKeyboardLayoutInputSourceID`
/// (`com.apple.keylayout.German`), else the `KeyboardLayout Name` of the first selected input source that has one.
pub fn mac_input_source(plist: &[u8]) -> Option<String> {
    if plist.starts_with(b"bplist00") {
        let p = Bplist::parse(plist)?;
        let top = p.dict(p.top)?;
        if let Some(id) = top.iter().find(|(k, _)| p.string(*k).as_deref() == Some("AppleCurrentKeyboardLayoutInputSourceID")).and_then(|(_, v)| p.string(*v)) {
            return Some(id);
        }
        let selected = top.iter().find(|(k, _)| p.string(*k).as_deref() == Some("AppleSelectedInputSources"))?.1;
        return p.array(selected)?.into_iter().find_map(|source| {
            let dict = p.dict(source)?;
            dict.iter().find(|(k, _)| p.string(*k).as_deref() == Some("KeyboardLayout Name")).and_then(|(_, v)| p.string(*v))
        });
    }
    let text = std::str::from_utf8(plist).ok()?;
    xml_string_after(text, "AppleCurrentKeyboardLayoutInputSourceID").or_else(|| xml_string_after(text, "KeyboardLayout Name"))
}

/// The `<string>` that follows `<key>name</key>` in an XML property list.
fn xml_string_after(text: &str, name: &str) -> Option<String> {
    let at = text.find(&format!("<key>{name}</key>"))? + name.len() + 11;
    let rest = text[at..].trim_start().strip_prefix("<string>")?;
    Some(rest.split_once("</string>")?.0.to_string())
}

/// The layout name of the first `xkb` input source of the user's dconf database of GNOME (`de`, `us+intl`).
///
/// The file is a GVDB hash table (the format dconf writes) whose keys are full paths. The settings
/// `/org/gnome/desktop/input-sources/sources` (the configured layouts, in the order of the user's list) and
/// `.../mru-sources` (the same entries, most recently used first: the one in front is the layout the user last
/// switched to) are variants of type `a(ss)`, a list of pairs of the kind of source (`xkb`, `ibus`) and its name.
/// With `live` the most recently used list is read first, else the configured one first; the other is the
/// fallback (a setting that was never changed is not in the file). Only the little-endian format is read, every
/// offset is checked against the end of the file, and nothing but those two settings is looked at.
pub fn gnome_source(dconf: &[u8], live: bool) -> Option<String> {
    const BASE: &str = "/org/gnome/desktop/input-sources/";
    let order = if live { ["mru-sources", "sources"] } else { ["sources", "mru-sources"] };
    order.iter().find_map(|name| {
        let value = gvdb_value(dconf, &format!("{BASE}{name}"))?;
        let pairs = variant_pairs(value, "a(ss)")?;
        pairs.into_iter().find(|(kind, _)| kind == "xkb").map(|(_, name)| name).filter(|n| is_layout_name(n))
    })
}

/// A layout name as GNOME writes it: `de`, `us+intl`, `ch+de_nodeadkeys`.
fn is_layout_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-+()".contains(c))
}

/// A little-endian `u32` at `at`.
fn le32(data: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?)).ok()
}

/// A little-endian `u16` at `at`.
fn le16(data: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize)
}

/// The serialised variant (value, a NUL, the type) that a GVDB file keeps under `key`, a full path.
fn gvdb_value<'a>(file: &'a [u8], key: &str) -> Option<&'a [u8]> {
    // header: "GVar" "iant" (the signature of a little-endian file), version, options, the root pointer
    if file.get(..8)? != b"GVariant" || le32(file, 8)? != 0 {
        return None;
    }
    let table = file.get(le32(file, 16)?..le32(file, 20)?)?;
    // the table: bloom filter words (the low 27 bits count them), buckets, then 24-byte items
    let bloom = le32(table, 0)? & 0x07FF_FFFF;
    let buckets = le32(table, 4)?;
    let items = 8usize.checked_add(bloom.checked_mul(4)?)?.checked_add(buckets.checked_mul(4)?)?;
    table.get(items..)?.as_chunks::<24>().0.iter().find_map(|item| {
        let (start, size) = (le32(item, 8)?, le16(item, 12)?);
        if file.get(start..start.checked_add(size)?)? != key.as_bytes() || item[14] != b'v' {
            return None;
        }
        file.get(le32(item, 16)?..le32(item, 20)?)
    })
}

/// The pairs of strings of a serialised variant of type `ty` (`a(ss)`): the data, a NUL, the type.
fn variant_pairs(variant: &[u8], ty: &str) -> Option<Vec<(String, String)>> {
    let body = variant.strip_suffix(ty.as_bytes())?.strip_suffix(&[0])?;
    // an array of variable-sized elements ends with the end offsets of its elements, each as wide as the
    // whole array needs (1, 2 or 4 bytes); the last offset is where the offsets start
    let width = offset_width(body.len())?;
    let table = frame_offset(body, body.len().checked_sub(width)?, width)?;
    let size = body.len().checked_sub(table)?;
    if size == 0 || size % width != 0 {
        return None;
    }
    let mut start = 0;
    (0..size / width)
        .map(|i| {
            let end = frame_offset(body, table + i * width, width)?;
            let pair = body.get(start..end).and_then(string_pair);
            start = end;
            pair
        })
        .collect()
}

/// A tuple `(ss)`: both strings end with a NUL, and the end of the first one is the framing offset at the end.
fn string_pair(tuple: &[u8]) -> Option<(String, String)> {
    let width = offset_width(tuple.len())?;
    let second_end = tuple.len().checked_sub(width)?;
    let first_end = frame_offset(tuple, second_end, width)?;
    let string = |bytes: &[u8]| -> Option<String> {
        let text = std::str::from_utf8(bytes.strip_suffix(&[0])?).ok()?;
        (!text.contains('\0')).then(|| text.to_string())
    };
    Some((string(tuple.get(..first_end)?)?, string(tuple.get(first_end..second_end)?)?))
}

/// The width of the framing offsets of a container of `len` bytes.
fn offset_width(len: usize) -> Option<usize> {
    match len {
        0 => None,
        1..=0xFF => Some(1),
        0x100..=0xFFFF => Some(2),
        _ => Some(4),
    }
}

/// The framing offset of `width` bytes at `at`.
fn frame_offset(data: &[u8], at: usize, width: usize) -> Option<usize> {
    match width {
        1 => data.get(at).map(|b| *b as usize),
        2 => le16(data, at),
        _ => le32(data, at),
    }
}

/// A binary property list (`bplist00`), as far as a lookup of strings in dictionaries and arrays needs it.
struct Bplist<'a> {
    data: &'a [u8],
    offsets: Vec<usize>,
    ref_size: usize,
    top: usize,
}

impl<'a> Bplist<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        let trailer = data.get(data.len().checked_sub(32)?..)?;
        let (offset_size, ref_size) = (trailer[6] as usize, trailer[7] as usize);
        let count = usize::try_from(be(&trailer[8..16])?).ok()?;
        let top = usize::try_from(be(&trailer[16..24])?).ok()?;
        let table = usize::try_from(be(&trailer[24..32])?).ok()?;
        if !(1..=8).contains(&offset_size) || !(1..=8).contains(&ref_size) || count == 0 || top >= count || count > data.len() {
            return None;
        }
        let offsets = (0..count).map(|i| usize::try_from(be(data.get(table.checked_add(i.checked_mul(offset_size)?)?..)?.get(..offset_size)?)?).ok()).collect::<Option<Vec<_>>>()?;
        Some(Bplist { data, offsets, ref_size, top })
    }

    /// The marker's kind (the high nibble), its length and where the content starts.
    fn head(&self, index: usize) -> Option<(u8, usize, usize)> {
        let at = *self.offsets.get(index)?;
        let marker = *self.data.get(at)?;
        let (kind, small) = (marker >> 4, (marker & 0xF) as usize);
        if small != 0xF || !matches!(kind, 0x5 | 0x6 | 0xA | 0xD) {
            return Some((kind, small, at + 1));
        }
        // the length is an integer object that follows
        let int = *self.data.get(at + 1)?;
        let width = 1usize << (int & 0xF);
        if int >> 4 != 0x1 || width > 8 {
            return None;
        }
        let len = usize::try_from(be(self.data.get(at + 2..)?.get(..width)?)?).ok()?;
        Some((kind, len, at + 2 + width))
    }

    fn string(&self, index: usize) -> Option<String> {
        let (kind, len, start) = self.head(index)?;
        match kind {
            0x5 => String::from_utf8(self.data.get(start..start.checked_add(len)?)?.to_vec()).ok(),
            0x6 => {
                let units: Vec<u16> = self.data.get(start..start.checked_add(len.checked_mul(2)?)?)?.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                String::from_utf16(&units).ok()
            }
            _ => None,
        }
    }

    fn refs(&self, start: usize, n: usize) -> Option<Vec<usize>> {
        (0..n).map(|i| usize::try_from(be(self.data.get(start.checked_add(i.checked_mul(self.ref_size)?)?..)?.get(..self.ref_size)?)?).ok()).collect()
    }

    fn array(&self, index: usize) -> Option<Vec<usize>> {
        let (kind, len, start) = self.head(index)?;
        (kind == 0xA && len <= self.data.len()).then(|| self.refs(start, len)).flatten()
    }

    /// The (key, value) object numbers of a dictionary.
    fn dict(&self, index: usize) -> Option<Vec<(usize, usize)>> {
        let (kind, len, start) = self.head(index)?;
        if kind != 0xD || len > self.data.len() {
            return None;
        }
        let all = self.refs(start, len.checked_mul(2)?)?;
        Some(all[..len].iter().copied().zip(all[len..].iter().copied()).collect())
    }
}

/// A big-endian unsigned integer of up to 8 bytes.
fn be(bytes: &[u8]) -> Option<u64> {
    (bytes.len() <= 8).then(|| bytes.iter().fold(0u64, |n, b| (n << 8) | *b as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `{AppleCurrentKeyboardLayoutInputSourceID: com.apple.keylayout.German, AppleSelectedInputSources: [{KeyboardLayout Name: German, ...}]}`
    const WITH_ID: &str = "62706c6973743030d2010203045f10274170706c6543757272656e744b6579626f6172644c61796f7574496e707574536f7572636549445f10194170706c6553656c6563746564496e707574536f75726365735f101a636f6d2e6170706c652e6b65796c61796f75742e4765726d616ea105d3060708090a0b5f100f496e707574536f757263654b696e645f10114b6579626f6172644c61796f75742049445f10134b6579626f6172644c61796f7574204e616d655f100f4b6579626f617264204c61796f75741003564765726d616e080d37537072798b9fb5c7c90000000000000101000000000000000c000000000000000000000000000000d0";
    /// `{AppleEnabledInputSources: [], AppleSelectedInputSources: [{KeyboardLayout Name: French, ...}]}`, no id
    const WITHOUT_ID: &str = "62706c6973743030d2010203045f10184170706c65456e61626c6564496e707574536f75726365735f10194170706c6553656c6563746564496e707574536f7572636573a0a105d3060708090a0b5f100f496e707574536f757263654b696e645f10114b6579626f6172644c61796f75742049445f10134b6579626f6172644c61796f7574204e616d655f100f4b6579626f617264204c61796f757413ffffffffffffffff564672656e6368080d284445474e60748a9ca50000000000000101000000000000000c000000000000000000000000000000ac";

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    // spec: KEY-068
    #[test]
    fn key_068_a_windows_keyboard_layout_id_is_a_layout_of_the_view() {
        for (klid, l) in [
            ("00000409", Layout::Us),
            ("00020409", Layout::UsIntl),
            ("00000809", Layout::Uk),
            ("00001809", Layout::Uk),
            ("00000407", Layout::German),
            ("00000807", Layout::German),
            ("00000C07", Layout::German),
            ("0000040C", Layout::French),
            ("0000080C", Layout::French),
            ("0000100C", Layout::German),
            ("0000040A", Layout::Spanish),
            ("0000080A", Layout::Us),
            ("00000410", Layout::Italian),
            ("0000041D", Layout::Nordic),
            ("0000040B", Layout::Nordic),
            ("00000414", Layout::Nordic),
            ("00000406", Layout::Nordic),
            ("d0010407", Layout::German),
            (" 00000407\n", Layout::German),
        ] {
            assert_eq!(from_klid(klid), Some(l), "{klid:?}");
        }
        assert_eq!(from_klid("00000419"), None, "Russian has no table");
        assert_eq!(from_klid("nonsense"), None);
        assert_eq!(from_klid(""), None);
    }

    // spec: KEY-068
    #[test]
    fn key_068_a_mac_layout_name_is_the_nearest_layout_of_the_view() {
        for (name, l) in [
            ("com.apple.keylayout.US", Layout::Us),
            ("com.apple.keylayout.ABC", Layout::Us),
            ("com.apple.keylayout.USInternational-PC", Layout::UsIntl),
            ("com.apple.keylayout.British", Layout::Uk),
            ("com.apple.keylayout.Irish", Layout::Uk),
            ("German", Layout::German),
            ("com.apple.keylayout.Austrian", Layout::German),
            ("com.apple.keylayout.SwissGerman", Layout::German),
            ("com.apple.keylayout.SwissFrench", Layout::German),
            ("com.apple.keylayout.French", Layout::French),
            ("com.apple.keylayout.French-PC", Layout::French),
            ("com.apple.keylayout.Belgian", Layout::French),
            ("com.apple.keylayout.Spanish-ISO", Layout::Spanish),
            ("com.apple.keylayout.Italian-Pro", Layout::Italian),
            ("Swedish - Pro", Layout::Nordic),
            ("com.apple.keylayout.Finnish", Layout::Nordic),
            ("com.apple.keylayout.Norwegian", Layout::Nordic),
            ("com.apple.keylayout.Danish", Layout::Nordic),
        ] {
            assert_eq!(from_mac(name), Some(l), "{name}");
        }
        assert_eq!(from_mac("com.apple.keylayout.Russian"), None);
        assert_eq!(from_mac(""), None);
    }

    // spec: KEY-068
    #[test]
    fn key_068_the_active_layout_is_read_from_a_binary_or_xml_property_list_of_macos() {
        assert_eq!(mac_input_source(&hex(WITH_ID)).as_deref(), Some("com.apple.keylayout.German"), "the id of the current layout wins");
        assert_eq!(mac_input_source(&hex(WITHOUT_ID)).as_deref(), Some("French"), "else the name of the first selected layout");
        let xml = "<?xml version=\"1.0\"?><plist><dict><key>AppleCurrentKeyboardLayoutInputSourceID</key>\n\t<string>com.apple.keylayout.Spanish</string></dict></plist>";
        assert_eq!(mac_input_source(xml.as_bytes()).as_deref(), Some("com.apple.keylayout.Spanish"));
        let xml_name = "<plist><dict><key>KeyboardLayout Name</key><string>Italian</string></dict></plist>";
        assert_eq!(mac_input_source(xml_name.as_bytes()).as_deref(), Some("Italian"));
        assert_eq!(mac_input_source(b"<plist><dict></dict></plist>"), None);
    }

    // spec: KEY-068
    #[test]
    fn key_068_a_damaged_property_list_is_no_answer_and_no_crash() {
        let good = hex(WITH_ID);
        // every cut-off and every single changed byte: an answer or none, never a panic
        for cut in 0..good.len() {
            let _ = mac_input_source(&good[..cut]);
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] = bad[at].wrapping_add(0x55);
            let _ = mac_input_source(&bad);
            bad[at] = 0xFF;
            let _ = mac_input_source(&bad);
        }
        assert_eq!(mac_input_source(b"bplist00"), None);
        assert_eq!(mac_input_source(&[]), None);
        assert_eq!(mac_input_source(&[0xFF; 100]), None);
    }

    const SOURCES: &str = "/org/gnome/desktop/input-sources/sources";
    const MRU: &str = "/org/gnome/desktop/input-sources/mru-sources";

    // spec: KEY-072
    #[test]
    fn key_072_the_configured_sources_and_the_most_recently_used_ones_are_two_settings_of_the_file() {
        // the user has German and US configured and switched to US: the lists are the same, in another order
        let file = testdata::dconf(&[(SOURCES, &[("xkb", "de+nodeadkeys"), ("xkb", "us")]), (MRU, &[("xkb", "us"), ("xkb", "de+nodeadkeys")])]);
        assert_eq!(gnome_source(&file, false).as_deref(), Some("de+nodeadkeys"), "configured: the first of `sources`");
        assert_eq!(gnome_source(&file, true).as_deref(), Some("us"), "live: the first of `mru-sources`");
        // the key that comes first in the file does not matter
        let reversed = testdata::dconf(&[(MRU, &[("xkb", "us")]), (SOURCES, &[("xkb", "fr")])]);
        assert_eq!(gnome_source(&reversed, false).as_deref(), Some("fr"));
        assert_eq!(gnome_source(&reversed, true).as_deref(), Some("us"));
        // a list that was never changed is not in the file: the other one is the answer
        let only_sources = testdata::dconf(&[(SOURCES, &[("xkb", "it")])]);
        assert_eq!(gnome_source(&only_sources, true).as_deref(), Some("it"));
        let only_mru = testdata::dconf(&[(MRU, &[("xkb", "es")])]);
        assert_eq!(gnome_source(&only_mru, false).as_deref(), Some("es"));
        // other settings of the file, a key that only ends like ours, are not read
        let other = testdata::dconf(&[("/org/gnome/desktop/input-sources/xkb-options", &[("xkb", "fr")]), ("/x/org/gnome/desktop/input-sources/sources", &[("xkb", "fr")])]);
        assert_eq!(gnome_source(&other, false), None);
    }

    // spec: KEY-072
    #[test]
    fn key_072_only_a_pair_that_starts_with_xkb_and_names_a_layout_counts() {
        // an input method is not a layout: the first xkb pair is taken
        let ibus = testdata::dconf(&[(SOURCES, &[("ibus", "anthy"), ("xkb", "us+intl")])]);
        assert_eq!(gnome_source(&ibus, false).as_deref(), Some("us+intl"));
        let only_ibus = testdata::dconf(&[(SOURCES, &[("ibus", "anthy")])]);
        assert_eq!(gnome_source(&only_ibus, false), None);
        // an empty, odd or very long name is no layout; an empty list has no entry
        let long = "a".repeat(41);
        for name in ["", "de/../x", "ü", long.as_str()] {
            assert_eq!(gnome_source(&testdata::dconf(&[(SOURCES, &[("xkb", name)])]), false), None, "{name:?}");
        }
        assert_eq!(gnome_source(&testdata::dconf(&[(SOURCES, &[])]), false), None);
        // a name that is only found by searching the bytes is not an answer
        assert_eq!(gnome_source(b"input-sources\0sources\0\x01xkb\0de\0", false), None);
    }

    // spec: KEY-072
    #[test]
    fn key_072_a_list_of_more_than_255_bytes_has_two_byte_offsets() {
        let names: Vec<String> = (0..60).map(|i| format!("xx{i}")).collect();
        let mut pairs: Vec<(&str, &str)> = names.iter().map(|n| ("ibus", n.as_str())).collect();
        pairs.push(("xkb", "se"));
        let file = testdata::dconf(&[(SOURCES, &pairs)]);
        assert!(testdata::variant(&pairs).len() > 255, "the fixture needs the wider offsets");
        assert_eq!(gnome_source(&file, false).as_deref(), Some("se"));
    }

    // spec: KEY-072
    #[test]
    fn key_072_a_damaged_or_foreign_dconf_file_is_no_answer_and_no_crash() {
        let good = testdata::dconf(&[(SOURCES, &[("xkb", "de"), ("xkb", "us")]), (MRU, &[("xkb", "us"), ("xkb", "de")])]);
        assert_eq!(gnome_source(&good, false).as_deref(), Some("de"));
        // every cut-off and every changed byte: an answer or none, never a panic
        for cut in 0..good.len() {
            let _ = gnome_source(&good[..cut], true);
        }
        for at in 0..good.len() {
            for value in [0x00, 0x55, 0xFF] {
                let mut bad = good.clone();
                bad[at] = value;
                let _ = gnome_source(&bad, false);
                let _ = gnome_source(&bad, true);
            }
        }
        // a big-endian file, a wrong version, no file
        let mut big = good.clone();
        big[..8].copy_from_slice(b"raVGtnai");
        assert_eq!(gnome_source(&big, false), None);
        let mut version = good.clone();
        version[8] = 1;
        assert_eq!(gnome_source(&version, false), None);
        assert_eq!(gnome_source(&[], false), None);
        assert_eq!(gnome_source(b"GVariant", false), None);
        assert_eq!(gnome_source(&[0xFF; 200], true), None);
    }
}

/// A dconf database built in a test (GVDB: a header, the values, a hash table of items with the keys as paths).
#[cfg(test)]
pub mod testdata {
    /// A serialised variant of type `a(ss)`: the pairs with their framing offsets, a NUL and the type.
    pub fn variant(pairs: &[(&str, &str)]) -> Vec<u8> {
        let mut body = Vec::new();
        let mut ends = Vec::new();
        for (a, b) in pairs {
            let tuple_len = a.len() + 1 + b.len() + 1;
            // the tuple has one framing offset (the end of the first string), as wide as the tuple needs
            let width = if tuple_len < 0xFF { 1 } else { 2 };
            body.extend_from_slice(a.as_bytes());
            body.push(0);
            body.extend_from_slice(b.as_bytes());
            body.push(0);
            body.extend_from_slice(&(a.len() as u16 + 1).to_le_bytes()[..width]);
            ends.push(body.len());
        }
        // the array: the end offsets, as wide as the whole array needs
        let width = [1usize, 2, 4].into_iter().find(|w| body.len() + ends.len() * w < 1 << (8 * w)).unwrap_or(4);
        for end in ends {
            body.extend_from_slice(&(end as u32).to_le_bytes()[..width]);
        }
        if pairs.is_empty() {
            body.clear();
        }
        body.push(0);
        body.extend_from_slice(b"a(ss)");
        body
    }

    /// A little-endian GVDB file with these settings (key path and the pairs of its `a(ss)` value).
    pub fn dconf(settings: &[(&str, &[(&str, &str)])]) -> Vec<u8> {
        let mut file = b"GVariant".to_vec();
        file.extend_from_slice(&[0; 8]); // version, options
        file.extend_from_slice(&[0; 8]); // the root pointer, set below
        let mut items = Vec::new();
        for (key, pairs) in settings {
            let value = variant(pairs);
            let (value_start, key_start) = (file.len(), file.len() + value.len());
            file.extend_from_slice(&value);
            file.extend_from_slice(key.as_bytes());
            let mut item = Vec::new();
            item.extend_from_slice(&0u32.to_le_bytes()); // hash
            item.extend_from_slice(&u32::MAX.to_le_bytes()); // parent
            item.extend_from_slice(&(key_start as u32).to_le_bytes());
            item.extend_from_slice(&(key.len() as u16).to_le_bytes());
            item.extend_from_slice(&[b'v', 0]);
            item.extend_from_slice(&(value_start as u32).to_le_bytes());
            item.extend_from_slice(&(key_start as u32).to_le_bytes());
            items.extend_from_slice(&item);
        }
        let root = file.len();
        file.extend_from_slice(&1u32.to_le_bytes()); // one bloom word
        file.extend_from_slice(&1u32.to_le_bytes()); // one bucket
        file.extend_from_slice(&[0; 4]); // the bloom word
        file.extend_from_slice(&[0; 4]); // the bucket
        file.extend_from_slice(&items);
        let end = file.len() as u32;
        file[16..20].copy_from_slice(&(root as u32).to_le_bytes());
        file[20..24].copy_from_slice(&end.to_le_bytes());
        file
    }
}
