//! A proposal against the manifest's layout (EXT-095, EXT-096): the crate checks sizes, counts and names
//! (`LayoutProposal::validate`); what only the host can check is whether the add-on writes the keys it owns, and whether
//! the parts fit the layout's shape.

use super::LayoutExt;
use shale_source_protocol::{KeyValue, LayoutProposal, NoteLayout};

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
        if k.key == layout.hash_key {
            return Err(format!("layout: the key {:?} is the host's fingerprint, an add-on never writes it", k.key));
        }
        if !layout.owns(&k.key) {
            return Err(format!("layout: the key {:?} is not one this add-on owns (note_layout.owned_keys, owned_prefixes)", k.key));
        }
        if (layout.is_union(&k.key) || layout.prefix_of(&k.key).is_some()) && !matches!(k.value, KeyValue::List(_)) {
            return Err(format!("layout: the key {:?} is a list and needs a list value", k.key));
        }
    }
    if identity && super::find::identity_of_proposal(layout, p).is_none() {
        return Err(format!("layout: the proposal names no value for one of the identity keys {:?}", layout.identity_keys));
    }
    for s in &p.sections {
        let id_line = format!("{}:", layout.block_id_key);
        if s.block.first().and_then(|l| l.strip_prefix(id_line.as_str())).map(str::trim) != Some(s.id.as_str()) {
            return Err(format!("layout: the first line of the block of section {:?} is not `{} {}`", s.id, id_line, s.id));
        }
        if s.block.iter().any(|l| l.starts_with("```")) {
            return Err(format!("layout: the block of section {:?} has a line that would end it", s.id));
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
}
