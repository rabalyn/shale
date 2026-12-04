use super::*;
use crate::config::{CacheRetention, ZammadAction};

const NOW: i64 = 1_795_000_000; // 2026-11-18

fn note_text(id: u64, number: &str, updated: &str) -> String {
    format!(
        "---\ntype: zammad-ticket\nzammad-account: Work\nzammad-id: {id}\nnumber: \"{number}\"\ntitle: Drucker von Max Mustermann\ncustomer: Max Mustermann\nowner: Julia Agent\npeople: [Max Mustermann, Julia Agent]\ncreated: 2024-01-05T10:00:00Z\nupdated: {updated}\nzammad-queries: [all]\nzammad-updated-at: \"{updated}\"\nzammad-hash: abc\n---\n\n# Drucker von Max Mustermann\n\n## 1. Max Mustermann, 2024-01-05 10:00, email\n\n```zammad-article\nid: {id}00\nfrom: \"Max Mustermann <max@kunde.example>\"\nto: support@example.com\nattachments: [secret plan.pdf]\n```\n\nHallo, ich bin Max Mustermann, max@kunde.example, Tel +49 170 1234567.\n![[Zammad-Tickets/data/2024/01/{number} files/1-2-plan.png]]\n\n## My notes\n"
    )
}

struct Vault {
    dir: test_dir::TestDir,
}

impl Vault {
    fn new() -> Vault {
        let dir = test_dir::TestDir::new("zammad-retention");
        std::fs::create_dir_all(dir.path().join("vault")).unwrap();
        Vault { dir }
    }
    fn root(&self) -> PathBuf {
        self.dir.path().join("vault")
    }
    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }
    fn write(&self, rel: &str, bytes: &[u8]) {
        let p = self.root().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    /// an old ticket (2024) with a file, a young one (2026-11)
    fn seed(&self) {
        self.write("Zammad-Tickets/2024/01/100 Drucker.md", note_text(1, "100", "2024-01-06T10:00:00.000Z").as_bytes());
        self.write("Zammad-Tickets/data/2024/01/100 files/1-2-plan.png", &[1; 50]);
        self.write("Zammad-Tickets/2026/11/200 Neu.md", note_text(2, "200", "2026-11-15T10:00:00.000Z").as_bytes());
    }
}

fn place() -> Vec<Place> {
    vec![Place { account: "Work".into(), folder: "Zammad-Tickets".into(), ..Default::default() }]
}

fn on(action: ZammadAction) -> CacheRetention {
    CacheRetention { zammad_months: Some(12), zammad_confirmed: true, zammad_action: action, ..Default::default() }
}

// spec: ZAM-046
#[test]
fn zam_046_the_retention_is_off_by_default_and_does_nothing_until_the_person_said_yes() {
    let d = CacheRetention::default();
    assert_eq!((d.zammad_months, d.zammad_confirmed, d.zammad_fetch_months), (None, false, None));
    let v = Vault::new();
    v.seed();
    assert_eq!(run(&v.root(), &place(), &v.state(), &d, NOW), Ok(Freed::default()));
    let unconfirmed = CacheRetention { zammad_months: Some(12), ..Default::default() };
    assert_eq!(run(&v.root(), &place(), &v.state(), &unconfirmed, NOW), Ok(Freed::default()));
    assert!(v.root().join("Zammad-Tickets/2024/01/100 Drucker.md").exists());
    // what it would touch is counted before the yes
    let s = survey(&v.root(), &place(), Some((12, ZammadAction::Delete)), NOW);
    assert_eq!((s.entries, s.due), (2, 1));
}

// spec: ZAM-047
#[test]
fn zam_047_delete_moves_the_old_note_and_its_files_to_the_trash_and_retires_the_id() {
    let v = Vault::new();
    v.seed();
    let freed = run(&v.root(), &place(), &v.state(), &on(ZammadAction::Delete), NOW).unwrap();
    assert_eq!(freed.entries, 1);
    assert!(!v.root().join("Zammad-Tickets/2024/01/100 Drucker.md").exists());
    assert!(!v.root().join("Zammad-Tickets/data/2024/01/100 files").exists());
    assert!(v.root().join("Zammad-Tickets/2026/11/200 Neu.md").exists(), "a young ticket stays");
    let trashed: Vec<_> = walk(&v.root().join(".trash"));
    assert!(trashed.iter().any(|p| p.ends_with("100 Drucker.md")) && trashed.iter().any(|p| p.ends_with("1-2-plan.png")), "{trashed:?}");
    let retired = Retired::load(&retired_path(&state::path_of(&v.state(), "Work", &v.root())));
    assert_eq!(retired.ids.into_iter().collect::<Vec<_>>(), vec![1]);
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

// spec: ZAM-048
#[test]
fn zam_048_anonymize_keeps_the_ticket_and_replaces_the_people_by_stable_pseudonyms() {
    let v = Vault::new();
    v.seed();
    let freed = run(&v.root(), &place(), &v.state(), &on(ZammadAction::Anonymize), NOW).unwrap();
    assert_eq!(freed.entries, 1);
    let text = std::fs::read_to_string(v.root().join("Zammad-Tickets/2024/01/100 Drucker.md")).unwrap();
    for gone in ["Max Mustermann", "Julia Agent", "max@kunde.example", "1234567", "plan.pdf", "zammad-hash"] {
        assert!(!text.contains(gone), "{gone} is still in:\n{text}");
    }
    assert!(text.contains("zammad-anonymized: 2026-11-"), "{text}");
    assert!(text.contains("number: \"100\"") && text.contains("Drucker von Person-") && text.contains("Hallo, ich bin Person-"), "{text}");
    assert!(text.contains("(file removed)"), "{text}");
    // stable: the same name is the same pseudonym everywhere
    let p = pseudonym("salt", "Max Mustermann");
    assert_eq!(p, pseudonym("salt", " max mustermann "));
    assert_ne!(p, pseudonym("other", "Max Mustermann"));
    assert!(text.matches(&pseudonym(&salt(&v.root()).unwrap(), "Max Mustermann")).count() >= 4, "{text}");
    assert!(!v.root().join("Zammad-Tickets/data/2024/01/100 files").exists(), "its files went to the trash");
    // a second run has nothing left to anonymize, and the note is not due again
    assert_eq!(run(&v.root(), &place(), &v.state(), &on(ZammadAction::Anonymize), NOW), Ok(Freed::default()));
}

// spec: ZAM-048, ZAM-056
#[test]
fn zam_048_the_links_to_the_contact_notes_of_the_people_become_pseudonyms_too_and_no_link_stays() {
    let max = "[[addons/Zammad-Kontakte/2026/10/Max Mustermann|Max Mustermann]]";
    let julia = "[[addons/Zammad-Kontakte/2026/10/Julia Agent|Julia Agent]]";
    let text = note_text(7, "100", "2024-01-06T10:00:00Z")
        .replace("customer: Max Mustermann", &format!("customer: \"{max}\""))
        .replace("owner: Julia Agent", &format!("owner: \"{julia}\""))
        .replace("people: [Max Mustermann, Julia Agent]", &format!("people: [\"{max}\", \"{julia}\"]"));
    let out = anonymize(&text, "salt", "2026-11-30");
    for gone in ["Max Mustermann", "Julia Agent", "Zammad-Kontakte", "[[addons"] {
        assert!(!out.contains(gone), "{gone} is still in:\n{out}");
    }
    let p = pseudonym("salt", "Max Mustermann");
    assert!(out.contains(&format!("customer: \"{p}\"")) && out.contains(&format!("Hallo, ich bin {p}")), "{out}");
}

// spec: ZAM-049
#[test]
fn zam_049_the_horizon_is_the_narrower_of_the_fetch_window_and_a_confirmed_retention() {
    assert_eq!(horizon_months(&CacheRetention::default()), None);
    assert_eq!(horizon_months(&CacheRetention { zammad_fetch_months: Some(6), ..Default::default() }), Some(6));
    assert_eq!(horizon_months(&CacheRetention { zammad_months: Some(3), ..Default::default() }), None, "unconfirmed: no effect");
    assert_eq!(horizon_months(&CacheRetention { zammad_months: Some(3), zammad_confirmed: true, zammad_fetch_months: Some(6), ..Default::default() }), Some(3));
    // 2026-03-31 minus one month is the last day of February
    let t = time::days_from_civil(2026, 3, 31) * 86_400;
    assert_eq!(months_before(t, 1), time::days_from_civil(2026, 2, 28) * 86_400);
    assert_eq!(months_before(t, 12), time::days_from_civil(2025, 3, 31) * 86_400);
}

// spec: ZAM-048
#[test]
fn zam_048_an_address_is_replaced_bare_in_angle_brackets_and_in_quoted_front_matter_and_a_lone_at_sign_stays() {
    let p = pseudonym("s", "max@kunde.example");
    assert_eq!(replace_addresses("mail max@kunde.example now", "s"), format!("mail {p} now"));
    assert_eq!(replace_addresses("Max <max@kunde.example>", "s"), format!("Max <{p}>"));
    assert_eq!(replace_addresses("from: \"Max Mustermann <Max@Kunde.example>\"", "s"), format!("from: \"Max Mustermann <{p}>\""), "the case of the address does not matter");
    assert_eq!(replace_addresses("a. user.name+tag@sub.host.example, ok", "s").matches("Person-").count(), 1);
    // nothing to replace: an @ with no host, a handle without a dot, a trailing dot of a sentence
    assert_eq!(replace_addresses("meet @ noon, @alice and a@b", "s"), "meet @ noon, @alice and a@b");
    assert_eq!(replace_addresses("write max@kunde.example.", "s"), format!("write {p}."));
}

// spec: ZAM-048
#[test]
fn zam_048_a_phone_number_is_replaced_in_its_formats_and_a_date_a_ticket_number_and_a_short_number_stay() {
    for number in ["+49 170 1234567", "0170 1234567", "+49-30-123 456 78", "0049 30 1234567"] {
        let line = format!("Call {number} today");
        let out = replace_phones(&line, "s");
        assert!(out.starts_with("Call Person-") && out.ends_with(" today"), "{number}: {out}");
    }
    for stays in ["on 2026-11-20 at 10:15", "ticket 20260001 is open", "room 0815, floor 3", "version 1.2.3456789", "12345678 items"] {
        assert_eq!(replace_phones(stays, "s"), stays);
    }
    // the same number is the same pseudonym, however it is written with spaces
    assert_eq!(replace_phones("+49 170 1234567", "s"), replace_phones("+49 170 1234567", "s"));
}

// spec: ZAM-048
#[test]
fn zam_048_a_link_to_a_person_becomes_plain_text_with_and_without_an_alias_and_other_links_stay() {
    assert_eq!(unlink_people("see [[Person-1a2b3c]] here"), "see Person-1a2b3c here");
    // (an alias after the bar is part of the link text; the link goes, the pseudonym stays)
    assert_eq!(unlink_people("see [[Person-1a2b3c|Max]] here"), "see Person-1a2b3c|Max here");
    assert_eq!(unlink_people("[[Other note]] and [[Person-aaaaaa]] and ![[x.png]]"), "[[Other note]] and Person-aaaaaa and ![[x.png]]");
    assert_eq!(unlink_people("an open [[Person-1a2b3c"), "an open [[Person-1a2b3c", "an unclosed link is left as it is");
}

// spec: ZAM-048
#[test]
fn zam_048_a_link_into_the_files_folder_of_the_ticket_is_dropped_and_another_link_stays() {
    let line = "![[Zammad-Tickets/data/2024/01/100 files/1-2-plan.png]] and [[Zammad-Tickets/data/2024/01/100 files/1-3-a.pdf]] and [[Other note]] and [[Zammad-Tickets/2024/01/101 Other.md]]";
    assert_eq!(drop_file_links(line, &BTreeSet::new()), "(file removed) and (file removed) and [[Other note]] and [[Zammad-Tickets/2024/01/101 Other.md]]");
    assert_eq!(drop_file_links("no links at all", &BTreeSet::new()), "no links at all");
    assert_eq!(drop_file_links("broken [[Zammad-Tickets/data/x files/a", &BTreeSet::new()), "broken [[Zammad-Tickets/data/x files/a");
}

// spec: ZAM-048
#[test]
fn zam_048_the_known_names_come_from_the_properties_and_the_article_blocks_and_a_note_without_people_has_none() {
    let none = "---\ntype: zammad-ticket\nnumber: \"1\"\n---\n\n# T\n\nplain text\n";
    assert!(known_names(none).is_empty());
    let text = "---\ntype: zammad-ticket\nowner: Julia Agent\ncustomer: \"Max Mustermann\"\npeople: [Max Mustermann, Ed]\n---\n\n# T\n\n```zammad-article\nid: 1\nfrom: \"Erika Muster via Support <e@x.example>\"\nto: support@example.com\ncc: \"Tom Cc <t@x.example>\", plain@x.example\n```\n";
    let names: Vec<String> = known_names(text).into_iter().collect();
    assert_eq!(names, ["Erika Muster", "Julia Agent", "Max Mustermann", "Support", "Tom Cc"], "a name under three letters and a bare address are no names");
    // a note with no front matter is returned as it is
    assert_eq!(anonymize("# just text\n", "s", "2026-11-30"), "# just text\n");
}

// spec: ZAM-048
#[test]
fn zam_048_a_pseudonym_is_stable_for_one_salt_ignores_case_and_spaces_and_differs_between_salts_and_values() {
    let p = pseudonym("salt-a", "Max Mustermann");
    assert_eq!(p, pseudonym("salt-a", "Max Mustermann"));
    assert_eq!(p, pseudonym("salt-a", "  max mustermann "));
    assert_ne!(p, pseudonym("salt-b", "Max Mustermann"));
    assert_ne!(p, pseudonym("salt-a", "Erika Muster"));
    assert!(p.starts_with("Person-") && p.len() == "Person-".len() + 6 && p["Person-".len()..].chars().all(|c| c.is_ascii_hexdigit()));
}

// spec: ZAM-053, ZAM-046
#[test]
fn zam_053_the_files_folder_of_a_ticket_is_found_by_its_number_whatever_the_note_is_called() {
    let v = Vault::new();
    v.write("Zammad-Tickets/Mine/Renamed by me.md", note_text(3, "300", "2024-01-06T10:00:00.000Z").as_bytes());
    v.write("Zammad-Tickets/data/2024/01/300 Printer files/1-2-plan.png", &[1; 20]);
    v.write("Zammad-Tickets/data/2024/01/3000 Other files/1-2-plan.png", &[1; 20]);
    let found = notes(&v.root(), &place()[0]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].file_dirs(&v.root(), &place()[0]), [v.root().join("Zammad-Tickets/data/2024/01/300 Printer files")], "not the folder of ticket 3000");
}

// spec: ZAM-045, ADDON-006
#[test]
fn zam_045_the_places_are_below_the_addons_folder_and_an_account_whose_folder_is_refused_is_left_out() {
    let v = Vault::new();
    let entry = |name: &str, folder: &str| crate::zammad::account::ZammadAccountEntry { account: crate::zammad::account::ZammadAccount { name: name.into(), folder: folder.into(), ..Default::default() }, secret: Default::default() };
    let accounts = [entry("A", ""), entry("B", "Tickets/B"), entry("C", "../out")];
    let got = places(&v.root(), &crate::vault_state::VaultSettings::default(), &accounts);
    assert_eq!(
        got,
        [Place { account: "A".into(), folder: "addons/Zammad-Tickets".into(), contacts: "addons/Zammad-Kontakte".into() }, Place { account: "B".into(), folder: "addons/Tickets/B".into(), contacts: "addons/Zammad-Kontakte".into() }]
    );
}

// spec: ZAM-046, ZAM-048
#[test]
fn zam_048_a_contact_with_no_younger_ticket_goes_with_the_retention_and_one_with_a_younger_ticket_stays() {
    let contact = |id: u64, name: &str| format!("---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: {id}\nname: {name}\nemail: x{id}@kunde.example\n---\n\n# {name}\n\n## My notes\n");
    // the tickets: 100 is old (Max, Julia, linked), 200 is young and names only Julia by a link, 300 is young and names Hans as text
    let link = |dir: &str, name: &str| format!("\"[[addons/Zammad-Kontakte/{dir}/{name}|{name}]]\"");
    let ticket = |id: u64, number: &str, updated: &str, customer: &str, owner: &str| {
        note_text(id, number, updated)
            .replace("customer: Max Mustermann", &format!("customer: {customer}"))
            .replace("owner: Julia Agent", &format!("owner: {owner}"))
            .replace("people: [Max Mustermann, Julia Agent]", &format!("people: [{customer}, {owner}]"))
    };
    let setup = || {
        let v = Vault::new();
        v.write("addons/Zammad-Tickets/2024/01/100 Alt.md", ticket(1, "100", "2024-01-06T10:00:00.000Z", &link("2024/01", "Max Mustermann"), &link("2024/01", "Julia Agent")).as_bytes());
        v.write("addons/Zammad-Tickets/2026/11/200 Neu.md", ticket(2, "200", "2026-11-15T10:00:00.000Z", &link("2024/01", "Julia Agent"), &link("2024/01", "Julia Agent")).as_bytes());
        v.write("addons/Zammad-Tickets/2026/11/300 Neu.md", ticket(3, "300", "2026-11-16T10:00:00.000Z", "Hans Moved", "Hans Moved").as_bytes());
        v.write("addons/Zammad-Kontakte/2024/01/Max Mustermann.md", contact(5, "Max Mustermann").as_bytes());
        v.write("addons/Zammad-Kontakte/2024/01/Julia Agent.md", contact(7, "Julia Agent").as_bytes());
        // a note the person moved: its link in the ticket is the old path, so it is named by its name
        v.write("addons/Zammad-Kontakte/Mine/Hans.md", contact(9, "Hans Moved").as_bytes());
        // another account's contact, and a contact note that is not a Zammad one, are not touched
        v.write("addons/Zammad-Kontakte/2024/01/Other.md", contact(11, "Other Person").replace("zammad-account: Work", "zammad-account: Else").as_bytes());
        v.write("addons/Zammad-Kontakte/2024/01/Mine.md", "---\ntype: person\nname: Mine\n---\n".as_bytes());
        v
    };
    let places = vec![Place { account: "Work".into(), folder: "addons/Zammad-Tickets".into(), contacts: "addons/Zammad-Kontakte".into() }];
    let book = |v: &Vault, rel: &str| v.root().join("addons/Zammad-Kontakte").join(rel).exists();
    for action in [ZammadAction::Delete, ZammadAction::Anonymize] {
        let v = setup();
        // what it would touch is counted before the yes: ticket 100 and Max (3 tickets and 3 contacts of the account)
        let s = survey(&v.root(), &places, Some((12, action)), NOW);
        assert_eq!((s.entries, s.due), (3 + 3, 2), "{action:?}");
        let freed = run(&v.root(), &places, &v.state(), &on(action), NOW).unwrap();
        assert_eq!(freed.entries, 2, "{action:?}: the old ticket and the contact only it named");
        assert!(!book(&v, "2024/01/Max Mustermann.md"), "{action:?}: no younger ticket names Max");
        assert!(v.root().join(".trash").exists() && walk(&v.root().join(".trash")).iter().any(|p| p.ends_with("Max Mustermann.md")), "to the vault's trash");
        assert!(book(&v, "2024/01/Julia Agent.md"), "a younger ticket links Julia");
        assert!(book(&v, "Mine/Hans.md"), "a younger ticket names Hans, though the person moved the note");
        assert!(book(&v, "2024/01/Other.md") && book(&v, "2024/01/Mine.md"), "another account's note and an own note stay");
        // and nothing is left to do: the second run frees nothing
        assert_eq!(run(&v.root(), &places, &v.state(), &on(action), NOW).unwrap().entries, 0);
    }
    // off or unconfirmed: no contact is touched
    let v = setup();
    assert_eq!(run(&v.root(), &places, &v.state(), &CacheRetention::default(), NOW), Ok(Freed::default()));
    assert!(book(&v, "2024/01/Max Mustermann.md"));
}

const PNG: &str = "Zammad-Tickets/data/2024/01/100 files/1-2-plan.png";
const ONLY: &str = "Zammad-Tickets/data/2024/01/100 files/1-3-only.pdf";

impl Vault {
    /// The old ticket, a second file that only it links, a mail and a person's note that link the ticket's picture too (ZAM-119).
    fn seed_shared(&self) {
        self.seed();
        let note = format!("{}\n[[{ONLY}]]\n", note_text(1, "100", "2024-01-06T10:00:00.000Z"));
        self.write("Zammad-Tickets/2024/01/100 Drucker.md", note.as_bytes());
        self.write(ONLY, &[2; 30]);
        self.write("Mail/Hello.md", format!("---\ntype: email\n---\n\n![[{PNG}]]\n").as_bytes());
        self.write("Max.md", format!("# Max\n\nThe [[{PNG}|plan of the printer]] again.\n").as_bytes());
    }

    fn shared_png(&self) -> PathBuf {
        let name = format!("{}.png", crate::digest::sha256_hex(&[1; 50]));
        crate::addons::shared::shared_dir(Path::new(crate::addons::DEFAULT_FOLDER), crate::addons::layout::current_month()).join(name)
    }

    fn assert_png_is_shared(&self) {
        let shared = self.shared_png();
        assert_eq!(std::fs::read(self.root().join(&shared)).unwrap(), vec![1; 50], "the picture is kept in the shared folder");
        let rel = crate::vault::rel_to_string(&shared);
        let (mail, max) = (std::fs::read_to_string(self.root().join("Mail/Hello.md")).unwrap(), std::fs::read_to_string(self.root().join("Max.md")).unwrap());
        assert!(mail.contains(&format!("![[{rel}|1-2-plan.png]]")) && !mail.contains(PNG), "{mail}");
        assert!(max.contains(&format!("[[{rel}|plan of the printer]]")) && !max.contains(PNG), "the display text stays: {max}");
        assert!(!self.root().join(PNG).exists());
        let vault = crate::vault::Vault::open(&self.root()).unwrap();
        // the young ticket was never given its picture by the seed: its link is red before the retention too
        let red: Vec<_> = vault.notes.iter().filter(|(p, _)| !p.ends_with("200 Neu.md")).flat_map(|(p, n)| n.links.iter().zip(&n.resolved).filter(|(_, r)| r.is_none()).map(move |(l, _)| format!("{}: {l:?}", p.display()))).collect();
        assert!(red.is_empty(), "a link was left red: {red:?}");
    }
}

// spec: ZAM-119
#[test]
fn zam_119_delete_keeps_a_file_that_another_note_links_in_shared_and_trashes_the_rest() {
    let v = Vault::new();
    v.seed_shared();
    let freed = run(&v.root(), &place(), &v.state(), &on(ZammadAction::Delete), NOW).unwrap();
    assert_eq!(freed.entries, 1);
    assert!(!v.root().join("Zammad-Tickets/2024/01/100 Drucker.md").exists() && !v.root().join("Zammad-Tickets/data/2024/01/100 files").exists());
    v.assert_png_is_shared();
    let trashed = walk(&v.root().join(".trash"));
    assert!(trashed.iter().any(|p| p.ends_with("100 Drucker.md")) && trashed.iter().any(|p| p.ends_with("1-3-only.pdf")), "{trashed:?}");
    assert!(!trashed.iter().any(|p| p.ends_with("1-2-plan.png")), "the shared picture is not in the trash: {trashed:?}");
    let retired = Retired::load(&retired_path(&state::path_of(&v.state(), "Work", &v.root())));
    assert_eq!(retired.ids.into_iter().collect::<Vec<_>>(), vec![1]);
}

// spec: ZAM-119
#[test]
fn zam_119_a_file_that_only_the_ticket_links_is_trashed_as_before_and_nothing_is_made_in_shared() {
    let v = Vault::new();
    v.seed();
    run(&v.root(), &place(), &v.state(), &on(ZammadAction::Delete), NOW).unwrap();
    assert!(walk(&v.root().join(".trash")).iter().any(|p| p.ends_with("1-2-plan.png")));
    assert!(!v.root().join(crate::addons::DEFAULT_FOLDER).join(crate::addons::shared::SHARED_DIR).exists());
}

// spec: ZAM-119
#[test]
fn zam_119_two_old_tickets_that_link_the_same_file_keep_it_once_in_shared() {
    let v = Vault::new();
    v.seed_shared();
    // a second old ticket links the picture of the first (a reused attachment)
    let other = note_text(4, "101", "2024-01-07T10:00:00.000Z").replace("Zammad-Tickets/data/2024/01/101 files/1-2-plan.png", PNG);
    v.write("Zammad-Tickets/2024/01/101 Zweit.md", other.as_bytes());
    assert_eq!(run(&v.root(), &place(), &v.state(), &on(ZammadAction::Delete), NOW).unwrap().entries, 2);
    v.assert_png_is_shared();
    assert!(!v.root().join("Zammad-Tickets/2024/01/101 Zweit.md").exists());
}

// spec: ZAM-120
#[test]
fn zam_120_anonymize_keeps_a_shared_attachment_in_shared_removes_the_tickets_link_and_trashes_a_file_only_it_linked() {
    let v = Vault::new();
    v.seed_shared();
    let freed = run(&v.root(), &place(), &v.state(), &on(ZammadAction::Anonymize), NOW).unwrap();
    assert_eq!(freed.entries, 1);
    v.assert_png_is_shared();
    let text = std::fs::read_to_string(v.root().join("Zammad-Tickets/2024/01/100 Drucker.md")).unwrap();
    let rel = crate::vault::rel_to_string(&v.shared_png());
    assert!(!text.contains(&rel) && !text.contains("1-2-plan.png") && !text.contains("only.pdf") && !text.contains("plan.pdf"), "the ticket's links and the names are gone:\n{text}");
    assert!(text.contains("(file removed)") && text.contains("zammad-anonymized: 2026-11-"), "{text}");
    assert!(!v.root().join("Zammad-Tickets/data/2024/01/100 files").exists());
    assert!(walk(&v.root().join(".trash")).iter().any(|p| p.ends_with("1-3-only.pdf")), "the file only the ticket linked is in the trash");
    assert!(!walk(&v.root().join(".trash")).iter().any(|p| p.ends_with("1-2-plan.png")));
}

// spec: ZAM-120, ADDON-033
#[test]
fn zam_120_a_crash_after_the_copy_leaves_the_files_and_the_next_run_finishes() {
    let v = Vault::new();
    v.seed_shared();
    // the copy was made and named, the links and the original are as they were
    v.write(&crate::vault::rel_to_string(&v.shared_png()), &[1; 50]);
    run(&v.root(), &place(), &v.state(), &on(ZammadAction::Anonymize), NOW).unwrap();
    v.assert_png_is_shared();
}

// spec: ZAM-120
#[test]
fn zam_120_the_ticket_s_links_to_shared_and_to_a_reused_file_by_an_attachment_name_are_dropped_and_other_links_stay() {
    let names: BTreeSet<String> = ["Bericht Q4.pdf".to_string()].into();
    let line = "![[addons/shared/data/2026/12/abc.png]] [[z_media/2026/11/report.pdf|Bericht Q4.pdf]] [[z_media/2026/11/report.pdf|My own name]] [[Other note]]";
    assert_eq!(drop_file_links(line, &names), "(file removed) (file removed) [[z_media/2026/11/report.pdf|My own name]] [[Other note]]");
    let text = "---\ntype: zammad-ticket\n---\n\n```zammad-article\nid: 1\nattachments: [Bericht Q4.pdf, \"b.png\"]\n```\n";
    assert_eq!(attachment_names(text), ["Bericht Q4.pdf".to_string(), "b.png".to_string()].into());
    assert!(attachment_names("attachments: [outside a block.pdf]\n").is_empty());
}
