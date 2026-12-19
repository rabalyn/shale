//! People: contact notes in the vault's people folder (default "Adressbuch"), finding the
//! people of an imported e-mail or event, and matching them to existing contact notes by
//! e-mail address or name.

use crate::markdown;
use crate::vault::{rel_to_string, Vault};
use shale_people::name_from_email;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const DEFAULT_DIR: &str = "Adressbuch";

#[derive(Clone, Debug, PartialEq)]
pub enum Role {
    From,
    To,
    Cc,
    Organizer,
    Attendee,
}

impl Role {
    pub fn label(&self) -> &'static str {
        match self {
            Role::From => "from",
            Role::To => "to",
            Role::Cc => "cc",
            Role::Organizer => "organizer",
            Role::Attendee => "attendee",
        }
    }
}

/// One person of an imported item.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub name: String,
    /// lower case, may be empty
    pub email: String,
    pub role: Role,
    /// their contact note, if there is one
    pub existing: Option<PathBuf>,
    /// link them (and make a note for them when there is none)
    pub on: bool,
}

/// "Müller, Hans" → "Hans Müller"; quotes and extra spaces removed.
pub fn clean_name(n: &str) -> String {
    let n = n.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    let n = match n.split_once(',') {
        Some((last, first)) if !first.trim().is_empty() && !last.trim().is_empty() && !first.contains(',') && last.split_whitespace().count() <= 2 => format!("{} {}", first.trim(), last.trim()),
        _ => n.to_string(),
    };
    n.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `"Müller, Hans" <h@x.de>, info@y.de, Team <t@z>` → [(name, email)]. A `;` or a comma outside quotes and `<…>` separates two entries, except
/// a comma in an unquoted display name: when what is read of the entry holds no `@` yet and the text up to the next separator has a `<`,
/// the comma belongs to the name (`Müller, Hans <h@x.de>`, PPL-058).
pub fn parse_addresses(list: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = list.chars().collect();
    let mut parts = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut angle) = (false, false);
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '"' => quoted = !quoted,
            '<' => angle = true,
            '>' => angle = false,
            ',' | ';' if !quoted && !angle => {
                let in_name = c == ',' && !cur.contains('@') && !cur.trim().is_empty() && chars[i + 1..].iter().take_while(|n| !matches!(n, ',' | ';')).any(|n| *n == '<');
                if !in_name {
                    parts.push(std::mem::take(&mut cur));
                    continue;
                }
            }
            _ => {}
        }
        cur.push(c);
    }
    parts.push(cur);
    parts
        .into_iter()
        .filter_map(|p| {
            let p = p.trim();
            if p.is_empty() {
                return None;
            }
            let (name, email) = match (p.rfind('<'), p.rfind('>')) {
                (Some(a), Some(b)) if b > a => (p[..a].trim().to_string(), p[a + 1..b].trim().to_string()),
                _ if p.contains('@') && !p.contains(' ') => (String::new(), p.to_string()),
                _ => (p.to_string(), String::new()),
            };
            let email = email.trim_start_matches("mailto:").to_lowercase();
            let mut name = clean_name(&crate::remote_text::plain_name(&name));
            if name.is_empty() || name.contains('@') {
                name = name_from_email(&email);
            }
            (!name.is_empty() || !email.is_empty()).then_some((name, email))
        })
        .collect()
}

/// Addresses that are no person (newsletters, systems): the protocol crate's, which a source of contacts shares (EXT-114).
pub(crate) use shale_people::is_robot;

/// The contact notes: by e-mail address (found anywhere in the note) and by name.
/// What made a contact note match a person (PPL-022).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    Email,
    Name,
}

#[derive(Default, Debug)]
pub struct Contacts {
    by_email: HashMap<String, PathBuf>,
    by_name: HashMap<String, PathBuf>,
}

fn name_key(n: &str) -> String {
    clean_name(n).to_lowercase()
}

/// Words with an @ in a text, as e-mail addresses.
pub fn emails_in(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | ',' | ';' | '"' | '\'' | '|'))
        .map(|w| w.trim_matches(|c: char| c == '.' || c == ':' || c == '*').trim_start_matches("mailto:"))
        .filter(|w| {
            let mut it = w.splitn(2, '@');
            let (a, b) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
            !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.contains('@')
        })
        .map(|w| w.to_lowercase())
        .collect()
}

pub use crate::people::books::in_books;
use crate::people::books::prefixes as book_prefixes;

/// The person notes in the folders `dirs` (the address books, PPL-001) or below them, in path order, each
/// once; an empty folder name holds nothing. A group note is no person (PPL-039).
fn notes_in<'a, S: AsRef<str>>(vault: &'a Vault, dirs: &[S]) -> Vec<(&'a PathBuf, &'a std::sync::Arc<crate::vault::NoteIndex>)> {
    let prefixes = book_prefixes(dirs);
    let mut notes: Vec<_> = vault
        .notes
        .iter()
        .filter(|(p, n)| {
            let rel = rel_to_string(p).to_lowercase();
            prefixes.iter().any(|x| rel.starts_with(x)) && !crate::people::groups::is_group(&n.text)
        })
        .collect();
    notes.sort_by(|a, b| a.0.cmp(b.0));
    notes
}

/// Name and e-mail address of every address in the contact notes of the address books `dirs`, for
/// completing addresses when writing a mail (MAIL-128): the note's name with each address found in
/// its text.
pub fn addresses<S: AsRef<str>>(vault: &Vault, dirs: &[S]) -> Vec<(String, String)> {
    people_list(vault, dirs).into_iter().filter(|(_, e)| !e.is_empty()).collect()
}

/// [`addresses`] with a person who has no address in it too, with an empty address: every person of the address books `dirs`, for the
/// attendees of an event (CAL-048).
pub fn people_list<S: AsRef<str>>(vault: &Vault, dirs: &[S]) -> Vec<(String, String)> {
    let mut out = vec![];
    for (p, n) in notes_in(vault, dirs) {
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let emails = emails_in(&n.text);
        if emails.is_empty() {
            out.push((clean_name(&stem), String::new()));
        }
        out.extend(emails.into_iter().map(|e| (clean_name(&stem), e)));
    }
    out
}

impl Contacts {
    /// The contact notes of all address books `dirs` (PPL-001); a person in two books is the note
    /// that comes first in path order.
    pub fn index<S: AsRef<str>>(vault: &Vault, dirs: &[S]) -> Self {
        let mut c = Contacts::default();
        for (p, n) in notes_in(vault, dirs) {
            let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            c.by_name.entry(name_key(&stem)).or_insert_with(|| p.clone());
            for e in emails_in(&n.text) {
                c.by_email.entry(e).or_insert_with(|| p.clone());
            }
        }
        c
    }

    /// [`Contacts::find`] that also says what matched (PPL-022): an e-mail address first, else the name (also "Last, First").
    pub fn find_with_reason(&self, name: &str, email: &str) -> Option<(PathBuf, Match)> {
        let email = email.trim().to_lowercase();
        if let Some(p) = (!email.is_empty()).then(|| self.by_email.get(&email)).flatten() {
            return Some((p.clone(), Match::Email));
        }
        (!name.trim().is_empty()).then(|| self.by_name.get(&name_key(name))).flatten().map(|p| (p.clone(), Match::Name))
    }

    pub fn find(&self, name: &str, email: &str) -> Option<PathBuf> {
        (!email.is_empty()).then(|| self.by_email.get(email)).flatten().or_else(|| (!name.is_empty()).then(|| self.by_name.get(&name_key(name))).flatten()).cloned()
    }
}

/// The people of an e-mail: sender first, then To and Cc. New senders are ticked; new
/// recipients not (that is often yourself or a whole team); known contacts always are.
pub fn of_mail(m: &crate::mail::Mail, contacts: &Contacts) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::new();
    for (list, role) in [(&m.from, Role::From), (&m.to, Role::To), (&m.cc, Role::Cc)] {
        for (name, email) in parse_addresses(list) {
            push(&mut out, name, email, role.clone(), contacts);
        }
    }
    out
}

/// The people of an event: organizer and attendees.
pub fn of_event(e: &crate::calendar::ics::Event, contacts: &Contacts) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::new();
    for (name, email) in parse_addresses(&e.organizer) {
        push(&mut out, name, email, Role::Organizer, contacts);
    }
    for a in &e.attendees {
        for (name, email) in parse_addresses(a) {
            push(&mut out, name, email, Role::Attendee, contacts);
        }
    }
    out
}

fn push(out: &mut Vec<Person>, name: String, email: String, role: Role, contacts: &Contacts) {
    if (!email.is_empty() && out.iter().any(|p| p.email == email)) || (email.is_empty() && out.iter().any(|p| name_key(&p.name) == name_key(&name))) {
        return;
    }
    if is_robot(&email) || name.is_empty() {
        return;
    }
    let existing = contacts.find(&name, &email);
    let on = existing.is_some() || matches!(role, Role::From | Role::Organizer);
    out.push(Person { name, email, role, existing, on });
}

/// Mail domains that say nothing about where someone works.
const FREE_MAIL: [&str; 16] = ["gmail.com", "googlemail.com", "gmx.de", "gmx.net", "web.de", "t-online.de", "outlook.com", "hotmail.com", "live.com", "yahoo.com", "yahoo.de", "icloud.com", "me.com", "mailbox.org", "posteo.de", "proton.me"];

/// The note for a new contact.
pub fn note_for(p: &Person) -> String {
    use crate::remote_text::{neutralise, plain_name};
    // one line, whatever the header held: the address is used below for the property, the domain and the list
    let email = plain_name(&p.email);
    let domain = email.split('@').nth(1).unwrap_or("").to_string();
    let org = if domain.is_empty() || FREE_MAIL.contains(&domain.as_str()) { String::new() } else { domain };
    let mut s = String::from("---\ntype: person\n");
    if !email.is_empty() {
        // quoted: an address from a header never adds a line or a key to the properties (SEC-042)
        s.push_str(&format!("email: {}\n", crate::import::yaml(&email)));
    }
    if !org.is_empty() {
        s.push_str(&format!("organization: {}\n", crate::import::yaml(&org)));
    }
    s.push_str("tags: [person]\n---\n\n");
    s.push_str(&format!("# {}\n\n", neutralise(&plain_name(&p.name))));
    s.push_str(&format!("- **E-mail:** {}\n", neutralise(&email)));
    s.push_str("- **Phone:** \n");
    s.push_str(&format!("- **Organization:** {org}\n"));
    s.push_str("- **Role / department:** \n\n## Notes\n\n");
    s
}

/// The link text for a contact note: just the name when that is unique in the vault, else the path.
pub fn link_to(vault: &Vault, rel: &Path) -> String {
    let stem = rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let unique = vault.resolve(&stem, None).as_deref() == Some(rel);
    if unique {
        format!("[[{stem}]]")
    } else {
        format!("[[{}|{stem}]]", markdown::strip_md_ext(&rel_to_string(rel)))
    }
}

/// Make sure the person has a contact note (made in `dir`, the people folder, if needed; a note in
/// any of the `other` address books counts as theirs). Returns its path.
pub fn ensure_note(vault: &mut Vault, dir: &str, other: &[String], p: &Person) -> Result<PathBuf, String> {
    if let Some(e) = &p.existing {
        if vault.abs(e).exists() {
            return Ok(e.clone());
        }
    }
    // made a moment ago for another item of the same import?
    let books: Vec<&str> = std::iter::once(dir).chain(other.iter().map(String::as_str)).collect();
    if let Some(e) = Contacts::index(vault, &books).find(&p.name, &p.email) {
        return Ok(e);
    }
    let name = markdown::link_safe_name(&markdown::sanitize_note_name(&p.name.replace('/', "-")));
    let rel = vault.new_note_path_max(&crate::import::clean_folder(dir)?, if name.is_empty() { "Unknown" } else { &name }, crate::fsutil::MADE_NAME_MAX);
    vault.create_file(&rel, &note_for(p)).map_err(|e| format!("could not make the contact note for {}: {e}", p.name))
}

/// The keys of a person note that the contact card shows (PPL-024), each with the other names under which a note may hold the
/// same thing already; a key the note has under any of them is not added.
const PERSON_KEYS: [(&str, &[&str]); 4] = [("email", &["e-mail", "mail", "emails"]), ("phone", &["tel", "telephone", "mobile"]), ("organization", &["org", "company"]), ("role", &[])];

/// `text` as a person note (PPL-024): `type: person`, the keys of the contact card empty, and `created` (the value of
/// [`crate::note_props::prefix_created`], VAULT-045) when the note has none. A key the note has is not touched; `modified:` stays
/// (VAULT-046: front matter alone does not move it).
pub fn as_person(text: &str, created: Option<&str>) -> String {
    let have: Vec<String> = markdown::front_matter_values(text).into_iter().map(|(k, _)| k.trim().to_lowercase()).collect();
    let has = |names: &[&str]| have.iter().any(|h| names.contains(&h.as_str()));
    let mut out = text.to_string();
    if !has(&["type"]) {
        out = crate::note_props::set_property(&out, "type", "person");
    }
    if let Some(created) = created.filter(|_| !has(&["created"])) {
        out = crate::note_props::set_property(&out, "created", created);
    }
    for (key, others) in PERSON_KEYS {
        if !has(&[key]) && !has(others) {
            out = crate::properties::write(&out, key, &crate::properties::Value::Raw(String::new()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: PPL-002
    #[test]
    fn addresses_and_names() {
        let a = parse_addresses("\"Müller, Hans\" <H.Mueller@Arch.example>, info@lindner.example; Team Bau <bau@uni.example>, =?x?=, Ada Lovelace");
        assert_eq!(
            a,
            vec![
                ("Hans Müller".to_string(), "h.mueller@arch.example".to_string()),
                ("Info".into(), "info@lindner.example".into()),
                ("Team Bau".into(), "bau@uni.example".into()),
                ("=?x?=".into(), String::new()),
                ("Ada Lovelace".into(), String::new()),
            ]
        );
        assert_eq!(parse_addresses("<anna.schmidt@x.de>")[0].0, "Anna Schmidt");
        assert_eq!(clean_name("  Schmidt,  Anna "), "Anna Schmidt");
        assert_eq!(clean_name("Bauamt, Abteilung Technik, Haus 2"), "Bauamt, Abteilung Technik, Haus 2", "not a person's name");
        assert_eq!(emails_in("- **E-mail:** h.mueller@arch.example, (alt: <hm@x.de>) mailto:A@B.de."), vec!["h.mueller@arch.example", "hm@x.de", "a@b.de"]);
    }

    // spec: PPL-058
    #[test]
    fn ppl_058_a_comma_in_an_unquoted_display_name_does_not_separate_two_entries() {
        let p = |n: &str, e: &str| (n.to_string(), e.to_string());
        // the issue's example (#1558): two people, in order, with the name "Last, First" kept as one (cleaned to "First Last", PPL-002)
        assert_eq!(parse_addresses("Mustermann, Max <max.mustermann@example.org>, Musterfrau, Marianne <m.m@example.net>"), vec![p("Max Mustermann", "max.mustermann@example.org"), p("Marianne Musterfrau", "m.m@example.net")]);
        // bare addresses, with spaces, a trailing comma and `;`
        assert_eq!(parse_addresses("a@x.org, b@y.org"), vec![p("A", "a@x.org"), p("B", "b@y.org")]);
        assert_eq!(parse_addresses("a@x.org,b@y.org ,"), vec![p("A", "a@x.org"), p("B", "b@y.org")]);
        assert_eq!(parse_addresses("a@x.org; b@y.org"), vec![p("A", "a@x.org"), p("B", "b@y.org")]);
        // a mix of bare, unquoted "Last, First" and quoted names, in either order
        assert_eq!(parse_addresses("a@x.org, Mustermann, Max <m@x.org>, \"Roe, Jane\" <j@x.org>"), vec![p("A", "a@x.org"), p("Max Mustermann", "m@x.org"), p("Jane Roe", "j@x.org")]);
        assert_eq!(parse_addresses("Mustermann, Max <m@x.org>, a@x.org"), vec![p("Max Mustermann", "m@x.org"), p("A", "a@x.org")]);
        // names with no address stay separate entries; a single entry and an empty list
        assert_eq!(parse_addresses("Ada, Bob"), vec![p("Ada", ""), p("Bob", "")]);
        assert_eq!(parse_addresses("Mustermann, Max <m@x.org>"), vec![p("Max Mustermann", "m@x.org")]);
        assert!(parse_addresses("").is_empty() && parse_addresses(" , ; ").is_empty());
    }

    // spec: MAIL-128
    #[test]
    fn the_addresses_of_the_people_notes_are_offered_for_completion_with_their_names() {
        let d = test_dir::TestDir::new("people-addr");
        std::fs::create_dir_all(d.join("Adressbuch")).unwrap();
        std::fs::create_dir_all(d.join("Other")).unwrap();
        std::fs::write(d.join("Adressbuch/Hans Müller.md"), "# Hans Müller\n- E-mail: hans@arch.example\n").unwrap();
        std::fs::write(d.join("Adressbuch/Bauamt Info.md"), "- **E-mail:** bau@uni.example, zweite@uni.example\n").unwrap();
        std::fs::write(d.join("Other/Not a person.md"), "x@y.example\n").unwrap();
        let mut v = Vault::open(&d).unwrap();
        v.rescan();
        let a = addresses(&v, &["Adressbuch/"]);
        assert_eq!(a, vec![("Bauamt Info".to_string(), "bau@uni.example".to_string()), ("Bauamt Info".to_string(), "zweite@uni.example".to_string()), ("Hans Müller".to_string(), "hans@arch.example".to_string())]);
        assert!(addresses(&v, &[""]).is_empty());
    }

    // spec: PPL-002, PPL-003
    #[test]
    fn people_of_a_mail_and_their_notes() {
        let d = test_dir::TestDir::new("people");
        std::fs::create_dir_all(d.join("Adressbuch")).unwrap();
        std::fs::write(d.join("Adressbuch/Hans Müller.md"), "# Hans Müller\n- E-mail: other@arch.example\n").unwrap();
        std::fs::write(d.join("Adressbuch/Bauamt Info.md"), "- **E-mail:** bau@uni.example\n").unwrap();
        let mut v = Vault::open(&d).unwrap();
        v.rescan();
        let c = Contacts::index(&v, &["Adressbuch/"]);
        let m = crate::mail::Mail { from: "\"Müller, Hans\" <h.mueller@arch.example>".into(), to: "Me <me@uni.example>, noreply@system.example".into(), cc: "Bauamt <bau@uni.example>".into(), ..Default::default() };
        let p = of_mail(&m, &c);
        let short: Vec<(&str, &str, bool, bool)> = p.iter().map(|p| (p.name.as_str(), p.role.label(), p.existing.is_some(), p.on)).collect();
        assert_eq!(short, vec![("Hans Müller", "from", true, true), ("Me", "to", false, false), ("Bauamt", "cc", true, true)], "found by name, robots left out, found by address");
        assert_eq!(p[2].existing.as_deref(), Some(Path::new("Adressbuch/Bauamt Info.md")));
        // a new person gets a note from the template, once
        let new = Person { name: "Anna Schmidt".into(), email: "anna@lindner.example".into(), role: Role::From, existing: None, on: true };
        let rel = ensure_note(&mut v, "Adressbuch", &[], &new).unwrap();
        assert_eq!(rel, PathBuf::from("Adressbuch/Anna Schmidt.md"));
        let text = std::fs::read_to_string(v.abs(&rel)).unwrap();
        assert!(text.contains("email: \"anna@lindner.example\"\norganization: \"lindner.example\"\ntags: [person]") && text.contains("# Anna Schmidt"), "{text}");
        assert_eq!(ensure_note(&mut v, "Adressbuch", &[], &new).unwrap(), rel, "not made twice");
        assert_eq!(link_to(&v, &rel), "[[Anna Schmidt]]");
        let free = Person { email: "x@gmail.com".into(), ..new.clone() };
        assert!(!note_for(&free).contains("organization:"));
        // events: organizer and attendees as the calendar stores them
        let e = crate::calendar::ics::Event { organizer: "Hans Müller <h.mueller@arch.example>".into(), attendees: vec!["Anna Schmidt <anna@lindner.example>".into(), "Raum 2.04".into()], ..Default::default() };
        v.rescan();
        let p = of_event(&e, &Contacts::index(&v, &["Adressbuch"]));
        assert_eq!(p.iter().map(|p| (p.name.as_str(), p.existing.is_some(), p.on)).collect::<Vec<_>>(), vec![("Hans Müller", true, true), ("Anna Schmidt", true, true), ("Raum 2.04", false, false)]);
    }

    // spec: PPL-001, PPL-002, PPL-003, MAIL-128, ZAM-060
    #[test]
    fn ppl_001_the_index_the_completion_and_the_note_of_a_person_work_across_all_address_books() {
        let d = test_dir::TestDir::new("people-books");
        std::fs::create_dir_all(d.join("Adressbuch")).unwrap();
        std::fs::create_dir_all(d.join("Zammad-Kontakte")).unwrap();
        std::fs::write(d.join("Adressbuch/Hans Müller.md"), "- E-mail: hans@arch.example\n").unwrap();
        std::fs::write(d.join("Zammad-Kontakte/Berta Frei.md"), "- E-mail: berta@amt.example\n").unwrap();
        std::fs::write(d.join("Other.md"), "x@y.example\n").unwrap();
        let mut v = Vault::open(&d).unwrap();
        v.rescan();
        let books = ["Adressbuch", "Zammad-Kontakte"];
        let c = Contacts::index(&v, &books);
        assert_eq!(c.find("", "berta@amt.example"), Some(PathBuf::from("Zammad-Kontakte/Berta Frei.md")), "by address, in the second book");
        assert_eq!(c.find("Hans Müller", ""), Some(PathBuf::from("Adressbuch/Hans Müller.md")), "by name, in the first");
        assert_eq!(Contacts::index(&v, &["Adressbuch"]).find("Berta Frei", ""), None, "a book that is not listed is not searched");
        let a = addresses(&v, &books);
        assert_eq!(a, vec![("Hans Müller".to_string(), "hans@arch.example".to_string()), ("Berta Frei".to_string(), "berta@amt.example".to_string())], "the completion offers both books");
        // a person of the second book is not made again, a new one is made in the people folder
        let known = Person { name: "Berta Frei".into(), email: String::new(), role: Role::To, existing: None, on: true };
        assert_eq!(ensure_note(&mut v, "Adressbuch", &["Zammad-Kontakte".to_string()], &known).unwrap(), PathBuf::from("Zammad-Kontakte/Berta Frei.md"));
        let new = Person { name: "Neu Person".into(), ..known };
        assert_eq!(ensure_note(&mut v, "Adressbuch", &["Zammad-Kontakte".to_string()], &new).unwrap(), PathBuf::from("Adressbuch/Neu Person.md"));
    }

    // spec: PPL-003, EXT-114, ZAM-060
    #[test]
    fn ppl_003_ext_114_an_import_never_writes_into_the_book_of_an_add_on() {
        use crate::vault_state::{AddressBook, BookKind, VaultSettings};
        let d = test_dir::TestDir::new("people-addon-book");
        std::fs::create_dir_all(d.join("Adressbuch")).unwrap();
        std::fs::create_dir_all(d.join("Zammad-Kontakte")).unwrap();
        std::fs::write(d.join("Zammad-Kontakte/Berta Frei.md"), "- E-mail: berta@amt.example\n").unwrap();
        let mut v = Vault::open(&d).unwrap();
        v.rescan();
        // the book of the add-on comes first in the list: it is still never the place of a new note
        let settings = VaultSettings {
            address_books: vec![
                AddressBook { name: "Zammad contacts".into(), folder: "Zammad-Kontakte".into(), kind: BookKind::Zammad, ..Default::default() },
                AddressBook { name: "Mine".into(), folder: "Adressbuch".into(), kind: BookKind::Own, ..Default::default() },
            ],
            ..Default::default()
        };
        let (people, books) = (settings.new_contact_folder(), settings.book_folders());
        assert_eq!(people, "Adressbuch");
        let new = Person { name: "Neu Person".into(), email: "neu@x.example".into(), role: Role::From, existing: None, on: true };
        assert_eq!(ensure_note(&mut v, &people, &books, &new).unwrap(), PathBuf::from("Adressbuch/Neu Person.md"));
        // a person the add-on's book has is found there and not made again, and nothing was written into the book
        let known = Person { name: "Berta Frei".into(), email: String::new(), ..new };
        assert_eq!(ensure_note(&mut v, &people, &books, &known).unwrap(), PathBuf::from("Zammad-Kontakte/Berta Frei.md"));
        let mut files: Vec<String> = std::fs::read_dir(d.join("Zammad-Kontakte")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        files.sort();
        assert_eq!(files, ["Berta Frei.md"]);
        // a vault whose only added book is the add-on's (`add_book`, EXT-114) keeps the people folder for new notes
        let mut added = VaultSettings::default();
        added.add_book(BookKind::Zammad, "Zammad contacts", "Zammad-Kontakte");
        assert_eq!(added.new_contact_folder(), DEFAULT_DIR);
        assert_eq!(added.books().iter().filter(|b| b.kind == BookKind::Own).count(), 1);
    }

    // spec: VAULT-027
    #[test]
    fn a_contact_note_gets_a_portable_name() {
        let d = test_dir::TestDir::new("people-portable");
        let mut v = Vault::open(&d).unwrap();
        let p = Person { name: "Dr. Müller: Hans?".into(), email: "h@x.example".into(), role: Role::From, existing: None, on: true };
        let rel = ensure_note(&mut v, "Adressbuch", &[], &p).unwrap();
        assert_eq!(rel, PathBuf::from("Adressbuch/Dr. Müller- Hans-.md"));
        assert_eq!(link_to(&v, &rel), "[[Dr. Müller- Hans-]]", "the link has the name the note got");
        let long = Person { name: "L".repeat(300), email: "l@x.example".into(), role: Role::From, existing: None, on: true };
        let rel = ensure_note(&mut v, "Adressbuch", &[], &long).unwrap();
        assert!(rel.file_name().unwrap().len() <= 127, "{rel:?}");
    }

    // spec: SEC-042
    #[test]
    fn a_contact_note_quotes_the_address_and_keeps_a_name_on_one_line() {
        let p = Person { name: "Eve\u{202E}[[Secret]]\nx".into(), email: "e@x.example\ntype: injected".into(), role: Role::From, existing: None, on: true };
        let text = note_for(&p);
        assert!(!text.contains("\ntype: injected") && text.starts_with("---\ntype: person\nemail: \"e@x.example type: injected\"\n"), "{text}");
        assert!(text.contains("# Eve\\[[Secret]] x\n") && !text.contains('\u{202E}'), "{text}");
        assert_eq!(parse_addresses("Eve\u{202E}Smith <e@x.example>")[0].0, "EveSmith");
    }
    // spec: PPL-022
    #[test]
    fn ppl_022_a_matching_name_or_last_first_form_offers_the_person_first_by_the_matching_of_ppl_002() {
        let d = test_dir::TestDir::new("people-reason");
        std::fs::create_dir_all(d.join("Adressbuch")).unwrap();
        std::fs::write(d.join("Adressbuch/John Doe.md"), "- E-mail: john@doe.example\n").unwrap();
        let mut v = Vault::open(&d).unwrap();
        v.rescan();
        let c = Contacts::index(&v, &["Adressbuch"]);
        let found = |name: &str, email: &str| c.find_with_reason(name, email);
        assert_eq!(found("John Doe", ""), Some((PathBuf::from("Adressbuch/John Doe.md"), Match::Name)));
        assert_eq!(found("Doe, John", ""), Some((PathBuf::from("Adressbuch/John Doe.md"), Match::Name)), "the Last, First form");
        assert_eq!(found("Somebody", "John@Doe.example"), Some((PathBuf::from("Adressbuch/John Doe.md"), Match::Email)), "an e-mail first, in any case");
        assert_eq!(found("Jane Roe", ""), None);
        assert_eq!(found("", ""), None);
    }

    // spec: PPL-024
    #[test]
    fn ppl_024_a_person_note_gets_the_type_the_empty_keys_and_the_created_day_and_keeps_what_it_has() {
        let made = as_person("# Body\n", Some("2026-11-23T00:00:00+01:00"));
        let keys: Vec<String> = markdown::front_matter_values(&made).into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, ["type", "created", "email", "phone", "organization", "role"], "{made}");
        assert!(made.ends_with("---\n# Body\n"), "the body is as it was: {made}");
        // a key the note has is not touched, under its own name or a synonym; its `created:` stays
        let had = "---\ncreated: 2020-01-01\nE-Mail: me@x.example\nphone: 123\ntype: contact\n---\ntext\n";
        let kept = as_person(had, Some("2026-11-23T00:00:00+01:00"));
        let values = markdown::front_matter_values(&kept);
        let of = |k: &str| values.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
        assert_eq!(of("created"), Some(vec!["2020-01-01".to_string()]));
        assert_eq!(of("type"), Some(vec!["contact".to_string()]));
        assert_eq!(of("phone"), Some(vec!["123".to_string()]));
        assert_eq!(values.iter().filter(|(n, _)| n.to_lowercase().contains("mail")).count(), 1, "no second e-mail key: {kept}");
        assert!(of("organization").is_some() && of("role").is_some(), "{kept}");
        // no prefix date: no created
        assert!(of("created").is_some() && markdown::front_matter_values(&as_person("x\n", None)).iter().all(|(k, _)| k != "created"));
    }
}
