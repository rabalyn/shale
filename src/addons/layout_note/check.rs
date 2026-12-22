//! A proposal against the manifest's layout (EXT-095, EXT-096): the crate checks sizes, counts and names
//! (`LayoutProposal::validate`); what only the host can check is whether the add-on writes the keys it owns, and whether
//! the parts fit the layout's shape.

use super::{safe, LayoutExt};
use crate::contacts::matching::{OWN_CONTACT, OWN_MATCH, OWN_POSSIBLE};
use shale_source_protocol::{KeyValue, LayoutProposal, NoteLayout};

/// The keys of the matching of the contacts with the own address books (ZAM-067, EXT-114): the host writes them, a family that is an address
/// book never owns or names them.
const MATCHING_KEYS: [&str; 3] = [OWN_CONTACT, OWN_MATCH, OWN_POSSIBLE];

/// What is wrong with the declaration of a family, or `Ok` (EXT-114, made at install): a family that is an address book may not own a key of the
/// matching, by name or by a prefix that covers it, so its writer never owns what the matching writes and the person's own text and keys stay
/// byte for byte (EXT-097 a). The rest of the declaration is the crate's check (`NoteLayout::validate`) and the collision with other layouts
/// is [`super::collide`]'s.
pub fn check_declaration(layout: &NoteLayout) -> Result<(), String> {
    if layout.address_book.is_none() {
        return Ok(());
    }
    match MATCHING_KEYS.iter().find(|k| layout.owns(k)) {
        Some(k) => Err(format!("the family {:?} is an address book and may not own {k:?}, the host's matching writes it (note_layout.owned_keys, owned_prefixes)", layout.family_name())),
        None => Ok(()),
    }
}

/// Whether a proposal is a **part after the first** of a note too big for one message (EXT-096): it names no identity key and no
/// title, only additional sections (and perhaps the sync stamp), so the host finds the note by the account and the id of the
/// `vault/propose` that carries it and appends the sections to what the first part wrote (EXT-097).
pub fn is_part(layout: &NoteLayout, p: &LayoutProposal) -> bool {
    !p.sections.is_empty() && p.title.trim().is_empty() && layout.identity_keys.iter().all(|k| !p.keys.iter().chain(&p.late_keys).any(|x| &x.key == k))
}

/// [`check`] for a part after the first: the same rules for keys and sections, and no identity to find (the note is the one of the
/// account and the id of the request).
pub fn check_part(layout: &NoteLayout, p: &LayoutProposal) -> Result<(), String> {
    check_with(layout, p, false)
}

/// Refuses a proposal that writes a key the layout does not give the add-on, or one the host keeps for itself (the hash),
/// that lacks an identity key, that gives a list key a value that is no list, or whose blocks would break the note.
pub fn check(layout: &NoteLayout, p: &LayoutProposal) -> Result<(), String> {
    check_with(layout, p, true)
}

fn check_with(layout: &NoteLayout, p: &LayoutProposal, identity: bool) -> Result<(), String> {
    for k in p.keys.iter().chain(&p.late_keys) {
        safe::key_name(&k.key)?;
        if layout.address_book.is_some() && MATCHING_KEYS.contains(&k.key.as_str()) {
            return Err(format!("layout: the key {:?} is written by the host's matching, a contact family never proposes it", k.key));
        }
        if layout.is_hash(&k.key) {
            return Err(format!("layout: the key {:?} is the host's fingerprint, an add-on never writes it", k.key));
        }
        if !layout.owns(&k.key) {
            return Err(format!("layout: the key {:?} is not one this add-on owns (note_layout.owned_keys, owned_prefixes)", k.key));
        }
        if (layout.is_union(&k.key) || layout.is_leading_union(&k.key) || layout.prefix_of(&k.key).is_some()) && !matches!(k.value, KeyValue::List(_)) {
            return Err(format!("layout: the key {:?} is a list and needs a list value", k.key));
        }
    }
    if identity && super::find::identity_of_proposal(layout, p).is_none() {
        return Err(format!("layout: the proposal names no value for one of the identity keys {:?}", layout.identity_keys));
    }
    if !p.sections.is_empty() && !layout.has_sections() {
        return Err(format!("layout: the family {:?} has no owned sections (note_layout.block_info), a proposal for it carries none", layout.family_name()));
    }
    for s in &p.sections {
        let id_line = format!("{}:", layout.block_id_key);
        if s.block.first().and_then(|l| l.strip_prefix(id_line.as_str())).map(str::trim) != Some(s.id.as_str()) {
            return Err(format!("layout: the first line of the block of section {:?} is not `{} {}`", s.id, id_line, s.id));
        }
        if s.block.iter().any(|l| l.starts_with("```")) {
            return Err(format!("layout: the block of section {:?} has a line that would end it", s.id));
        }
        // (the line that marks a section written as a callout is the host's)
        if s.block.iter().any(|l| l.starts_with(super::section::CALLOUT_LINE)) {
            return Err(format!("layout: the block of section {:?} has a `{}` line, which is the host's", s.id, super::section::CALLOUT_LINE));
        }
        if s.heading.trim().is_empty() {
            return Err(format!("layout: section {:?} has no heading", s.id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_fixture::{sample, section};

    // spec: EXT-095, EXT-096
    #[test]
    fn ext_096_a_proposal_may_write_only_owned_keys_and_never_the_hash() {
        let layout = crate::addons::layout_note::zammad_layout();
        check(&layout, &sample()).unwrap();
        for (what, key) in [("a key of the person's", "rating"), ("the host's hash", "zammad-hash")] {
            let mut p = sample();
            p.keys.push(shale_source_protocol::LayoutKey { key: key.into(), value: KeyValue::Text("x".into()) });
            assert!(check(&layout, &p).unwrap_err().contains(key), "{what}");
        }
        let mut p = sample();
        p.late_keys.push(shale_source_protocol::LayoutKey { key: "zammad-custom".into(), value: KeyValue::Text("x".into()) });
        check(&layout, &p).unwrap();
        p.late_keys.push(shale_source_protocol::LayoutKey { key: "status".into(), value: KeyValue::Text("x".into()) });
        assert!(check(&layout, &p).is_err(), "a late key is owned too");
    }

    // spec: EXT-095, EXT-096
    #[test]
    fn ext_096_the_identity_the_list_keys_and_the_blocks_are_checked() {
        let layout = crate::addons::layout_note::zammad_layout();
        let mut p = sample();
        p.keys.retain(|k| k.key != "zammad-id");
        assert!(check(&layout, &p).unwrap_err().contains("identity"));
        let mut p = sample();
        p.keys.iter_mut().find(|k| k.key == "tags").unwrap().value = KeyValue::Text("a".into());
        assert!(check(&layout, &p).unwrap_err().contains("list"));
        let mut p = sample();
        p.sections.push(section("2", "x"));
        p.sections[1].block[0] = "id: 3".into();
        assert!(check(&layout, &p).unwrap_err().contains("first line"));
        let mut p = sample();
        p.sections[0].block.push("```".into());
        assert!(check(&layout, &p).unwrap_err().contains("end it"));
    }

    // spec: EXT-114, ZAM-067
    #[test]
    fn ext_114_a_family_of_an_address_book_cannot_own_a_key_of_the_matching_and_a_proposal_cannot_name_one() {
        use crate::addons::layout_note::contact_layout;
        use shale_source_protocol::LayoutKey;
        let contact = contact_layout();
        check_declaration(&contact).unwrap();
        // by name, and by a prefix that covers them
        let changes: [fn(&mut NoteLayout); 4] =
            [|l| l.owned_keys.push("own-contact".into()), |l| l.owned_keys.push("own-contact-match".into()), |l| l.owned_keys.push("own-contact-possible".into()), |l| l.owned_prefixes.push("own-".into())];
        for change in changes {
            let mut bad = contact.clone();
            change(&mut bad);
            assert!(check_declaration(&bad).unwrap_err().contains("matching"), "{:?}", bad.owned_keys);
        }
        // a family that is no address book is not checked: the matching keys mean nothing to its notes
        let mut ticket = zammad_layout_with("own-contact");
        ticket.address_book = None;
        check_declaration(&ticket).unwrap();
        // a proposal that names one is refused, though the family would own it by a prefix the declaration refused
        let mut p = LayoutProposal { title: "Julia".into(), ..Default::default() };
        p.keys = vec![
            LayoutKey { key: "zammad-account".into(), value: KeyValue::Text("acme".into()) },
            LayoutKey { key: "zammad-user-id".into(), value: KeyValue::Text("42".into()) },
            LayoutKey { key: "name".into(), value: KeyValue::Text("Julia".into()) },
        ];
        check(&contact, &p).unwrap();
        for key in ["own-contact", "own-contact-match", "own-contact-possible"] {
            let mut named = p.clone();
            named.keys.push(LayoutKey { key: key.into(), value: KeyValue::Text("x".into()) });
            assert!(check(&contact, &named).unwrap_err().contains(key), "{key}");
            let mut late = p.clone();
            late.late_keys.push(LayoutKey { key: key.into(), value: KeyValue::Text("x".into()) });
            assert!(check(&contact, &late).is_err(), "{key} late");
        }
    }

    fn zammad_layout_with(key: &str) -> NoteLayout {
        let mut l = crate::addons::layout_note::contact_layout();
        l.owned_keys.push(key.into());
        l
    }

    // spec: EXT-111
    #[test]
    fn ext_111_a_family_without_sections_refuses_a_proposal_that_carries_one_and_a_leading_union_key_needs_a_list() {
        use crate::addons::layout_note::contact_layout;
        use shale_source_protocol::LayoutKey;
        let contact = contact_layout();
        let mut p = LayoutProposal {
            keys: vec![
                LayoutKey { key: "zammad-account".into(), value: KeyValue::Text("acme".into()) },
                LayoutKey { key: "zammad-user-id".into(), value: KeyValue::Text("42".into()) },
                LayoutKey { key: "emails".into(), value: KeyValue::List(vec!["a@x.org".into()]) },
            ],
            ..LayoutProposal::default()
        };
        check(&contact, &p).unwrap();
        p.sections.push(section("1", "x"));
        assert!(check(&contact, &p).unwrap_err().contains("no owned sections"));
        p.sections.clear();
        p.keys[2].value = KeyValue::Text("a@x.org".into());
        assert!(check(&contact, &p).unwrap_err().contains("needs a list value"));
        // a key with a line break or a colon never reaches the front matter
        p.keys[2] = LayoutKey { key: "a: b".into(), value: KeyValue::Text("x".into()) };
        assert!(check(&contact, &p).unwrap_err().contains("plain key"));
    }
}
