//! Two add-ons that declare a note layout must not collide, family by family (EXT-095, EXT-111): a note is found by its identity keys, fingerprinted by its hash key
//! and left alone by its frozen key, and the keys of the add-on's own are named by prefix, so two layouts that share one of those names or
//! whose prefixes lie inside each other would take each other's notes for their own. The crate checks one declaration alone; this is the host's
//! check of a declaration against the others that are installed, made when the add-on is to be started. The families of one add-on may share key
//! names and prefixes but must differ in what tells their notes apart and may not share a folder ([`within`]).

use super::LayoutExt;
use shale_source_protocol::NoteLayout;

/// The names that decide which notes are an add-on's: the identity keys, the hash key and the frozen key.
fn deciding(l: &NoteLayout) -> Vec<&str> {
    l.identity_keys.iter().map(String::as_str).chain(l.hash()).chain(l.frozen_key.as_deref()).collect()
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

/// A folder below the addons folder that something else writes into: another installed add-on, or a core source of Shale (EXT-120).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    /// Who writes there, in words: `the add-on Paper`, `Shale's own Chat archive`.
    pub owner: String,
    /// The folder, relative to the addons folder, as typed.
    pub folder: String,
}

/// A folder in the form two folders are compared in: `/` between the parts, no empty or `.` part, lower case (a vault may live on a system that
/// does not tell `Zammad` from `zammad`).
fn compared(folder: &str) -> String {
    folder.split(['/', '\\']).map(str::trim).filter(|p| !p.is_empty() && *p != ".").collect::<Vec<_>>().join("/").to_lowercase()
}

/// Why the family folder `folder` (below the addons folder) cannot be used because of the folders others write into, or none (EXT-120): it is
/// one of them, lies inside one or holds one, compared part by part. The reason names `setting`, the setting that holds the folder.
pub fn folder_overlap(setting: &str, folder: &str, claims: &[Claim]) -> Option<String> {
    let mine = compared(folder);
    if mine.is_empty() {
        return None;
    }
    claims.iter().find_map(|c| {
        let theirs = compared(&c.folder);
        let how = match () {
            _ if theirs.is_empty() => return None,
            _ if mine == theirs => "is the same as",
            _ if mine.starts_with(&format!("{theirs}/")) => "lies inside",
            _ if theirs.starts_with(&format!("{mine}/")) => "holds",
            _ => return None,
        };
        Some(format!("{setting}: the folder “{}” {how} the folder “{}” that {} writes into; choose another in Settings → Add-ons", folder.trim(), c.folder.trim(), c.owner))
    })
}

/// The setting that holds the folder of `l`'s notes, as a refusal names it (ADDON-006).
pub fn setting_of(l: &NoteLayout) -> String {
    match (&l.address_book, &l.folder) {
        (Some(_), _) => "Address book folder".to_string(),
        (None, Some(_)) => format!("Folder of the {} notes", l.family_name()),
        (None, None) => "Account folder".to_string(),
    }
}

/// Where a family lives, as a pair that two families must not share: the add-on's shared folder, a folder below the account's, or the account's
/// own folder.
fn place(l: &NoteLayout) -> (u8, &str) {
    match (&l.folder, &l.subfolder) {
        (Some(f), _) => (0, f.trim()),
        (None, Some(s)) => (1, s.trim()),
        (None, None) => (2, ""),
    }
}

/// Why two families of **one** add-on cannot live together, or none (EXT-111): they may share key names and prefixes (a ticket and a contact both
/// have `type` and `zammad-account`) but must differ in the set of their identity keys, in their hash keys and in their frozen keys when those are
/// set, and may not share a folder.
pub fn within(a: &NoteLayout, b: &NoteLayout) -> Option<String> {
    fn set(l: &NoteLayout) -> Vec<&str> {
        let mut k: Vec<&str> = l.identity_keys.iter().map(String::as_str).collect();
        k.sort_unstable();
        k
    }
    if set(a) == set(b) {
        return Some(format!("the families {:?} and {:?} have the same identity keys", a.family_name(), b.family_name()));
    }
    for (what, x, y) in [("hash key", a.hash(), b.hash()), ("frozen key", a.frozen_key.as_deref(), b.frozen_key.as_deref())] {
        if let (Some(x), Some(y)) = (x, y) {
            if x == y {
                return Some(format!("the families {:?} and {:?} have the same {what} {x:?}", a.family_name(), b.family_name()));
            }
        }
    }
    (place(a) == place(b)).then(|| format!("the families {:?} and {:?} share a folder", a.family_name(), b.family_name()))
}

/// The first reason that a family of `own` collides with a family of `other`, an add-on installed too (EXT-111): [`collision`] for every pair of
/// one family of each.
pub fn between<'a>(own: impl IntoIterator<Item = &'a NoteLayout>, other: impl IntoIterator<Item = &'a NoteLayout> + Clone) -> Option<String> {
    let own: Vec<&NoteLayout> = own.into_iter().collect();
    own.iter().find_map(|a| other.clone().into_iter().find_map(|b| collision(a, b)))
}

/// The first reason that two families of one add-on cannot live together, or none ([`within`] for every pair).
pub fn within_all(families: &[NoteLayout]) -> Option<String> {
    families.iter().enumerate().find_map(|(i, a)| families[..i].iter().find_map(|b| within(b, a)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_layout;

    fn claims(folders: &[(&str, &str)]) -> Vec<Claim> {
        folders.iter().map(|(owner, folder)| Claim { owner: (*owner).to_string(), folder: (*folder).to_string() }).collect()
    }

    // spec: EXT-120, EXT-111, ADDON-037
    #[test]
    fn ext_120_a_family_folder_inside_another_add_ons_or_a_core_source_folder_is_refused() {
        let others = claims(&[("the add-on Paper", "Paper-Docs"), ("Shale's chat archive", "Chat/Rooms")]);
        let why = |folder: &str| folder_overlap("Folder of the contact notes", folder, &others);
        assert_eq!(why("Zammad-Kontakte"), None);
        assert_eq!(why("Paper"), None, "a name that only begins like another is no folder inside it");
        for (folder, how) in [("Paper-Docs", "is the same as"), (" paper-docs/ ", "is the same as"), ("Paper-Docs/People", "lies inside"), ("Chat/Rooms/2026", "lies inside"), ("Chat", "holds")] {
            let why = why(folder).unwrap_or_else(|| panic!("{folder} collides"));
            assert!(why.starts_with("Folder of the contact notes: ") && why.contains(how) && why.contains("Settings → Add-ons"), "{folder}: {why}");
        }
        assert!(why("Chat/Rooms").unwrap().contains("Shale's chat archive") && why("Paper-Docs/x").unwrap().contains("the add-on Paper"));
        assert_eq!(folder_overlap("x", "", &others), None);
        // `shared` stays refused as before (ADDON-037), by the check of the resolved path
        assert!(crate::addons::path::addon_path(&std::env::temp_dir(), "addons", "Folder of the contact notes", "shared/x").is_err());
        let (zammad, contact) = (setting_of(&zammad_layout()), setting_of(&crate::addons::layout_note::contact_layout()));
        assert_eq!((zammad.as_str(), contact.as_str()), ("Account folder", "Address book folder"));
    }

    fn other(f: impl FnOnce(&mut NoteLayout)) -> NoteLayout {
        let mut l = zammad_layout();
        l.owned_keys.clear();
        l.owned_prefixes = vec!["paper-".into()];
        l.identity_keys = vec!["paper-account".into(), "paper-id".into()];
        l.hash_key = Some("paper-hash".into());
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
            ("the same hash key", Box::new(|l| l.hash_key = Some("zammad-hash".into())), "both use the key \"zammad-hash\""),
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

    // spec: EXT-111
    #[test]
    fn ext_111_families_of_one_add_on_may_share_key_names_but_not_identity_set_hash_frozen_key_or_folder_and_two_add_ons_collide_per_pair_of_families() {
        use crate::addons::layout_note::contact_layout;
        let (ticket, contact) = (zammad_layout(), contact_layout());
        assert_eq!(within_all(&[ticket.clone(), contact.clone()]), None, "a ticket and a contact share type, zammad-account and the prefix");
        assert_eq!(within_all(std::slice::from_ref(&ticket)), None);
        let mut same_identity = contact.clone();
        same_identity.identity_keys = vec!["zammad-id".into(), "zammad-account".into()];
        assert!(within(&ticket, &same_identity).unwrap().contains("same identity keys"), "the order does not matter");
        let mut same_hash = contact.clone();
        same_hash.hash_key = ticket.hash_key.clone();
        assert!(within(&ticket, &same_hash).unwrap().contains("hash key"));
        let mut same_frozen = contact.clone();
        same_frozen.frozen_key = ticket.frozen_key.clone();
        assert!(within(&ticket, &same_frozen).unwrap().contains("frozen key"));
        // the folders: the same shared folder, the same subfolder, or two families in the account's folder
        let mut in_account = contact.clone();
        in_account.folder = None;
        assert!(within(&ticket, &in_account).unwrap().contains("share a folder"), "the ticket's family is in the account's folder too");
        let (mut a, mut b) = (contact.clone(), contact.clone());
        b.identity_keys = vec!["zammad-account".into(), "zammad-org-id".into()];
        assert!(within(&a, &b).unwrap().contains("share a folder"));
        b.folder = Some("Zammad-Organisationen".into());
        assert_eq!(within(&a, &b), None);
        a.folder = None;
        a.subfolder = Some("People".into());
        b.folder = None;
        b.subfolder = Some("People".into());
        assert!(within(&a, &b).unwrap().contains("share a folder"));
        b.subfolder = Some("Orgs".into());
        assert_eq!(within(&a, &b), None);
        // between two add-ons every pair of families is checked
        let paper = other(|_| {});
        let mut paper_second = other(|l| l.identity_keys = vec!["zammad-user-id".into()]);
        paper_second.family = Some("second".into());
        assert_eq!(between([&ticket, &contact], [&paper]), None);
        assert!(between([&ticket, &contact], [&paper, &paper_second]).unwrap().contains("zammad-user-id"), "the second family of the other add-on collides with a family of ours");
        assert!(between([&ticket], [&ticket]).is_some());
    }
}
