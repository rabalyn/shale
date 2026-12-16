//! The rules of the Zammad crate (BUILD-054, BUILD-056, EXT-102, EXT-106, EXT-107, EXT-109): it depends on the protocol crate and
//! external crates only, it has no path into the vault (the one module that touches a file is `state.rs`, and it only takes the
//! add-on's own data folder), no network of its own, and its manifest is a valid manifest that says what the specs say.

use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, CredentialScheme, FieldKind, Manifest};
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn manifest() -> Manifest {
    toml::from_str(&fs::read_to_string(root().join("manifest.toml")).unwrap()).expect("manifest.toml is a manifest")
}

// spec: EXT-106, BUILD-056
#[test]
fn ext_106_the_crate_depends_on_the_protocol_crate_and_external_crates_only() {
    let doc: toml::Table = fs::read_to_string(root().join("Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(doc["package"]["name"].as_str(), Some("shale-addon-zammad"));
    let mut deps: Vec<String> = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(t) = doc.get(kind).and_then(|t| t.as_table()) {
            for (name, value) in t {
                deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(name).to_string());
            }
        }
    }
    assert!(doc.get("target").is_none(), "no target-specific dependency has been looked at: add the check when there is one");
    assert!(deps.contains(&"shale-source-protocol".to_string()));
    let shale: Vec<&String> = deps.iter().filter(|d| d.as_str() == "shale" || d.starts_with("shale-")).collect();
    // the protocol crate and the pure domain helper crates of EXT-253 (BUILD-056), no other Shale crate
    // and the add-on SDK (EXT-250)
    let allowed = ["shale-source-protocol", "shale-addon-sdk", "shale-fsio", "shale-tzrule", "shale-ical", "shale-dav", "shale-people"];
    assert!(shale.iter().all(|d| allowed.contains(&d.as_str())), "an add-on depends on no Shale crate but the protocol and the helper crates: {deps:?}");
    assert!(!deps.iter().any(|d| d.starts_with("shale-addon-") && d != "shale-addon-sdk"), "{deps:?}");
    // the binary is the helper of BUILD-054
    let bins: Vec<&str> = doc["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(bins, ["shale-source-zammad"]);
}

/// The source files of the crate that are not tests: `src/*.rs` but the `*_tests.rs` files.
fn sources() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(root().join("src"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "rs") && !e.file_name().to_string_lossy().ends_with("_tests.rs"))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), strip_tests(&fs::read_to_string(e.path()).unwrap())))
        .collect();
    out.sort();
    out
}

/// A source without its `#[cfg(test)]` modules inline (and without its comments, which may name what the code must not do).
fn strip_tests(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("#[cfg(test)]") {
            break;
        }
        if !line.trim_start().starts_with("//") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

// spec: EXT-102, ZAM-036, ZAM-122, EXT-106
#[test]
fn ext_102_no_code_of_the_crate_but_its_state_module_touches_a_file_and_it_only_takes_the_data_folder() {
    let files = sources();
    assert!(files.len() >= 12, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    // what writes, removes, moves or opens a file, or reaches a folder
    let touches = ["std::fs", "fs::", "File::", "OpenOptions", "remove_file", "remove_dir", "create_dir", "read_dir", "set_permissions", "hard_link", "symlink", "std::os"];
    for (name, text) in &files {
        if name == "state.rs" {
            continue;
        }
        for t in touches {
            assert!(!text.contains(t), "{name} uses {t}: only state.rs touches a file (the add-on has no path into the vault; `vault/retire` is the only way it removes anything)");
        }
    }
    // state.rs: every function that touches a file takes the data folder or a path made from it; none builds a path from the vault
    let state = &files.iter().find(|f| f.0 == "state.rs").unwrap().1;
    for pub_fn in state.lines().filter(|l| l.trim_start().starts_with("pub fn ")) {
        assert!(!pub_fn.contains("vault_root") && !pub_fn.contains("root:") && !pub_fn.contains("addons_folder"), "{pub_fn}");
    }
    for t in ["current_dir", "home_dir", "temp_dir", "var_os", "env::var", "data_dir()"] {
        assert!(!state.contains(t), "state.rs asks the system for a folder ({t}): the data folder is given");
    }
    // the one place that asks for the working directory is the binary
    for (name, text) in &files {
        assert_eq!(text.contains("current_dir"), name == "main.rs", "{name}");
    }
}

// spec: EXT-107
#[test]
fn ext_107_the_crate_opens_no_connection_and_starts_no_program_and_has_no_unsafe_code() {
    for (name, text) in sources() {
        for t in ["std::net", "TcpStream", "TcpListener", "UdpSocket", "std::process::Command", "Command::new", "unsafe ", "libc::"] {
            assert!(!text.contains(t), "{name} uses {t}: the add-on reaches Zammad only through the host's `http/request`");
        }
        // (the helper may end itself with an exit code)
        assert!(!text.contains("std::process") || name == "main.rs", "{name}");
    }
}

// spec: EXT-106, EXT-107, EXT-094, EXT-095, EXT-104, EXT-111, EXT-114, ZAM-061
#[test]
fn ext_106_the_manifest_is_valid_asks_for_no_network_and_declares_the_credential_the_layout_and_the_account_schema() {
    let m = manifest();
    m.validate().unwrap();
    assert_eq!(m.id, "zammad");
    assert_eq!(m.protocol.min.to_string(), "1.0");
    assert_eq!(m.protocol.max.to_string(), "1.1", "the add-on uses protocol 1.1");
    assert!(!m.capabilities.network && !m.capabilities.programs && !m.capabilities.oauth, "it reaches Zammad only through the host (EXT-107): {:?}", m.capabilities);
    assert!(m.families.iter().all(|f| f.as_str() == "ticket"));
    // EXT-094: the token is the host's: the scheme is `Token token=<value>` and no sign-in step asks for a password
    let c = m.credential.as_ref().expect("a credential declaration");
    assert_eq!((c.field.as_str(), &c.scheme), ("token", &CredentialScheme::Token));
    // EXT-095: the identity keys are the ones the notes have today, so no note is rewritten
    let l = m.note_layout.as_ref().expect("a note layout");
    assert_eq!(l.identity_keys, ["zammad-account", "zammad-id"]);
    assert_eq!((l.hash_key.as_deref().unwrap_or_default(), l.frozen_key.as_deref(), l.count_key.as_deref(), l.files_folder_key.as_deref()), ("zammad-hash", Some("zammad-anonymized"), Some("articles"), Some("number")));
    assert_eq!((l.person_heading.as_str(), l.block_info.as_deref().unwrap_or_default(), l.block_id_key.as_str()), ("## My notes", "zammad-article", "id"));
    assert_eq!(l.union_keys, ["zammad-queries"], "`people` is written whole, so a person no longer named drops out (ZAM-056, EXT-095)");
    assert_eq!((l.prefix_lists[0].key.as_str(), l.prefix_lists[0].prefix.as_str()), ("tags", "zammad/"));
    assert_eq!(l.volatile_block_keys, ["attachments"]);
    assert_eq!(l.list_keys, ["zammad-updated-at", "zammad-queries", "zammad-anonymized", "zammad-state-type"], "what `vault/list` may answer, EXT-102; the type of the state tells the full run of ZAM-059 which notes lack it");
    // every key the add-on proposes is owned by the layout, by name or by prefix
    for k in
        ["type", "zammad-account", "zammad-id", "zammad-url", "number", "title", "state", "priority", "group", "owner", "customer", "people", "organization", "tags", "created", "updated", "closed", "zammad-queries", "zammad-updated-at"]
    {
        assert!(l.owned_keys.iter().any(|o| o == k) || l.owned_prefixes.iter().any(|p| k.starts_with(p.as_str())), "{k} is not owned by the layout");
    }
    // ZAM-061, EXT-111, EXT-114: the people of the tickets are a family of their own, which is an address book
    let layouts = m.layouts();
    assert_eq!(layouts.len(), 2, "the tickets and the contacts");
    let c = layouts[1];
    assert_eq!((c.family.as_deref(), c.folder.as_deref(), c.subfolder.as_deref()), (Some("contact"), Some("Zammad-Kontakte"), None));
    assert_eq!(c.identity_keys, ["zammad-account", "zammad-user-id"]);
    assert_eq!(c.owned_keys, shale_addon_zammad::people::OWNED, "the owned keys of today's contact notes, in the order the proposal has them");
    assert_eq!((c.hash_key.as_deref(), c.block_info.as_deref(), c.frozen_key.as_deref(), c.count_key.as_deref()), (None, None, None, None), "no fingerprint, no sections");
    assert!(c.owned_prefixes.is_empty() && c.union_keys.is_empty() && c.prefix_lists.is_empty());
    assert_eq!(c.leading_union_keys, ["emails"], "the current address first, then those the note had");
    let book = c.address_book.as_ref().expect("an address book");
    assert_eq!((book.kind.as_str(), book.name.as_str()), ("zammad", "Zammad contacts"));
    // EXT-104: the form: a secret token, the queries as a list of records, the size cap and the other settings
    let s = m.account_schema.as_ref().expect("an account schema");
    let field = |id: &str| s.fields.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("no field {id}"));
    assert_eq!(field("token").kind, FieldKind::Secret);
    let queries = field("queries");
    assert_eq!(queries.kind, FieldKind::List);
    assert_eq!(queries.fields.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["name", "text", "paused"], "the columns of the record are the fields of `Query`");
    for id in ["max_file_mb", "ask_above", "max_age_days"] {
        assert_eq!(field(id).kind, FieldKind::Number);
    }
    assert!(s.fields.iter().all(|f| f.id != "margin_days"), "the overlap of a run is fixed: the form has no look-back days (ZAM-032)");
    let row = queries.row_action.as_ref().expect("the queries have the preview button (ZAM-015)");
    assert_eq!((row.action.as_str(), row.params.get("text").map(String::as_str)), ("preview", Some("text")));
    assert_eq!(field("extra_fields").kind, FieldKind::Text);
    assert_eq!(field("user_id_field").kind, FieldKind::Text, "the attribute of the Zammad user that holds the organisation's user ID (ZAM-063)");
    // the actions the form uses
    assert_eq!(m.actions.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["check", "examples", "preview"]);
    // the buttons of the form (#1101): the check and the examples are the account's, the preview is the button of a row
    assert_eq!(m.actions.iter().filter(|a| a.account).map(|a| (a.id.as_str(), a.label.as_str())).collect::<Vec<_>>(), [("check", "Check the account"), ("examples", "Add an example")]);
    // what the helper is built with is the file
    assert_eq!(shale_addon_zammad::MANIFEST, fs::read_to_string(root().join("manifest.toml")).unwrap());
    assert_eq!(m.version, env!("CARGO_PKG_VERSION"), "the manifest and the crate are of one version");
}

// spec: EXT-121, ZAM-123, ZAM-059
#[test]
fn ext_121_the_manifest_declares_the_tree_view_of_the_tickets_and_every_key_of_it_is_owned() {
    let m = manifest();
    let v = m.note_layout.as_ref().and_then(|l| l.view.as_ref()).expect("the ticket layout has a view");
    assert_eq!((v.group_key.as_str(), v.group_separator.as_deref(), v.date_key.as_deref(), v.state_key.as_deref(), v.state_type_key.as_deref()), ("group", Some("::"), Some("created"), Some("state"), Some("zammad-state-type")));
    assert_eq!(v.header_keys, ["state", "priority", "group", "customer", "owner", "people", "organization", "created", "updated", "closed"]);
    let filters: Vec<_> = v.filters.iter().map(|f| (f.keys.iter().map(String::as_str).collect::<Vec<_>>(), f.kind.as_str(), f.via.as_ref().map(|v| (v.key.as_str(), v.family.as_str())))).collect();
    assert_eq!(
        filters,
        [(vec!["customer", "owner", "people"], "person", None), (vec!["organization"], "choice", None), (vec!["tags"], "tag", None), (vec!["department"], "choice", Some(("customer", "contact"))),],
        "the department is the customer's: read through `customer` from the contact family"
    );
    // (`validate` of the manifest checked that every key but the department is owned by the ticket family and the department by the contacts)
    m.validate().unwrap();
    assert!(m.note_layouts[0].view.is_none(), "the contacts have no tree");
}

// spec: EXT-125, ZAM-126
#[test]
fn zam_126_the_manifest_names_the_key_of_the_ticket_address_and_it_is_owned() {
    let m = manifest();
    let tickets = m.note_layout.as_ref().expect("the ticket layout");
    assert_eq!(tickets.source_url_key.as_deref(), Some("zammad-url"));
    assert!(tickets.owned_prefixes.iter().any(|p| "zammad-url".starts_with(p.as_str())), "an owned key, by its prefix");
    assert!(m.note_layouts[0].source_url_key.is_none(), "the contacts have no address of this kind");
    m.validate().unwrap();
}

// spec: EXT-106, EXT-004
#[test]
fn ext_106_the_hello_of_the_helper_lists_the_features_of_1_1_and_the_manifests_id_and_version() {
    let h = shale_addon_zammad::server::hello();
    assert_eq!(h.features, feature::V1_1.iter().chain([&feature::SYNC_PENDING]).map(|f| f.to_string()).collect::<Vec<_>>(), "the features of 1.1 and `sync-pending` (EXT-289)");
    let e = h.extension.unwrap();
    assert_eq!((e.id.as_str(), e.version.as_str()), (manifest().id.as_str(), manifest().version.as_str()));
    // EXT-004: the hash of the manifest text, which the host compares with the manifest it read
    assert_eq!(e.manifest_hash, shale_addon_zammad::state::sha256_hex(&fs::read_to_string(root().join("manifest.toml")).unwrap()));
    assert_eq!(e.manifest_hash.len(), 64);
    assert!(Path::new(env!("CARGO_MANIFEST_DIR")).join("manifest.toml").is_file());
}

// spec: ZAM-067, EXT-114
#[test]
fn zam_067_the_crate_names_no_key_of_the_matching_and_no_family_but_its_own() {
    // the keys of the matching with the own address book are the host's: no code of the crate names one, so it neither reads nor writes an own note
    let matching = ["own-contact", "own-contact-match", "own-contact-possible"];
    for (name, text) in sources() {
        assert!(!text.contains("own-contact"), "{name} names a key of the matching (ZAM-065, ZAM-067)");
    }
    let m = manifest();
    for l in m.layouts() {
        for k in matching {
            assert!(!l.owned_keys.iter().any(|o| o == k) && !l.owned_prefixes.iter().any(|p| k.starts_with(p.as_str())), "a family owns {k}");
        }
    }
    // it proposes, lists and retires only the families it declares: the one name of a family in the code is the const of its contacts
    let declared: Vec<&str> = m.layouts().iter().filter_map(|l| l.family.as_deref()).collect();
    assert_eq!(declared, ["contact"], "the main family names none, the contacts are `contact`");
    for (name, text) in sources() {
        for line in text.lines().filter(|l| l.contains("family: Some(") || l.contains("Some(FAMILY)")) {
            assert!(line.contains("FAMILY"), "{name} names a family other than the const of its contacts: {line}");
        }
    }
    assert_eq!(shale_addon_zammad::people::FAMILY, declared[0]);
    // nothing of a note's own text is read: the vault is reached only through `vault/propose`, `vault/list` (identity keys) and `vault/retire`
    for (name, text) in sources() {
        assert!(!text.contains("vault/read") && !text.contains("VAULT_READ"), "{name}");
    }
}

// spec: EXT-157
#[test]
fn ext_157_the_manifest_declares_the_note_types_of_the_notes_it_writes_and_every_one_is_usable() {
    let m = manifest();
    let (good, problems) = shale_source_protocol::usable_note_types("zammad", &m.note_types, &["email", "person"]);
    assert!(problems.is_empty(), "{problems:?}");
    let values: Vec<&str> = good.iter().map(|t| t.value.as_str()).collect();
    assert_eq!(values, ["zammad-ticket", "zammad-contact"], "the `type:` of a ticket note and of a contact note");
}
