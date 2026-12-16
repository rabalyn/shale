//! The helper over the in-process pipe (EXT-008, EXT-343 to EXT-345, EXT-363): the handshake, `diagram/open`, `diagram/page`, `diagram/index` and
//! `diagram/close` on every fixture of the crate and on the three file kinds, what a request that makes no sense gets, the sizes of the answers, the cancel
//! and that no file of the input folder is ever changed.

use crate::answer::{fit_index, within_message, MAX_ANSWER};
use crate::server::{cancel_key, hello, serve, Reader, FORMAT, ID, MAX_SESSIONS};
use crate::testkit::{drawio_png, drawio_svg, model, mxfile, picture_cell, tiny_png};
use serde_json::{json, Value};
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::retry::RetryPolicy;
use shale_source_protocol::framing::{Id, Message, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::transport::{pipe, Endpoint, PipeEndpoint};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, DiagramIndexed, DiagramOpened, DiagramPageFile, DisplayPage, Hello, IndexedFile, IndexedPage, Manifest, ProtocolVersion, DIAGRAM_CLOSE, DIAGRAM_INDEX, DIAGRAM_OPEN, DIAGRAM_PAGE};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use test_dir::TestDir;

/// The fixtures of the crate, as files (`tests/fixtures/`).
const FIXTURES: [(&str, &[u8]); 6] = [
    ("er", include_bytes!("../tests/fixtures/er.drawio")),
    ("flowchart", include_bytes!("../tests/fixtures/flowchart.drawio")),
    ("swimlanes", include_bytes!("../tests/fixtures/swimlanes.drawio")),
    ("two-pages", include_bytes!("../tests/fixtures/two-pages.drawio")),
    ("uml-class", include_bytes!("../tests/fixtures/uml-class.drawio")),
    ("uml-sequence", include_bytes!("../tests/fixtures/uml-sequence.drawio")),
];

const MANIFEST: &str = include_str!("../manifest.toml");

fn manifest() -> Manifest {
    toml::from_str(MANIFEST).expect("manifest.toml is a manifest")
}

/// A helper on a thread, and the host's end of its pipes.
fn helper() -> (PipeEndpoint, std::thread::JoinHandle<Result<(), String>>) {
    let (host_writes, helper_reads) = pipe();
    let (helper_writes, host_reads) = pipe();
    let thread = std::thread::spawn(move || serve(helper_reads, helper_writes));
    (Endpoint::new(host_reads, host_writes), thread)
}

/// The answer to a request.
fn call(host: &mut PipeEndpoint, id: i64, method: &str, params: Value) -> Result<Value, RpcError> {
    host.send(&Message::request(id, method, params)).unwrap();
    loop {
        if let Message::Response(r) = host.recv().unwrap().expect("the helper answers") {
            if r.id == Id::Number(id) {
                return r.outcome;
            }
        }
    }
}

/// The folders of a run, as the host makes them: the copy of the file in `in`, an empty `out`.
struct Run {
    dir: TestDir,
    input: PathBuf,
    output: PathBuf,
}

fn run(tag: &str, file: &str, bytes: &[u8]) -> Run {
    let dir = TestDir::new(tag);
    let (input, output) = (dir.join("in"), dir.join("out"));
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(&output).unwrap();
    fs::write(input.join(file), bytes).unwrap();
    Run { dir, input, output }
}

fn open_params(run: &Run, session: &str, file: &str) -> Value {
    json!({"session": session, "format": FORMAT, "in_dir": run.input.to_str().unwrap(), "file": file, "out_dir": run.output.to_str().unwrap()})
}

fn open(host: &mut PipeEndpoint, id: i64, run: &Run, session: &str, file: &str) -> Result<DiagramOpened, RpcError> {
    call(host, id, DIAGRAM_OPEN, open_params(run, session, file)).map(|v| serde_json::from_value(v).expect("the answer is a DiagramOpened"))
}

fn page(host: &mut PipeEndpoint, id: i64, session: &str, page: &str) -> Result<DiagramPageFile, RpcError> {
    call(host, id, DIAGRAM_PAGE, json!({"session": session, "page": page})).map(|v| serde_json::from_value(v).expect("the answer is a DiagramPageFile"))
}

/// The names of the files of a folder, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// What the input folder is: the names, the bytes and the modification time of each file.
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>, SystemTime)> {
    names(dir).into_iter().map(|n| (n.clone(), fs::read(dir.join(&n)).unwrap(), fs::metadata(dir.join(&n)).unwrap().modified().unwrap())).collect()
}

fn stop(host: PipeEndpoint, thread: std::thread::JoinHandle<Result<(), String>>) {
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-004, EXT-343, DIO-090
#[test]
fn dio_090_the_helper_says_hello_with_the_feature_diagrams_and_does_not_know_the_editing_methods() {
    let (mut host, thread) = helper();
    let answer = call(&mut host, 1, methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::CURRENT], &[feature::DIAGRAMS])).unwrap());
    let theirs: Hello = serde_json::from_value(answer.unwrap()).unwrap();
    assert_eq!(theirs.features, [feature::DIAGRAMS]);
    let extension = theirs.extension.unwrap();
    assert_eq!((extension.id.as_str(), extension.version.as_str()), (ID, env!("CARGO_PKG_VERSION")));
    hello().validate().unwrap();
    assert!(call(&mut host, 2, methods::PING, json!({})).is_ok());
    assert_eq!(call(&mut host, 3, "sync", json!({})).unwrap_err().code, METHOD_NOT_FOUND);
    for (n, method) in ["diagram/edit", "diagram/save", "diagram/relink"].into_iter().enumerate() {
        let refused = call(&mut host, 4 + n as i64, method, json!({"session": "s"})).unwrap_err();
        assert_eq!(refused.code, METHOD_NOT_FOUND, "{method}");
        assert!(refused.message.contains("not supported"), "{}", refused.message);
    }
    stop(host, thread);
}

// spec: EXT-344, EXT-345, EXT-363, EXT-359, DIO-064, DIO-090, DIO-091, DIO-092
#[test]
fn dio_064_every_fixture_opens_lists_its_pages_renders_each_of_them_is_indexed_and_closes() {
    let (mut host, thread) = helper();
    let decl = manifest().file_formats.remove(0);
    for (n, (name, bytes)) in FIXTURES.iter().enumerate() {
        let r = run(&format!("drawio-fixture-{name}"), "diagram.drawio", bytes);
        let (session, base) = (format!("s-{name}"), 100 * n as i64);
        let opened = open(&mut host, base + 1, &r, &session, "diagram.drawio").unwrap();
        opened.validate_for(&decl, "diagram.drawio").unwrap();
        assert!(opened.read_only.is_some() && opened.revision == 0 && !opened.pages.is_empty(), "{name}: {opened:?}");
        for (k, p) in opened.pages.iter().enumerate() {
            let file = page(&mut host, base + 2 + k as i64, &session, &p.id).unwrap();
            file.validate().unwrap();
            let on_disk = fs::read(r.output.join(&file.file)).unwrap();
            assert_eq!(on_disk.len() as u64, file.bytes, "{name}");
            let display = DisplayPage::parse(&on_disk).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(display.id, p.id);
            assert!(!display.items.is_empty(), "{name} page {}", p.id);
        }
        let indexed: DiagramIndexed = serde_json::from_value(call(&mut host, base + 50, DIAGRAM_INDEX, json!({"format": FORMAT, "in_dir": r.input.to_str().unwrap(), "files": ["diagram.drawio"]})).unwrap()).unwrap();
        assert_eq!(indexed.files.len(), 1);
        assert_eq!(indexed.files[0].error, None, "{name}");
        let ids: Vec<&str> = indexed.files[0].pages.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, opened.pages.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), "{name}");
        assert!(indexed.files[0].pages.iter().any(|p| !p.texts.is_empty()), "{name} has texts");
        assert_eq!(call(&mut host, base + 60, DIAGRAM_CLOSE, json!({"session": session})), Ok(json!({})));
    }
    stop(host, thread);
}

// spec: EXT-344, DIO-090
#[test]
fn dio_090_a_png_and_an_svg_with_a_diagram_open_like_a_plain_file() {
    let (mut host, thread) = helper();
    let xml = mxfile(&[("Only", model(&picture_cell("a", &tiny_png(1, 1))))]);
    let decl = manifest().file_formats.remove(0);
    for (n, (file, bytes)) in [("diagram.drawio.png", drawio_png(&xml)), ("diagram.drawio.svg", drawio_svg(&xml).into_bytes()), ("diagram.dio", xml.clone().into_bytes())].into_iter().enumerate() {
        let r = run(&format!("drawio-kind-{n}"), file, &bytes);
        let session = format!("k{n}");
        let opened = open(&mut host, 10 * n as i64 + 1, &r, &session, file).unwrap();
        opened.validate_for(&decl, file).unwrap();
        assert_eq!(opened.pages.len(), 1, "{file}");
        let shown = page(&mut host, 10 * n as i64 + 2, &session, &opened.pages[0].id).unwrap();
        let display = DisplayPage::parse(&fs::read(r.output.join(&shown.file)).unwrap()).unwrap();
        assert_eq!(display.items[0].picture.as_ref().map(|p| p.file.as_str()), Some("picture-1.png"), "{file}");
        assert_eq!(fs::read(r.output.join("picture-1.png")).unwrap(), tiny_png(1, 1));
    }
    stop(host, thread);
}

// spec: DIO-091
#[test]
fn dio_091_pictures_are_written_once_over_the_pages_and_a_page_asked_twice_gives_the_same_answer_and_no_new_file() {
    let (mut host, thread) = helper();
    let png = tiny_png(4, 4);
    let xml = mxfile(&[("One", model(&picture_cell("a", &png))), ("Two", model(&picture_cell("b", &png)))]);
    let r = run("drawio-pictures-once", "diagram.drawio", xml.as_bytes());
    open(&mut host, 1, &r, "s", "diagram.drawio").unwrap();
    let first = page(&mut host, 2, "s", "p1").unwrap();
    let again = page(&mut host, 3, "s", "p1").unwrap();
    let second = page(&mut host, 4, "s", "p2").unwrap();
    assert_eq!(first, again);
    assert_ne!(first.file, second.file);
    assert_eq!(names(&r.output), ["page-1.json", "page-2.json", "picture-1.png"]);
    stop(host, thread);
}

// spec: DIO-065, DIO-090, DIO-094
#[test]
fn dio_065_the_file_of_the_input_folder_keeps_its_bytes_and_its_time_and_the_folder_gets_no_new_file() {
    let (mut host, thread) = helper();
    let xml = mxfile(&[("One", model(&picture_cell("a", &tiny_png(1, 1)))), ("Two", model(""))]);
    let r = run("drawio-input-untouched", "diagram.drawio", xml.as_bytes());
    let (input_before, output_before) = (snapshot(&r.input), names(&r.output));
    let opened = open(&mut host, 1, &r, "s", "diagram.drawio").unwrap();
    for (k, p) in opened.pages.iter().enumerate() {
        page(&mut host, 2 + k as i64, "s", &p.id).unwrap();
    }
    call(&mut host, 10, DIAGRAM_INDEX, json!({"format": FORMAT, "in_dir": r.input.to_str().unwrap(), "files": ["diagram.drawio"]})).unwrap();
    call(&mut host, 11, DIAGRAM_CLOSE, json!({"session": "s"})).unwrap();
    assert_eq!(snapshot(&r.input), input_before, "bytes, names and times of the input folder");
    assert_eq!(input_before.len(), 1);
    assert!(output_before.is_empty() && names(&r.output).iter().all(|n| n.starts_with("page-") || n.starts_with("picture-")), "{:?}", names(&r.output));
    assert_eq!(names(&r.dir), ["in", "out"], "nothing beside the two folders");
    stop(host, thread);
}

// spec: DIO-093
#[test]
fn dio_093_a_request_that_makes_no_sense_is_an_error_answer_and_the_helper_goes_on() {
    let (mut host, thread) = helper();
    let r = run("drawio-nonsense", "diagram.drawio", FIXTURES[3].1);
    let good = open_params(&r, "s", "diagram.drawio");
    let with = |key: &str, value: Value| {
        let mut p = good.clone();
        p[key] = value;
        p
    };
    let refused: Vec<(&str, Value)> = vec![
        ("a file name with a separator", with("file", json!("../diagram.drawio"))),
        ("a name that is no file", with("file", json!(".."))),
        ("a folder that is not absolute", with("in_dir", json!("in"))),
        ("an output folder that is not absolute", with("out_dir", json!("out"))),
        ("an output folder that is not there", with("out_dir", json!(r.dir.join("nothing").to_str().unwrap()))),
        ("a format of another add-on", with("format", json!("other"))),
        ("a file that is not there", with("file", json!("missing.drawio"))),
        ("params of the wrong shape", json!({"session": 3})),
    ];
    for (n, (what, params)) in refused.into_iter().enumerate() {
        let e = call(&mut host, n as i64 + 1, DIAGRAM_OPEN, params).unwrap_err();
        assert!(e.code == INVALID_PARAMS || e.code == INTERNAL_ERROR, "{what}: {e:?}");
        assert!(!e.message.is_empty(), "{what}");
    }
    // none of the failed opens made a session
    assert_eq!(page(&mut host, 20, "s", "p1").unwrap_err().code, INVALID_PARAMS);
    open(&mut host, 21, &r, "s", "diagram.drawio").unwrap();
    assert_eq!(page(&mut host, 22, "s", "nope").unwrap_err().code, INVALID_PARAMS, "a page that is not in the file");
    assert_eq!(page(&mut host, 23, "other", "p1").unwrap_err().code, INVALID_PARAMS, "a session that is not open");
    assert_eq!(call(&mut host, 24, DIAGRAM_CLOSE, json!({"session": "s"})), Ok(json!({})));
    assert_eq!(call(&mut host, 25, DIAGRAM_CLOSE, json!({"session": "s"})).unwrap_err().code, INVALID_PARAMS, "closed twice");
    assert_eq!(page(&mut host, 26, "s", "p1").unwrap_err().code, INVALID_PARAMS, "a page after the close");
    assert!(call(&mut host, 27, methods::PING, json!({})).is_ok());
    stop(host, thread);
}

// spec: DIO-093
#[test]
fn dio_093_a_file_that_is_no_diagram_or_is_empty_or_too_large_is_an_error_with_a_sentence() {
    let (mut host, thread) = helper();
    let r = run("drawio-bad-files", "garbage.drawio", b"this is not a diagram at all");
    fs::write(r.input.join("empty.drawio"), b"").unwrap();
    let big = fs::File::create(r.input.join("big.drawio")).unwrap();
    big.set_len(32 * 1024 * 1024 + 1).unwrap();
    drop(big);
    for (n, (file, sentence)) in [("garbage.drawio", "not a draw.io file"), ("empty.drawio", "empty"), ("big.drawio", "larger than 32 MiB")].into_iter().enumerate() {
        let e = open(&mut host, n as i64 + 1, &r, "s", file).unwrap_err();
        assert!(e.message.contains(sentence), "{file}: {}", e.message);
    }
    assert_eq!(page(&mut host, 10, "s", "p1").unwrap_err().code, INVALID_PARAMS, "a failed open leaves no session");
    stop(host, thread);
}

// spec: DIO-093, DIO-097
#[test]
fn dio_093_at_most_sixteen_diagrams_are_open_and_replacing_one_or_closing_one_makes_room() {
    let (mut host, thread) = helper();
    let r = run("drawio-sessions", "diagram.drawio", FIXTURES[3].1);
    for n in 0..MAX_SESSIONS {
        open(&mut host, n as i64 + 1, &r, &format!("s{n}"), "diagram.drawio").unwrap();
    }
    let e = open(&mut host, 100, &r, "one-too-many", "diagram.drawio").unwrap_err();
    assert!(e.message.contains("Too many diagrams"), "{}", e.message);
    open(&mut host, 101, &r, "s3", "diagram.drawio").expect("a session of the same id is replaced, not added");
    assert_eq!(call(&mut host, 102, DIAGRAM_CLOSE, json!({"session": "s0"})), Ok(json!({})));
    open(&mut host, 103, &r, "one-too-many", "diagram.drawio").expect("a closed session made room");
    stop(host, thread);
}

// spec: EXT-363, DIO-092
#[test]
fn dio_092_the_index_answers_every_file_named_once_and_a_file_that_cannot_be_read_has_an_error_of_its_own() {
    let (mut host, thread) = helper();
    let r = run("drawio-index", "good.drawio", FIXTURES[3].1);
    fs::write(r.input.join("garbage.drawio"), b"nonsense").unwrap();
    let params = |files: Value| json!({"format": FORMAT, "in_dir": r.input.to_str().unwrap(), "files": files});
    let asked = shale_source_protocol::DiagramIndex { format: FORMAT.to_string(), in_dir: r.input.to_str().unwrap().to_string(), files: vec!["good.drawio".into(), "garbage.drawio".into(), "missing.drawio".into(), "good.drawio".into()] };
    let answer: DiagramIndexed = serde_json::from_value(call(&mut host, 1, DIAGRAM_INDEX, params(json!(asked.files))).unwrap()).unwrap();
    answer.validate_for(&asked).unwrap();
    let files: Vec<(&str, usize, bool)> = answer.files.iter().map(|f| (f.file.as_str(), f.pages.len(), f.error.is_some())).collect();
    assert_eq!(files, [("good.drawio", 2, false), ("garbage.drawio", 0, true), ("missing.drawio", 0, true)], "the file named twice is answered once");
    assert_eq!(call(&mut host, 2, DIAGRAM_INDEX, params(json!(["../good.drawio"]))).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(call(&mut host, 3, DIAGRAM_INDEX, json!({"format": "other", "in_dir": r.input.to_str().unwrap(), "files": []})).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(call(&mut host, 4, DIAGRAM_INDEX, json!({"format": FORMAT, "in_dir": "relative", "files": []})).unwrap_err().code, INVALID_PARAMS);
    stop(host, thread);
}

// spec: DIO-092, DIO-093
#[test]
fn dio_093_an_answer_never_passes_the_size_of_one_message_and_the_index_is_cut_at_the_end() {
    let page_with = |texts: usize| IndexedPage { id: "p1".into(), name: "Page".into(), texts: (0..texts).map(|n| format!("text number {n} {}", "x".repeat(200))).collect(), links: Vec::new() };
    let file = |name: &str, texts: usize| IndexedFile { file: name.into(), pages: vec![page_with(texts)], error: None };
    // far more text than a message holds, in three files: each gets a share and the whole fits
    let fitted = fit_index(vec![file("a.drawio", 20_000), file("b.drawio", 20_000), file("c.drawio", 5)]);
    let answer = DiagramIndexed { files: fitted };
    answer.validate().unwrap();
    assert!(serde_json::to_vec(&answer).unwrap().len() <= MAX_ANSWER);
    assert!(within_message(serde_json::to_value(&answer).unwrap()).is_ok());
    assert_eq!(answer.files[2].pages[0].texts.len(), 5, "a small file keeps all of its texts");
    assert!(!answer.files[0].pages[0].texts.is_empty() && answer.files[0].pages[0].texts.len() < 20_000, "{}", answer.files[0].pages[0].texts.len());
    assert!(answer.files[0].pages[0].texts[0].starts_with("text number 0 "), "cut from the end");
    // a value over the limit is an error, not a message the host would never get
    let e = within_message(json!({"text": "x".repeat(MAX_ANSWER)})).unwrap_err();
    assert!(e.message.contains("too large"), "{}", e.message);
}

// spec: DIO-093, EXT-015
#[test]
fn dio_093_a_cancelled_open_or_index_ends_with_an_error_and_leaves_no_session() {
    let r = run("drawio-cancelled", "diagram.drawio", FIXTURES[3].1);
    let reader = Reader::default();
    let e = reader.open(open_params(&r, "s", "diagram.drawio"), &|| true).unwrap_err();
    assert!(e.message.contains("cancelled"), "{}", e.message);
    assert_eq!(reader.page(json!({"session": "s", "page": "p1"}), &|| false).unwrap_err().code, INVALID_PARAMS, "no session was made");
    let e = reader.index(json!({"format": FORMAT, "in_dir": r.input.to_str().unwrap(), "files": ["diagram.drawio"]}), &|| true).unwrap_err();
    assert!(e.message.contains("cancelled"), "{}", e.message);
    assert!(reader.open(open_params(&r, "s", "diagram.drawio"), &|| false).is_ok());
    assert_eq!(cancel_key(), "drawio/diagram");
}

// spec: DIO-093, EXT-015
#[test]
fn dio_093_a_cancel_that_follows_a_request_does_not_stop_the_helper_and_the_next_request_is_not_cancelled() {
    let (mut host, thread) = helper();
    let r = run("drawio-cancel-wire", "diagram.drawio", FIXTURES[3].1);
    open(&mut host, 1, &r, "s", "diagram.drawio").unwrap();
    host.send(&Message::request(2, DIAGRAM_PAGE, json!({"session": "s", "page": "p1"}))).unwrap();
    host.send(&Message::request(3, methods::TASKS_CANCEL, json!({"key": cancel_key()}))).unwrap();
    let mut answers: Vec<(i64, Result<Value, RpcError>)> = Vec::new();
    while answers.len() < 2 {
        if let Message::Response(response) = host.recv().unwrap().expect("the helper answers") {
            let Id::Number(n) = response.id else { panic!("a number id") };
            answers.push((n, response.outcome));
        }
    }
    assert_eq!(answers.iter().filter(|(n, _)| *n == 3).map(|(_, a)| a.clone()).collect::<Vec<_>>(), [Ok(json!({}))]);
    let first = answers.iter().find(|(n, _)| *n == 2).map(|(_, a)| a.clone()).expect("the page request is answered once");
    assert!(first.is_ok() || first.unwrap_err().message.contains("cancelled"));
    // the cancel of the old request does not cancel the next one
    assert!(page(&mut host, 4, "s", "p2").is_ok());
    stop(host, thread);
}

// spec: EXT-252, EXT-254
#[test]
fn ext_254_drawio_conforms() {
    let mut manifest = manifest();
    // the shipped file names no target: the build adds it for each platform
    manifest.targets.push("x86_64-unknown-linux-gnu".into());
    let subject = Subject {
        id: ID.into(),
        start: Box::new(|| {
            Helper::in_process(|reader, writer| {
                let _ = serve(reader, writer);
            })
        }),
        manifest,
        retry: RetryPolicy::DEFAULT,
    };
    assert_conforms(&subject);
}
