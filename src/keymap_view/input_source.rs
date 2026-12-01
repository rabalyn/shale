//! What the desktops of the three systems keep about the active keyboard layout, as text to parse
//! (KEY-068, rabalyn/shale#899): the parts of the lookup of `default_layout.rs` that read a format of their own.
//! Nothing here reads the machine; the callers hand in the bytes.
//!
//! * a Windows keyboard layout id (`00000407`, the value of `HKCU\Keyboard Layout\Preload`);
//! * the property list `com.apple.HIToolbox.plist` of macOS (binary or XML) and the names of Mac layouts;
//! * the user's dconf file of GNOME, searched for the `xkb` entries of `input-sources`.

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

/// The layout name of the first `xkb` input source in the user's dconf database of GNOME (`de`, `us+intl`). The
/// file is a GVariant database, in which the setting `input-sources/sources` is a list of pairs of strings
/// (`xkb`, `de`) that sit in the file as `xkb\0de\0`; the file is searched for that, and has to name `input-sources`.
pub fn gnome_source(dconf: &[u8]) -> Option<String> {
    const NEEDLE: &[u8] = b"input-sources";
    if !dconf.windows(NEEDLE.len()).any(|w| w == NEEDLE) {
        return None;
    }
    let at = dconf.windows(4).position(|w| w == b"xkb\0")? + 4;
    let name = dconf[at..].split(|b| *b == 0).next()?;
    let name = std::str::from_utf8(name).ok()?;
    (!name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-+()".contains(c))).then(|| name.to_string())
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

    // spec: KEY-068
    #[test]
    fn key_068_gnomes_first_xkb_input_source_is_found_in_its_dconf_file() {
        let mut file = b"GVariant\0\0input-sources\0sources\0".to_vec();
        file.extend_from_slice(b"\x01xkb\0de+nodeadkeys\0\x0bxkb\0us\0");
        assert_eq!(gnome_source(&file).as_deref(), Some("de+nodeadkeys"));
        // an input method is not a layout: only the pair that starts with xkb counts
        let mut ibus = b"input-sources\0ibus\0anthy\0xkb\0us\0".to_vec();
        assert_eq!(gnome_source(&ibus).as_deref(), Some("us"));
        // a file that does not name the setting, one with no xkb entry, an odd or cut name
        assert_eq!(gnome_source(b"xkb\0de\0"), None);
        assert_eq!(gnome_source(b"input-sources\0nothing"), None);
        ibus.truncate(0);
        ibus.extend_from_slice(b"input-sources xkb\0\xff\xfe\0");
        assert_eq!(gnome_source(&ibus), None);
        assert_eq!(gnome_source(b"input-sources xkb\0"), None);
        assert_eq!(gnome_source(&[]), None);
    }
}
