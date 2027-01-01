//! The text of `set.toml`, `family.toml` and a shape file, read as hostile input (SHAPE-005, SHAPE-006, SHAPE-009, SHAPE-024,
//! SHAPE-025): data only, every text cleaned of control and direction characters and bounded, a link only `http` or `https`, numbers
//! finite and in range. An unknown key is ignored. A refusal says why and, where it can, on which line.

use super::model::*;
use super::picture;
use crate::limits::*;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use toml::Spanned;

/// The format this Shale reads (SHAPE-005).
pub const FORMAT: i64 = 1;
/// Longest name of a folder, file, port, slot or board type, and longest former id.
const MAX_NAME: usize = 100;
const MAX_ID: usize = 320;

/// Why a file was not taken in.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal {
    pub line: Option<usize>,
    pub reason: String,
}

/// A shape, and what was dropped from it (a link that is not allowed).
#[derive(Debug)]
pub struct ShapeFile {
    pub shape: Shape,
    pub dropped: Vec<Refusal>,
}

#[derive(Debug)]
pub struct SetFile {
    pub name: String,
    pub version: String,
    pub licence: String,
    pub source: String,
    pub description: String,
    pub maker: String,
    pub maker_url: Option<String>,
    pub notice: BTreeMap<String, String>,
}

#[derive(Debug)]
pub struct FamilyFile {
    pub title: Option<String>,
    pub order: Option<i64>,
}

/// A name of a folder or a file of a set: `a-z`, `0-9` and `-` (SHAPE-004).
pub fn is_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_NAME && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A shape id: names with `/` between them.
fn is_id(s: &str) -> bool {
    s.len() <= MAX_ID && s.split('/').all(is_name)
}

/// The id of a port or a slot: a name, `_` allowed.
fn is_part_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_NAME && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Characters that change the direction of text or hide themselves.
fn is_hidden_char(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// Plain text on one line: line ends and tabs become spaces, control and direction characters are removed (SHAPE-024).
pub fn clean(text: &str) -> String {
    let spaced = text.chars().map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c });
    spaced.filter(|c| !c.is_control() && !is_hidden_char(*c)).collect::<String>().trim().to_string()
}

fn refuse(line: Option<usize>, reason: impl Into<String>) -> Refusal {
    Refusal { line, reason: reason.into() }
}

/// The line (from 1) of the byte `at` of `text`.
fn line_at(text: &str, at: usize) -> usize {
    text.bytes().take(at).filter(|&b| b == b'\n').count() + 1
}

/// The line on which the top level key `key` is set, when it can be seen.
fn line_of(text: &str, key: &str) -> Option<usize> {
    text.lines().position(|l| l.trim_start().strip_prefix(key).is_some_and(|r| r.trim_start().starts_with('='))).map(|n| n + 1)
}

fn syntax(text: &str, e: &toml::de::Error) -> Refusal {
    let reason: String = clean(e.message()).chars().take(MAX_SHAPE_LABEL).collect();
    refuse(e.span().map(|s| line_at(text, s.start)), reason)
}

/// Check the format number, then read `text` as `T`.
fn read<T: DeserializeOwned>(text: &str, needs_format: bool) -> Result<T, Refusal> {
    let table: toml::Table = text.parse().map_err(|e| syntax(text, &e))?;
    let line = line_of(text, "format");
    match table.get("format") {
        Some(toml::Value::Integer(FORMAT)) => {}
        Some(toml::Value::Integer(n)) if *n > FORMAT => return Err(refuse(line, "needs a newer Shale")),
        None if !needs_format => {}
        None => return Err(refuse(None, "has no format = 1")),
        Some(_) => return Err(refuse(line, "format is not 1")),
    }
    toml::from_str(text).map_err(|e| syntax(text, &e))
}

/// Cleaned text of at most `max` characters; `key` names it in a refusal.
fn bounded(text: &str, raw: &str, key: &str, max: usize) -> Result<String, Refusal> {
    let cleaned = clean(raw);
    if cleaned.chars().count() > max {
        return Err(refuse(line_of(text, key), format!("{key} is longer than {max} characters")));
    }
    Ok(cleaned)
}

fn at_most<T>(text: &str, list: &[T], key: &str, max: usize) -> Result<(), Refusal> {
    if list.len() > max {
        return Err(refuse(line_of(text, key), format!("has more than {max} entries in {key}")));
    }
    Ok(())
}

#[derive(Deserialize)]
struct RawSet {
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    licence: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    maker: String,
    #[serde(default)]
    maker_url: String,
    #[serde(default)]
    notice: BTreeMap<String, String>,
}

/// `set.toml`: name, version, licence and source are required (SHAPE-003); the maker, its address and the notice are not (SHAPE-104).
pub fn set_file(text: &str) -> Result<SetFile, Refusal> {
    let raw: RawSet = read(text, true)?;
    let need = |value: &str, key: &str, max: usize| {
        let v = bounded(text, value, key, max)?;
        if v.is_empty() {
            return Err(refuse(line_of(text, key), format!("has no {key}")));
        }
        Ok(v)
    };
    Ok(SetFile {
        name: need(&raw.name, "name", MAX_SHAPE_LABEL)?,
        version: need(&raw.version, "version", MAX_SHAPE_LABEL)?,
        licence: need(&raw.licence, "licence", MAX_SHAPE_TEXT)?,
        source: need(&raw.source, "source", MAX_SHAPE_TEXT)?,
        description: bounded(text, &raw.description, "description", MAX_SHAPE_TEXT)?,
        maker: bounded(text, &raw.maker, "maker", MAX_SHAPE_LABEL)?,
        maker_url: maker_url(text, &raw.maker_url)?,
        notice: notice(text, raw.notice)?,
    })
}

fn maker_url(text: &str, raw: &str) -> Result<Option<String>, Refusal> {
    let url = bounded(text, raw, "maker_url", MAX_SHAPE_TEXT)?;
    if url.is_empty() {
        return Ok(None);
    }
    if !is_web_address(&url, raw) {
        return Err(refuse(line_of(text, "maker_url"), "maker_url is not a plain http or https address"));
    }
    Ok(Some(url))
}

/// The notice by language; an empty text is left out.
fn notice(text: &str, raw: BTreeMap<String, String>) -> Result<BTreeMap<String, String>, Refusal> {
    if raw.len() > MAX_SHAPE_LIST {
        return Err(refuse(None, format!("has more than {MAX_SHAPE_LIST} entries in notice")));
    }
    let mut notice = BTreeMap::new();
    for (language, value) in raw {
        if !is_name(&language) {
            return Err(refuse(None, "a notice has a language that is not made of a-z, 0-9 and -"));
        }
        let value = bounded(text, &value, &language, MAX_SHAPE_TEXT)?;
        if !value.is_empty() {
            notice.insert(language, value);
        }
    }
    Ok(notice)
}

#[derive(Deserialize)]
struct RawFamily {
    title: Option<String>,
    order: Option<i64>,
}

/// `family.toml`.
pub fn family_file(text: &str) -> Result<FamilyFile, Refusal> {
    let raw: RawFamily = read(text, false)?;
    let title = raw.title.map(|t| bounded(text, &t, "title", MAX_SHAPE_LABEL)).transpose()?.filter(|t| !t.is_empty());
    Ok(FamilyFile { title, order: raw.order })
}

#[derive(Deserialize)]
struct RawVariant {
    #[serde(default)]
    article: String,
    label: Option<String>,
}

#[derive(Deserialize)]
struct RawSlot {
    #[serde(default)]
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    takes: String,
}

#[derive(Deserialize)]
struct RawWorksWith {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
struct RawPort {
    #[serde(default)]
    id: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    dir: String,
    #[serde(default)]
    side: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    modes: Vec<String>,
    #[serde(default)]
    works_with: Vec<RawWorksWith>,
    protocol: Option<String>,
    #[serde(default)]
    cables: String,
    at: Option<Vec<f64>>,
}

#[derive(Deserialize)]
struct RawShape {
    #[serde(default)]
    name: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    picture: String,
    #[serde(default)]
    way: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    source: String,
    #[serde(default)]
    body: String,
    fits: Option<String>,
    #[serde(default)]
    variants: Vec<Spanned<RawVariant>>,
    #[serde(default)]
    slots: Vec<Spanned<RawSlot>>,
    #[serde(default)]
    ports: Vec<Spanned<RawPort>>,
}

/// A kind of a port: its name in lower case, or `other` when it is none (SHAPE-005: an unknown one keeps its name).
fn kind_name(raw: &str) -> String {
    let name = raw.trim();
    if is_part_id(name) && name.len() <= 32 {
        name.to_string()
    } else {
        "other".to_string()
    }
}

/// A shape file whose id (from its path) is `id`.
pub fn shape_file(text: &str, id: String) -> Result<ShapeFile, Refusal> {
    let raw: RawShape = read(text, true)?;
    let name = bounded(text, &raw.name, "name", MAX_SHAPE_LABEL)?;
    if name.is_empty() {
        return Err(refuse(line_of(text, "name"), "has no name"));
    }
    at_most(text, &raw.keywords, "keywords", MAX_SHAPE_KEYWORDS)?;
    at_most(text, &raw.aliases, "aliases", MAX_SHAPE_LIST)?;
    at_most(text, &raw.variants, "variants", MAX_SHAPE_LIST)?;
    at_most(text, &raw.slots, "slots", MAX_SHAPE_SLOTS)?;
    at_most(text, &raw.ports, "ports", MAX_SHAPE_PORTS)?;
    if let Some(bad) = raw.aliases.iter().find(|a| !is_id(a)) {
        return Err(refuse(line_of(text, "aliases"), format!("{:?} is not an id", clean(bad).chars().take(MAX_NAME).collect::<String>())));
    }
    let variants = variants(text, raw.variants)?;
    let source = bounded(text, &raw.source, "source", MAX_SHAPE_TEXT)?;
    if !variants.is_empty() && source.is_empty() {
        return Err(refuse(line_of(text, "source"), "has an article number and no source"));
    }
    let mut dropped = Vec::new();
    let url = link(text, &raw.url, &mut dropped)?;
    let keywords = raw.keywords.iter().map(|k| bounded(text, k, "keywords", MAX_SHAPE_LABEL)).collect::<Result<Vec<_>, _>>()?;
    let fits = raw.fits.map(|f| bounded(text, &f, "fits", MAX_NAME)).transpose()?.filter(|f| !f.is_empty());
    let role = ROLES.iter().find(|r| **r == raw.role).copied().unwrap_or("other");
    let shape = Shape {
        id,
        name,
        title: bounded(text, &raw.title, "title", MAX_SHAPE_LABEL)?,
        description: bounded(text, &raw.description, "description", MAX_SHAPE_TEXT)?,
        url,
        role,
        picture: if raw.picture.is_empty() { picture::of_role(role) } else { picture::picture(&raw.picture) },
        way: Way::named(&raw.way).unwrap_or_else(|| Way::of_role(role)),
        status: match raw.status.as_str() {
            "current" => Status::Current,
            "retired" => Status::Retired,
            _ => Status::Unknown,
        },
        keywords: keywords.into_iter().filter(|k| !k.is_empty()).collect(),
        aliases: raw.aliases,
        source,
        body: match raw.body.as_str() {
            "rack-1u" => Body::Rack1u,
            "rack-2u" => Body::Rack2u,
            "wallplate" => Body::Wallplate,
            _ => Body::Box,
        },
        fits,
        variants,
        slots: slots(text, raw.slots)?,
        ports: ports(text, raw.ports)?,
    };
    Ok(ShapeFile { shape, dropped })
}

/// Whether the cleaned `url` is a plain `http` or `https` address and nothing of `raw` was cleaned away.
fn is_web_address(url: &str, raw: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/')) && !url.contains(char::is_whitespace) && url == raw.trim()
}

/// The link of a shape: only `http` or `https`; another one is dropped and said, the shape stays (SHAPE-024).
fn link(text: &str, raw: &str, dropped: &mut Vec<Refusal>) -> Result<Option<String>, Refusal> {
    let url = bounded(text, raw, "url", MAX_SHAPE_TEXT)?;
    if is_web_address(&url, raw) {
        return Ok(Some(url));
    }
    if !url.is_empty() {
        dropped.push(refuse(line_of(text, "url"), "the link is not a plain http or https address and is left out"));
    }
    Ok(None)
}

fn variants(text: &str, raw: Vec<Spanned<RawVariant>>) -> Result<Vec<Variant>, Refusal> {
    let each = |s: Spanned<RawVariant>| {
        let line = Some(line_at(text, s.span().start));
        let v = s.into_inner();
        let article = bounded(text, &v.article, "article", MAX_SHAPE_LABEL)?;
        if article.is_empty() {
            return Err(refuse(line, "a variant has no article number"));
        }
        let label = v.label.map(|l| bounded(text, &l, "label", MAX_SHAPE_LABEL)).transpose()?.filter(|l| !l.is_empty());
        Ok(Variant { article, label })
    };
    raw.into_iter().map(each).collect()
}

fn slots(text: &str, raw: Vec<Spanned<RawSlot>>) -> Result<Vec<Slot>, Refusal> {
    let mut seen = HashSet::new();
    let each = |s: Spanned<RawSlot>| {
        let line = Some(line_at(text, s.span().start));
        let slot = s.into_inner();
        if !is_part_id(&slot.id) || !seen.insert(slot.id.clone()) {
            return Err(refuse(line, "a slot has no id of its own made of a-z, 0-9, - and _"));
        }
        let label = bounded(text, &slot.label, "label", MAX_SHAPE_LABEL)?;
        let takes = bounded(text, &slot.takes, "takes", MAX_NAME)?;
        Ok(Slot { id: slot.id, label, takes })
    };
    raw.into_iter().map(each).collect()
}

fn ports(text: &str, raw: Vec<Spanned<RawPort>>) -> Result<Vec<Port>, Refusal> {
    let mut seen = HashSet::new();
    let each = |s: Spanned<RawPort>| {
        let line = Some(line_at(text, s.span().start));
        let p = s.into_inner();
        if !is_part_id(&p.id) {
            return Err(refuse(line, "a port has no id made of a-z, 0-9, - and _"));
        }
        if !seen.insert(p.id.clone()) {
            return Err(refuse(line, format!("the port id {} is there twice", p.id)));
        }
        port(text, p, line)
    };
    raw.into_iter().map(each).collect()
}

fn port(text: &str, p: RawPort, line: Option<usize>) -> Result<Port, Refusal> {
    let dir = match p.dir.as_str() {
        "in" => Dir::In,
        "out" => Dir::Out,
        "both" => Dir::Both,
        _ => return Err(refuse(line, format!("the port {} has no dir in, out or both", p.id))),
    };
    let side = match p.side.as_str() {
        "left" => Side::Left,
        "right" => Side::Right,
        "top" => Side::Top,
        "bottom" => Side::Bottom,
        _ => return Err(refuse(line, format!("the port {} has no side left, right, top or bottom", p.id))),
    };
    let label = bounded(text, &p.label, "label", MAX_SHAPE_LABEL)?;
    if label.is_empty() || p.kind.trim().is_empty() {
        return Err(refuse(line, format!("the port {} needs a kind and a label", p.id)));
    }
    if p.modes.len() > MAX_SHAPE_PORT_LIST || p.works_with.len() > MAX_SHAPE_PORT_LIST {
        return Err(refuse(line, format!("the port {} has more than {MAX_SHAPE_PORT_LIST} modes or works_with entries", p.id)));
    }
    let at = match p.at.as_deref() {
        None => None,
        // (a number that is not finite is in no range)
        Some([x, y]) if (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y) => Some([*x as f32, *y as f32]),
        Some(_) => return Err(refuse(line, format!("at of the port {} is not two numbers from 0 to 1", p.id))),
    };
    let works_with = p.works_with.iter().map(|w| Ok(WorksWith { kind: kind_name(&w.kind), note: bounded(text, &w.note, "note", MAX_SHAPE_TEXT)? })).collect::<Result<Vec<_>, Refusal>>()?;
    let protocol = p.protocol.map(|v| bounded(text, &v, "protocol", MAX_SHAPE_LABEL)).transpose()?.filter(|v| !v.is_empty());
    Ok(Port { kind: kind_name(&p.kind), modes: p.modes.iter().map(|m| kind_name(m)).collect(), cables: if p.cables == "several" { Cables::Several } else { Cables::One }, id: p.id, dir, side, label, works_with, protocol, at })
}
