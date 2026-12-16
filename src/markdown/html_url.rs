//! What an address in an attribute of raw HTML is, from its characters alone (SITE-107, #1497). It is read the way a browser reads it, so that nothing a browser
//! would take for a path passes as a web address: character references are decoded first (named, decimal, hex, with and without the `;`), tabs and line breaks
//! are taken out of it and blanks and control characters off its ends, `\` is a `/`, and a percent escape is undone at every level (`%2520`). No vault is looked
//! at here: [`kind`] only says what the address could be, and `html_addr` asks the vault.

/// How many times a percent escape is undone when a path is looked for (`%2520` is `%20` is a blank).
const LEVELS: usize = 3;

/// What an address is.
#[derive(Debug, PartialEq, Eq)]
pub enum Kind {
    /// a web, mail or phone address, or a place on the same page (`#x`): written as it was typed
    Plain,
    /// a path or a name that may be a note or a file of the vault: every level of percent decoding
    Path(Vec<Place>),
    /// `//x`: a web address of the same scheme, unless the vault has a file of that path (the vault looks it up with its leading `/` taken off)
    WebOrPath(Vec<Place>),
    /// anything else: another scheme (`file:`, `javascript:`, `data:`), a path of this computer (`C:\x`, `\\server\share`), an address that cannot be read
    Other,
}

/// A path or name that an address may name in the vault, and the heading after its `#`.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Place {
    pub target: String,
    pub heading: Option<String>,
}

/// What the address `raw` is, as typed in an attribute.
pub fn kind(raw: &str) -> Kind {
    let Some(decoded) = decode_entities(raw) else { return Kind::Other };
    // a browser takes tabs and line breaks out of an address wherever they stand, and blanks and control characters off its ends
    let joined: String = decoded.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
    let s = joined.trim_matches(|c: char| c <= ' ');
    if s.is_empty() || s.starts_with('#') {
        return Kind::Plain;
    }
    let slashed = s.replace('\\', "/");
    if let Some(scheme) = scheme_of(s) {
        return match scheme.to_ascii_lowercase().as_str() {
            "http" | "https" if web_host(&slashed[scheme.len() + 1..]) => Kind::Plain,
            "mailto" | "tel" => Kind::Plain,
            _ => Kind::Other,
        };
    }
    if s.starts_with("//") {
        if s.contains('\\') {
            return Kind::Other;
        }
        // (`///home/anna` has no host, and `//Private/Plan.md` has a name with no dot: no address of the web)
        return if host_has_dot(&slashed[2..]) { Kind::WebOrPath(places(&slashed)) } else { Kind::Path(places(&slashed)) };
    }
    if slashed.starts_with("//") {
        return Kind::Other;
    }
    Kind::Path(places(&slashed))
}

/// The scheme of `s` (`https` of `https://x`), when it starts with one: a letter, then letters, digits, `+`, `-` and `.`, then `:`.
fn scheme_of(s: &str) -> Option<&str> {
    let name = &s[..s.find(':')?];
    let mut chars = name.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
    ok.then_some(name)
}

/// Whether the host at the start of `rest` (what follows `//`) has a dot, as every host of the web has.
fn host_has_dot(rest: &str) -> bool {
    rest.split(['/', '?', '#']).next().is_some_and(|host| host.trim_matches('.').contains('.'))
}

/// Whether `rest` (what follows `https:`) is `//` and a host.
fn web_host(rest: &str) -> bool {
    rest.strip_prefix("//").is_some_and(|host| !host.is_empty() && !host.starts_with('/'))
}

/// The places in the vault that the address `s` (with `/` for `\`) may name: as typed, then with a percent escape undone, up to [`LEVELS`] times. Each is
/// cut at its first `#` into a target (without `.md`) and a heading. None is empty.
pub fn places(s: &str) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    let mut current = s.to_string();
    for _ in 0..LEVELS {
        let (path, heading) = match current.split_once('#') {
            Some((path, heading)) => (path, Some(unescape(heading))),
            None => (current.as_str(), None),
        };
        let place = Place { target: crate::markdown::strip_md_ext(path).to_string(), heading };
        if !place.target.is_empty() && !out.contains(&place) {
            out.push(place);
        }
        let next = unescape(&current);
        if next == current {
            break;
        }
        current = next;
    }
    out
}

/// `s` with its percent escapes (`%20`) undone.
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = s.get(i + 1..i + 3).filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit())).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `s` with its character references decoded as a browser decodes them in an attribute value. `None` when one is left that is not known here (a name with its
/// `;`, such as `&Pcy;`): a browser may read it as any character, so what it makes of the address cannot be said.
pub fn decode_entities(s: &str) -> Option<String> {
    if !s.contains('&') {
        return Some(s.to_string());
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        match reference(rest)? {
            Some((text, used)) => {
                out.push_str(&text);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Some(out)
}

/// The character reference at the start of `rest`, which starts with `&`: `Some(None)` when there is none, `None` when it is one that is not known, else the
/// text it stands for and how many bytes it is.
fn reference(rest: &str) -> Option<Option<(String, usize)>> {
    let b = rest.as_bytes();
    if b.get(1) == Some(&b'#') {
        let hex = matches!(b.get(2), Some(b'x' | b'X'));
        let from = if hex { 3 } else { 2 };
        let digits = rest[from..].bytes().take_while(|c| if hex { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }).count().min(10);
        if digits == 0 {
            return Some(None);
        }
        let number = u32::from_str_radix(&rest[from..from + digits], if hex { 16 } else { 10 }).ok();
        let used = from + digits + usize::from(b.get(from + digits) == Some(&b';'));
        let c = number.and_then(char::from_u32).filter(|c| *c != '\0').unwrap_or('\u{fffd}');
        return Some(Some((c.to_string(), used)));
    }
    let len = rest[1..].bytes().take_while(u8::is_ascii_alphanumeric).count();
    if len == 0 {
        return Some(None);
    }
    let name = &rest[1..1 + len];
    let after = b.get(1 + len).copied();
    if after == Some(b';') {
        return named(name).map(|c| Some((c.to_string(), len + 2)));
    }
    // without the `;` only the old names count, and not before a `=` (a letter or digit would be part of the name already)
    match legacy(name) {
        Some(c) if after != Some(b'=') => Some(Some((c.to_string(), 1 + len))),
        _ => Some(None),
    }
}

/// The names that a browser reads without the `;`.
fn legacy(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" | "AMP" => "&",
        "lt" | "LT" => "<",
        "gt" | "GT" => ">",
        "quot" | "QUOT" => "\"",
        "nbsp" => "\u{a0}",
        "auml" => "ä",
        "ouml" => "ö",
        "uuml" => "ü",
        "Auml" => "Ä",
        "Ouml" => "Ö",
        "Uuml" => "Ü",
        "szlig" => "ß",
        _ => return None,
    })
}

/// The names of the references that are known here: the ones a web address or a path is written with.
fn named(name: &str) -> Option<&'static str> {
    legacy(name).or(match name {
        "apos" => Some("'"),
        "colon" => Some(":"),
        "sol" => Some("/"),
        "bsol" => Some("\\"),
        "period" => Some("."),
        "comma" => Some(","),
        "semi" => Some(";"),
        "num" => Some("#"),
        "percnt" => Some("%"),
        "commat" => Some("@"),
        "excl" => Some("!"),
        "quest" => Some("?"),
        "equals" => Some("="),
        "plus" => Some("+"),
        "lpar" => Some("("),
        "rpar" => Some(")"),
        "lsqb" | "lbrack" => Some("["),
        "rsqb" | "rbrack" => Some("]"),
        "lcub" | "lbrace" => Some("{"),
        "rcub" | "rbrace" => Some("}"),
        "lowbar" | "UnderBar" => Some("_"),
        "ast" | "midast" => Some("*"),
        "dollar" => Some("$"),
        "grave" => Some("`"),
        "Hat" => Some("^"),
        "vert" | "verbar" | "VerticalLine" => Some("|"),
        "Tab" => Some("\t"),
        "NewLine" => Some("\n"),
        "copy" => Some("\u{a9}"),
        "reg" => Some("\u{ae}"),
        _ => None,
    })
}

/// The candidates of a `srcset` (or `imagesrcset`) as the HTML standard reads them: each address with its descriptor (`2x`, `300w`; empty when it has none or
/// has one that is not a size). An address may hold commas; one that ends in commas has no descriptor.
pub fn srcset(value: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = value;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            return out;
        }
        let end = rest.find(|c: char| c.is_ascii_whitespace()).unwrap_or(rest.len());
        let (url, after) = rest.split_at(end);
        let bare = url.trim_end_matches(',');
        if bare.len() != url.len() {
            out.push((bare.to_string(), String::new()));
            rest = after;
            continue;
        }
        // (the descriptor ends at the next comma that is not inside parentheses)
        let mut depth = 0usize;
        let mut stop = after.len();
        for (i, c) in after.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => {
                    stop = i;
                    break;
                }
                _ => {}
            }
        }
        out.push((url.to_string(), descriptor(after[..stop].trim())));
        rest = &after[stop..];
    }
}

/// `d` when it is the size of a candidate of a `srcset` (digits, `.`, `w`, `x`, `h` and blanks), else nothing.
fn descriptor(d: &str) -> String {
    if d.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'w' | 'x' | 'h' | ' ')) {
        d.to_string()
    } else {
        String::new()
    }
}

/// The time and the address of the `content` of `<meta http-equiv=refresh>` as typed (`5; url=x.html`, `0;x.html`): the time as digits and dots, and the address.
/// `None` when it names no address (`5`).
pub fn refresh(content: &str) -> Option<(String, String)> {
    let s = content.trim_start();
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let rest = s[end..].trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ';' || c == ',');
    if rest.is_empty() {
        return None;
    }
    let mut address = rest;
    if address.get(..3).is_some_and(|u| u.eq_ignore_ascii_case("url")) {
        if let Some(after) = address[3..].trim_start().strip_prefix('=') {
            address = after.trim_start();
        }
    }
    Some((s[..end].to_string(), address.trim_matches(['"', '\'']).to_string()))
}

/// Whether the value of a `style` attribute (its character references decoded) loads nothing that is not a web address: every `url(`, `src(`, `image-set(` and
/// `@import` in it names a web address (or a place of the page). A `\` (a CSS escape can spell `url(`) makes it not safe. A style with none of those, such as
/// the colours of a note, is safe as it is.
pub fn style_is_safe(decoded: &str) -> bool {
    if decoded.contains('\\') {
        return false;
    }
    let low = without_comments(&decoded.to_ascii_lowercase());
    ["url(", "src(", "image-set(", "@import"].iter().all(|key| {
        low.match_indices(key).all(|(at, _)| {
            let rest = &low[at + key.len()..];
            if matches!(*key, "url(" | "src(") {
                is_web(rest.split(')').next().unwrap_or("").trim().trim_matches(['"', '\'']))
            } else {
                // (what follows an `image-set(` or an `@import` up to the end of the declaration: every string in it)
                quoted(rest.split([';', '}']).next().unwrap_or("")).into_iter().all(is_web)
            }
        })
    })
}

/// Whether `a` is a web address or a place of the page.
fn is_web(a: &str) -> bool {
    let a: String = a.chars().filter(|c| !c.is_whitespace()).collect();
    a.starts_with("http://") || a.starts_with("https://") || a.starts_with('#') || a.strip_prefix("//").is_some_and(host_has_dot)
}

/// `s` without its `/* … */` comments (one that is never closed takes the rest).
fn without_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find("/*") {
        out.push_str(&rest[..p]);
        rest = match rest[p + 2..].find("*/") {
            Some(e) => &rest[p + 2 + e + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// The strings of `s`, in `"` or `'`, without their quotes (one that is never closed runs to the end).
fn quoted(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(p) = rest.find(['"', '\'']) {
        let q = rest.as_bytes()[p] as char;
        let after = &rest[p + 1..];
        match after.find(q) {
            Some(e) => {
                out.push(&after[..e]);
                rest = &after[e + 1..];
            }
            None => {
                out.push(after);
                break;
            }
        }
    }
    out
}
