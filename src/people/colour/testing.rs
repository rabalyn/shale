//! A vault of people and the snapshot of its colours, for the tests of the views that draw links to people (PPL-013).

#![cfg(test)]

use super::{Colour, Hue, Mode, State};
use crate::vault::Vault;

/// The address book of [`people_vault`].
pub fn books() -> Vec<String> {
    vec!["Adressbuch".to_string()]
}

/// Anna Berg's colour (`colour: Blue`).
pub fn blue() -> Colour {
    Colour { own: Some(Hue::Named(7)), ..Default::default() }
}

/// The colour of the person a link target names in the open vault, as the views ask it ([`super::with_colours`]).
pub fn of_link(target: &str) -> Colour {
    super::with_colours().map(|people| people.of_link(target)).unwrap_or_default()
}

/// A vault with Anna Berg (own colour blue, the alias Annie), Bob Berg (a person with no colour), `Notes/Plain` (a red `colour` key but no
/// person) and `Notes/Other` (no key), and the snapshot of its colours in `mode`.
pub fn people_vault(tag: &str, mode: Mode) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("person-links-{tag}"));
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.join(rel).parent().unwrap()).unwrap();
        std::fs::write(d.join(rel), text).unwrap();
    };
    write("Adressbuch/Anna Berg.md", "---\ncolour: Blue\naliases: [Annie]\n---\n\nanna@example.org\n");
    write("Adressbuch/Bob Berg.md", "# Bob\n\nbob@example.org\n");
    write("Notes/Plain.md", "---\ncolour: red\n---\n\nplain@example.org\n");
    write("Notes/Other.md", "# Other\n");
    let vault = Vault::open(&d).unwrap();
    State::new().refresh(Some(&vault), mode, &books());
    (vault, d)
}
