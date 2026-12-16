use super::*;
use crate::v1::{feature, Manifest};
use serde_json::json;

const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn decl() -> SinkDecl {
    serde_json::from_value(json!({
        "id": "push",
        "name": "XWiki",
        "push_label": "Push to the XWiki",
        "note_property": "xwiki",
        "reads": ["notes", "files"],
        "credentials": ["basic", "cookie"],
        "writes_back": ["state", "status"],
        "cli_alias": "xwiki",
        "settings_schema": {"type": "object", "properties": {
            "url": {"type": "string", "net_origin": true},
            "password": {"type": "string", "secret": true},
            "cookie": {"type": "string", "secret": true},
            "space": {"type": "string", "default": "Shale"}
        }}
    }))
    .unwrap()
}

fn with(f: impl Fn(&mut Value)) -> Result<(), ValidationError> {
    let mut v = serde_json::to_value(decl()).unwrap();
    f(&mut v);
    serde_json::from_value::<SinkDecl>(v).unwrap().validate()
}

// spec: EXT-150
#[test]
fn ext_150_the_manifest_key_describe_reads_defaults_to_false_and_an_old_reader_ignores_it() {
    assert!(!decl().describe, "off by default");
    assert!(with(|v| v["describe"] = json!(true)).is_ok());
    let mut on_value = serde_json::to_value(decl()).unwrap();
    on_value["describe"] = json!(true);
    let on: SinkDecl = serde_json::from_value(on_value.clone()).unwrap();
    assert!(on.describe);
    assert!(serde_json::to_value(decl()).unwrap().get("describe").is_none(), "a sink that does not describe writes no key");
    assert_eq!(serde_json::to_value(&on).unwrap()["describe"], json!(true));
    // an older reader knows no `describe` and no `deny_unknown_fields`: it reads the rest of the declaration
    on_value["future"] = json!(1);
    assert_eq!(serde_json::from_value::<SinkDecl>(on_value).unwrap().id, "push");
    assert!(SINK_METHODS.contains(&SINK_DESCRIBE));
    let p: SinkDescribe = serde_json::from_value(json!({"sink": "push", "settings": {"password": {"stored": false}}, "sample": {"key": "a/b.md", "title": "b"}, "x": 1})).unwrap();
    assert_eq!(p.sample, Some(DescribeSample { key: "a/b.md".into(), title: "b".into() }));
    assert_eq!(serde_json::from_value::<SinkDescribe>(json!({"sink": "push"})).unwrap().sample, None);
}

// spec: EXT-150
#[test]
fn ext_150_the_answer_is_cut_to_3_lines_of_200_characters_without_control_characters_or_markup() {
    let d = SinkDescribed { lines: vec!["x".repeat(300), "a\u{1b}[31mb\u{0}\n<b>c</b>".into(), "  ".into(), "two".into(), "three".into(), "four".into()] };
    let lines = d.cleaned();
    assert_eq!(lines.len(), MAX_DESCRIBE_LINES, "at most 3 lines, an empty one is not counted");
    assert_eq!(lines[0].chars().count(), MAX_DESCRIBE_LINE);
    assert_eq!(lines[1], "a[31mbbc/b");
    assert_eq!(lines[2], "two");
    assert!(lines.iter().all(|l| !l.chars().any(char::is_control) && !l.contains(['<', '>'])));
    assert_eq!(SinkDescribed::default().cleaned(), Vec::<String>::new());
}

// spec: EXT-135
#[test]
fn ext_135_a_sink_names_at_most_8_response_headers_that_start_with_x_and_never_one_that_sets_a_cookie() {
    assert!(with(|v| v["response_headers"] = json!(["XWiki-User", "XWiki-Form-Token", "X-Other"])).is_ok());
    assert!(with(|v| v["response_headers"] = json!((0..9).map(|n| format!("X-H{n}")).collect::<Vec<_>>())).is_err(), "nine are too many");
    for bad in ["Set-Cookie", "Authorization", "ETag", "X Space", "X-Ünï", ""] {
        assert!(with(|v| v["response_headers"] = json!([bad])).is_err(), "{bad:?}");
    }
    assert!(decl().response_headers.is_empty(), "none by default");
}

// spec: EXT-132
#[test]
fn ext_132_a_manifest_with_a_sink_reads_and_an_old_reader_ignores_it() {
    let m: Manifest = serde_json::from_value(json!({
        "id": "xwiki", "version": "1", "protocol": {"min": "1.0", "max": "1.1"},
        "sinks": [serde_json::to_value(decl()).unwrap()],
        "future": 1
    }))
    .unwrap();
    assert_eq!(m.sinks.len(), 1);
    assert_eq!(m.sinks[0].key("xwiki"), "xwiki/push");
    assert_eq!(m.sinks[0].secret_fields(), ["cookie", "password"]);
    assert_eq!(m.sinks[0].net_origin_field().as_deref(), Some("url"));
    assert!(m.validate().is_ok());
    assert_eq!(serde_json::from_value::<Manifest>(serde_json::to_value(&m).unwrap()).unwrap(), m);
    // an older reader has no `sinks` field and no `deny_unknown_fields`: the table is dropped, the rest is read
    let old: Manifest = serde_json::from_value(json!({"id": "xwiki", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}})).unwrap();
    assert!(old.sinks.is_empty());
}

// spec: EXT-132
#[test]
fn ext_132_a_sink_with_a_bad_key_or_an_unknown_choose_is_refused() {
    assert_eq!(decl().choose, SinkChoose::PublishRules, "the default");
    assert_eq!(with(|v| v["id"] = "Push/../".into()).unwrap_err().field, "sink.id");
    assert_eq!(with(|v| v["choose"] = "everything".into()).unwrap_err().field, "sink.choose");
    assert_eq!(with(|v| v["push_label"] = "x".repeat(81).into()).unwrap_err().field, "sink.push_label");
    assert_eq!(with(|v| v["name"] = "a\nb".into()).unwrap_err().field, "sink.name");
    assert_eq!(with(|v| v["credentials"] = json!(["kerberos"])).unwrap_err().field, "sink.credentials");
    assert_eq!(with(|v| v["note_property"] = "a b".into()).unwrap_err().field, "sink.note_property");
    assert_eq!(with(|v| v["limits"] = json!({"note_bytes": 0})).unwrap_err().field, "sink.limits");
}

// spec: EXT-132
#[test]
fn ext_132_a_secret_field_must_be_a_string_without_a_default_and_a_login_needs_one() {
    let err = with(|v| v["settings_schema"]["properties"]["password"]["type"] = "integer".into()).unwrap_err();
    assert_eq!(err.field, "sink.settings_schema.password");
    let err = with(|v| v["settings_schema"]["properties"]["password"]["default"] = "hunter2".into()).unwrap_err();
    assert!(err.reason.contains("no default"), "{err}");
    let err = with(|v| v["settings_schema"]["properties"]["password"]["secret"] = false.into()).unwrap_err();
    assert!(err.reason.contains("secret field named password"), "{err}");
    let err = with(|v| v["settings_schema"]["properties"]["space"]["net_origin"] = true.into()).unwrap_err();
    assert!(err.reason.contains("more than one"), "{err}");
    assert!(with(|v| {
        v.as_object_mut().unwrap().remove("settings_schema");
    })
    .is_err());
}

// spec: EXT-132
#[test]
fn ext_132_sink_ids_and_aliases_are_unique() {
    let a = decl();
    let mut b = decl();
    assert!(check_sinks(std::slice::from_ref(&a)).is_ok());
    assert_eq!(check_sinks(&[a.clone(), b.clone()]).unwrap_err().field, "sink.id");
    b.id = "other".into();
    assert_eq!(check_sinks(&[a, b]).unwrap_err().field, "sink.cli_alias");
}

// spec: EXT-134
#[test]
fn ext_134_a_manifest_may_lower_the_limits_but_not_raise_them() {
    assert_eq!(SinkLimits::default().effective(), (4 << 20, 100 << 20));
    let l = SinkLimits { note_bytes: Some(1 << 20), file_bytes: Some(50 << 20) };
    assert_eq!(l.effective(), (1 << 20, 50 << 20));
    let l = SinkLimits { note_bytes: Some(u64::MAX), file_bytes: Some(u64::MAX) };
    assert_eq!(l.effective(), (MAX_NOTE_BYTES, MAX_FILE_BYTES));
}

// spec: EXT-134
#[test]
fn ext_134_an_entry_has_a_vault_relative_key_a_hash_and_a_render_has_its_block() {
    let note = SinkEntry { key: "a/b.md".into(), kind: EntryKind::Note, size: 3, sha256: HASH.into(), title: "B".into(), block: None, source_sha256: None, format: None };
    assert!(note.validate().is_ok());
    for key in ["", "/a.md", "a/../b.md", "a\\b.md", "a//b.md"] {
        assert_eq!(SinkEntry { key: key.into(), ..note.clone() }.validate().unwrap_err().field, "entry.key", "{key:?}");
    }
    assert_eq!(SinkEntry { sha256: "ABC".into(), ..note.clone() }.validate().unwrap_err().field, "entry.sha256");
    assert_eq!(SinkEntry { kind: EntryKind::Other("x".into()), ..note.clone() }.validate().unwrap_err().field, "entry.kind");
    let render = SinkEntry { kind: EntryKind::Render, block: Some(2), source_sha256: Some(HASH.into()), format: Some("svg".into()), ..note.clone() };
    assert!(render.validate().is_ok());
    assert_eq!(SinkEntry { block: None, ..render.clone() }.validate().unwrap_err().field, "entry.block");
    assert_eq!(SinkEntry { block: Some(1), ..note.clone() }.validate().unwrap_err().field, "entry.block");
    assert_eq!(SinkEntry { format: Some("gif".into()), ..render }.validate().unwrap_err().field, "entry.format");
}

// spec: EXT-134
#[test]
fn ext_134_a_page_has_at_most_500_entries() {
    let e = SinkEntry { key: "a.md".into(), kind: EntryKind::Note, size: 1, sha256: HASH.into(), title: String::new(), block: None, source_sha256: None, format: None };
    let mut page = SinkEntriesPage { entries: vec![e; PLAN_PAGE], total: 900 };
    assert!(page.validate().is_ok());
    page.entries.push(page.entries[0].clone());
    assert_eq!(page.validate().unwrap_err().field, "entries");
    let line = serde_json::to_string(&SinkEntriesPage { entries: vec![page.entries[0].clone(); PLAN_PAGE], total: 900 }).unwrap();
    assert!(line.len() < 1 << 20, "a page of 500 entries is under 1 MiB");
}

// spec: EXT-135
#[test]
fn ext_135_the_push_params_carry_a_secret_only_as_stored_true_and_no_method_gives_one_out() {
    let p: SinkPush = serde_json::from_value(json!({"run": "r1", "sink": "xwiki/push", "input": "in", "settings": {"password": {"stored": true}}})).unwrap();
    assert_eq!(p.mode, SinkMode::Push);
    assert!(!p.dry_run);
    assert_eq!(p.settings["password"], json!({"stored": true}));
    assert!(p.validate().is_ok());
    for m in SINK_METHODS {
        assert!(m.starts_with("sink/") && !m.contains("secret"), "{m}");
    }
}

// spec: EXT-137
#[test]
fn ext_137_the_outcome_maps_to_exit_codes_0_3_1_4() {
    assert_eq!([SinkOutcome::Done, SinkOutcome::Partly, SinkOutcome::Failed, SinkOutcome::Auth].map(|o| o.exit_code()), [0, 3, 1, 4]);
    assert_eq!(SinkOutcome::Other("later".into()).exit_code(), 1);
    assert_eq!(push_task_key("xwiki", "push"), "xwiki/push-push");
    assert_eq!(check_task_key("xwiki", "push"), "xwiki/push-check");
}

// spec: EXT-137
#[test]
fn ext_137_lines_and_texts_over_their_limits_are_cut_and_control_characters_are_made_plain() {
    let r = SinkResult {
        outcome: SinkOutcome::Partly,
        counts: (0..30).map(|i| SinkCount { label: format!("c{i}{}", "x".repeat(60)), n: i }).collect(),
        summary: format!("one\ntwo\u{1b}[31m{}", "y".repeat(600)),
        lines: (0..2100)
            .map(|i| SinkLine {
                level: if i == 0 { LineLevel::Other("fatal".into()) } else { LineLevel::Error },
                entry: Some("a\n.md".into()),
                text: "z".repeat(700),
                url: Some(if i == 1 { "javascript:alert(1)".into() } else { "https://wiki.example/x".into() }),
            })
            .collect(),
    };
    let c = r.cleaned();
    assert_eq!(c.counts.len(), MAX_COUNTS);
    assert!(c.counts.iter().all(|c| c.label.chars().count() <= MAX_COUNT_LABEL));
    assert_eq!(c.lines.len(), MAX_LINES);
    assert!(c.lines.iter().all(|l| l.text.chars().count() <= MAX_LINE));
    assert!(c.summary.chars().count() <= MAX_LINE && !c.summary.contains(['\n', '\u{1b}']));
    assert_eq!(c.lines[0].level, LineLevel::Warn, "an unknown level is a warning");
    assert_eq!(c.lines[0].entry.as_deref(), Some("a .md"));
    assert_eq!(c.lines[1].url, None, "only https is shown");
    assert_eq!(c.lines[2].url.as_deref(), Some("https://wiki.example/x"));
}

// spec: EXT-137
#[test]
fn ext_137_a_shown_url_is_https_or_this_computer_without_a_login_in_it() {
    for ok in ["https://wiki.example/bin/view/A", "http://localhost:8080/x", "http://127.0.0.1/", "http://[::1]:1/"] {
        assert!(shown_url(ok), "{ok}");
    }
    for bad in ["http://wiki.example/", "https://user:pw@wiki.example/", "https://a b", "file:///etc/passwd", "http://localhost.evil.example/", "https://x\u{7}"] {
        assert!(!shown_url(bad), "{bad}");
    }
}

// spec: EXT-139
#[test]
fn ext_139_the_sink_messages_round_trip_and_unknown_fields_are_ignored() {
    assert_eq!(feature::SINKS, "sinks");
    let r: SinkResult = serde_json::from_value(json!({"outcome": "done", "summary": "ok", "future": 1, "counts": [{"label": "created", "n": 2, "more": 1}]})).unwrap();
    assert_eq!(r.counts[0].n, 2);
    assert_eq!(serde_json::from_value::<SinkResult>(serde_json::to_value(&r).unwrap()).unwrap(), r);
    let o: SinkOpen = serde_json::from_value(json!({"run": "r", "key": "a.md", "x": 1})).unwrap();
    assert_eq!(o.block, None);
    let c: SinkChecked = serde_json::from_value(json!({"text": "XWiki 18.4.8", "ok": true, "x": 1})).unwrap();
    assert!(c.ok);
    // a name this version does not know is kept, not an error (EXT-004)
    let m: SinkMode = serde_json::from_value(json!("sync")).unwrap();
    assert_eq!(m, SinkMode::Other("sync".into()));
}

// spec: EXT-134
#[test]
fn ext_134_a_request_body_may_name_a_copy_of_the_input_folder_and_not_together_with_a_text_body() {
    use crate::v1::HttpRequest;
    let mut r: HttpRequest = serde_json::from_value(json!({"account": "push", "method": "POST", "url": "https://w.example/x", "from_input": "00003.bin"})).unwrap();
    assert!(r.validate().is_ok());
    assert_eq!(serde_json::to_value(&r).unwrap()["from_input"], "00003.bin");
    for bad in ["", "../x", "a/b", ".hidden", "a b", "/abs"] {
        r.from_input = Some(bad.into());
        assert_eq!(r.validate().unwrap_err().field, "http.from_input", "{bad:?}");
    }
    r.from_input = Some("00003.bin".into());
    r.body = Some("text".into());
    assert_eq!(r.validate().unwrap_err().field, "http.from_input");
    // an older request has none and is unchanged on the wire
    let old: HttpRequest = serde_json::from_value(json!({"account": "a", "method": "GET", "url": "https://z.example/"})).unwrap();
    assert!(old.from_input.is_none() && serde_json::to_value(&old).unwrap().get("from_input").is_none());
}

// spec: EXT-132
#[test]
fn ext_132_a_sink_names_the_form_of_its_notes_and_the_page_keys_it_reads() {
    assert_eq!(decl().note_form, NoteForm::Markdown, "the default");
    assert!(decl().page_keys.is_empty());
    assert!(with(|v| {
        v["note_form"] = "blocks".into();
        v["page_keys"] = json!(["toc", "xwiki-layout"]);
    })
    .is_ok());
    assert_eq!(with(|v| v["note_form"] = "html".into()).unwrap_err().field, "sink.note_form");
    assert_eq!(with(|v| v["page_keys"] = json!(["a b"])).unwrap_err().field, "sink.page_keys");
}

// spec: EXT-140
#[test]
fn ext_140_the_cookie_texts_of_the_schema_are_a_cookie_name_and_plain_help_or_the_manifest_is_refused() {
    let cookie = |bare: Value, help: Value| with(|v| v["settings_schema"]["properties"]["cookie"] = json!({"type": "string", "secret": true, "bare_name": bare, "paste_help": help}));
    assert!(cookie(json!("JSESSIONID"), json!("Copy the value of the cookie.")).is_ok());
    assert!(with(|v| v["settings_schema"]["properties"]["cookie"]["bare_name"] = json!("SID")).is_ok(), "each text alone is fine");
    assert!(with(|v| v["settings_schema"]["properties"]["cookie"]["paste_help"] = json!("Help.")).is_ok());
    let long = "x".repeat(301);
    for bad in [json!(""), json!("a b"), json!("a=b"), json!("a;b"), json!("x".repeat(65)), json!("Ünï"), json!(7)] {
        assert!(cookie(bad.clone(), json!("ok")).is_err(), "bare_name {bad}");
    }
    assert!(cookie(json!("SID"), json!("x".repeat(300))).is_ok(), "300 characters are the limit");
    for bad in [json!(""), json!("   "), json!(long), json!("a\nb"), json!("a\u{1b}[31mb"), json!("<b>bold</b>"), json!("a > b"), json!(7)] {
        assert!(cookie(json!("SID"), bad.clone()).is_err(), "paste_help {bad}");
    }
    // the texts belong to the property named cookie: another property may carry any key
    assert!(with(|v| v["settings_schema"]["properties"]["space"]["bare_name"] = json!("a b")).is_ok());
}

// spec: EXT-151
#[test]
fn ext_151_only_reads_an_old_reader_ignores_it_and_the_limits_hold() {
    let base = json!({"run": "r1", "sink": "xwiki/push", "input": "in"});
    let full: SinkPush = serde_json::from_value(base.clone()).unwrap();
    assert!(full.only.is_none() && serde_json::to_value(&full).unwrap().get("only").is_none(), "absent stays absent on the wire");
    let mut with_only = base;
    with_only["only"] = json!(["a.md", "b/c.md"]);
    let p: SinkPush = serde_json::from_value(with_only.clone()).unwrap();
    assert_eq!(p.only.as_deref(), Some(&["a.md".to_string(), "b/c.md".to_string()][..]));
    assert!(p.validate().is_ok());
    assert_eq!(serde_json::to_value(&p).unwrap()["only"], with_only["only"]);
    // a reader of the older shape (no `only` field) takes the same line and ignores the key
    #[derive(serde::Deserialize)]
    struct Old {
        run: String,
    }
    assert_eq!(serde_json::from_value::<Old>(with_only).unwrap().run, "r1");
    let many: Vec<String> = (0..MAX_ONLY).map(|i| format!("n{i}.md")).collect();
    assert!(check_only(&many).is_ok());
    let mut over = many;
    over.push("one-more.md".into());
    assert!(check_only(&over).is_err());
    let mut bad = p;
    bad.only = Some(over);
    assert_eq!(bad.validate().unwrap_err().field, "push.only");
    bad.only = Some(vec!["a.md".into(), "a.md".into()]);
    assert!(check_only(bad.only.as_deref().unwrap()).unwrap_err().contains("twice"));
    assert_eq!(bad.validate().unwrap_err().field, "push.only");
}

// spec: EXT-152
#[test]
fn ext_152_home_keys_names_a_text_or_a_text_field_of_the_rows_of_a_list_and_is_checked_against_the_schema() {
    let homes = |v: &mut Value| {
        v["settings_schema"]["properties"]["homes"] = json!({"type": "array", "maxItems": 5, "items": {"type": "object", "properties": {"home": {"type": "string", "format": "vault-folder", "default": "", "description": "d"}, "on": {"type": "boolean", "default": true, "description": "d"}}}});
    };
    assert!(decl().home_keys.is_none() && decl().home_key_parts().is_none(), "absent by default: an older reader ignores it");
    assert!(with(|v| v["home_keys"] = json!("space")).is_ok(), "a plain key");
    let mut v = serde_json::to_value(decl()).unwrap();
    homes(&mut v);
    v["home_keys"] = json!("homes[].home");
    let d: SinkDecl = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(d.home_key_parts(), Some((Some("homes"), "home")));
    assert!(d.validate().is_ok());
    assert_eq!(serde_json::from_value::<SinkDecl>(serde_json::to_value(&d).unwrap()).unwrap(), d);
    for (keys, why) in [
        ("nothing", "not a text property"),
        ("homes[].on", "not a text field"),
        ("homes[].missing", "not a text field"),
        ("space[].home", "not a text field"),
        ("homes[].", "plain key name"),
        ("[].home", "plain key name"),
        ("a b", "plain key name"),
    ] {
        v["home_keys"] = json!(keys);
        let e = serde_json::from_value::<SinkDecl>(v.clone()).unwrap().validate().unwrap_err().to_string();
        assert!(e.contains(why), "{keys}: {e}");
    }
    let mut none = serde_json::to_value(decl()).unwrap();
    none.as_object_mut().unwrap().remove("settings_schema");
    none["home_keys"] = json!("home");
    assert!(serde_json::from_value::<SinkDecl>(none).unwrap().validate().is_err());
}

// spec: EXT-156
#[test]
fn ext_156_outside_is_absent_when_empty_an_old_helper_reads_the_params_and_the_cap_holds() {
    let base = json!({"run": "r1", "sink": "xwiki/push", "input": "in"});
    let full: SinkPush = serde_json::from_value(base.clone()).unwrap();
    let wire = serde_json::to_value(&full).unwrap();
    assert!(full.outside.is_empty() && !full.outside_truncated && wire.get("outside").is_none() && wire.get("outside_truncated").is_none(), "absent stays absent on the wire");
    let mut with = base;
    with["outside"] = json!([{"key": "Elsewhere/A.md", "sha256": "ab"}]);
    with["outside_truncated"] = json!(true);
    let p: SinkPush = serde_json::from_value(with.clone()).unwrap();
    assert_eq!((p.outside.clone(), p.outside_truncated), (vec![SinkOutside { key: "Elsewhere/A.md".into(), sha256: "ab".into() }], true));
    assert_eq!(serde_json::to_value(&p).unwrap()["outside"], with["outside"]);
    assert!(p.validate().is_ok());
    // a reader of the older shape takes the same line and ignores both keys
    #[derive(serde::Deserialize)]
    struct Old {
        run: String,
    }
    assert_eq!(serde_json::from_value::<Old>(with).unwrap().run, "r1");
    let mut over = p;
    over.outside = (0..=MAX_OUTSIDE).map(|i| SinkOutside { key: format!("n{i}.md"), sha256: String::new() }).collect();
    assert!(over.validate().is_err(), "more than 1000 are refused");
    over.outside.pop();
    assert!(over.validate().is_ok());
}

// spec: EXT-200
#[test]
fn ext_200_held_back_is_absent_when_empty_a_params_without_it_parses_an_older_reader_ignores_it_and_the_cap_and_the_keys_hold() {
    let base = json!({"run": "r1", "sink": "xwiki/push", "input": "in"});
    let none: SinkPush = serde_json::from_value(base.clone()).unwrap();
    assert!(none.held_back.is_empty(), "a host that does not send the field (an older Shale) is no list");
    assert!(serde_json::to_value(&none).unwrap().get("held_back").is_none(), "absent stays absent on the wire");
    let mut with = base;
    with["held_back"] = json!([{"note": "Team/A.md", "files": ["z_media/plan.pdf"]}]);
    let p: SinkPush = serde_json::from_value(with.clone()).unwrap();
    assert_eq!(p.held_back, vec![SinkHeld { note: "Team/A.md".into(), files: vec!["z_media/plan.pdf".into()] }]);
    assert_eq!(serde_json::to_value(&p).unwrap()["held_back"], with["held_back"]);
    assert!(p.validate().is_ok());
    // a reader of the older shape takes the same line and ignores the key
    #[derive(serde::Deserialize)]
    struct Old {
        run: String,
    }
    assert_eq!(serde_json::from_value::<Old>(with).unwrap().run, "r1");
    // a key only has to be a name to compare: not empty, no NUL; a backslash is a file name on Linux and the plan takes it as an entry, so the push must not fail for it
    for bad in ["", "x\0y"] {
        let mut worse = p.clone();
        worse.held_back[0].files = vec![bad.to_string()];
        assert!(worse.validate().is_err(), "{bad:?} is no file key");
    }
    let mut worse = p.clone();
    worse.held_back[0].note = String::new();
    assert!(worse.validate().is_err(), "nor a note key");
    // the break: use `check_plan_key` for the held keys again in `validate`: the push fails as a whole for a file called `a\\b.pdf`
    worse = p.clone();
    worse.held_back[0].files = vec!["a\\b.pdf".into(), "z_media/..x.pdf".into()];
    assert!(worse.validate().is_ok(), "a backslash does not fail the push");
    // the counts: notes and files each have a cap, and the list is never cut by the host but refused
    let mut over = p.clone();
    over.held_back = (0..=MAX_HELD).map(|i| SinkHeld { note: format!("n{i}.md"), files: Vec::new() }).collect();
    assert!(over.validate().is_err(), "more notes than a push takes");
    over.held_back = vec![SinkHeld { note: "A.md".into(), files: (0..=MAX_HELD_FILES).map(|i| format!("f{i}.pdf")).collect() }];
    assert!(over.validate().is_err(), "more files than a push takes");
    over.held_back[0].files.pop();
    assert!(over.validate().is_ok());
}

// spec: EXT-200
#[test]
fn ext_200_a_list_over_the_byte_budget_and_under_the_counts_is_refused_and_a_list_at_it_fits_the_line_with_a_full_outside_and_only() {
    use crate::framing::{Message, MAX_LINE};
    // 4000 files of 200 bytes are under both counts and over 512 KiB as JSON
    let long: Vec<String> = (0..4000).map(|i| format!("{i:0>200}")).collect();
    let mut p: SinkPush = serde_json::from_value(json!({"run": "r1", "sink": "xwiki/push", "input": "in"})).unwrap();
    p.held_back = vec![SinkHeld { note: "A.md".into(), files: long }];
    assert!(p.held_back[0].files.len() < MAX_HELD_FILES && held_json_len(&p.held_back) > MAX_HELD_BYTES);
    // the break: leave the `held_json_len` check out of `validate`
    assert_eq!(p.validate().unwrap_err().field, "held_back", "{:?}", p.validate());
    // a list at the budget: keys of 200 bytes, as many as the BYTE budget takes (not the count: 2582 files are under the cap of 5000), built once from the size of one key
    let key = |i: usize| format!("z_media/2026/12/{i:0>180}.pdf");
    let base = held_json_len(&[SinkHeld { note: "A.md".into(), files: Vec::new() }]);
    let each = key(0).len() + 3; // the quotes and the comma
    let n = (MAX_HELD_BYTES - base + 1) / each;
    let files: Vec<String> = (0..n).map(key).collect();
    p.held_back = vec![SinkHeld { note: "A.md".into(), files }];
    p.outside = (0..MAX_OUTSIDE).map(|i| SinkOutside { key: format!("Elsewhere/Team/{i:0>60}.md"), sha256: HASH.into() }).collect();
    p.only = Some((0..MAX_ONLY).map(|i| format!("Team/Notes/{i:0>60}.md")).collect());
    p.settings = json!({"url": "https://wiki.example.org", "space": "Docs", "login": "basic", "user": "shale", "password": {"stored": true}});
    let held = held_json_len(&p.held_back);
    assert!(held <= MAX_HELD_BYTES && MAX_HELD_BYTES - held < each && n < MAX_HELD_FILES, "the byte budget stops the list ({held} bytes, {n} files), not the count");
    assert!(p.validate().is_ok());
    // by calculation: held list 524 174 bytes, `outside` 1000 x 165 = about 165 000, `only` 1000 x 77 = 77 000, the rest about 500: the line is about 766 000 bytes of 1 048 576
    let line = serde_json::to_vec(&Message::request(1, SINK_PUSH, &p).to_value()).unwrap();
    // the break: raise `MAX_HELD_BYTES` to 1 MiB: the list then has more files than `MAX_HELD_FILES` takes, and `validate` above fails
    assert!(line.len() <= MAX_LINE, "{} bytes", line.len());
    // a list as big as a budget of 1 MiB would make the line about 1 290 000 bytes: too long for a transport
    assert!(line.len() - held + (1 << 20) > MAX_LINE);
}
