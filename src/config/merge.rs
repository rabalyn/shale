//! The three-way merge of the settings file for the lists whose entries have an identity (CFG-095, #1534).
//!
//! `vault_state::merge_value` treats a list as one value (CFG-094 depends on that, and it stays so). For `config.toml` that would drop a calendar that was added in the window
//! when another program changed another calendar. So here the lists of [`LISTS`] are merged entry by entry, and everything else goes to `merge_value`.
//!
//! Every list of objects of `Config` has a decision: it is in [`LISTS`] (entries with an identity), or in [`ONE_VALUE`] (one value, and why), or it is inside an entry of
//! [`LISTS`] (the entry is one whole value). `config/text.rs::cfg_095_every_list_of_objects_has_a_decision` fails for a list of the sample that has none.

use serde_json::{Map, Value};
use std::collections::HashMap;

/// A list of the settings file whose entries are told apart by fields.
pub(super) struct Listed {
    /// The key of the list in the file, tables separated by dots (`focus_timer.presets`).
    pub path: &'static str,
    /// The fields (strings) that make the identity of an entry; none: the entries are strings and each is its own identity.
    pub key: &'static [&'static str],
    /// The fields that name an entry for the person, the first that holds text; the identity when none does.
    pub name: &'static [&'static str],
}

/// The lists that are merged entry by entry, with what identifies an entry.
pub(super) const LISTS: &[Listed] = &[
    // the folder is what a known vault is (the name is the person's label for it)
    Listed { path: "vaults", key: &["path"], name: &["name"] },
    Listed { path: "calendars", key: &["id"], name: &["name"] },
    Listed { path: "logins", key: &["id"], name: &["name"] },
    Listed { path: "mail_accounts", key: &["id"], name: &["name"] },
    // an account of a social network is its server and its handle, the id is made from them
    Listed { path: "social_accounts", key: &["server", "handle"], name: &["display_name", "handle"] },
    Listed { path: "chat_accounts", key: &["id"], name: &["display_name", "user_id"] },
    // links name a library (`@Videos/...`)
    Listed { path: "media_libraries", key: &["name"], name: &["name"] },
    Listed { path: "note_type_colours", key: &["id"], name: &["id"] },
    Listed { path: "focus_timer.presets", key: &["name"], name: &["name"] },
    // sets of ids: the text is the identity
    Listed { path: "enabled_addons", key: &[], name: &[] },
    Listed { path: "addons_move_yes", key: &[], name: &[] },
    // one remembered list for each add-on
    Listed { path: "shared_lists_side", key: &["addon"], name: &["addon"] },
];

/// The lists of objects that are one value, and why: they have no identity (the order and the position are what they mean).
#[cfg(test)]
pub(super) const ONE_VALUE: &[(&str, &str)] = &[("sidebars.right", "the views of the right sidebar are told apart by their position (top to bottom), not by a name")];

/// The place of an entry: its identity and which of the entries with that identity it is (a hand-edited file may hold two alike).
type Slot = (String, usize);

/// The list at `path` of `v`: `Ok(None)` when it is not there, `Err` when a table on the way is not a table.
fn lookup<'a>(v: &'a Value, path: &str) -> Result<Option<&'a Value>, ()> {
    let mut cur = v;
    for part in path.split('.') {
        match cur {
            Value::Object(m) => match m.get(part) {
                Some(next) => cur = next,
                None => return Ok(None),
            },
            _ => return Err(()),
        }
    }
    Ok(Some(cur))
}

/// Remove the list at `path` of `v`, and tell whether it was there.
fn take(v: &mut Value, path: &str) -> bool {
    fn at(v: &mut Value, parts: &[&str]) -> bool {
        match (v, parts) {
            (Value::Object(m), [leaf]) => m.remove(*leaf).is_some(),
            (Value::Object(m), [first, rest @ ..]) => m.get_mut(*first).is_some_and(|next| at(next, rest)),
            _ => false,
        }
    }
    at(v, &path.split('.').collect::<Vec<_>>())
}

/// Put `list` at `path` of `v`, making the tables on the way.
fn put(v: &mut Value, path: &str, list: Value) {
    fn at(v: &mut Value, parts: &[&str], list: Value) {
        let Value::Object(m) = v else { return };
        match parts {
            [leaf] => {
                m.insert((*leaf).to_string(), list);
            }
            [first, rest @ ..] => at(m.entry((*first).to_string()).or_insert_with(|| Value::Object(Map::new())), rest, list),
            [] => {}
        }
    }
    at(v, &path.split('.').collect::<Vec<_>>(), list);
}

fn identity(l: &Listed, entry: &Value) -> Option<String> {
    if l.key.is_empty() {
        return entry.as_str().map(str::to_string);
    }
    let o = entry.as_object()?;
    let parts: Option<Vec<&str>> = l.key.iter().map(|k| o.get(*k).and_then(Value::as_str)).collect();
    Some(parts?.join("\u{1f}"))
}

/// What names an entry for the person.
fn name_of(l: &Listed, entry: &Value) -> String {
    let text = |k: &&str| entry.get(*k).and_then(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_string);
    l.name.iter().find_map(text).or_else(|| identity(l, entry).map(|i| i.replace('\u{1f}', " "))).unwrap_or_default()
}

/// The entries of a list in their order, each with its slot. `None` when the list is not of the shape the table says (not a list, or an entry without its identity): the
/// list is then one value.
fn entries(l: &Listed, list: Option<&Value>) -> Option<Vec<(Slot, Value)>> {
    let Some(list) = list else { return Some(Vec::new()) };
    let mut seen: HashMap<String, usize> = HashMap::new();
    list.as_array()?
        .iter()
        .map(|e| {
            let id = identity(l, e)?;
            let n = seen.entry(id.clone()).or_insert(0);
            *n += 1;
            Some(((id, *n - 1), e.clone()))
        })
        .collect()
}

/// What becomes of one entry, and whether the person is told about it: `b` the entry as loaded, `m` as in memory, `f` as in the file.
fn resolve<'a>(b: Option<&'a Value>, m: Option<&'a Value>, f: Option<&'a Value>) -> (Option<&'a Value>, bool) {
    if m == f {
        return (m, false);
    }
    // changed, added or removed on one side only: that side's
    if b == m {
        return (f, false);
    }
    if b == f {
        return (m, false);
    }
    // both sides differ from the base and from each other: the file's, unless the file removed it and it was changed here
    match f {
        Some(f) => (Some(f), true),
        None => (m, true),
    }
}

/// The merge of one list. A list that is unchanged on one side is the other side's, with its order (the known vaults have the one opened last first). Changed on both sides: the
/// file's order, then the entries that only memory has, in memory's order.
fn merge_list(l: &Listed, base: &[(Slot, Value)], memory: &[(Slot, Value)], file: &[(Slot, Value)], told: &mut Vec<String>) -> Value {
    if file == base || memory == base {
        let changed = if file == base { memory } else { file };
        return Value::Array(changed.iter().map(|(_, v)| v.clone()).collect());
    }
    let by = |list: &[(Slot, Value)]| list.iter().map(|(s, v)| (s.clone(), v.clone())).collect::<HashMap<Slot, Value>>();
    let (b, m, f) = (by(base), by(memory), by(file));
    let order = file.iter().map(|(s, _)| s).chain(memory.iter().map(|(s, _)| s).filter(|s| !f.contains_key(*s)));
    let mut out = Vec::new();
    for slot in order {
        let (kept, named) = resolve(b.get(slot), m.get(slot), f.get(slot));
        if let Some(kept) = kept {
            if named {
                told.push(format!("{}: {}", l.path, name_of(l, kept)));
            }
            out.push(kept.clone());
        }
    }
    Value::Array(out)
}

/// The three-way merge of the settings as JSON, the sides `base` (as loaded), `file` and `memory`. A list of [`LISTS`] is merged entry by entry; everything else by
/// `vault_state::merge_value`, where a value changed on both sides is the file's. The names of what the file won are added to `told`. `None` when a side is no table.
pub(super) fn merge(base: &Value, file: &Value, memory: &Value, told: &mut Vec<String>) -> Option<Value> {
    let (mut b, mut f, mut m) = (base.clone(), file.clone(), memory.clone());
    let mut merged = Vec::new();
    for l in LISTS {
        let at = |v: &Value| lookup(v, l.path).ok().and_then(|x| entries(l, x));
        let (Some(eb), Some(ef), Some(em)) = (at(&b), at(&f), at(&m)) else { continue };
        let present = [take(&mut b, l.path), take(&mut f, l.path), take(&mut m, l.path)];
        let list = merge_list(l, &eb, &em, &ef, told);
        if present.contains(&true) || list.as_array().is_some_and(|a| !a.is_empty()) {
            merged.push((l.path, list));
        }
    }
    let mut out = crate::vault_state::merge_value("", Some(&b), Some(&f), Some(&m), told)?;
    for (path, list) in merged {
        put(&mut out, path, list);
    }
    Some(out)
}

/// The names of the entries of the list at `path` that are changed in `ours` since `base` and that `now` does not hold as they are, for the text that is kept when the program
/// ends; also an entry that was removed here and is still in `now`. `false` when `path` is no list of [`LISTS`] or has not the shape: the caller names the list.
pub(super) fn unsaved(path: &str, base: Option<&Value>, ours: Option<&Value>, now: Option<&Value>, names: &mut Vec<String>) -> bool {
    let Some(l) = LISTS.iter().find(|l| l.path == path) else { return false };
    let (Some(b), Some(o), Some(n)) = (entries(l, base), entries(l, ours), entries(l, now)) else { return false };
    let by = |list: &[(Slot, Value)]| list.iter().map(|(s, v)| (s.clone(), v.clone())).collect::<HashMap<Slot, Value>>();
    let (in_base, in_file, mine) = (by(&b), by(&n), by(&o));
    for (slot, e) in &o {
        if in_base.get(slot) != Some(e) && in_file.get(slot) != Some(e) {
            names.push(format!("{path}: {}", name_of(l, e)));
        }
    }
    for (slot, e) in b.iter().filter(|(s, _)| !mine.contains_key(s)) {
        if in_file.contains_key(slot) {
            names.push(format!("{path}: {}", name_of(l, e)));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cal(id: &str, name: &str) -> Value {
        json!({"id": id, "name": name})
    }

    /// Merge the lists `b`, `m` (memory) and `f` (the file) at `key`; what comes out, and what is told.
    fn run(key: &str, b: Value, m: Value, f: Value) -> (Value, Vec<String>) {
        let wrap = |v: &Value| json!({ key: v });
        let mut told = Vec::new();
        let out = merge(&wrap(&b), &wrap(&f), &wrap(&m), &mut told).unwrap();
        (out[key].clone(), told)
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_every_rule_of_the_merge_of_the_entries_of_a_list_holds() {
        let (a, a1, a2) = (cal("a", "A"), cal("a", "A here"), cal("a", "A file"));
        let none = json!([]);
        // base, memory, file, what comes out, what is told
        let cases = [
            ("added here", none.clone(), json!([a]), none.clone(), json!([a]), vec![]),
            ("added in the file", none.clone(), none.clone(), json!([a]), json!([a]), vec![]),
            ("added on both sides alike", none.clone(), json!([a]), json!([a]), json!([a]), vec![]),
            ("added on both sides, different", none.clone(), json!([a1]), json!([a2]), json!([a2]), vec!["calendars: A file"]),
            ("changed here only", json!([a]), json!([a1]), json!([a]), json!([a1]), vec![]),
            ("changed in the file only", json!([a]), json!([a]), json!([a2]), json!([a2]), vec![]),
            ("removed here, unchanged in the file", json!([a]), none.clone(), json!([a]), none.clone(), vec![]),
            ("removed in the file, unchanged here", json!([a]), json!([a]), none.clone(), none.clone(), vec![]),
            ("changed on both sides to different values", json!([a]), json!([a1]), json!([a2]), json!([a2]), vec!["calendars: A file"]),
            ("removed here, changed in the file", json!([a]), none.clone(), json!([a2]), json!([a2]), vec!["calendars: A file"]),
            ("changed here, removed in the file", json!([a]), json!([a1]), none.clone(), json!([a1]), vec!["calendars: A here"]),
        ];
        for (what, b, m, f, want, told) in cases {
            // the break: in `resolve` delete the line `if b == m {` and its `return (f, false);` (a change of the file only is not taken: "changed in the file only" fails)
            let (got, said) = run("calendars", b, m, f);
            assert_eq!((got, said), (want, told.into_iter().map(String::from).collect::<Vec<_>>()), "{what}");
        }
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_the_file_s_order_comes_first_then_the_entries_only_memory_has_in_their_order() {
        let (a, b, c, d) = (cal("a", "A"), cal("b", "B"), cal("c", "C"), cal("d", "D"));
        // the break: in `merge_list` chain the entries of `file` after those of `memory` in `order`
        let (got, said) = run("calendars", json!([]), json!([a, c, d]), json!([b, a]));
        assert_eq!((got, said), (json!([b, a, c, d]), vec![]));
    }

    // spec: CFG-095, VAULT-029
    #[test]
    fn cfg_095_a_list_that_only_one_side_put_in_another_order_has_that_order() {
        let (a, b) = (json!({"name": "A", "path": "a"}), json!({"name": "B", "path": "b"}));
        // the break: in `merge_list` delete the return for a list that is unchanged on one side (the vault opened last is not the first any more)
        assert_eq!(run("vaults", json!([a, b]), json!([b, a]), json!([a, b])), (json!([b, a]), vec![]));
        assert_eq!(run("vaults", json!([a, b]), json!([a, b]), json!([b, a])), (json!([b, a]), vec![]));
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_two_entries_with_one_identity_are_told_apart_by_their_number_and_none_is_dropped() {
        let (one, two, two_here) = (json!({"id": "a", "name": "one"}), json!({"id": "a", "name": "two"}), json!({"id": "a", "name": "two here"}));
        // the break: in `entries` give every entry the occurrence number 0 (the second entry of an identity replaces the first)
        let (got, said) = run("calendars", json!([one, two]), json!([one, two_here]), json!([one, two]));
        assert_eq!((got, said), (json!([one, two_here]), vec![]));
        let (got, _) = run("calendars", json!([]), json!([]), json!([one, two]));
        assert_eq!(got, json!([one, two]));
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_a_list_without_an_identity_is_one_value_and_named() {
        // an entry that is not of the expected shape (no id) makes the list one value
        let (got, said) = run("calendars", json!([{"name": "x"}]), json!([{"name": "y"}]), json!([{"name": "z"}]));
        // the break: in `identity` answer `Some(String::new())` for an entry without the field (the list is merged entry by entry)
        assert_eq!((got, said), (json!([{"name": "z"}]), vec!["calendars".to_string()]));
        // a list that is in no table is one value, whatever it holds
        let (got, said) = run("sidebars", json!({"right": [{"icons": ["a"]}]}), json!({"right": [{"icons": ["b"]}]}), json!({"right": [{"icons": ["c"]}]}));
        assert_eq!((got, said), (json!({"right": [{"icons": ["c"]}]}), vec!["sidebars.right".to_string()]));
        // a name that is empty is told by the identity
        let (_, said) = run("calendars", json!([cal("a", "x")]), json!([cal("a", "")]), json!([cal("a", " ")]));
        assert_eq!(said, vec!["calendars: a".to_string()]);
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_a_set_of_ids_is_merged_by_the_text_and_an_account_by_its_server_and_handle() {
        // the break: in `identity` return the entry as text for every list (an object has no text: the list becomes one value)
        let (got, said) = run("enabled_addons", json!(["a"]), json!(["a", "b"]), json!(["a", "c"]));
        assert_eq!((got, said), (json!(["a", "c", "b"]), vec![]));
        let acc = |server: &str, handle: &str, name: &str| json!({"id": "x", "server": server, "handle": handle, "display_name": name});
        let (got, said) = run("social_accounts", json!([]), json!([acc("https://s", "ada", "Ada")]), json!([acc("https://s", "bob", "Bob")]));
        assert_eq!((got, said), (json!([acc("https://s", "bob", "Bob"), acc("https://s", "ada", "Ada")]), vec![]));
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_the_other_settings_are_merged_as_before_and_a_table_inside_a_table_has_its_list_merged_too() {
        let mut told = Vec::new();
        let (b, m, f) = (
            json!({"toolbar_size": 1, "focus_timer": {"presets": [{"name": "p"}]}}),
            json!({"toolbar_size": 2, "focus_timer": {"presets": [{"name": "p"}, {"name": "mine"}]}}),
            json!({"toolbar_size": 3, "focus_timer": {"presets": [{"name": "p"}, {"name": "theirs"}]}}),
        );
        // the break: in `merge` skip the `put(&mut out, path, list)` for the lists
        let out = merge(&b, &f, &m, &mut told).unwrap();
        assert_eq!(out["toolbar_size"], 3);
        assert_eq!(told, vec!["toolbar_size".to_string()]);
        assert_eq!(out["focus_timer"]["presets"], json!([{"name": "p"}, {"name": "theirs"}, {"name": "mine"}]));
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_the_unsaved_entries_are_named_by_entry_and_an_entry_that_the_file_has_is_not() {
        let (a, b, a1) = (cal("a", "A"), cal("b", "B"), cal("a", "A here"));
        let name = |base: Value, ours: Value, now: Value| {
            let mut names = Vec::new();
            assert!(unsaved("calendars", Some(&base), Some(&ours), Some(&now), &mut names));
            names
        };
        // our change is in the file, which has other entries as well: nothing is named
        assert!(name(json!([a]), json!([a1]), json!([b, a1])).is_empty());
        // the file does not have it, or has another version
        assert_eq!(name(json!([a]), json!([a1]), json!([b, a])), vec!["calendars: A here".to_string()]);
        assert_eq!(name(json!([]), json!([b]), json!([a])), vec!["calendars: B".to_string()]);
        // removed here and still in the file
        // the break: in `unsaved` delete the loop over the entries of the base that memory does not have
        assert_eq!(name(json!([a, b]), json!([a]), json!([a, b])), vec!["calendars: B".to_string()]);
        // removed here and in the file: nothing
        assert!(name(json!([a, b]), json!([a]), json!([a])).is_empty());
        // not a list of the table: the caller names the list
        assert!(!unsaved("sidebars.right", None, None, None, &mut Vec::new()));
    }
}
