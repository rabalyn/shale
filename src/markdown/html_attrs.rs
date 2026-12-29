//! The attributes of one raw HTML tag, as a browser reads them (SITE-107, #1497): the tag text from its `<` to its `>` (`html_raw::TagText`) cut into
//! attributes, each with where its name, its value and the whole of it stand. The reading follows the tokenizer of the HTML standard: blanks and `/` between
//! attributes (or none at all after a quote), a value in `"`, in `'` or with no quote, a name that may start with `=`, and no value after a name alone.

use super::html_url::{self, Kind};
use std::collections::BTreeSet;
use std::ops::Range;

/// One attribute of a tag. All ranges are in the text of the tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    /// its name, as it was typed
    pub name: Range<usize>,
    /// the whole attribute, from its name to the end of its value (with the closing quote)
    pub whole: Range<usize>,
    /// its value without the quotes; `None` for a name with no `=`
    pub value: Option<Range<usize>>,
}

/// The blanks of HTML.
pub fn is_blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// The name of the tag `tag` in lower case (`<A href=x>` is `a`); empty for an end tag.
pub fn tag_name(tag: &str) -> String {
    let b = tag.as_bytes();
    if b.get(1) == Some(&b'/') {
        return String::new();
    }
    let end = (1..b.len()).find(|i| is_blank(b[*i]) || matches!(b[*i], b'/' | b'>')).unwrap_or(b.len());
    tag.get(1..end).unwrap_or("").to_ascii_lowercase()
}

/// The attributes of the tag `tag`, in order. The same attribute twice is two entries (a browser takes the first, so both are looked at).
pub fn parse_attrs(tag: &str) -> Vec<Attr> {
    let b = tag.as_bytes();
    let mut out = Vec::new();
    // (an end tag has none for a browser, but what is typed in it is in the page)
    let mut i = if b.get(1) == Some(&b'/') { 2 } else { 1 };
    while i < b.len() && !is_blank(b[i]) && !matches!(b[i], b'/' | b'>') {
        i += 1;
    }
    loop {
        while i < b.len() && (is_blank(b[i]) || b[i] == b'/') {
            i += 1;
        }
        if i >= b.len() || b[i] == b'>' {
            return out;
        }
        let start = i;
        // (the first character may be a `=`: it is part of the name)
        i += 1;
        while i < b.len() && !is_blank(b[i]) && !matches!(b[i], b'/' | b'>' | b'=') {
            i += 1;
        }
        let name = start..i;
        let mut j = i;
        while j < b.len() && is_blank(b[j]) {
            j += 1;
        }
        if b.get(j) != Some(&b'=') {
            out.push(Attr { whole: name.clone(), name, value: None });
            continue;
        }
        j += 1;
        while j < b.len() && is_blank(b[j]) {
            j += 1;
        }
        let (value, end) = value_at(tag, j);
        out.push(Attr { whole: start..end, name, value: Some(value) });
        i = end;
    }
}

/// The value that starts at `j` (after the `=` and the blanks): its range without quotes, and where the attribute ends. A quote that is never closed ends at the `>`.
fn value_at(tag: &str, j: usize) -> (Range<usize>, usize) {
    let b = tag.as_bytes();
    match b.get(j) {
        Some(&q) if q == b'"' || q == b'\'' => match tag[j + 1..].find(q as char) {
            Some(p) => (j + 1..j + 1 + p, j + 2 + p),
            None => {
                let stop = tag.len().saturating_sub(1).max(j + 1);
                (j + 1..stop, stop)
            }
        },
        _ => {
            let mut k = j;
            while k < b.len() && !is_blank(b[k]) && b[k] != b'>' {
                k += 1;
            }
            (j..k, k)
        }
    }
}

/// The attributes that hold an address (the HTML standard's URL attributes, those of older HTML and of SVG), in lower case. `content` of
/// `<meta http-equiv=refresh>` holds one too and is read apart. This is the one list: a test goes through all of it.
pub const ADDRESS_ATTRS: &[&str] = &[
    "href",
    "src",
    "srcset",
    "imagesrcset",
    "poster",
    "data",
    "cite",
    "action",
    "formaction",
    "background",
    "longdesc",
    "xlink:href",
    "ping",
    "manifest",
    "codebase",
    "archive",
    "classid",
    "code",
    "profile",
    "icon",
    "lowsrc",
    "dynsrc",
    "xml:base",
    "usemap",
    "itemid",
    "itemtype",
];

/// Whether the tag `joined` with the attributes `attrs` holds an address that is no web, mail or phone address: an address attribute, a `srcdoc`, a `style` or another attribute
/// that loads such a file with `url(…)`, or any value that is a `file:` address (PDF-051, SITE-107).
pub fn holds_address(joined: &str, attrs: &[Attr]) -> bool {
    attrs.iter().any(|a| {
        let name = joined[a.name.clone()].to_ascii_lowercase();
        let typed = a.value.clone().map_or("", |v| &joined[v]);
        if name == "srcdoc" || (ADDRESS_ATTRS.contains(&name.as_str()) && html_url::kind(typed) != Kind::Plain) {
            return true;
        }
        let Some(decoded) = html_url::decode_entities(typed) else { return name == "style" };
        let loads = name == "style" || decoded.to_ascii_lowercase().contains("url(");
        (loads && !html_url::style_is_safe(&decoded)) || decoded.trim().get(..5).is_some_and(|f| f.eq_ignore_ascii_case("file:"))
    })
}

/// Where the tags that `markdown::find_links` reads as a picture stand, as `(start, end)` in `text`: such a tag is drawn by the exports from its own reading, not as raw
/// HTML. Only when both read the same tag and no math is in it (what one of them leaves of it would stay as typed).
pub fn drawn_images(text: &str) -> BTreeSet<(usize, usize)> {
    let math = crate::markdown::find_math(text);
    let picture = |l: &crate::markdown::LinkSpan| text[l.range.clone()].starts_with('<') && !math.iter().any(|m| m.range.start < l.range.end && l.range.start < m.range.end);
    crate::markdown::find_links(text).into_iter().filter(picture).map(|l| (l.range.start, l.range.end)).collect()
}
