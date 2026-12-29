//! The merge of a person or group note of a synced address book by its properties (SYNC-130 to SYNC-136, #1443), so that two devices that edit one person make one note and no
//! conflict copy. Pure: the bytes of the common version, of ours (this device) and of theirs (the server's) in, the note out. **Anything that is not certain is refused**, and
//! the sync then makes today's conflict copy (SYNC-008). The text stays as the server wrote it: only the keys that the merge changes are written.

use super::people_front::{self as front, bare, Entry, Front, Item, Value};
use crate::i18n::tr;
use crate::markdown::{cut_yaml_comment, front_matter_lines};
use crate::people::groups::is_group;
use crate::property_doc::Property;
use std::collections::{BTreeMap, BTreeSet};

/// The prefixes of the keys that a source writes, with its entries in `identities` (PPL-029).
const SOURCES: [&str; 3] = ["zammad", "carddav", "ldap"];
const IDENTITIES: &str = "identities";
/// Keys whose value is a list even when it is written as one value (SYNC-132).
const LISTS: [&str; 5] = ["emails", "phones", "members", "links", IDENTITIES];

/// What the merge says about a conflicted note.
#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    /// No person or group note with properties in all three versions: not this merge's business, the sync does what it did before.
    Other,
    /// The merged note. `differ` names the keys that both devices set to different single values: the note has the server's, and the caller keeps ours as waiting
    /// values (PPL-062) when `values` holds them all, else as a copy.
    Merged { bytes: Vec<u8>, differ: Vec<String>, values: Option<Vec<Differ>> },
    /// Not settled: the sync makes today's copy. `differ` names the keys the person should look at (empty: the note was not clear enough to read).
    Refused { differ: Vec<String> },
}

/// A key both devices set to different single values, as YAML text: all of ours that the merged note does not hold.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Differ {
    pub key: String,
    pub ours: String,
    pub theirs: String,
}

/// A value as two versions compare it: the spelling (quotes, spaces, order of a list) is no change.
#[derive(Debug, Clone, PartialEq)]
enum Sem {
    One(String),
    /// identity of each entry → the entry as written
    Set(BTreeMap<String, String>),
    Nested(String),
}

/// Where the lines of a key of the result come from.
enum Pick<'a> {
    Theirs,
    Ours,
    /// a list made of the entries of both
    Built(Vec<Item<'a>>),
}

/// The three versions of the front matter, the common version first.
struct Three<'a> {
    base: Front<'a>,
    ours: Front<'a>,
    theirs: Front<'a>,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Base,
    Ours,
    Theirs,
}

impl<'a> Three<'a> {
    fn front(&self, side: Side) -> &Front<'a> {
        match side {
            Side::Base => &self.base,
            Side::Ours => &self.ours,
            Side::Theirs => &self.theirs,
        }
    }

    fn entry(&self, side: Side, key: &str) -> Option<&Entry<'a>> {
        self.front(side).entries.iter().find(|e| e.key == key)
    }

    /// Every key of the three, ours and theirs first.
    fn keys(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for side in [Side::Theirs, Side::Ours, Side::Base] {
            for e in &self.front(side).entries {
                if !out.contains(&e.key) {
                    out.push(e.key.clone());
                }
            }
        }
        out
    }

    fn is_list(&self, key: &str) -> bool {
        let entries = [Side::Base, Side::Ours, Side::Theirs].map(|s| self.entry(s, key));
        let many = entries.iter().flatten().any(|e| matches!(e.value, Value::Many(_)));
        let all_fit = entries.iter().flatten().all(|e| match &e.value {
            Value::Many(_) => true,
            Value::One(v) => v.is_empty() || LISTS.contains(&key),
            Value::Nested(_) => false,
        });
        all_fit && (many || LISTS.contains(&key))
    }

    /// Whether the server wrote the lines of `key` otherwise than the common version has them.
    fn rewritten(&self, key: &str) -> bool {
        let lines = |s: Side| self.entry(s, key).map(|e| std::iter::once(&e.head).chain(&e.rest).map(|l| bare(l)).collect::<Vec<_>>());
        lines(Side::Theirs) != lines(Side::Base)
    }

    /// The entries of the list `key` on `side`; a single value is a list of one.
    fn items(&self, side: Side, key: &str) -> Vec<Item<'a>> {
        match self.entry(side, key) {
            Some(e) => items_of(e),
            None => vec![],
        }
    }
}

fn items_of<'a>(e: &Entry<'a>) -> Vec<Item<'a>> {
    match &e.value {
        Value::Many(l) => l.items.clone(),
        Value::One(v) if !v.is_empty() => vec![Item { value: v.clone(), fields: vec![], raw: front::inline(e.head), lead: vec![], lines: vec![] }],
        _ => vec![],
    }
}

/// The target of a link written as an entry, in lower case, without alias and heading.
fn target(value: &str) -> String {
    let v = value.trim();
    let v = v.strip_prefix("[[").and_then(|x| x.strip_suffix("]]")).unwrap_or(v);
    v.split(['|', '#']).next().unwrap_or(v).trim().to_lowercase()
}

fn last_part(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether two different notes of one name are among the links: then links are told apart by their whole path.
fn whole_paths(t: &Three, key: &str) -> bool {
    if !matches!(key, "links" | "members") {
        return false;
    }
    let paths: BTreeSet<String> = [Side::Base, Side::Ours, Side::Theirs].iter().flat_map(|s| t.items(*s, key)).map(|i| target(&i.value)).filter(|p| p.contains('/')).collect();
    let names: BTreeSet<&str> = paths.iter().map(|p| last_part(p)).collect();
    names.len() < paths.len()
}

fn field<'i>(item: &'i Item, name: &str) -> Option<&'i str> {
    item.fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
}

/// `<source>:<account>/<id>` of an entry of `identities`.
fn identity(item: &Item) -> Option<String> {
    if item.fields.is_empty() {
        return Some(item.value.clone()).filter(|v| v.contains(':'));
    }
    let id = field(item, "id")?;
    if id.contains(':') {
        return Some(id.to_string());
    }
    let source = field(item, "source")?;
    Some(match field(item, "account") {
        Some(account) => format!("{source}:{account}/{id}"),
        None => format!("{source}:{id}"),
    })
}

/// What a person wrote in a link beside the note it names: the alias or the heading.
fn beside(value: &str) -> &str {
    let v = value.trim();
    let v = v.strip_prefix("[[").and_then(|x| x.strip_suffix("]]")).unwrap_or(v);
    v.find(['|', '#']).map_or("", |at| v[at..].trim())
}

/// Whether both sides gave a link to one note another alias or heading: the entry is the server's, and ours is to be told (SYNC-133).
fn links_differ(t: &Three, key: &str, whole: bool) -> bool {
    if !matches!(key, "links" | "members") {
        return false;
    }
    let of = |side: Side, id: &Option<String>| t.items(side, key).into_iter().find(|i| same_as(key, i, whole) == *id).map(|i| beside(&i.value).to_string());
    t.items(Side::Ours, key).iter().any(|o| {
        let (id, ours) = (same_as(key, o, whole), beside(&o.value));
        let was = of(Side::Base, &id).unwrap_or_default();
        of(Side::Theirs, &id).is_some_and(|theirs| ours != theirs && ours != was && theirs != was)
    })
}

/// What makes two entries of the list `key` the same entry (SYNC-132).
fn same_as(key: &str, item: &Item, whole: bool) -> Option<String> {
    Some(match key {
        IDENTITIES => identity(item)?,
        "emails" => item.value.to_lowercase(),
        "links" | "members" => {
            let path = target(&item.value);
            if whole {
                path
            } else {
                last_part(&path).to_string()
            }
        }
        _ => item.value.clone(),
    })
}

/// The entry as it is compared for a change.
fn spelled(item: &Item) -> String {
    if item.fields.is_empty() {
        return item.value.clone();
    }
    let mut fields: Vec<String> = item.fields.iter().map(|(k, v)| format!("{k}={v}")).collect();
    fields.sort();
    fields.join("\n")
}

/// The list as a set; `None`: an entry that cannot be told apart, or an identity that is there twice.
fn set(key: &str, items: &[Item], whole: bool) -> Option<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for item in items {
        let value = spelled(item);
        if out.insert(same_as(key, item, whole)?, value).is_some() && key == IDENTITIES {
            return None;
        }
    }
    Some(out)
}

fn sem(key: &str, list: bool, whole: bool, e: Option<&Entry>) -> Option<Option<Sem>> {
    if list {
        return Some(Some(Sem::Set(set(key, &e.map(items_of).unwrap_or_default(), whole)?)));
    }
    Some(match e.map(|e| &e.value) {
        None => None,
        Some(Value::One(v)) => Some(Sem::One(v.clone())),
        Some(Value::Nested(v)) => Some(Sem::Nested(v.clone())),
        Some(Value::Many(l)) => Some(Sem::Nested(l.items.iter().map(spelled).collect::<Vec<_>>().join("\n"))),
    })
}

/// Seconds since 1970 of a date or a date and time as properties hold them, and whether it names its time zone.
fn date(value: &str) -> Option<(i64, bool)> {
    let v = value.trim();
    let day = crate::time::parse_ymd(v.get(..10)?)?;
    let rest = &v[10..];
    if rest.is_empty() {
        return Some((day * 86_400, false));
    }
    let rest = rest.strip_prefix(['T', ' '])?;
    let (clock, zone) = rest.split_at(rest.find(['Z', '+', '-']).unwrap_or(rest.len()));
    let mut parts = clock.split(':');
    let two = |p: &str| p.parse::<u8>().ok().filter(|_| p.len() == 2).map(i64::from);
    let (h, m) = (two(parts.next()?)?, two(parts.next()?)?);
    let s = match parts.next() {
        Some(p) => two(p.split('.').next()?)?,
        None => 0,
    };
    if parts.next().is_some() || h > 23 || m > 59 || s > 60 {
        return None;
    }
    let offset = match zone {
        "" => None,
        "Z" => Some(0),
        z => {
            let (sign, z) = z.split_at(1);
            let (zh, zm) = z.split_once(':').unwrap_or((z.get(..2)?, z.get(2..)?));
            let minutes = two(zh)? * 60 + two(zm)?;
            Some(if sign == "-" { -minutes } else { minutes } * 60)
        }
    };
    Some((day * 86_400 + h * 3600 + m * 60 + s - offset.unwrap_or(0), offset.is_some()))
}

/// Whether the date `a` is after `b`; `None`: they cannot be compared.
fn after(a: &str, b: &str) -> Option<bool> {
    let (a, b) = (date(a)?, date(b)?);
    (a.1 == b.1).then_some(a.0 > b.0)
}

/// The latest `synced` of the entries of `source`, else the note's (SYNC-134).
fn synced(t: &Three, side: Side, source: Option<&str>, entry: Option<&Item>) -> Option<i64> {
    let of_item = |i: &Item| field(i, "synced").and_then(date).map(|d| d.0);
    let of_entries = match (entry, source) {
        (Some(i), _) => of_item(i),
        (None, Some(s)) => t.items(side, IDENTITIES).iter().filter(|i| source_of(i).as_deref() == Some(s)).filter_map(of_item).max(),
        (None, None) => None,
    };
    of_entries.or_else(|| match &t.entry(side, "synced")?.value {
        Value::One(v) => date(v).map(|d| d.0),
        _ => None,
    })
}

fn source_of(item: &Item) -> Option<String> {
    identity(item)?.split_once(':').map(|(s, _)| s.to_string())
}

/// The identities of `side` by their identity.
fn identities(t: &Three, side: Side) -> Option<BTreeSet<String>> {
    t.items(side, IDENTITIES).iter().map(identity).collect()
}

/// Did `side` forget or anonymize: an identity of the common version is gone, or an `…-anonymized` key is new (ZAM-048, PPL-032). With `source`: of that source only.
fn removed_identity(t: &Three, side: Side, source: Option<&str>) -> Option<bool> {
    let (base, there) = (identities(t, Side::Base)?, identities(t, side)?);
    let of_source = |id: &str| source.is_none_or(|s| id.split_once(':').is_some_and(|(p, _)| p == s));
    let gone = base.iter().any(|id| of_source(id) && !there.contains(id));
    let marked = t.front(side).entries.iter().any(|e| e.key.strip_suffix("-anonymized").is_some_and(|p| source.is_none_or(|s| p == s)) && t.entry(Side::Base, &e.key).is_none());
    Some(gone || marked)
}

fn source_key(key: &str) -> Option<&'static str> {
    SOURCES.into_iter().find(|s| key.strip_prefix(s).is_some_and(|r| r.starts_with('-')))
}

fn stamp(key: &str) -> bool {
    matches!(key, "created" | "modified" | "updated" | "synced")
}

/// Which side gives the keys of `source`, all together (SYNC-134); `None`: not settled.
fn source_side(t: &Three, source: &str, keys: &[String]) -> Option<Side> {
    let values = |side: Side| -> Vec<Option<Sem>> { keys.iter().map(|k| sem(k, false, false, t.entry(side, k)).flatten()).collect() };
    let (base, ours, theirs) = (values(Side::Base), values(Side::Ours), values(Side::Theirs));
    if ours == theirs {
        return Some(Side::Theirs);
    }
    // a forgotten or anonymized identity never comes back through an update of its source
    match (removed_identity(t, Side::Ours, Some(source))?, removed_identity(t, Side::Theirs, Some(source))?) {
        (true, false) => return Some(Side::Ours),
        (false, true) => return Some(Side::Theirs),
        (true, true) => return Some(Side::Theirs),
        (false, false) => {}
    }
    let none = |v: &[Option<Sem>]| v.iter().all(Option::is_none);
    Some(if ours == base {
        Side::Theirs
    } else if theirs == base || none(&theirs) {
        Side::Ours
    } else if none(&ours) {
        Side::Theirs
    } else if synced(t, Side::Ours, Some(source), None) > synced(t, Side::Theirs, Some(source), None) {
        Side::Ours
    } else {
        Side::Theirs
    })
}

/// The merged list of `key` (SYNC-132): what either side removed is removed, what either side added is added; the server's order, then ours.
fn union<'a>(t: &Three<'a>, key: &str, whole: bool) -> Option<Vec<Item<'a>>> {
    let by_id = |side: Side| -> Option<Vec<(String, Item<'a>)>> { t.items(side, key).into_iter().map(|i| Some((same_as(key, &i, whole)?, i))).collect() };
    let (base, ours, theirs) = (by_id(Side::Base)?, by_id(Side::Ours)?, by_id(Side::Theirs)?);
    let find = |list: &[(String, Item<'a>)], id: &str| list.iter().find(|(i, _)| i == id).map(|(_, item)| item.clone());
    let mut out: Vec<Item<'a>> = vec![];
    let mut done: BTreeSet<&str> = BTreeSet::new();
    for (id, _) in theirs.iter().chain(&ours) {
        if !done.insert(id) {
            continue;
        }
        let (b, o, th) = (find(&base, id), find(&ours, id), find(&theirs, id));
        out.extend(match (o, th) {
            (Some(o), Some(th)) => {
                let was = b.as_ref().map(spelled);
                Some(if spelled(&o) == spelled(&th) || was.as_ref() == Some(&spelled(&o)) {
                    th
                } else if was.as_ref() == Some(&spelled(&th)) || (key == IDENTITIES && synced(t, Side::Ours, None, Some(&o)) > synced(t, Side::Theirs, None, Some(&th))) {
                    o
                } else {
                    th
                })
            }
            // there on one side only: added by it, unless the common version had it (then the other side removed it)
            (o, th) => o.or(th).filter(|_| b.is_none()),
        });
    }
    Some(out)
}

/// What the merge makes of every key, and the keys both sides set differently.
struct Plan<'a> {
    picks: BTreeMap<String, (Pick<'a>, Option<Sem>)>,
    differ: Vec<String>,
    /// the keys of `differ` whose value of ours is one scalar on its line
    values: Vec<Differ>,
}

/// The value of `e` as YAML text, when it is one scalar on the key's line, so that a waiting file holds all of it.
fn one_line(e: Option<&Entry>) -> Option<String> {
    let e = e.filter(|e| e.rest.iter().all(|l| bare(l).trim().is_empty()))?;
    let Value::One(v) = &e.value else { return None };
    let raw = front::inline(e.head);
    (crate::markdown::yaml_scalar(raw) == *v).then(|| raw.to_string())
}

/// The plan of the merge; `Err`: not settled, with the keys to look at.
fn plan<'a>(t: &Three<'a>) -> Result<Plan<'a>, Vec<String>> {
    let unclear = Vec::new;
    let keys = t.keys();
    let name = |k: &str| [Side::Theirs, Side::Ours, Side::Base].iter().find_map(|s| t.entry(*s, k)).map_or_else(|| k.to_string(), |e| e.name.to_string());

    // a forgotten or anonymized identity against an edit of the person's own key: the two did not see each other, nothing says which came last
    let mut unsure: BTreeSet<String> = BTreeSet::new();
    for (side, other) in [(Side::Ours, Side::Theirs), (Side::Theirs, Side::Ours)] {
        if !removed_identity(t, side, None).ok_or_else(unclear)? {
            continue;
        }
        for k in keys.iter().filter(|k| *k != IDENTITIES && !stamp(k) && source_key(k).is_none()) {
            let (list, whole) = (t.is_list(k), whole_paths(t, k));
            let at = |s: Side| sem(k, list, whole, t.entry(s, k)).ok_or_else(unclear);
            let (base, mine, their) = (at(Side::Base)?, at(side)?, at(other)?);
            if mine != base && their != base && mine != their {
                unsure.insert(name(k));
            }
        }
    }
    if !unsure.is_empty() {
        return Err(unsure.into_iter().collect());
    }

    let mut sources = BTreeMap::new();
    for source in SOURCES {
        let of_source: Vec<String> = keys.iter().filter(|k| source_key(k) == Some(source)).cloned().collect();
        if !of_source.is_empty() {
            sources.insert(source, source_side(t, source, &of_source).ok_or_else(unclear)?);
        }
    }

    let mut out = Plan { picks: BTreeMap::new(), differ: vec![], values: vec![] };
    for k in &keys {
        let (list, whole) = (t.is_list(k), whole_paths(t, k));
        let at = |s: Side| sem(k, list, whole, t.entry(s, k)).ok_or_else(unclear);
        let (base, ours, theirs) = (at(Side::Base)?, at(Side::Ours)?, at(Side::Theirs)?);
        let of = |side: Side| match side {
            Side::Ours => (Pick::Ours, ours.clone()),
            _ => (Pick::Theirs, theirs.clone()),
        };
        let both_removed_source = source_key(k).is_some_and(|s| removed_identity(t, Side::Ours, Some(s)) == Some(true) && removed_identity(t, Side::Theirs, Some(s)) == Some(true));
        let picked = if let Some(source) = source_key(k) {
            // removed by both: a key that either of them removed stays removed
            if both_removed_source && ours.is_none() {
                of(Side::Ours)
            } else {
                of(sources[source])
            }
        } else if ours == theirs {
            of(Side::Theirs)
        } else if let Some(side) = stamp(k).then(|| by_date(k, ours.as_ref(), theirs.as_ref())).flatten() {
            of(side)
        } else if ours == base {
            of(Side::Theirs)
        } else if theirs == base && !(list && t.rewritten(k)) {
            of(Side::Ours)
        } else if list {
            let items = union(t, k, whole).ok_or_else(unclear)?;
            if links_differ(t, k, whole) {
                out.differ.push(name(k));
            }
            let value = Some(Sem::Set(set(k, &items, whole).ok_or_else(unclear)?));
            // every entry removed, and one side removed the key itself: it is gone
            let gone = |s: Side| items.is_empty() && t.entry(s, k).is_none();
            match value {
                _ if gone(Side::Theirs) => (Pick::Theirs, value),
                _ if gone(Side::Ours) => (Pick::Ours, value),
                v if v == theirs => of(Side::Theirs),
                // (the server's lines were edited without another value: its comments stay, so the list is written from both)
                v if v == ours && !t.rewritten(k) => of(Side::Ours),
                v => (Pick::Built(items), v),
            }
        } else if theirs.is_none() {
            // removed on one side and changed on the other: the changed value
            of(Side::Ours)
        } else if ours.is_none() {
            of(Side::Theirs)
        } else if matches!(ours, Some(Sem::Nested(_))) || matches!(theirs, Some(Sem::Nested(_))) {
            return Err(unclear());
        } else {
            if let (Some(ours), Some(theirs)) = (one_line(t.entry(Side::Ours, k)), one_line(t.entry(Side::Theirs, k))) {
                out.values.push(Differ { key: name(k), ours, theirs });
            }
            out.differ.push(name(k));
            of(Side::Theirs)
        };
        out.picks.insert(k.clone(), picked);
    }
    Ok(out)
}

/// The side with the value a stamp takes: the earliest `created`, the latest of the others; `None`: not both are dates that compare.
fn by_date(key: &str, ours: Option<&Sem>, theirs: Option<&Sem>) -> Option<Side> {
    let (Some(Sem::One(o)), Some(Sem::One(t))) = (ours, theirs) else { return None };
    let ours_later = after(o, t)?;
    Some(if ours_later != (key == "created") && date(o)?.0 != date(t)?.0 { Side::Ours } else { Side::Theirs })
}

/// `line` with the line end `eol`.
fn ended(out: &mut String, line: &str, eol: &str) {
    out.push_str(bare(line));
    out.push_str(eol);
}

/// The lines of a list made of the entries of both sides, in the form the server's note writes it (ours when theirs has none).
fn built(out: &mut String, t: &Three, key: &str, items: &[Item], eol: &str) -> Option<()> {
    let has_list = |e: &&Entry| matches!(&e.value, Value::Many(l) if !l.items.is_empty());
    let theirs = t.entry(Side::Theirs, key);
    let template = theirs.filter(has_list).or_else(|| t.entry(Side::Ours, key).filter(has_list)).or(theirs).or_else(|| t.entry(Side::Ours, key))?;
    let (flow, indent) = match &template.value {
        Value::Many(l) => (l.flow, l.indent),
        _ => (false, "  "),
    };
    let token = |i: &Item| cut_yaml_comment(i.raw).trim().to_string();
    if flow || items.is_empty() {
        if items.iter().any(|i| !i.fields.is_empty()) {
            return None;
        }
        let tokens = items.iter().map(token).collect::<Vec<_>>().join(", ");
        let head = bare(template.head);
        let code = cut_yaml_comment(head);
        match (flow, code.find('['), code.rfind(']')) {
            (true, Some(a), Some(b)) => ended(out, &format!("{}{tokens}{}", &head[..=a], &head[b..]), eol),
            _ => ended(out, &format!("{}: []", template.name), eol),
        }
        return Some(());
    }
    if front::inline(template.head).is_empty() {
        ended(out, template.head, eol);
    } else {
        ended(out, &format!("{}:", template.name), eol);
    }
    let all_theirs = theirs.map(|e| match &e.value {
        Value::Many(l) => (l.items.clone(), l.foot.clone()),
        _ => (vec![], vec![]),
    });
    for item in items {
        item.lead.iter().for_each(|l| ended(out, l, eol));
        match item.lines.first() {
            Some(first) => {
                let own = first.len() - first.trim_start_matches(' ').len();
                for line in &item.lines {
                    ended(out, &format!("{indent}{}", line.get(own..).unwrap_or(line.trim_start())), eol);
                }
            }
            None => ended(out, &format!("{indent}- {}", item.raw), eol),
        }
    }
    // the comments of the server's entries that are gone stay
    if let Some((old, foot)) = all_theirs {
        let kept: Vec<&str> = items.iter().flat_map(|i| i.lead.iter().copied()).collect();
        old.iter().flat_map(|i| i.lead.iter()).filter(|l| !kept.iter().any(|k| std::ptr::eq(*k, **l))).for_each(|l| ended(out, l, eol));
        foot.iter().for_each(|l| ended(out, l, eol));
    }
    Some(())
}

/// The front matter of the merged note, with the server's lines for everything that does not change (SYNC-135).
fn render(t: &Three, plan: &Plan) -> Option<String> {
    let eol = if t.theirs.open.ends_with("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::from(t.theirs.open);
    out.extend(t.theirs.prelude.iter().copied());
    let write = |out: &mut String, key: &str, pick: &Pick| -> Option<()> {
        match pick {
            Pick::Theirs => {
                if let Some(e) = t.entry(Side::Theirs, key) {
                    out.push_str(e.head);
                    out.extend(e.rest.iter().copied());
                }
            }
            Pick::Ours => {
                if let Some(e) = t.entry(Side::Ours, key) {
                    std::iter::once(&e.head).chain(&e.rest).for_each(|l| ended(out, l, eol));
                }
            }
            Pick::Built(items) => built(out, t, key, items, eol)?,
        }
        Some(())
    };
    for e in &t.theirs.entries {
        write(&mut out, &e.key, &plan.picks.get(&e.key)?.0)?;
        out.extend(e.tail.iter().copied());
    }
    // new keys at the end of the front matter
    for e in &t.ours.entries {
        if t.entry(Side::Theirs, &e.key).is_none() {
            write(&mut out, &e.key, &plan.picks.get(&e.key)?.0)?;
        }
    }
    out.push_str(t.theirs.close);
    Some(out)
}

/// Read the written front matter again: it must hold exactly the computed values (SYNC-135).
fn holds(t: &Three, plan: &Plan, text: &str) -> bool {
    let Ok(Some(read)) = front::parse(text) else { return false };
    let as_wanted = plan.picks.iter().all(|(k, (_, want))| {
        let (list, whole) = (t.is_list(k), whole_paths(t, k));
        let entry = read.entries.iter().find(|e| e.key == *k);
        // (a list that is gone is the empty one)
        sem(k, list, whole, entry).as_ref() == Some(want)
    });
    as_wanted && read.entries.iter().all(|e| plan.picks.contains_key(&e.key))
}

/// The line ends of `text`: `Some(true)` all `\r\n`, `Some(false)` all `\n`, `None` both.
fn line_ends(text: &str) -> Option<bool> {
    let all = text.matches('\n').count();
    let crlf = text.matches("\r\n").count();
    (crlf == 0 || crlf == all).then_some(crlf > 0)
}

/// The text below the properties, merged by lines as git does (SYNC-136), with the server's line ends; `None`: both changed the same place.
fn body(base: &str, ours: &str, theirs: &str) -> Option<String> {
    use crate::own::canon::{unix, with_ends};
    let (b, o, t) = (unix(base), unix(ours), unix(theirs));
    if o == t || o == b {
        return Some(theirs.to_string());
    }
    let crlf = line_ends(theirs)?;
    if t == b {
        return Some(with_ends(&o, crlf));
    }
    fn lines(s: &str) -> Vec<&str> {
        s.split('\n').collect()
    }
    let merged = crate::own::merge::merge3(&lines(&b), &lines(&o), &lines(&t))?.join("\n");
    Some(if merged == t { theirs.to_string() } else { with_ends(&merged, crlf) })
}

/// What the forced fault of the tests does to the written front matter.
#[cfg(test)]
pub(super) type Breaker = fn(String) -> String;

#[cfg(test)]
thread_local! {
    /// The forced fault of the test of SYNC-135: what the written front matter is changed into before it is read again.
    pub(super) static FAULT: std::cell::Cell<Option<Breaker>> = const { std::cell::Cell::new(None) };
}

/// The comments of a front matter, with how often each is there.
fn comments(front: &str) -> BTreeMap<&str, usize> {
    let mut out = BTreeMap::new();
    for line in front.lines() {
        let code = cut_yaml_comment(line);
        if code.len() < line.len() {
            *out.entry(line[code.len()..].trim()).or_insert(0) += 1;
        }
    }
    out
}

/// Whether a comment that `side` wrote since the common version is not in the merged note.
fn comment_lost(base: &str, side: &str, merged: &str) -> bool {
    let (base, merged) = (comments(base), comments(merged));
    comments(side).into_iter().any(|(c, n)| {
        let had = base.get(c).copied().unwrap_or(0);
        n > had && merged.get(c).copied().unwrap_or(0) < n
    })
}

/// Merge a conflicted note from its common version, ours and theirs (SYNC-130).
pub(super) fn merge(base: &[u8], ours: &[u8], theirs: &[u8]) -> Outcome {
    let read = |bytes: &[u8]| crate::vault::decode_note(bytes.to_vec()).ok();
    let (Some((b, fb)), Some((o, fo)), Some((t, ft))) = (read(base), read(ours), read(theirs)) else { return Outcome::Other };
    if [&b, &o, &t].iter().any(|x| front_matter_lines(x) == 0) {
        return Outcome::Other;
    }
    let refused = |differ: Vec<String>| Outcome::Refused { differ };
    // a group on one device and a person on the other: no guess
    if is_group(&b) != is_group(&o) || is_group(&o) != is_group(&t) {
        return refused(vec!["type".to_string()]);
    }
    if fb != fo || fo != ft {
        return refused(vec![]);
    }
    let (Ok(Some(bf)), Ok(Some(of)), Ok(Some(tf))) = (front::parse(&b), front::parse(&o), front::parse(&t)) else { return refused(vec![]) };
    let three = Three { base: bf, ours: of, theirs: tf };
    let plan = match plan(&three) {
        Ok(plan) => plan,
        Err(differ) => return refused(differ),
    };
    let Some(text) = render(&three, &plan) else { return refused(vec![]) };
    #[cfg(test)]
    let text = FAULT.get().map_or(text.clone(), |f| f(text));
    if !holds(&three, &plan, &text) {
        return refused(vec![]);
    }
    // a comment the server's note got is never taken out of it; one of ours that the merged note has no place for is kept in the copy
    let head = |x: &'_ str| crate::markdown::front_matter_head(x).to_string();
    let (base_head, our_head, their_head, new_head) = (head(&b), head(&o), head(&t), head(&text));
    if comment_lost(&base_head, &their_head, &new_head) {
        return refused(vec![]);
    }
    let mut differ = plan.differ.clone();
    if comment_lost(&base_head, &our_head, &new_head) {
        differ.push("comments".to_string());
    }
    // only when every difference is a value that a waiting file can hold is there nothing else to keep
    let values = (plan.values.len() == differ.len()).then_some(plan.values);
    let Some(below) = body(three.base.body, three.ours.body, three.theirs.body) else { return refused(vec![]) };
    match crate::vault::encode_note(&(text + below.as_str()), ft) {
        Ok(bytes) => Outcome::Merged { bytes: bytes.into_owned(), differ, values },
        Err(_) => refused(vec![]),
    }
}

/// Whether the text of the front matter of `side` differs from the common version's (line ends aside): what the check of a clean merge asks (SYNC-137).
pub(super) fn properties_changed(base: &[u8], side: &[u8]) -> bool {
    let front = |bytes: &[u8]| crate::vault::decode_note(bytes.to_vec()).ok().map(|(text, _)| crate::markdown::front_matter_head(&crate::own::canon::unix(&text)).to_string());
    front(base) != front(side)
}

/// Whether the note's front matter can be read for certain (no duplicate key): the only check of a clean merge with more than one common version (SYNC-137).
pub(super) fn reads_clearly(bytes: &[u8]) -> bool {
    crate::vault::decode_note(bytes.to_vec()).is_ok_and(|(text, _)| matches!(front::parse(&text), Ok(Some(_))))
}

/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] =
    &[Property::new("identities", || tr("property-identities")), Property::new("emails", || tr("property-emails")).private(), Property::new("links", || tr("property-links")), Property::new("synced", || tr("property-synced")).hidden()];
