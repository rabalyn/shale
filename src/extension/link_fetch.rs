//! The fetch of a download through a link source (EXT-433, EXT-441, EXT-452), on a worker thread: the account's settings, `link/file`, the blob of
//! the add-on's own spool, the picture the person chose ([`remake`]) and the server's picture where the original can't give it. At most three
//! `link/file` requests. Every blob that is answered is taken or removed, also the one of an answer that nobody waits for any more. No vault file is
//! touched here and no address or name is logged.

use super::app::services::MAX_FILE_BYTES;
use super::chat::link::AddonLink;
use super::chat::ChatLink;
use super::host::Pending;
use super::services::spool::Spool;
use crate::busy::Cancel;
use crate::limits::MAX_REMADE_PICTURE_BYTES;
use crate::link_file::{self, Request};
use crate::media::dedup::{self, Held};
use crate::media::remake::{self, Location, Made, Refusal, Size, Source};
use serde_json::Value;
use shale_source_protocol::framing::RpcError;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{methods, AccountRecord, InvokeParams, LinkFileAnswer, LinkFileParams, LinkVariant, LINK_FILE, LINK_FILE_FORBIDDEN};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// After this long one request is given up. The host's limit for a large file of an add-on is 300 s, for each redirect hop.
const GIVE_UP: Duration = Duration::from_secs(420);
/// How often a waiting fetch looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// What a fetch needs.
pub struct FileJob {
    pub link: Arc<AddonLink>,
    /// the spool of the add-on that is asked, and of no other
    pub spool: Arc<Spool>,
    pub record: AccountRecord,
    pub request: Request,
    /// the vault the file is for, to find one with the same content
    pub vault: PathBuf,
}

/// Why the picture was taken from the server's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerWhy {
    /// Shale can't make the choice from the original.
    CannotOpen,
    /// The key may not read the original.
    Forbidden,
}

/// The picture to save.
pub struct Fetched {
    pub made: Made,
    /// the ending told by the content, never by a server
    pub ending: &'static str,
    /// the name the add-on answered with
    pub name: String,
    pub server: Option<ServerWhy>,
    /// a file of the vault that was proved to hold the same bytes
    pub held: Option<Held>,
}

/// Why nothing is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    Cancelled,
    TimedOut,
    /// The add-on or its server did not give the file.
    NotFetched,
    /// The key may not read the original.
    Forbidden,
    /// The answer of the add-on was not what it has to be.
    BadAnswer,
    /// The original did not arrive whole, or can't be told to be whole (EXT-452).
    Incomplete,
    Refused(Refusal),
}

/// One answer of `link/file`.
struct Blob {
    bytes: Vec<u8>,
    name: String,
}

/// Waits for the answer, looking for a cancel. When nobody waits any more, the blob of a late answer is still removed.
fn answer(pending: Pending, spool: &Arc<Spool>, cancel: &Cancel) -> Result<Result<Value, RpcError>, Failed> {
    let began = Instant::now();
    loop {
        let why = if cancel.is_cancelled() {
            Failed::Cancelled
        } else if began.elapsed() >= GIVE_UP {
            Failed::TimedOut
        } else if let Some(answer) = pending.wait(LOOK) {
            return Ok(answer);
        } else {
            continue;
        };
        remove_when_it_comes(pending, Arc::clone(spool));
        return Err(why);
    }
}

fn remove_when_it_comes(pending: Pending, spool: Arc<Spool>) {
    std::thread::spawn(move || {
        let late = pending.wait(GIVE_UP).and_then(Result::ok);
        if let Some(late) = late.and_then(|v| serde_json::from_value::<LinkFileAnswer>(v).ok()) {
            spool.remove(&late.blob);
        }
    });
}

/// Whether the bytes of an original arrived as the server has them (EXT-452): its SHA-1 decides when it says one, else its size, else only
/// a picture that Shale can read to its end counts as whole.
fn arrived_whole(bytes: &[u8], said: &LinkFileAnswer) -> bool {
    match (&said.sha1, said.size) {
        (Some(sha1), _) => crate::digest::transfer_sha1_hex(bytes) == *sha1,
        (None, Some(size)) => bytes.len() as u64 == size,
        (None, None) => remake::reads_to_its_end(bytes),
    }
}

/// The answer of one `link/file`: checked, read out of the spool and removed from it in every case.
fn file(job: &FileJob, variant: LinkVariant, cancel: &Cancel) -> Result<Blob, Failed> {
    // (cancelled just as the answer before this request came: nothing more is asked for)
    if cancel.is_cancelled() {
        return Err(Failed::Cancelled);
    }
    // (an original that is kept as it came is not decoded: it may be as large as any file of an add-on)
    let as_it_came = variant == LinkVariant::Original && job.request.choice.size == Size::Original && job.request.choice.location == Location::Keep;
    let max = if as_it_came { MAX_FILE_BYTES } else { MAX_REMADE_PICTURE_BYTES as u64 };
    let params = LinkFileParams { account: job.request.file.account.clone(), url: job.request.file.url.clone(), variant: variant.clone() };
    let params = serde_json::to_value(params).unwrap_or(Value::Null);
    let pending = ChatLink::request(job.link.as_ref(), LINK_FILE, params);
    let value = answer(pending, &job.spool, cancel)?.map_err(|e| if e.code == LINK_FILE_FORBIDDEN { Failed::Forbidden } else { Failed::NotFetched })?;
    let answer: LinkFileAnswer = serde_json::from_value(value).map_err(|_| Failed::BadAnswer)?;
    if answer.validate().is_err() {
        job.spool.remove(&answer.blob);
        return Err(Failed::BadAnswer);
    }
    if answer.blob.size > max {
        job.spool.remove(&answer.blob);
        return Err(Failed::Refused(Refusal::TooLarge));
    }
    let bytes = job.spool.take(&answer.blob, max).map_err(|_| Failed::BadAnswer)?;
    // (before anything is removed, converted or decoded; the blob is gone already)
    if variant == LinkVariant::Original && !arrived_whole(&bytes, &answer) {
        return Err(Failed::Incomplete);
    }
    Ok(Blob { bytes, name: answer.name })
}

/// The first step, as for every request (FRG-114): the helper is told the account's settings, which also starts it.
fn tell_account(job: &FileJob, cancel: &Cancel) -> Result<(), Failed> {
    let params = InvokeParams { account: job.request.file.account.clone(), action: "account".into(), items: Vec::new(), params: Value::Null, record: Some(job.record.clone()) };
    let params = serde_json::to_value(params).unwrap_or(Value::Null);
    let pending = ChatLink::request(job.link.as_ref(), methods::INVOKE, params);
    // (a helper that does not know the action says so: nothing is lost)
    answer(pending, &job.spool, cancel).map(drop)
}

/// What [`remake`] makes of bytes that came as `source`; content that is no picture Shale knows is never saved, whatever its name.
fn made(bytes: &[u8], source: Source, job: &FileJob) -> Result<(Made, &'static str), Refusal> {
    let made = remake::remake(bytes, source, job.request.choice)?;
    let ending = link_file::ending_of(&made.bytes).ok_or(Refusal::Unknown)?;
    Ok((made, ending))
}

/// The server's picture of the original, the larger first (EXT-433); `why` the original did not do is kept when neither does.
fn from_server(job: &FileJob, why: Failed, server: ServerWhy, cancel: &Cancel) -> Result<Fetched, Failed> {
    for variant in [LinkVariant::Full, LinkVariant::Preview] {
        match file(job, variant, cancel) {
            Ok(blob) => {
                if let Ok((made, ending)) = made(&blob.bytes, Source::ServerMade, job) {
                    return Ok(Fetched { made, ending, name: blob.name, server: Some(server), held: None });
                }
            }
            Err(Failed::Cancelled) => return Err(Failed::Cancelled),
            Err(_) => {}
        }
    }
    Err(why)
}

fn original(job: &FileJob, cancel: &Cancel) -> Result<Fetched, Failed> {
    let choice = job.request.choice;
    match file(job, LinkVariant::Original, cancel) {
        Ok(blob) => match made(&blob.bytes, Source::Original, job) {
            Ok((made, ending)) => Ok(Fetched { made, ending, name: blob.name, server: None, held: None }),
            Err(why) if why.server_picture_may_do(choice) => from_server(job, Failed::Refused(why), ServerWhy::CannotOpen, cancel),
            Err(why) => Err(Failed::Refused(why)),
        },
        // (too large to be remade: the server's smaller picture may do)
        Err(Failed::Refused(why)) if why.server_picture_may_do(choice) => from_server(job, Failed::Refused(why), ServerWhy::CannotOpen, cancel),
        Err(Failed::Forbidden) if choice.size != Size::Original && choice.location == Location::Remove => from_server(job, Failed::Forbidden, ServerWhy::Forbidden, cancel),
        Err(why) => Err(why),
    }
}

/// The picture of the download `job`, and a file of the vault with the same content if there is one. Takes as long as the requests do: never on the
/// window's thread. A cancel may come after the last look at it here: whoever saves the picture asks the job again.
pub fn fetch(job: &FileJob, cancel: &Cancel) -> Result<Fetched, Failed> {
    tell_account(job, cancel)?;
    let mut fetched = original(job, cancel)?;
    fetched.held = dedup::check_held(&job.vault, vec![dedup::Wanted::Bytes(fetched.made.bytes.clone())], cancel, &|_| {});
    Ok(fetched)
}
