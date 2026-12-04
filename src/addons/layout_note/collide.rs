//! Two add-ons that declare a `note_layout` must not collide (EXT-095): a note is found by its identity keys, fingerprinted by its hash key
//! and left alone by its frozen key, and the keys of the add-on's own are named by prefix, so two layouts that share one of those names or
//! whose prefixes lie inside each other would take each other's notes for their own. The crate checks one declaration alone; this is the host's
//! check of a declaration against the others that are installed, made when the add-on is to be started.

use shale_source_protocol::NoteLayout;

/// The names that decide which notes are an add-on's: the identity keys, the hash key and the frozen key.
fn deciding(l: &NoteLayout) -> Vec<&str> {
    l.identity_keys.iter().map(String::as_str).chain([l.hash_key.as_str()]).chain(l.frozen_key.as_deref()).collect()
}

/// Why `a` and `b` collide, or none when they do not: they share a name that decides which notes are theirs, one of those names is inside
/// the other's owned prefixes, or an owned prefix of one lies inside an owned prefix of the other.
pub fn collision(a: &NoteLayout, b: &NoteLayout) -> Option<String> {
    let (da, db) = (deciding(a), deciding(b));
    if let Some(shared) = da.iter().find(|k| db.contains(k)) {
        return Some(format!("both use the key {shared:?} to tell their notes"));
    }
    for (x, y) in [(a, b), (b, a)] {
        if let Some(key) = deciding(x).into_iter().find(|k| y.owned_prefixes.iter().any(|p| !p.is_empty() && k.starts_with(p.as_str()))) {
            return Some(format!("the key {key:?} that tells notes apart is inside a prefix the other owns"));
        }
    }
    for p in a.owned_prefixes.iter().filter(|p| !p.is_empty()) {
        if let Some(q) = b.owned_prefixes.iter().find(|q| !q.is_empty() && (q.starts_with(p.as_str()) || p.starts_with(q.as_str()))) {
            return Some(format!("the prefixes {p:?} and {q:?} lie inside each other"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_layout;

    fn other(f: impl FnOnce(&mut NoteLayout)) -> NoteLayout {
        let mut l = zammad_layout();
        l.owned_keys.clear();
        l.owned_prefixes = vec!["paper-".into()];
        l.identity_keys = vec!["paper-account".into(), "paper-id".into()];
        l.hash_key = "paper-hash".into();
        l.frozen_key = Some("paper-frozen".into());
        f(&mut l);
        l
    }

    // spec: EXT-095
    #[test]
    fn ext_095_layouts_that_share_a_deciding_key_or_whose_prefixes_lie_inside_each_other_collide() {
        let zammad = zammad_layout();
        assert_eq!(collision(&zammad, &other(|_| {})), None, "two layouts of their own names do not collide");
        assert_eq!(collision(&zammad, &zammad).as_deref(), Some("both use the key \"zammad-account\" to tell their notes"), "a layout collides with itself");
        type Change = Box<dyn FnOnce(&mut NoteLayout)>;
        let cases: [(&str, Change, &str); 5] = [
            ("the same identity key", Box::new(|l| l.identity_keys.push("zammad-id".into())), "both use the key \"zammad-id\""),
            ("the same hash key", Box::new(|l| l.hash_key = "zammad-hash".into()), "both use the key \"zammad-hash\""),
            ("the same frozen key", Box::new(|l| l.frozen_key = Some("zammad-anonymized".into())), "both use the key \"zammad-anonymized\""),
            ("an identity key inside the other's prefix", Box::new(|l| l.identity_keys = vec!["zammad-other".into()]), "inside a prefix the other owns"),
            ("a prefix inside the other's", Box::new(|l| l.owned_prefixes = vec!["zammad-x-".into()]), "lie inside each other"),
        ];
        for (what, change, says) in cases {
            let why = collision(&zammad, &other(change)).unwrap_or_else(|| panic!("{what} does not collide"));
            assert!(why.contains(says), "{what}: {why}");
        }
        assert_eq!(collision(&other(|l| l.owned_prefixes = vec![String::new()]), &zammad), None, "an empty prefix owns nothing");
    }
}
