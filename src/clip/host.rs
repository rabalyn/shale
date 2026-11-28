//! `shale --native-host`, the program a browser starts for the clipper extension (CLIP-001, CLIP-002, CLIP-007,
//! CLIP-008, CLIP-074, CLIP-075, ADR-0036): it reads one native-messaging message from standard input (4 bytes
//! of length in the machine's byte order, then JSON), answers it on standard output and ends. It opens no
//! socket of its own and no window, needs no running Shale and writes one file at most, into the spool (CLIP-004); a
//! Shale that runs is told after that (CLIP-067, by the loopback message of DATA-015) and the host does not wait for it.

use super::target::{self, View};
use super::{receive, spool_dir, MAX_MESSAGE};
use serde_json::{json, Map, Value};
use std::io::{self, Read, Write};
use std::path::PathBuf;

/// The flag that chooses this mode (CLIP-001). A browser that starts the binary itself passes only its own
/// caller argument (see [`requested`]); a wrapper script or a Flatpak command line can put the flag in front.
const FLAG: &str = "--native-host";

/// The fixed ID of the extension in Chromium browsers; the origin the browser passes is
/// `chrome-extension://<id>/` (CLIP-002). It is the ID that Chromium derives from the `key` of `extension/manifest.json`
/// (the SHA-256 of the key, 16 bytes, written with the letters a to p), fixed since #616; a test checks the two agree.
pub const CHROMIUM_EXTENSION_ID: &str = "gnledefjkhlpbppbhegggahkpcmopolp";

/// The fixed ID of the extension in Firefox (`browser_specific_settings.gecko.id`), the second argument Firefox
/// passes (CLIP-002).
pub const FIREFOX_EXTENSION_ID: &str = "web-clipper@shale.rabalyn.de";

/// The origin Chromium passes for the extension.
fn chromium_origin() -> String {
    format!("chrome-extension://{CHROMIUM_EXTENSION_ID}/")
}

/// Whether the command line asks for the host (CLIP-001): the flag first, or the arguments of a browser that
/// starts the binary itself, which cannot add a flag: Chromium passes `chrome-extension://<id>/` (and on
/// Windows `--parent-window=<number>`), Firefox the path of the manifest and the add-on ID of the extension.
/// The check of who is calling is [`caller_ok`].
pub fn requested(args: &[String]) -> bool {
    match args {
        [first, ..] if first == FLAG => true,
        [first, ..] if first.starts_with("chrome-extension://") => true,
        [manifest, id] => manifest.ends_with(".json") && id == FIREFOX_EXTENSION_ID,
        _ => false,
    }
}

/// Whether the browser started the host for the extension's fixed ID (CLIP-002): Chromium's origin argument
/// (and nothing else but its window argument), or Firefox's manifest path and add-on ID. Any other or missing
/// caller is refused.
pub fn caller_ok(caller: &[String]) -> bool {
    match caller {
        [origin, rest @ ..] if origin.starts_with("chrome-extension://") => *origin == chromium_origin() && rest.iter().all(|a| a.strip_prefix("--parent-window=").is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))),
        [manifest, id] => manifest.ends_with(".json") && id == FIREFOX_EXTENSION_ID,
        _ => false,
    }
}

/// Where the host reads and writes. The program uses the folders of the user ([`run`]); a test its own.
pub struct Paths {
    pub spool: Option<PathBuf>,
    pub config: Option<PathBuf>,
    /// The folder where a running Shale says how to reach it (DATA-015); None: nobody is told.
    pub instance: Option<PathBuf>,
}

/// What stdin held.
enum Frame {
    Message(Vec<u8>),
    /// The length says more than the native-messaging limit; the body is not read (CLIP-003).
    TooLarge,
    /// The input ended inside the message.
    Truncated,
}

/// Read one message: 4 bytes of length in the machine's byte order, then that many bytes. None when there is no
/// message at all.
fn read_frame(input: &mut impl Read) -> Option<Frame> {
    let mut length = [0u8; 4];
    input.read_exact(&mut length).ok()?;
    let length = u32::from_ne_bytes(length) as usize;
    if length > MAX_MESSAGE {
        return Some(Frame::TooLarge);
    }
    // grown as the bytes come, so a length that lies costs no memory
    let mut body = Vec::new();
    input.take(length as u64).read_to_end(&mut body).ok()?;
    Some(if body.len() == length { Frame::Message(body) } else { Frame::Truncated })
}

fn write_frame(output: &mut impl Write, reply: &Map<String, Value>) -> io::Result<()> {
    let bytes = serde_json::to_vec(reply).map_err(io::Error::other)?;
    output.write_all(&u32::try_from(bytes.len()).map_err(io::Error::other)?.to_ne_bytes())?;
    output.write_all(&bytes)?;
    output.flush()
}

fn refusal(why: &str, view: Option<&View>, with_vaults: bool) -> Map<String, Value> {
    let mut reply = Map::new();
    reply.insert("ok".into(), json!(false));
    reply.insert("error".into(), json!(why));
    reply.extend(view.map(|v| v.fields(with_vaults)).unwrap_or_default());
    reply
}

/// The answer to one message (CLIP-003, CLIP-004, CLIP-060, CLIP-062): `{ok:true}` or `{ok:false,error}`, and the
/// clip target, its revision and the known vaults of `hello` (CLIP-060) on both.
fn answer(frame: Frame, paths: &Paths) -> Map<String, Value> {
    let view = target::read(paths.config.as_deref());
    let body = match frame {
        Frame::Message(body) => body,
        Frame::TooLarge => return refusal("message too large", Some(&view), false),
        Frame::Truncated => return refusal("the message ended early", Some(&view), false),
    };
    let Some(spool) = paths.spool.as_deref() else {
        return refusal("Shale has no data folder for the spool", Some(&view), false);
    };
    match receive(spool, &body) {
        Ok(stored) => {
            let mut reply = Map::new();
            reply.insert("ok".into(), json!(true));
            // a file was stored: a running Shale is told at once, and finds it at its next look if not (CLIP-067)
            if stored.is_some() {
                if let Some(dir) = paths.instance.as_deref() {
                    let _ = crate::instance::ping_clips(dir);
                }
            }
            // nothing stored: it was a hello, which also wants the known vaults
            reply.extend(view.fields(stored.is_none()));
            reply
        }
        Err(e) => refusal(&e.to_string(), Some(&view), false),
    }
}

/// The host on any streams: the caller check, one message in, one reply out. True when a reply was written; a
/// refused caller gets `{ok:false}` and nothing is read or written (CLIP-002).
pub fn serve(caller: &[String], input: &mut impl Read, output: &mut impl Write, paths: &Paths) -> bool {
    let reply = if caller_ok(caller) {
        match read_frame(input) {
            Some(frame) => answer(frame, paths),
            None => return false,
        }
    } else {
        refusal("this caller is not the Shale clipper extension", None, false)
    };
    write_frame(output, &reply).is_ok()
}

/// `shale --native-host` and the start by a browser (CLIP-001): serves one message on stdin and stdout, and
/// returns the exit code: 0 when a reply was written (also a refusal), 1 when there was nobody to talk to.
pub fn run(args: &[String]) -> i32 {
    let caller = if args.first().is_some_and(|a| a == FLAG) { &args[1..] } else { args };
    let paths = Paths { spool: spool_dir(), config: crate::config::config_path(), instance: Some(crate::instance::default_dir()) };
    let served = serve(caller, &mut io::stdin().lock(), &mut io::stdout().lock(), &paths);
    i32::from(!served)
}
