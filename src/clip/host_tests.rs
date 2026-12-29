//! The native host (CLIP-001 to CLIP-003, CLIP-006 to CLIP-008, CLIP-074, CLIP-075) on in-memory streams and
//! folders of its own; `tests/native_host.rs` starts the real program.

use super::host::{caller_ok, requested, serve, Paths, CHROMIUM_EXTENSION_ID, FIREFOX_EXTENSION_ID};
use super::*;
use serde_json::Value;
use std::fs;
use std::io::Cursor;
use std::path::Path;
use test_dir::TestDir;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn origin() -> String {
    format!("chrome-extension://{CHROMIUM_EXTENSION_ID}/")
}

fn clip_message() -> String {
    r#"{"version":1,"scope":"page","url":"https://example.org/a?token=1#top","title":"A","html":"<p>x</p>"}"#.to_string()
}

/// A native-messaging message: the length in the machine's byte order, then the bytes.
fn framed(body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32).to_ne_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

/// Run the host on one message; the reply it wrote.
fn talk(caller: &[String], input: Vec<u8>, paths: &Paths) -> Value {
    let (reply, written) = talk_with(caller, input, paths);
    assert!(written, "a reply was written");
    reply
}

fn talk_with(caller: &[String], input: Vec<u8>, paths: &Paths) -> (Value, bool) {
    let mut output = Vec::new();
    let written = serve(caller, &mut Cursor::new(input), &mut output, paths);
    if !written {
        return (Value::Null, false);
    }
    let length = u32::from_ne_bytes(output[..4].try_into().unwrap()) as usize;
    assert_eq!(output.len(), 4 + length, "one length, one JSON reply, nothing else");
    (serde_json::from_slice(&output[4..]).unwrap(), true)
}

struct Home {
    dir: TestDir,
}

impl Home {
    fn new(tag: &str) -> Home {
        Home { dir: TestDir::new(tag) }
    }
    fn paths(&self) -> Paths {
        Paths { spool: Some(self.dir.join("data/clips")), config: Some(self.dir.join("config/config.toml")), instance: None }
    }
    fn spooled(&self) -> Vec<std::path::PathBuf> {
        match fs::read_dir(self.dir.join("data/clips")) {
            Ok(entries) => entries.map(|e| e.unwrap().path()).collect(),
            Err(_) => Vec::new(),
        }
    }
    /// A vault folder, optionally with its own settings file.
    fn vault(&self, name: &str, settings: Option<&str>) -> std::path::PathBuf {
        let root = self.dir.join(name);
        fs::create_dir_all(root.join(".shale")).unwrap();
        if let Some(text) = settings {
            fs::write(root.join(".shale/settings.json"), text).unwrap();
        }
        crate::known_vaults::canonical(&root)
    }
    fn config(&self, text: &str) {
        fs::create_dir_all(self.dir.join("config")).unwrap();
        fs::write(self.dir.join("config/config.toml"), text).unwrap();
    }
}

fn vault_entry(name: &str, path: &Path) -> String {
    format!("[[vaults]]\nname = {name:?}\npath = {:?}\n\n", path.to_string_lossy())
}

// spec: CLIP-001
#[test]
fn clip_001_the_host_mode_is_chosen_by_its_flag_or_by_the_arguments_of_a_browser() {
    assert!(requested(&args(&["--native-host"])));
    assert!(requested(&args(&["--native-host", &origin()])));
    // a browser starts the binary itself and cannot add a flag
    assert!(requested(&args(&[&origin()])));
    assert!(requested(&args(&["chrome-extension://other/", "--parent-window=1234"])));
    assert!(requested(&args(&["/home/me/.mozilla/native-messaging-hosts/shale_clipper.json", FIREFOX_EXTENSION_ID])));
    // the ordinary command lines are not the host
    for other in [&[][..], &["notes"], &["--vault", "notes"], &["--screenshot", "a.png"], &["a.json", "b"], &["export-site", "v", "o"], &["--export-pdf", "a", "b.pdf"]] {
        assert!(!requested(&args(other)), "{other:?}");
    }
}

// spec: CLIP-001, CLIP-004
#[test]
fn clip_001_the_host_reads_one_message_answers_once_and_a_clip_waits_in_the_spool() {
    let home = Home::new("host-one");
    let message = clip_message();
    let reply = talk(&args(&[&origin()]), framed(message.as_bytes()), &home.paths());
    assert_eq!(reply["ok"], true, "{reply}");
    let files = home.spooled();
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read(&files[0]).unwrap(), message.as_bytes(), "the file is the message, unchanged");
    // a second message in the same input is not read: one message, one reply
    let mut twice = framed(message.as_bytes());
    twice.extend(framed(message.as_bytes()));
    talk(&args(&[&origin()]), twice, &home.paths());
    assert_eq!(home.spooled().len(), 2);
    // nobody to talk to: no reply, nothing written
    assert!(!talk_with(&args(&[&origin()]), Vec::new(), &home.paths()).1);
    assert!(!talk_with(&args(&[&origin()]), vec![1, 0], &home.paths()).1, "an input that ends inside the length");
    assert_eq!(home.spooled().len(), 2);
}

// spec: CLIP-002
#[test]
fn clip_002_only_the_fixed_extension_id_is_a_caller() {
    let manifest = "/home/me/.mozilla/native-messaging-hosts/shale_clipper.json";
    assert!(caller_ok(&args(&[&origin()])));
    assert!(caller_ok(&args(&[&origin(), "--parent-window=123456"])), "Chromium on Windows adds its window");
    assert!(caller_ok(&args(&[manifest, FIREFOX_EXTENSION_ID])));
    for wrong in [
        &[][..],
        &["chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/"],
        &["chrome-extension://gnledefjkhlpbppbhegggahkpcmopolp"],
        &["chrome-extension://gnledefjkhlpbppbhegggahkpcmopolp/x"],
        &["moz-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"],
        &["--native-host"],
        &["something"],
        &[manifest],
        &[manifest, "other@example.org"],
        &["not-a-manifest", FIREFOX_EXTENSION_ID],
        &[manifest, FIREFOX_EXTENSION_ID, "more"],
    ] {
        assert!(!caller_ok(&args(wrong)), "{wrong:?}");
    }
    let mut with_other = args(&[&origin(), "--parent-window=1"]);
    assert!(caller_ok(&with_other));
    with_other.push("--something-else".into());
    assert!(!caller_ok(&with_other), "nothing but the window argument may follow");
    assert!(!caller_ok(&args(&[&origin(), "--parent-window=12x"])));
    // the fixed IDs have the shape the browsers give them
    assert!(CHROMIUM_EXTENSION_ID.len() == 32 && CHROMIUM_EXTENSION_ID.bytes().all(|b| (b'a'..=b'p').contains(&b)));
    assert!(FIREFOX_EXTENSION_ID.contains('@'));
}

// spec: CLIP-002
#[test]
fn clip_002_a_refused_caller_gets_ok_false_and_nothing_is_read_or_written() {
    let home = Home::new("host-caller");
    let input = framed(clip_message().as_bytes());
    for wrong in [&[][..], &["chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/"], &["x.json", "other@example.org"]] {
        let mut cursor = Cursor::new(input.clone());
        let mut output = Vec::new();
        assert!(serve(&args(wrong), &mut cursor, &mut output, &home.paths()));
        assert_eq!(cursor.position(), 0, "the message is not even read");
        let reply: Value = serde_json::from_slice(&output[4..]).unwrap();
        assert_eq!(reply["ok"], false);
        assert!(reply.get("target").is_none() && reply.get("vaults").is_none(), "a stranger learns nothing: {reply}");
    }
    assert!(!home.dir.join("data").exists(), "not even the folder is made");
}

// spec: CLIP-003
#[test]
fn clip_003_the_host_refuses_what_is_too_large_cut_short_not_json_or_of_the_wrong_shape() {
    let home = Home::new("host-bad");
    let caller = args(&[&origin()]);
    // a length over the limit is answered from the length alone: nothing follows it
    let too_large = (MAX_MESSAGE as u32 + 1).to_ne_bytes().to_vec();
    let reply = talk(&caller, too_large, &home.paths());
    assert_eq!((reply["ok"].clone(), reply["error"].as_str().unwrap()), (Value::Bool(false), "message too large"));
    // the length says more than there is
    let mut cut = (100u32).to_ne_bytes().to_vec();
    cut.extend_from_slice(b"{\"version\":1");
    assert_eq!(talk(&caller, cut, &home.paths())["ok"], false);
    for bad in [&b"not json"[..], br#"{"version":2,"scope":"page"}"#, br#"{"version":1,"scope":"page"}"#, br#"{"version":1,"type":"launch"}"#, br#"{"version":1,"type":"hello","extra":1}"#, b"[]", b""] {
        let reply = talk(&caller, framed(bad), &home.paths());
        assert_eq!(reply["ok"], false, "{}", String::from_utf8_lossy(bad));
        assert!(reply["error"].as_str().is_some_and(|e| !e.is_empty()));
    }
    assert!(home.spooled().is_empty() && !home.dir.join("data").exists(), "nothing was written");
}

// spec: CLIP-006
#[test]
fn clip_006_a_full_spool_is_answered_with_the_reason() {
    let home = Home::new("host-full");
    let caller = args(&[&origin()]);
    for _ in 0..MAX_PENDING {
        assert_eq!(talk(&caller, framed(clip_message().as_bytes()), &home.paths())["ok"], true);
    }
    let reply = talk(&caller, framed(clip_message().as_bytes()), &home.paths());
    assert_eq!((reply["ok"].clone(), reply["error"].as_str().unwrap()), (Value::Bool(false), "spool full"));
    assert_eq!(home.spooled().len(), MAX_PENDING);
}

// spec: CLIP-007
#[test]
fn clip_007_no_code_of_the_clipper_opens_a_socket_or_uses_an_http_client() {
    for (file, text) in [("mod.rs", include_str!("mod.rs")), ("host.rs", include_str!("host.rs")), ("spool.rs", include_str!("spool.rs")), ("target.rs", include_str!("target.rs")), ("url.rs", include_str!("url.rs"))] {
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for banned in ["std::net", "TcpListener", "TcpStream", "UdpSocket", "tokio::net", "ureq", "reqwest", "hyper", "tiny_http", "tungstenite", "crate::net", "crate::mail::imap", "crate::mail::smtp"] {
                assert!(!code.contains(banned), "{file}:{}: {banned}", n + 1);
            }
        }
    }
}

// spec: CLIP-008
#[test]
fn clip_008_the_host_needs_no_running_shale_no_vault_and_no_settings_file() {
    let home = Home::new("host-alone");
    let reply = talk(&args(&[&origin()]), framed(clip_message().as_bytes()), &home.paths());
    assert_eq!(reply["ok"], true);
    assert!(reply["target"].is_null(), "no vault is known yet: {reply}");
    assert_eq!(home.spooled().len(), 1, "the clip waits for Shale");
    assert!(!home.dir.join("config").exists(), "no settings file is made");
}

/// The listener of the running Shale answers first and then queues the news: wait a moment for it.
fn told(running: &crate::instance::Handover) -> bool {
    (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        running.take_clips()
    })
}

// spec: CLIP-067, CLIP-008
#[test]
fn clip_067_the_host_tells_a_running_shale_after_it_stored_a_clip_and_needs_none() {
    let home = Home::new("host-ping");
    let instance = home.dir.join("instance");
    fs::create_dir_all(&instance).unwrap();
    let paths = Paths { instance: Some(instance.clone()), ..home.paths() };
    let caller = args(&[&origin()]);
    // nobody runs: the reply is the same and comes at once
    let before = crate::instance::calls_made();
    assert_eq!(talk(&caller, framed(clip_message().as_bytes()), &paths)["ok"], true);
    assert_eq!(crate::instance::calls_made() - before, 1, "one try to tell the Shale, no wait for it to come up (counted, not timed, DEV-130)");
    assert_eq!(home.spooled().len(), 1);
    // a Shale runs: it is told after the clip is stored, and a hello (nothing stored) tells it nothing
    let running = crate::instance::listen(&instance).unwrap();
    assert_eq!(talk(&caller, framed(br#"{"version":1,"type":"hello"}"#), &paths)["ok"], true);
    assert!(!running.take_clips(), "nothing was stored");
    assert_eq!(talk(&caller, framed(clip_message().as_bytes()), &paths)["ok"], true);
    assert!(told(&running), "the running Shale was told");
    assert!(!running.take_clips(), "once");
    // a request to change the clip target is a spool file too
    let request = r#"{"version":1,"type":"set_target","vault":"v","folder":"F","rev":0}"#;
    assert_eq!(talk(&caller, framed(request.as_bytes()), &paths)["ok"], true);
    assert!(told(&running));
    // a refused message stores nothing and tells nobody
    assert_eq!(talk(&caller, framed(b"{not json"), &paths)["ok"], false);
    assert!(!running.take_clips());
}

// spec: CLIP-074, CLIP-060
#[test]
fn clip_074_a_reply_carries_the_target_the_revision_and_the_setting_of_the_target_vault() {
    let home = Home::new("host-target");
    let alpha = home.vault("alpha", Some(r#"{"version":1,"clipper":{"show_import_dialog":false}}"#));
    let beta = home.vault("beta", None);
    home.config(&format!("version = 3\n\n{}{}[clipper]\nvault = {:?}\nfolder = \"Web\"\nrev = 7\n", vault_entry("Alpha notes", &alpha), vault_entry("Beta", &beta), alpha.to_string_lossy()));
    let caller = args(&[&origin()]);
    let reply = talk(&caller, framed(clip_message().as_bytes()), &home.paths());
    assert_eq!(reply["ok"], true);
    assert_eq!((reply["target"]["vault"].as_str(), reply["target"]["folder"].as_str(), reply["target"]["missing"].as_bool()), (Some("Alpha notes"), Some("Web"), Some(false)));
    assert_eq!((reply["rev"].as_u64(), reply["show_import_dialog"].as_bool()), (Some(7), Some(false)), "the setting of the clip's vault, not of another");
    assert!(reply.get("vaults").is_none(), "the list of vaults is for a hello");
    // a hello adds the known vaults, as ids and names
    let hello = talk(&caller, framed(br#"{"version":1,"type":"hello"}"#), &home.paths());
    assert_eq!(hello["ok"], true);
    let vaults = hello["vaults"].as_array().unwrap();
    assert_eq!(vaults.iter().map(|v| v["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Alpha notes", "Beta"]);
    assert_eq!(hello["target"]["vault_id"], vaults[0]["id"], "the target is one of the list");
    let text = hello.to_string();
    for path in [&alpha, &beta] {
        assert!(!text.contains(&*path.to_string_lossy()), "no folder path goes to the browser: {text}");
    }
    assert!(vaults.iter().all(|v| v["id"].as_str().is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))));
    assert_ne!(vaults[0]["id"], vaults[1]["id"]);
    assert_eq!(vaults[1]["id"].as_str().unwrap(), target::vault_id(&beta), "an id is a hash of the canonical path");
    assert!(home.spooled().len() == 1, "a hello writes no file");
}

// spec: CLIP-074, CLIP-057
#[test]
fn clip_074_without_a_clip_target_it_is_the_vault_opened_last_and_a_forgotten_vault_is_missing() {
    let home = Home::new("host-defaults");
    let (first, second, gone) = (home.vault("first", None), home.vault("second", Some("not json")), home.dir.join("forgotten"));
    home.config(&format!("version = 3\n\n{}{}", vault_entry("First", &first), vault_entry("Second", &second)));
    let caller = args(&[&origin()]);
    let hello = || talk(&caller, framed(br#"{"version":1,"type":"hello"}"#), &home.paths());
    let reply = hello();
    assert_eq!(
        (reply["target"]["vault"].as_str(), reply["target"]["folder"].as_str(), reply["target"]["missing"].as_bool(), reply["rev"].as_u64(), reply["show_import_dialog"].as_bool()),
        (Some("First"), Some("Clips"), Some(false), Some(0), Some(true)),
        "{reply}"
    );
    // a stored vault that is not known any more stays the target, shown as missing
    home.config(&format!("version = 3\n\n{}[clipper]\nvault = {:?}\nrev = 2\n", vault_entry("First", &first), gone.to_string_lossy()));
    let reply = hello();
    assert_eq!((reply["target"]["vault"].as_str(), reply["target"]["missing"].as_bool(), reply["rev"].as_u64(), reply["show_import_dialog"].as_bool()), (Some("forgotten"), Some(true), Some(2), Some(true)), "{reply}");
    assert_eq!(reply["vaults"].as_array().unwrap().len(), 1);
    // an unreadable settings file of the vault, and a file that is not TOML: the defaults, and still an answer
    home.config(&format!("version = 3\n\n{}", vault_entry("Second", &second)));
    assert_eq!(hello()["show_import_dialog"], true);
    home.config("this is [not toml");
    let reply = hello();
    assert_eq!((reply["ok"].clone(), reply["target"].is_null(), reply["vaults"].as_array().map(Vec::len)), (Value::Bool(true), true, Some(0)));
}

// spec: CLIP-060, CLIP-074
#[test]
fn clip_060_the_host_only_reads_the_settings_and_never_writes_them() {
    let home = Home::new("host-readonly");
    let vault = home.vault("v", None);
    let text = format!("version = 3\n\n{}[clipper]\nrev = 1\n", vault_entry("V", &vault));
    home.config(&text);
    let file = home.dir.join("config/config.toml");
    let caller = args(&[&origin()]);
    for message in [&br#"{"version":1,"type":"hello"}"#[..], clip_message().as_bytes(), br#"{"version":1,"type":"set_target","vault":"x","folder":"F","rev":1}"#] {
        assert_eq!(talk(&caller, framed(message), &home.paths())["ok"], true);
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), text, "the file is as it was");
    // a broken file is not quarantined as the app does (CFG-004)
    home.config("version = [");
    talk(&caller, framed(br#"{"version":1,"type":"hello"}"#), &home.paths());
    let names: Vec<String> = fs::read_dir(home.dir.join("config")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["config.toml"]);
    // and the code of the host has no call that writes a file but the spool's
    for (file, text) in [("host.rs", include_str!("host.rs")), ("target.rs", include_str!("target.rs"))] {
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for banned in ["write", "File::create", "OpenOptions", "rename", "remove_", "create_dir", ".save(", "Config::load"] {
                // `write_frame` and `Write` are the output stream
                let code = code.replace("write_frame", "").replace("write_all", "").replace("io::Write", "").replace("impl Write", "").replace("Write,", "");
                assert!(!code.contains(banned), "{file}:{}: {banned}", n + 1);
            }
        }
    }
}

// spec: CLIP-075, CLIP-062
#[test]
fn clip_075_set_target_is_stored_as_a_request_and_nothing_is_changed() {
    let home = Home::new("host-set-target");
    let vault = home.vault("v", None);
    let text = format!("version = 3\n\n{}[clipper]\nrev = 4\n", vault_entry("V", &vault));
    home.config(&text);
    let caller = args(&[&origin()]);
    let request = format!(r#"{{"version":1,"type":"set_target","vault":"{}","folder":"Web/Clips","rev":4}}"#, target::vault_id(&vault));
    let reply = talk(&caller, framed(request.as_bytes()), &home.paths());
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["rev"], 4, "the reply still shows the value in force: Shale applies the request later");
    let files = home.spooled();
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read(&files[0]).unwrap(), request.as_bytes());
    assert_eq!(check_spool_file(&files[0]), Ok(Message::SetTarget(super::SetTarget { vault: target::vault_id(&vault), folder: "Web/Clips".into(), rev: 4 })), "Shale reads the file again as a request");
    assert_eq!(fs::read_to_string(home.dir.join("config/config.toml")).unwrap(), text, "no setting was written");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&files[0]).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(home.dir.join("data/clips")).unwrap().permissions().mode() & 0o777, 0o700);
    }
}

// spec: CLIP-075, CLIP-003
#[test]
fn clip_075_a_set_target_of_the_wrong_shape_is_refused_and_writes_nothing() {
    let home = Home::new("host-set-target-bad");
    let caller = args(&[&origin()]);
    let long = "x".repeat(2000);
    for bad in [
        r#"{"version":1,"type":"set_target","folder":"F","rev":1}"#.to_string(),
        r#"{"version":1,"type":"set_target","vault":"v","rev":1}"#.to_string(),
        r#"{"version":1,"type":"set_target","vault":"v","folder":"F"}"#.to_string(),
        r#"{"version":1,"type":"set_target","vault":"","folder":"F","rev":1}"#.to_string(),
        r#"{"version":1,"type":"set_target","vault":1,"folder":"F","rev":1}"#.to_string(),
        r#"{"version":1,"type":"set_target","vault":"v","folder":["F"],"rev":1}"#.to_string(),
        r#"{"version":1,"type":"set_target","vault":"v","folder":"F","rev":"1"}"#.to_string(),
        r#"{"version":1,"type":"set_target","vault":"v","folder":"F","rev":-1}"#.to_string(),
        r#"{"version":1,"type":"set_target","vault":"v","folder":"F","rev":1,"path":"/etc"}"#.to_string(),
        r#"{"version":2,"type":"set_target","vault":"v","folder":"F","rev":1}"#.to_string(),
        format!(r#"{{"version":1,"type":"set_target","vault":"v","folder":"{long}","rev":1}}"#),
        format!(r#"{{"version":1,"type":"set_target","vault":"{}","folder":"F","rev":1}}"#, "v".repeat(200)),
    ] {
        let reply = talk(&caller, framed(bad.as_bytes()), &home.paths());
        assert_eq!(reply["ok"], false, "{bad}");
    }
    assert!(home.spooled().is_empty());
    // a request is a spool file like a clip: the 101st is refused too
    let request = r#"{"version":1,"type":"set_target","vault":"v","folder":"F","rev":0}"#;
    for _ in 0..MAX_PENDING {
        assert_eq!(talk(&caller, framed(request.as_bytes()), &home.paths())["ok"], true);
    }
    assert_eq!(talk(&caller, framed(request.as_bytes()), &home.paths())["error"], "spool full");
}
