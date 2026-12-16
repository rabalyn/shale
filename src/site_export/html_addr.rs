//! The addresses in the raw HTML of a note (SITE-105, #1497). A link or picture of Markdown is looked up in the vault: a note that is not published is only its
//! words (SITE-007). The same address typed as HTML (`<a href="Private/Plan.md">`, `<source srcset="Private/photo.png">`) was written to the page as it was
//! typed, and with it the folder and the name of a note that is not published (SITE-010), or the name of the user of this computer in a `file:///home/…`
//! address. This module reads every tag of raw HTML, in an HTML block and in a paragraph, and decides for each address in it:
//!
//! * a web, mail or phone address or a place on the same page (`#x`): as it was typed;
//! * a note that is published or a file that is copied to the site, found the way a Markdown link finds it (`body::site_address`): the address of the site,
//!   written by the theme's shortcode `shale-url`, so that it works also when the site is served below a path;
//! * anything else (not published, missing, ambiguous, a path of this computer, `file:` or another scheme, an address that cannot be read): the attribute is
//!   taken out and the words of the tag stay, and a warning names the note, the tag and the line, never the address.
//!
//! Also: a `style` that loads a file that is not a web address and a `srcdoc` (a page of its own) are taken out; any other attribute whose whole value is the
//! path of a note or file that is not published is taken out; a link reference definition (`[r]: Private/Plan.md`) and a link in angle brackets
//! (`<file:///home/…>`), which Goldmark reads, get the same rule. What stays, named as limits in the spec: a path in the middle of a sentence, the text of
//! `<script>` and `<style>`, comments that stay, and a title or an alt text of a Markdown link that is a path.
//!
//! The work is one pass over the tags of a text (`html_raw::Raw::texts`), each read once.

use super::body::{self, Env, State};
use super::html_attrs::{parse_attrs, tag_name, Attr};
use super::html_form::{url_shortcode, Late};
use super::html_raw::{Raw, TagText};
use super::html_url::{self, Kind, Place};
use crate::markdown;
use crate::publish_rules::files::file_allowed;
use crate::vault::{rel_to_string, FileKind};
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;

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

/// How many addresses an attribute holds and how they are told apart.
enum Shape {
    One,
    /// candidates with a size (`a.png 1x, b.png 2x`)
    Srcset,
    /// addresses between blanks (`ping`, `itemtype`), and `archive`, which has commas too
    List {
        commas: bool,
    },
}

fn shape(name: &str) -> Shape {
    match name {
        "srcset" | "imagesrcset" => Shape::Srcset,
        "archive" => Shape::List { commas: true },
        "ping" | "itemtype" => Shape::List { commas: false },
        _ => Shape::One,
    }
}

/// What becomes of an attribute.
enum Act {
    Keep,
    /// its value is written anew; `held`: an address of it was taken out
    Replace {
        text: String,
        held: bool,
    },
    /// the attribute goes
    Drop,
}

/// What becomes of an address.
enum Fate {
    Keep,
    /// the address of the site
    Site(String),
    /// taken out
    Held,
}

/// Something that was taken out, for the summary.
struct Held {
    /// how it is named (`<a>`)
    who: String,
    /// lower case: what the stored line of the note has where it stands (`<a`)
    needle: String,
    /// where it stands in the text
    at: usize,
    /// what was wrong with it
    said: String,
}

/// The state of a pass over one text.
struct Pass<'a, 'e> {
    env: &'a Env<'e>,
    st: &'a mut State,
    from: &'a Path,
    text: &'a str,
    late: &'a mut Late,
    edits: Vec<(Range<usize>, String)>,
    held: Vec<Held>,
}

/// The edits that give the addresses in the raw HTML of `text` (see the module) the form the site has, and what is said about them in `st.warnings`. `raw` is
/// what `html_raw::analyse` found in `text`; `late` takes the shortcodes that are written; `line` gives the line of the stored note of a place in `text`, when it
/// has `needle` on it. The text has to be read again after the edits are made.
pub fn clean(env: &Env, st: &mut State, from: &Path, text: &str, raw: &Raw, late: &mut Late, line: &dyn Fn(usize, &str) -> Option<usize>) -> Vec<(Range<usize>, String)> {
    let mut pass = Pass { env, st, from, text, late, edits: Vec::new(), held: Vec::new() };
    if !raw.texts.is_empty() {
        // (a picture tag that `markdown::find_links` reads is written whole by `html_form`: the theme's picture, with the address of the site)
        // (only when both read the same tag, and no math is in it: what one of them leaves of it would stay as typed)
        let math = markdown::find_math(text);
        let picture = |l: &markdown::LinkSpan| text[l.range.clone()].starts_with('<') && !math.iter().any(|m| m.range.start < l.range.end && l.range.start < m.range.end);
        let own: BTreeSet<(usize, usize)> = markdown::find_links(text).into_iter().filter(picture).map(|l| (l.range.start, l.range.end)).collect();
        for tag in raw.texts.iter().filter(|t| !own.contains(&(t.start, t.start + t.joined.len()))) {
            pass.tag(tag);
        }
    }
    for (range, address) in &raw.autolinks {
        if matches!(pass.fate(address), Fate::Held) {
            pass.edits.push((range.clone(), String::new()));
            pass.hold("a link in angle brackets".into(), text.get(range.clone()).unwrap_or("<").chars().take(2).collect::<String>().to_ascii_lowercase(), range.start, "its address is not a web address".into());
        }
    }
    pass.definitions(raw);
    pass.say(line);
    pass.edits
}

impl Pass<'_, '_> {
    fn hold(&mut self, who: String, needle: String, at: usize, said: String) {
        self.held.push(Held { who, needle, at, said });
    }

    /// The edits of one tag.
    fn tag(&mut self, tag: &TagText) {
        let joined = tag.joined.as_str();
        let name = tag_name(joined);
        let attrs = parse_attrs(joined);
        if joined.starts_with("</") {
            // (an end tag has no attributes: a browser drops them, and the page would still hold them)
            if let (Some(first), Some(last)) = (attrs.first(), attrs.last()) {
                let edit = replace_in(self.text, tag, back_over_blanks(joined, first.whole.start)..last.whole.end, "", true);
                self.edits.extend(edit);
                self.hold("an end tag".into(), "</".into(), tag.start, "it has attributes, which an end tag cannot have".into());
            }
            return;
        }
        let refresh = name == "meta" && attrs.iter().any(|a| is_refresh(joined, a));
        let who: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ':')).take(20).collect();
        for a in &attrs {
            let Some(value) = a.value.clone() else { continue };
            let attr = joined[a.name.clone()].to_ascii_lowercase();
            let act = self.act(&attr, &joined[value], refresh);
            let (edit, held) = match act {
                Act::Keep => continue,
                Act::Replace { text, held } => (replace_in(self.text, tag, a.whole.clone(), &format!("{}=\"{}\"", &joined[a.name.clone()], text), true), held),
                Act::Drop => (replace_in(self.text, tag, back_over_blanks(joined, a.whole.start)..a.whole.end, "", true), true),
            };
            self.edits.extend(edit);
            if held {
                self.hold(format!("<{who}>"), format!("<{who}"), tag.start, said(&attr, refresh));
            }
        }
    }

    /// What becomes of the attribute `name` with the value `value` (as typed).
    fn act(&mut self, name: &str, value: &str, refresh: bool) -> Act {
        match name {
            "style" if html_url::decode_entities(value).is_some_and(|d| html_url::style_is_safe(&d)) => Act::Keep,
            "style" | "srcdoc" => Act::Drop,
            "content" if refresh => self.refresh(value),
            n if ADDRESS_ATTRS.contains(&n) => self.address(n, value),
            _ if self.is_unpublished_path(value) || loads_a_file(value) => Act::Drop,
            _ => Act::Keep,
        }
    }

    /// An attribute that holds addresses: each is judged on its own, the ones that are taken out are gone, the others are as typed or the address of the site.
    fn address(&mut self, name: &str, value: &str) -> Act {
        let items: Vec<(String, String)> = match shape(name) {
            Shape::One => vec![(value.to_string(), String::new())],
            Shape::Srcset => html_url::srcset(value),
            Shape::List { commas } => value.split(|c: char| c.is_ascii_whitespace() || (commas && c == ',')).filter(|a| !a.is_empty()).map(|a| (a.to_string(), String::new())).collect(),
        };
        let (mut parts, mut changed, mut held) = (Vec::new(), false, false);
        for (address, size) in &items {
            let text = match self.fate(address) {
                Fate::Keep => attr_safe(address),
                Fate::Site(dest) => {
                    changed = true;
                    self.late.done(url_shortcode(&dest))
                }
                Fate::Held => {
                    changed = true;
                    held = true;
                    continue;
                }
            };
            parts.push(if size.is_empty() { text } else { format!("{text} {size}") });
        }
        if !changed {
            Act::Keep
        } else if parts.is_empty() {
            Act::Drop
        } else {
            Act::Replace { text: parts.join(if matches!(shape(name), Shape::Srcset) { ", " } else { " " }), held }
        }
    }

    /// The `content` of `<meta http-equiv=refresh>`: the time stays, the address is judged.
    fn refresh(&mut self, value: &str) -> Act {
        let Some((time, address)) = html_url::refresh(value) else { return Act::Keep };
        let time = if time.is_empty() { "0".to_string() } else { time };
        match self.fate(&address) {
            Fate::Keep => Act::Keep,
            Fate::Site(dest) => Act::Replace { text: format!("{time}; url={}", self.late.done(url_shortcode(&dest))), held: false },
            Fate::Held => Act::Drop,
        }
    }

    /// What becomes of the address `address` as typed in an attribute or in the text of a note.
    fn fate(&mut self, address: &str) -> Fate {
        match html_url::kind(address) {
            Kind::Plain => Fate::Keep,
            Kind::Other => Fate::Held,
            Kind::Path(places) => self.site(&places).map_or(Fate::Held, Fate::Site),
            Kind::WebOrPath(places) if self.names_vault(&places) => self.site(&places).map_or(Fate::Held, Fate::Site),
            Kind::WebOrPath(_) => Fate::Keep,
        }
    }

    fn names_vault(&self, places: &[Place]) -> bool {
        places.iter().any(|p| self.env.vault.resolve(&p.target, Some(self.from)).is_some())
    }

    /// The address on the site of the first of `places` that the vault has, found as a Markdown link finds it; `None` when it is not published, is ambiguous, or
    /// none is there.
    fn site(&mut self, places: &[Place]) -> Option<String> {
        let place = places.iter().find(|p| self.env.vault.resolve(&p.target, Some(self.from)).is_some())?;
        body::site_address(self.env, self.st, self.from, &place.target, place.heading.as_deref())
    }

    /// Whether `value`, whole, is the path of a note or file of the vault that is not published: it has a `/` or a file extension, the vault has it, and it is
    /// not published (or it is ambiguous). Free text that only has a path in it is not.
    fn is_unpublished_path(&self, value: &str) -> bool {
        unpublished_path(self.env, self.from, value)
    }

    /// The link reference definitions of the text (`[r]: Private/Plan.md "title"`): Goldmark reads them, and the address of one that a link of the page
    /// uses is written by the theme as it is. One with a destination that is not a web address is rewritten (the address of the site) or has none (`<>`), and
    /// its title goes with it (it can be the path again).
    fn definitions(&mut self, raw: &Raw) {
        for (range, address) in &raw.definitions {
            let written = match self.fate(address) {
                Fate::Keep => continue,
                Fate::Site(url) => format!(" <{url}>"),
                Fate::Held => {
                    self.hold("a link definition".into(), "[".into(), range.start, "its address is not a web address".into());
                    " <>".to_string()
                }
            };
            self.edits.push((range.clone(), written));
        }
    }

    /// What was taken out, in `st.warnings`: the note, what, and when the line is known its line; never the address. At most five are named, the rest are counted.
    fn say(&mut self, line: &dyn Fn(usize, &str) -> Option<usize>) {
        let note = rel_to_string(self.from);
        for h in self.held.iter().take(5) {
            let at = line(h.at, &h.needle).map_or(String::new(), |n| format!(" in line {n}"));
            let w = format!("{note}: {}{at}: {}; it is left out of the page and the words stay", h.who, h.said);
            if !self.st.warnings.contains(&w) {
                self.st.warnings.push(w);
            }
        }
        if self.held.len() > 5 {
            self.st.warnings.push(format!("{note}: {} more addresses that are not published or not web addresses are left out", self.held.len() - 5));
        }
    }
}

/// Whether the value of an attribute that is no `style` (`fill`, `filter` and `mask` of SVG) loads a file with `url(…)` that is not a web address.
fn loads_a_file(value: &str) -> bool {
    html_url::decode_entities(value).is_some_and(|d| d.to_ascii_lowercase().contains("url(") && !html_url::style_is_safe(&d))
}

/// The edits that put `with` in the place of the bytes `r` of the tag in `text`: in the first line of them; a line break in them stays, with the marks of a quote in
/// front of the next line. `in_tag`: the tag around them stays, and a line that would be empty or begin with the `>` of the tag gets an attribute with no value,
/// because an empty line would end the paragraph that the tag is in, and a `>` in front would begin a quote.
fn replace_in(text: &str, tag: &TagText, r: Range<usize>, with: &str, in_tag: bool) -> Vec<(Range<usize>, String)> {
    tag.places(r)
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            let end = p.start + text[p.clone()].trim_end_matches(['\n', '\r']).len();
            let with = if i == 0 { with } else { "" };
            let before = &text[text[..p.start].rfind('\n').map_or(0, |n| n + 1)..p.start];
            let alone = before.trim_matches([' ', '\t', '>']).is_empty() && matches!(text.as_bytes().get(end), None | Some(b'\n' | b'\r' | b' ' | b'\t' | b'>' | b'/'));
            (p.start..end, if in_tag && alone && with.is_empty() { "data-x".to_string() } else { with.to_string() })
        })
        .collect()
}

/// `value` (a property of a note, its title, the name of a lane of a board: text that is shown as it is) without the tags that hold an address that is not a web,
/// mail or phone address or a place on the page, and without the links in angle brackets that do (SITE-105): the words between the tags stay. A tag here would be
/// shown as characters, with the address in them. No vault is looked at: a tag with the address of a note that is published goes too.
pub fn without_address_tags(value: &str) -> String {
    if !value.contains('<') {
        return value.to_string();
    }
    let raw = super::html_raw::analyse(value, &[]);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for tag in &raw.texts {
        let held = parse_attrs(&tag.joined).iter().any(|a| {
            let name = tag.joined[a.name.clone()].to_ascii_lowercase();
            let typed = a.value.clone().map_or("", |v| &tag.joined[v]);
            (ADDRESS_ATTRS.contains(&name.as_str()) && html_url::kind(typed) != Kind::Plain) || name == "srcdoc" || (name == "style" && !html_url::decode_entities(typed).is_some_and(|d| html_url::style_is_safe(&d)))
        });
        if held {
            edits.extend(replace_in(value, tag, 0..tag.joined.len(), "", false));
        }
    }
    edits.extend(raw.autolinks.iter().filter(|(_, address)| html_url::kind(address) == Kind::Other).map(|(range, _)| (range.clone(), String::new())));
    edits.sort_by_key(|e| (e.0.start, e.0.end));
    let mut out = String::with_capacity(value.len());
    let mut at = 0;
    for (range, with) in edits {
        if range.start >= at {
            out.push_str(&value[at..range.start]);
            out.push_str(&with);
            at = range.end;
        }
    }
    out.push_str(&value[at..]);
    out
}

/// What is wrong with the attribute `name` that is taken out, for the summary.
fn said(name: &str, refresh: bool) -> String {
    match name {
        "style" => "its style loads a file that is not a web address".into(),
        "srcdoc" => "its srcdoc is a page of its own".into(),
        "content" if refresh => "the address of the refresh is not published or not a web address".into(),
        n if ADDRESS_ATTRS.contains(&n) => format!("the address in {n} is not published, is missing or is not a web address"),
        _ => "an attribute names a note or file that is not published".into(),
    }
}

/// Whether the attribute `a` of the tag `tag` is `http-equiv="refresh"`.
fn is_refresh(tag: &str, a: &Attr) -> bool {
    tag[a.name.clone()].eq_ignore_ascii_case("http-equiv") && a.value.clone().and_then(|v| html_url::decode_entities(&tag[v])).is_some_and(|d| d.trim().eq_ignore_ascii_case("refresh"))
}

/// `s` for the inside of an attribute in `"`: nothing in it ends the value or opens a tag.
fn attr_safe(s: &str) -> String {
    s.replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Where the spaces and tabs in front of `at` start, so that an attribute that goes takes its blank with it (`<video src=x>` is `<video>`); never a line break.
fn back_over_blanks(tag: &str, mut at: usize) -> usize {
    let b = tag.as_bytes();
    while at > 1 && matches!(b[at - 1], b' ' | b'\t') {
        at -= 1;
    }
    at
}

/// Whether `value`, whole, is the path of a note or file of the vault that is not published (`names_unpublished` of the module's rule for any other attribute).
/// It has a `/` or a file extension; a value with more in it is free text. A `file:` address is one too, wherever it leads.
pub fn unpublished_path(env: &Env, from: &Path, value: &str) -> bool {
    let Some(decoded) = html_url::decode_entities(value) else { return false };
    let s = decoded.trim();
    if s.get(..5).is_some_and(|f| f.eq_ignore_ascii_case("file:")) {
        return true;
    }
    if s.is_empty() || !(s.contains('/') || s.contains('\\') || Path::new(s).extension().is_some()) {
        return false;
    }
    let found = html_url::places(&s.replace('\\', "/")).into_iter().find_map(|p| env.vault.resolve(&p.target, Some(from)).map(|rel| (rel, p.target)));
    found.is_some_and(|(rel, target)| !published(env, from, &rel, &target))
}

/// Whether the note or file `rel`, named by `target` in the note `from`, is on the site.
fn published(env: &Env, from: &Path, rel: &Path, target: &str) -> bool {
    if env.vault.ambiguity(target, Some(from)).is_some() {
        return false;
    }
    match env.vault.file(rel).map(|f| f.kind) {
        Some(FileKind::Note) => env.layout.notes.contains_key(rel),
        Some(FileKind::Text | FileKind::Other) => file_allowed(rel) && body::site_refusal(&env.vault.abs(rel)).is_none() && !env.private_files.contains(rel),
        _ => false,
    }
}
