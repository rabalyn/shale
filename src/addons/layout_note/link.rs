//! Links between the notes of an add-on's families (EXT-113) and the links that go with a retired note (EXT-117).
//!
//! An add-on never sees a path: it names a note of a family by the values of its identity keys ([`NoteLink`]) and the host decides, at
//! the time it **writes** the note that holds the reference, whether it is a link. Exactly one note of the family with those identity
//! values: `[[<vault path without .md>|<label>]]`; none, or two or more: the label as text, because a link to the wrong note is worse than
//! text. The host keeps no list of links to repair: a note that is not proposed again is not touched.

use super::find::Index;
use super::safe;
use super::scalar::identity_text;
use shale_source_protocol::{KeyValue, LayoutKey, LayoutProposal, NoteLayout, NoteLink};
use std::path::Path;

/// The identity values a link names, in the order of the identity keys of `layout`; `None` when the link names no value for one of them.
pub fn identity(layout: &NoteLayout, link: &NoteLink) -> Option<Vec<String>> {
    layout.identity_keys.iter().map(|k| link.keys.iter().find(|x| &x.key == k).and_then(|x| identity_text(&x.value))).collect()
}

/// Whether the keys of a link are exactly the identity keys of the family, in its order (EXT-113: `keys` holds **all** of them).
pub fn names_the_identity(layout: &NoteLayout, link: &NoteLink) -> bool {
    link.keys.len() == layout.identity_keys.len() && link.keys.iter().zip(&layout.identity_keys).all(|(k, i)| &k.key == i) && identity(layout, link).is_some()
}

/// The vault path of the note without its `.md`, with `/`, as a link writes it.
pub fn path_of(root: &Path, note: &Path) -> String {
    let rel = note.strip_prefix(root).unwrap_or(note);
    crate::vault::rel_to_string(&rel.with_extension(""))
}

/// The vault path (without `.md`) of the one note of the family that `link` names, looked up in `index` (the family's notes as they are
/// now, those written earlier in the batch included); none for no note and for two or more.
pub fn target(root: &Path, layout: &NoteLayout, index: &Index, link: &NoteLink) -> Option<String> {
    index.only(&identity(layout, link)?).map(|note| path_of(root, note))
}

/// The text a link is written as: `[[<path>|<label>]]` when `found` names the note, else the label as text. A label that says nothing is
/// `None`: the key is left out (ZAM-050).
pub fn text(link: &NoteLink, found: Option<&str>) -> Option<String> {
    match found {
        Some(path) => {
            let label = safe::link_label(&link.label);
            (!label.is_empty()).then(|| format!("[[{path}|{label}]]"))
        }
        None => Some(safe::label(&link.label)).filter(|l| !l.is_empty()),
    }
}

/// Whether any value of the keys of a proposal is a link.
pub fn has_links(p: &LayoutProposal) -> bool {
    p.keys.iter().chain(&p.late_keys).any(|k| matches!(k.value, KeyValue::Link(_) | KeyValue::Links(_)))
}

/// Every link of a proposal's keys, in order.
pub fn links(p: &LayoutProposal) -> Vec<&NoteLink> {
    p.keys
        .iter()
        .chain(&p.late_keys)
        .flat_map(|k| match &k.value {
            KeyValue::Link(l) => vec![l],
            KeyValue::Links(l) => l.iter().collect(),
            _ => vec![],
        })
        .collect()
}

/// The proposal with each link turned into the text it is written as: a `link` into a `text` value (an empty one is left out by the scalar
/// rule), a `links` into a `list` of the entries that say something. `found` answers, for a link that names a family, the vault path of its
/// note (without `.md`) when there is exactly one.
pub fn resolve(p: &LayoutProposal, found: &mut dyn FnMut(&NoteLink) -> Option<String>) -> LayoutProposal {
    let mut one = |k: &LayoutKey| match &k.value {
        KeyValue::Link(l) => LayoutKey { key: k.key.clone(), value: KeyValue::Text(text(l, found(l).as_deref()).unwrap_or_default()) },
        KeyValue::Links(list) => LayoutKey { key: k.key.clone(), value: KeyValue::List(list.iter().filter_map(|l| text(l, found(l).as_deref())).collect()) },
        _ => k.clone(),
    };
    let (keys, late_keys) = (p.keys.iter().map(&mut one).collect(), p.late_keys.iter().map(&mut one).collect());
    LayoutProposal { keys, late_keys, ..p.clone() }
}

// ---------------------------------------------------------------- retired notes (EXT-117)

/// `text` with every wiki link whose target lies in one of `folders` (vault-relative, with `/`, no trailing slash) turned into its label
/// (`[[<path>|<name>]]` into `<name>`; a link with no label into the file's name): the links the host wrote to notes of the add-on's families
/// hold a vault path the add-on never knew, which can hold a name (EXT-117). A link to any other note, an embed (`![[...]]`) and a link to a
/// file below a `data/` folder (ZAM-120's) stay as they are.
pub fn unlink(text: &str, folders: &[String]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("[[") {
        let after = &rest[at + 2..];
        let Some(end) = after.find("]]") else { break };
        let inner = &after[..end];
        let (target, label) = inner.split_once('|').map_or((inner, None), |(t, l)| (t, Some(l)));
        let path = target.split('#').next().unwrap_or("").trim();
        let embed = rest[..at].ends_with('!');
        if !embed && !path.contains("/data/") && folders.iter().any(|f| path.strip_prefix(f.as_str()).is_some_and(|r| r.starts_with('/'))) {
            out.push_str(&rest[..at]);
            let name = path.rsplit('/').next().unwrap_or(path);
            out.push_str(label.map(str::trim).filter(|l| !l.is_empty()).unwrap_or_else(|| name.strip_suffix(".md").unwrap_or(name)));
        } else {
            out.push_str(&rest[..at + 2 + end + 2]);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::{contact_layout, zammad_layout};

    fn contact_note(root: &Path, dir: &str, name: &str, account: &str, user: &str) -> std::path::PathBuf {
        let path = root.join(dir).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("---\ntype: zammad-contact\nzammad-account: {account}\nzammad-user-id: {user}\n---\n# {name}\n")).unwrap();
        path
    }

    fn link(label: &str, account: &str, user: &str) -> NoteLink {
        NoteLink {
            label: label.into(),
            family: Some("contact".into()),
            keys: vec![LayoutKey { key: "zammad-account".into(), value: KeyValue::Text(account.into()) }, LayoutKey { key: "zammad-user-id".into(), value: KeyValue::Text(user.into()) }],
        }
    }

    // spec: EXT-113, ZAM-056
    #[test]
    fn ext_113_exactly_one_note_is_a_link_with_the_path_without_md_and_the_label_none_or_two_is_the_label_as_text() {
        let dir = test_dir::TestDir::new("ext-113-link");
        let layout = contact_layout();
        contact_note(&dir, "addons/Zammad-Kontakte/2026/12", "Julia Agent.md", "acme", "42");
        contact_note(&dir, "addons/Zammad-Kontakte/2026/12", "Twin.md", "acme", "7");
        contact_note(&dir, "addons/Zammad-Kontakte/Archive", "Twin copy.md", "acme", "7");
        let index = Index::scan(&dir.join("addons/Zammad-Kontakte"), &layout, &[]);
        let one = link("Julia Agent", "acme", "42");
        let found = target(&dir, &layout, &index, &one);
        assert_eq!(found.as_deref(), Some("addons/Zammad-Kontakte/2026/12/Julia Agent"), "the vault path with /, no .md");
        assert_eq!(text(&one, found.as_deref()).as_deref(), Some("[[addons/Zammad-Kontakte/2026/12/Julia Agent|Julia Agent]]"));
        assert_eq!(target(&dir, &layout, &index, &link("Nobody", "acme", "99")), None, "no note: the label");
        assert_eq!(target(&dir, &layout, &index, &link("Twin", "acme", "7")), None, "two notes: the label, a link to the wrong note is worse than text");
        assert_eq!(text(&link("Twin", "acme", "7"), None).as_deref(), Some("Twin"));
        // the account is part of the identity
        assert_eq!(target(&dir, &layout, &index, &link("Julia", "other", "42")), None);
        // a link that names no family is text; an empty label is a key to leave out
        let plain = NoteLink { label: "Robot  Name".into(), family: None, keys: vec![] };
        assert_eq!(text(&plain, None).as_deref(), Some("Robot Name"));
        assert_eq!(text(&link("  ", "acme", "42"), found.as_deref()), None);
        assert_eq!(text(&plain_empty(), None), None);
        // a proposal's links are made text, `links` a list of the ones that say something
        let p = LayoutProposal {
            keys: vec![
                LayoutKey { key: "customer".into(), value: KeyValue::Link(one.clone()) },
                LayoutKey { key: "owner".into(), value: KeyValue::Link(plain_empty()) },
                LayoutKey { key: "people".into(), value: KeyValue::Links(vec![one, link("Nobody", "acme", "99"), plain_empty()]) },
                LayoutKey { key: "title".into(), value: KeyValue::Text("t".into()) },
            ],
            ..LayoutProposal::default()
        };
        assert!(has_links(&p));
        assert_eq!(links(&p).len(), 5);
        let out = resolve(&p, &mut |l| target(&dir, &layout, &index, l));
        assert_eq!(out.keys[0].value, KeyValue::Text("[[addons/Zammad-Kontakte/2026/12/Julia Agent|Julia Agent]]".into()));
        assert_eq!(out.keys[1].value, KeyValue::Text(String::new()), "an empty label says nothing and the key is left out by the scalar rule");
        assert_eq!(out.keys[2].value, KeyValue::List(vec!["[[addons/Zammad-Kontakte/2026/12/Julia Agent|Julia Agent]]".into(), "Nobody".into()]));
        assert_eq!(out.keys[3], p.keys[3]);
        assert!(!has_links(&out));
        out.validate_parts().unwrap();
    }

    fn plain_empty() -> NoteLink {
        NoteLink { label: " ".into(), family: None, keys: vec![] }
    }

    // spec: EXT-113, EXT-112
    #[test]
    fn ext_113_a_note_written_earlier_in_the_batch_is_found_and_one_that_appears_later_changes_no_note_written_before() {
        let dir = test_dir::TestDir::new("ext-113-batch");
        let layout = contact_layout();
        let folder = dir.join("addons/Zammad-Kontakte");
        let mut index = Index::scan(&folder, &layout, &[]);
        let l = link("Julia Agent", "acme", "42");
        assert_eq!(target(&dir, &layout, &index, &l), None);
        let before = resolve(&LayoutProposal { keys: vec![LayoutKey { key: "customer".into(), value: KeyValue::Link(l.clone()) }], ..Default::default() }, &mut |x| target(&dir, &layout, &index, x));
        // the contact is written, then the ticket that names it
        let note = contact_note(&dir, "addons/Zammad-Kontakte/2026/12", "Julia Agent.md", "acme", "42");
        index.insert(vec!["acme".into(), "42".into()], note);
        let after = resolve(&LayoutProposal { keys: vec![LayoutKey { key: "customer".into(), value: KeyValue::Link(l.clone()) }], ..Default::default() }, &mut |x| target(&dir, &layout, &index, x));
        assert_eq!(before.keys[0].value, KeyValue::Text("Julia Agent".into()), "what was resolved before stays the text it was: nothing repairs it later");
        assert_eq!(after.keys[0].value, KeyValue::Text("[[addons/Zammad-Kontakte/2026/12/Julia Agent|Julia Agent]]".into()));
        // inserting the note again does not make it two notes
        index.insert(vec!["acme".into(), "42".into()], dir.join("addons/Zammad-Kontakte/2026/12/Julia Agent.md"));
        assert!(target(&dir, &layout, &index, &l).is_some());
    }

    // spec: EXT-113
    #[test]
    fn ext_113_a_label_is_one_line_and_has_no_bracket_or_bar_inside_a_link() {
        let found = Some("addons/Zammad-Kontakte/Julia");
        let t = |label: &str| text(&NoteLink { label: label.into(), family: Some("contact".into()), keys: vec![] }, found);
        assert_eq!(t("Julia\r\nAgent").as_deref(), Some("[[addons/Zammad-Kontakte/Julia|Julia Agent]]"));
        assert_eq!(t("Ju]]lia | [[Agent").as_deref(), Some("[[addons/Zammad-Kontakte/Julia|Ju lia Agent]]"));
        assert_eq!(t("[]|"), None, "a label of nothing but those says nothing");
        assert_eq!(text(&NoteLink { label: "a [[b]] | c".into(), family: None, keys: vec![] }, None).as_deref(), Some("a [[b]] | c"), "as text it is one line, and the scalar rule quotes it");
    }

    // spec: EXT-113, EXT-114
    #[test]
    fn ext_113_a_family_of_another_add_on_is_refused() {
        // the identity of a link is checked against the family it names: the names and the order of its keys
        let (contact, ticket) = (contact_layout(), zammad_layout());
        let l = link("Julia", "acme", "42");
        assert!(names_the_identity(&contact, &l));
        assert!(!names_the_identity(&ticket, &l), "the keys of another family are not this family's identity");
        let mut swapped = l.clone();
        swapped.keys.reverse();
        assert!(!names_the_identity(&contact, &swapped), "in the family's order");
        let mut short = l.clone();
        short.keys.pop();
        assert!(!names_the_identity(&contact, &short), "all the identity keys");
        let mut list = l;
        list.keys[0].value = KeyValue::List(vec![]);
        assert!(!names_the_identity(&contact, &list), "a value that is no text, quoted or number names nothing");
    }

    // spec: EXT-117
    #[test]
    fn ext_117_unlink_turns_the_links_to_the_notes_of_the_families_into_their_labels_and_leaves_the_rest() {
        let folders = vec!["addons/Zammad-Kontakte".to_string(), "addons/Zammad".to_string()];
        let text = "customer: \"[[addons/Zammad-Kontakte/2026/12/Julia Agent|Julia Agent]]\"\nsee [[addons/Zammad/2026/10/20264711 Printer.md]] and [[addons/Zammad-Kontakte/Anna]], \
                    [[Other note|mine]], [[addons/Zammad-Kontakte-x/a|b]], ![[addons/Zammad-Kontakte/2026/pic.png]], [[addons/Zammad/data/2026/10/1 files/x.pdf]], [[addons/Zammad/2026/x#Head|the head]] [[ open";
        assert_eq!(
            unlink(text, &folders),
            "customer: \"Julia Agent\"\nsee 20264711 Printer and Anna, [[Other note|mine]], [[addons/Zammad-Kontakte-x/a|b]], ![[addons/Zammad-Kontakte/2026/pic.png]], [[addons/Zammad/data/2026/10/1 files/x.pdf]], the head [[ open"
        );
        assert_eq!(unlink("nothing here", &folders), "nothing here");
        assert_eq!(unlink("[[addons/Zammad-Kontakte/a|b]]", &[]), "[[addons/Zammad-Kontakte/a|b]]");
    }
}
