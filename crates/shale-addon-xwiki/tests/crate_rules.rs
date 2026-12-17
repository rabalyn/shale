//! The rules of the XWiki crate (BUILD-054, BUILD-056, EXT-102, EXT-107, EXT-136, EXT-141, EXT-142): it depends on the protocol crate and external crates only, it has
//! no Markdown parser, no path into the vault (the only files it touches are the state it is given, the copies in the input folder and the files of the output
//! folder, all in `files.rs`), no network of its own and no program, it sends a `DELETE` to nothing but an attachment, and its manifest is a valid manifest
//! that declares one sink.

use shale_source_protocol::validate::Validate;
use shale_source_protocol::{Manifest, NoteForm, SinkChoose, SinkLogin, SinkRead, SinkWriteBack};
use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn manifest() -> Manifest {
    toml::from_str(&fs::read_to_string(root().join("manifest.toml")).unwrap()).expect("manifest.toml is a manifest")
}

// spec: EXT-141, BUILD-056
#[test]
fn ext_141_the_crate_depends_on_the_protocol_crate_and_external_crates_only_and_has_no_markdown_parser() {
    let doc: toml::Table = fs::read_to_string(root().join("Cargo.toml")).unwrap().parse().unwrap();
    assert_eq!(doc["package"]["name"].as_str(), Some("shale-addon-xwiki"));
    let mut deps: Vec<String> = Vec::new();
    for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(t) = doc.get(kind).and_then(|t| t.as_table()) {
            for (name, value) in t {
                deps.push(value.get("package").and_then(|p| p.as_str()).unwrap_or(name).to_string());
            }
        }
    }
    assert!(doc.get("target").is_none(), "no target-specific dependency has been looked at: add the check when there is one");
    let mut shale: Vec<&String> = deps.iter().filter(|d| d.as_str() == "shale" || d.starts_with("shale-")).collect();
    shale.sort();
    shale.dedup();
    assert_eq!(shale, ["shale-addon-sdk", "shale-fsio", "shale-source-protocol"], "an add-on depends on no Shale crate but the protocol, the add-on SDK and the file crate: {deps:?}");
    for parser in ["pulldown-cmark", "comrak", "markdown", "markdown-it", "cmark", "pulldown", "mdast", "markdown-rs"] {
        assert!(!deps.iter().any(|d| d == parser), "{parser}: the add-on carries no Markdown parser (EXT-149)");
    }
    let bins: Vec<&str> = doc["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert_eq!(bins, ["shale-source-xwiki"]);
}

/// The source files of the crate that are not tests, without their comments.
fn sources() -> Vec<(String, String)> {
    // `src/` and the submodules of `client.rs` (`src/client/`)
    let mut out: Vec<(String, String)> = ["src", "src/client"]
        .iter()
        .flat_map(|dir| fs::read_dir(root().join(dir)).unwrap().flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x == "rs") && !e.file_name().to_string_lossy().ends_with("_tests.rs") && e.file_name() != "fake_host.rs")
        .map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read_to_string(e.path()).unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")))
        .collect();
    out.sort();
    out
}

// spec: EXT-136, EXT-102
#[test]
fn ext_136_only_files_rs_touches_a_file_and_the_crate_never_asks_the_system_for_a_folder() {
    let files = sources();
    assert!(files.len() >= 15, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    let touches = ["std::fs", "fs::", "File::", "OpenOptions", "remove_file", "remove_dir", "create_dir", "read_dir", "set_permissions", "hard_link", "symlink", "std::os"];
    for (name, text) in &files {
        if name == "files.rs" {
            continue;
        }
        for t in touches {
            assert!(!text.contains(t), "{name} uses {t}: only files.rs touches a file");
        }
    }
    for (name, text) in &files {
        for t in ["current_dir", "home_dir", "temp_dir", "var_os", "env::var", "data_dir()"] {
            assert!(!text.contains(t), "{name} asks the system for a folder ({t}): the folders are given in `sink/push`");
        }
    }
    // files.rs removes nothing and writes only through the output folder it is given
    let files_rs = &files.iter().find(|f| f.0 == "files.rs").unwrap().1;
    assert!(!files_rs.contains("remove_") && files_rs.contains("Path::new(output)") && files_rs.contains("create_new"), "files.rs only makes files below the output folder and removes none");
}

// spec: EXT-107, EXT-135, EXT-136
#[test]
fn ext_135_the_crate_opens_no_connection_starts_no_program_has_no_unsafe_code_and_sets_no_login_header() {
    for (name, text) in sources() {
        for t in ["std::net", "TcpStream", "TcpListener", "UdpSocket", "std::process::Command", "Command::new", "unsafe ", "libc::"] {
            assert!(!text.contains(t), "{name} uses {t}: a sink reaches the network only through the host");
        }
        assert!(!text.contains("std::process") || name == "main.rs", "{name}");
        // the host adds the login: the helper never writes one (EXT-135)
        assert!(!text.to_ascii_lowercase().contains("\"authorization\"") && !text.to_ascii_lowercase().contains("\"cookie\"") || name == "config.rs", "{name} names a login header");
    }
}

// spec: EXT-142, XWIKI-004
#[test]
fn ext_142_a_delete_is_sent_by_one_function_and_only_to_the_address_of_an_attachment() {
    let sources = sources();
    let mut deletes: Vec<String> = Vec::new();
    for (name, text) in &sources {
        for (n, line) in text.lines().enumerate() {
            if line.contains("\"DELETE\"") {
                deletes.push(format!("{name}:{}", n + 1));
            }
        }
    }
    // the method name is in the list of writes (the form token) and in `delete_attachment`, nowhere else
    assert_eq!(deletes.len(), 2, "{deletes:?}");
    assert!(deletes.iter().all(|d| d.starts_with("client.rs:")), "{deletes:?}");
    let client = &sources.iter().find(|f| f.0 == "client.rs").unwrap().1;
    let at = client.find("pub fn delete_attachment").unwrap();
    let body = &client[at..at + client[at..].find("\n    }\n").unwrap()];
    assert!(body.contains("self.attachment_url(") && body.contains("\"DELETE\""), "{body}");
}

// spec: EXT-141, EXT-132
#[test]
fn ext_141_the_manifest_is_valid_declares_one_sink_with_the_rules_of_the_move_and_asks_for_no_capability() {
    let m = manifest();
    m.validate().unwrap();
    assert_eq!(m.id, "xwiki");
    assert_eq!(m.version, env!("CARGO_PKG_VERSION"), "the manifest and the crate are of one version");
    assert!(!m.capabilities.network && !m.capabilities.programs && !m.capabilities.oauth && !m.capabilities.notify, "{:?}", m.capabilities);
    assert!(m.default_enabled);
    assert!(m.importers.is_empty() && m.note_layout.is_none() && m.account_schema.is_none() && m.actions.is_empty());
    assert_eq!(m.sinks.len(), 1);
    let s = &m.sinks[0];
    assert_eq!((s.id.as_str(), s.choose.clone(), s.note_property.as_deref(), s.cli_alias.as_deref(), s.note_form.clone()), ("push", SinkChoose::PublishRules, Some("xwiki"), Some("xwiki"), NoteForm::Blocks));
    assert_eq!(s.reads, [SinkRead::Notes, SinkRead::Files]);
    assert_eq!(s.credentials, [SinkLogin::Basic, SinkLogin::Cookie]);
    assert_eq!(s.writes_back, [SinkWriteBack::State, SinkWriteBack::Status]);
    assert_eq!(s.limits.effective(), (1 << 20, 50 << 20), "a page of 1 MB and an attachment of 50 MB (XWIKI-013)");
    assert_eq!(s.secret_fields(), ["cookie", "password"]);
    assert_eq!(s.net_origin_field().as_deref(), Some("url"));
    assert_eq!(s.response_headers, ["XWiki-User", "XWiki-Form-Token"]);
    for key in ["xwiki-layout", "toc", "toc-start", "xwiki-children", "xwiki-attachments", "xwiki-grid", "xwiki-captions"] {
        assert!(s.page_keys.iter().any(|k| k == key), "{key}");
    }
    // what the helper is built with is the file
    assert_eq!(shale_addon_xwiki::MANIFEST, fs::read_to_string(root().join("manifest.toml")).unwrap());
}

// spec: XWIKI-160, EXT-152
#[test]
fn xwiki_160_the_manifest_lists_homes_with_x_disjoint_x_unique_and_home_keys() {
    let m = manifest();
    m.validate().unwrap();
    let s = &m.sinks[0];
    assert_eq!(s.home_keys.as_deref(), Some("homes[].home"), "the host takes the union of the homes for the plan, the marks and the new notes");
    let props = &s.settings_schema.as_ref().unwrap()["properties"];
    assert!(props.get("home").is_none() && props.get("space").is_none(), "the plain keys left the schema");
    let homes = &props["homes"];
    assert_eq!((homes["type"].as_str(), homes["maxItems"].as_u64(), homes["x-unique"].as_str()), (Some("array"), Some(20), Some("space")));
    let row = &homes["items"]["properties"];
    assert_eq!((row["home"]["format"].as_str(), row["home"]["x-disjoint"].as_bool(), row["home"]["type"].as_str()), (Some("vault-folder"), Some(true), Some("string")));
    assert_eq!(row["space"]["type"].as_str(), Some("string"));
}

// spec: TPL-050, TPL-053, EXT-127, EXT-153
#[test]
fn tpl_050_the_manifest_ships_the_five_office_templates_as_files_that_need_the_push_sink() {
    use shale_source_protocol::usable_templates;
    let m = manifest();
    let (usable, problems) = usable_templates(&m.templates);
    assert!(problems.is_empty(), "{problems:?}");
    let by_id: Vec<(&str, &str)> = usable.iter().map(|t| (t.id.as_str(), t.name.as_str())).collect();
    assert_eq!(by_id, [("encyclopedia", "Enzyklopädie"), ("minutes", "Besprechungsprotokoll"), ("article", "Artikel"), ("simple", "Einfache Seite"), ("techdoc", "Technische Dokumentation")]);
    for t in &usable {
        assert_eq!(t.group, "XWiki", "{}", t.id);
        // offered only while the sink is on; the page options go from a note made while it is off (EXT-153)
        assert_eq!(t.needs_sink.as_deref(), Some("push"), "{}", t.id);
        assert!(m.sinks.iter().any(|s| Some(s.id.as_str()) == t.needs_sink.as_deref()), "{}: names a sink of the manifest", t.id);
        assert!(t.front_keys.iter().all(|k| m.sinks[0].page_keys.contains(k)), "{}: only page options of the sink: {:?}", t.id, t.front_keys);
        assert!(t.front_keys.contains(&"xwiki-layout".to_string()), "{}", t.id);
        assert!(t.text.is_none(), "the source manifest names the file; the build writes the text into the copy that ships");
        let text = fs::read_to_string(root().join(&t.file)).unwrap_or_else(|e| panic!("{}: {e}", t.file));
        assert!(text.len() <= 256 * 1024 && !text.contains('\0') && !text.contains("'''"), "{}", t.file);
        assert!(text.contains(&format!("xwiki-layout: {}\n", t.id)), "{}: its layout is its id (TPL-050)", t.file);
    }
    let files: Vec<String> = fs::read_dir(root().join("templates")).unwrap().flatten().map(|e| format!("templates/{}", e.file_name().to_string_lossy())).collect();
    assert!(files.iter().all(|f| usable.iter().any(|t| &t.file == f)), "no file of templates/ that the manifest does not name: {files:?}");
}
