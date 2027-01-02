//! Shale's own transfer of LFS files (SYNC-250, SEC-105): the batch API, then each file through the confined curl and the
//! connection broker. A downloaded file is in the store only whole and checked; a file the server lacks and this computer
//! cannot give stops the upload.

use super::batch::{self, Action, Answered};
use super::config;
use super::group;
use super::server::{self, Server, SshRemote};
use super::*;
use crate::git::login::{self, Login};
use crate::grant::Grant;
use crate::http_curl::{request_group, request_scoped, Account, BytesResponse, Member, Origin, Payload, Tls};
use std::sync::atomic::{AtomicUsize, Ordering};

/// One file to move: its pointer and the name a person knows it by.
pub(super) type Wanted = (Pointer, String);

/// What the person can do about a file address on the local network that is not the server's (SEC-105).
const DELIVER_ITSELF: &str = "Let the Git LFS server deliver the files itself: switch off direct delivery from the storage (SERVE_DIRECT in Forgejo or Gitea), or switch on proxy_download in GitLab. If the server calls itself by another name than the remote's address does (ROOT_URL in Forgejo or Gitea, external_url in GitLab), use that name in the remote's address.";

/// The LFS server of one transfer, with the login as far as it is known.
struct Session<'a> {
    git: &'a Git,
    vault: &'a Path,
    base: String,
    /// header lines that sign in at `base` (from `git-lfs-authenticate`)
    headers: Vec<String>,
    user: Option<String>,
    account: Account,
    grant: Grant,
    /// the certificate files of the person and the system for `base`
    tls: Tls,
    /// the header of `http.extraheader`, for the server's own host and port
    extra: Vec<String>,
    /// the check of certificates is switched off in git's settings (it is made all the same)
    unchecked: bool,
    /// an ssh remote and the operation, to ask for new headers when `headers` expired
    ssh: Option<(SshRemote, String)>,
    /// a login that the server has not been asked with successfully yet
    filled: Option<Login>,
}

impl<'a> Session<'a> {
    fn open(git: &'a Git, vault: &'a Path, server: Server, operation: &str) -> Result<Session<'a>, String> {
        let mut ssh = None;
        let (base, headers, user, password) = match server {
            Server::Http(web) => (web.base, Vec::new(), web.user, web.password),
            Server::Ssh(remote) => {
                let answer = super::ssh::authenticate(git, vault, &remote, operation)?;
                let (href, headers) = answer.map_or((None, Vec::new()), |a| (a.href, a.headers));
                let base = href.unwrap_or_else(|| remote.fallback.clone());
                ssh = Some((remote, operation.to_string()));
                (base, headers, None, None)
            }
            Server::Folder => return Err("a folder remote has no LFS server".to_string()),
        };
        crate::http_curl::check_url(&base).map_err(|e| format!("the Git LFS server cannot be used: {e}"))?;
        server::no_agent(git, vault, &base)?;
        let grant = crate::http_curl::server_grant("Git LFS server", &base)?.server_alone_is_local(DELIVER_ITSELF);
        let tls = config::certificates(git, vault, &base)?;
        let extra = config::extra_headers(git, vault, &base)?;
        let unchecked = config::check_off(git, vault, &base);
        let username = password.as_ref().and(user.clone()).unwrap_or_default();
        let account = Account { url: base.clone(), username, password: password.unwrap_or_default() };
        Ok(Session { git, vault, base, headers, user, account, grant, tls, extra, unchecked, ssh, filled: None })
    }

    /// One request; a refused certificate is said as such when the check was switched off.
    fn request(&self, url: &str, headers: &[String], payload: Payload, grant: &Grant) -> Result<BytesResponse, String> {
        request_scoped(url, headers, &self.account, payload, grant, &self.tls).map_err(|e| config::certificate_words(String::from(e), self.unchecked))
    }

    fn batch_headers(&self) -> Vec<String> {
        let mut headers = vec![format!("Accept: {}", batch::MEDIA_TYPE), format!("Content-Type: {}", batch::MEDIA_TYPE)];
        headers.extend(self.headers.iter().cloned());
        config::add_missing(&mut headers, &self.extra);
        headers
    }

    fn no_login(&self) -> String {
        let server = crate::http_curl::Origin::parse(&self.base).map_or_else(|_| self.base.clone(), |o| o.label());
        format!("the Git LFS server {server} asks for a login and none is stored for it (sign in to the remote with git once, or enter the token in the sync settings)")
    }

    /// The batch request; at a `401` it is made once more, with new headers over ssh or with the login of the person.
    fn post_batch(&mut self, url: &str, body: &str) -> Result<BytesResponse, String> {
        let headers = self.batch_headers();
        let answer = self.request(url, &headers, Payload::Json(body), &self.grant)?;
        if answer.status != 401 {
            return Ok(answer);
        }
        if let Some((remote, operation)) = self.ssh.as_ref().filter(|_| !self.headers.is_empty()) {
            // the headers of `git-lfs-authenticate` expire
            let again = super::ssh::authenticate(self.git, self.vault, remote, operation)?;
            self.headers = again.map_or_else(Vec::new, |a| a.headers);
        } else if headers.iter().any(|h| h.to_ascii_lowercase().starts_with("authorization:")) {
            return Ok(answer);
        } else {
            let login = login::fill(self.git, self.vault, &self.base, self.user.as_deref())?.ok_or_else(|| self.no_login())?;
            self.account.username = login.username.clone();
            self.account.password = login.password.clone();
            self.filled = Some(login);
        }
        self.request(url, &self.batch_headers(), Payload::Json(body), &self.grant)
    }

    fn batch(&mut self, operation: &str, objects: &[Pointer], branch: Option<&str>) -> Result<Vec<Option<Answered>>, String> {
        let url = format!("{}/objects/batch", self.base);
        let body = batch::request(operation, objects, branch);
        let answer = self.post_batch(&url, &body)?;
        let mut left = None;
        if let Some(login) = self.filled.take() {
            match answer.status {
                200 => login::approve(self.git, self.vault, &login),
                401 => left = login::reject(self.git, self.vault, &login),
                _ => {}
            }
        }
        match answer.status {
            200 => batch::parse(&answer.body, objects),
            401 => Err(["the Git LFS server did not accept the login".to_string()].into_iter().chain(left).collect::<Vec<_>>().join(". ")),
            status => {
                let message = serde_json::from_slice::<serde_json::Value>(&answer.body).ok().and_then(|v| v.get("message")?.as_str().map(batch::words)).unwrap_or_default();
                Err(format!("the Git LFS server answered {status} {message}"))
            }
        }
    }

    /// The server of the address of `action` and the headers of a request to it; `put`: a file is sent there.
    fn aim(&self, action: &Action, headers: &[String], put: bool) -> Result<(Origin, Vec<String>), String> {
        let origin = crate::http_curl::check_url(&action.href).map_err(|_| "the Git LFS server named an address that is not allowed (https only)".to_string())?;
        // curl adds the name of the file to an address that ends in a slash
        if put && action.href.split(['?', '#']).next().is_some_and(|path| path.ends_with('/')) {
            return Err("the Git LFS server named an upload address that ends in “/”".to_string());
        }
        let mut headers = headers.to_vec();
        if self.grant.is_own(&origin.host, origin.port) {
            config::add_missing(&mut headers, &self.extra);
        }
        Ok((origin, headers))
    }

    /// One request to the address of `action`. A host that the answer names is reached for this answer's files alone, with no
    /// login (SEC-105).
    fn act(&self, action: &Action, headers: &[String], payload: Payload) -> Result<BytesResponse, String> {
        let (origin, headers) = self.aim(action, headers, matches!(payload, Payload::Put { .. }))?;
        let grant = action_grant(&self.grant, &origin, payload);
        let answer = self.request(&action.href, &headers, payload, &grant)?;
        match answer.status {
            200..=299 => Ok(answer),
            status => Err(format!("the server answered {status}")),
        }
    }

    /// The requests of `members`, all of one kind and for the server `origin`, by one run of curl with the grant and the
    /// headers of `act`; `true` at the ones that are done. Every other one is left to `act`, which follows redirects and says what is wrong.
    fn together(&self, members: &[Member], origin: &Origin) -> Vec<bool> {
        let Some(first) = members.first() else { return Vec::new() };
        let grant = action_grant(&self.grant, origin, first.payload);
        // a file or a body that is sent
        let upload = !matches!(first.payload, Payload::Get { .. });
        let sizes: Vec<u64> = members.iter().map(|m| m.size).collect();
        request_group(members, &self.account, &grant, &self.tls, &|out| group::results(out, &sizes, upload)).unwrap_or_else(|_| vec![false; members.len()])
    }
}

/// The grant of one request to an address that an answer named: the file itself (`GET`, `PUT`) may also be at another port
/// of the server's machine, the confirmation of an upload may not (SEC-105).
pub(super) fn action_grant(server: &Grant, origin: &Origin, payload: Payload) -> Grant {
    let (grant, host, ports) = (server.clone(), origin.host.as_str(), [origin.port]);
    match payload {
        Payload::Get { .. } => grant.extra(host, &ports).public_downloads().file_address(),
        Payload::Put { .. } => grant.data_to(host, &ports).file_address(),
        Payload::Json(_) => grant.data_to(host, &ports),
    }
}

/// A file that is removed when this is dropped.
pub(super) struct Temp(pub(super) PathBuf);

impl Temp {
    /// A name of its own in the temporary folder of the LFS folder of the store `media`.
    pub(super) fn beside(media: &Path) -> Result<Temp, String> {
        static N: AtomicUsize = AtomicUsize::new(0);
        let folder = media.parent().unwrap_or(media).join("tmp");
        std::fs::create_dir_all(&folder).map_err(unwritable)?;
        Ok(Temp(folder.join(format!("shale-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))))
    }
}

fn unwritable(e: std::io::Error) -> String {
    format!("the LFS store could not be written ({e})")
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The store holds the object, undamaged. The size is looked at first, so a missing or short object costs no read; only
/// files that are still pointers in the vault are asked for, so in the usual case nothing is read twice.
fn held(media: &Path, p: &Pointer) -> bool {
    std::fs::metadata(object_of(media, p)).is_ok_and(|m| m.is_file() && m.len() == p.size) && read_object(media, p).is_ok()
}

/// The same object once, in the order given.
fn once(files: impl IntoIterator<Item = Wanted>) -> Vec<Wanted> {
    let mut seen = std::collections::HashSet::new();
    files.into_iter().filter(|(p, _)| seen.insert(p.oid.clone())).collect()
}

/// Bring the objects of `wanted` that the store `media` lacks into it. One file that fails does not keep the others back.
pub(super) fn fetch(git: &Git, vault: &Path, media: &Path, server: Server, wanted: Vec<Wanted>) -> Result<(), String> {
    let wanted = once(wanted.into_iter().filter(|(p, _)| !held(media, p)));
    if wanted.is_empty() {
        return Ok(());
    }
    let mut session = Session::open(git, vault, server, "download")?;
    let mut failed = None;
    for chunk in wanted.chunks(batch::MAX_OBJECTS) {
        let objects: Vec<Pointer> = chunk.iter().map(|(p, _)| p.clone()).collect();
        let answers = session.batch("download", &objects, None)?;
        let stored = get_together(&session, media, chunk, &answers);
        for (((p, name), answer), stored) in chunk.iter().zip(answers).zip(stored) {
            if stored {
                continue;
            }
            let got = match answer {
                None => Err("the server did not answer for it".to_string()),
                Some(Answered { error: Some(e), .. }) => Err(e),
                Some(Answered { download: None, .. }) => Err("the server does not offer it".to_string()),
                Some(Answered { download: Some(action), .. }) => get(&session, media, p, &action),
            };
            if let Err(e) = got {
                failed.get_or_insert_with(|| format!("“{name}” was not downloaded: {e}"));
            }
        }
    }
    failed.map_or(Ok(()), Err)
}

/// One file of a batch answer whose address may be asked: its position in the batch and what a request there takes.
struct Planned<'a> {
    at: usize,
    action: &'a Action,
    origin: Origin,
    headers: Vec<String>,
}

/// The downloads of one batch answer that can go together, a group by each run of curl; `true` at the files that are in
/// the store now. The others are asked for one by one.
fn get_together(session: &Session, media: &Path, chunk: &[Wanted], answers: &[Option<Answered>]) -> Vec<bool> {
    let mut stored = vec![false; chunk.len()];
    let planned: Vec<Planned> = answers
        .iter()
        .enumerate()
        .filter_map(|(at, answer)| {
            let action = answer.as_ref().filter(|a| a.error.is_none())?.download.as_ref()?;
            let (origin, headers) = session.aim(action, &action.headers, false).ok()?;
            Some(Planned { at, action, origin, headers })
        })
        .collect();
    let keys: Vec<(&Origin, u64)> = planned.iter().map(|f| (&f.origin, chunk[f.at].0.size)).collect();
    for group in group::split(&keys) {
        let Ok(temps) = group.iter().map(|_| Temp::beside(media)).collect::<Result<Vec<_>, _>>() else { continue };
        let members: Vec<Member> = group
            .iter()
            .zip(&temps)
            .map(|(&i, temp)| {
                let file = &planned[i];
                let size = chunk[file.at].0.size;
                Member { url: &file.action.href, headers: &file.headers, payload: Payload::Get { to: &temp.0, max: size }, size }
            })
            .collect();
        let done = session.together(&members, &planned[group[0]].origin);
        for ((&i, temp), done) in group.iter().zip(&temps).zip(done) {
            let at = planned[i].at;
            stored[at] = done && keep(media, temp, &chunk[at].0).is_ok();
        }
    }
    stored
}

/// One object into a temporary file of the LFS folder, then into the store.
fn get(session: &Session, media: &Path, p: &Pointer, action: &Action) -> Result<(), String> {
    let temp = Temp::beside(media)?;
    session.act(action, &action.headers, Payload::Get { to: &temp.0, max: p.size })?;
    keep(media, &temp, p)
}

/// The downloaded file, checked against its pointer, moved to its place in the store.
fn keep(media: &Path, temp: &Temp, p: &Pointer) -> Result<(), String> {
    let file = crate::fsutil::open_read(&temp.0).map_err(unwritable)?;
    copy_checked(file, &mut std::io::sink(), p).map_err(|_| "what the server sent is not the file (another size or SHA-256)".to_string())?;
    crate::fsutil::sync_file(&temp.0).map_err(unwritable)?;
    let object = object_of(media, p);
    let parent = object.parent().unwrap_or(media);
    std::fs::create_dir_all(parent).map_err(unwritable)?;
    crate::fsutil::rename_replace(&temp.0, &object).map_err(unwritable)?;
    crate::fsutil::sync_folder(parent);
    Ok(())
}

/// Another store's copy of a damaged object, given the checked copy that replaces it.
pub(super) type Elsewhere<'a> = &'a dyn Fn(&Pointer, &Path) -> Result<(), String>;

/// Why the file `name` stops the push.
fn not_sent(name: &str, why: &str) -> String {
    format!("“{name}” was not uploaded, so nothing was pushed: {why}")
}

/// Every object of `files` that the store holds is the one its pointer names, before git-lfs copies them to a folder remote
/// (SYNC-250): each is read once, a damaged one made again first ([`whole_or_made_again`]). One that the store lacks is
/// left to `git lfs push`, which names it and fails. `remote` is told of each damaged one, see [`whole_or_made_again`].
pub(super) fn check_stored(vault: &Path, media: &Path, files: &[Wanted], remote: Elsewhere) -> Result<(), String> {
    for (p, name) in files {
        if !matches!(object_of(media, p).try_exists(), Ok(false)) {
            whole_or_made_again(vault, media, p, name, remote).map_err(|why| not_sent(name, &why))?;
        }
    }
    Ok(())
}

/// The store holds the object of the file `name`, with the size and hash of its pointer. A damaged one is made again from
/// the file of the work tree of the same name, when that one is the file the pointer names: git-lfs keeps an object of the
/// right size as it is, so a damaged one would stop every later push (SYNC-250). The work tree is only read. What cannot be
/// made stays as it is and is the error.
///
/// `elsewhere` gets the checked copy before it takes the damaged object's place: when it fails, the object here stays
/// damaged, so that the next push looks again.
fn whole_or_made_again(vault: &Path, media: &Path, p: &Pointer, name: &str, elsewhere: Elsewhere) -> Result<(), String> {
    let Err(e) = read_object(media, p) else { return Ok(()) };
    if e.kind() == std::io::ErrorKind::InvalidData {
        match copy_again(vault, media, p, name) {
            Ok(temp) => {
                elsewhere(p, &temp.0)?;
                keep(media, &temp, p)?;
                return read_object(media, p).map_err(|e| unusable(&e));
            }
            Err(why) => tracing::warn!("the damaged LFS object of “{name}” was not made again: {why}"),
        }
    }
    Err(unusable(&e))
}

/// The work tree file `name`, checked against `p` while it is copied into a temporary file of the store.
fn copy_again(vault: &Path, media: &Path, p: &Pointer, name: &str) -> Result<Temp, String> {
    let path = crate::vault_path::VaultPath::new(Path::new(name)).map_err(|e| e.to_string())?;
    let abs = vault.join(path.as_path());
    // no link in the way, and the file itself is opened without following one
    crate::fsutil::ensure_no_links(vault, &abs).map_err(|e| e.to_string())?;
    let (folder, file) = abs.parent().zip(abs.file_name().and_then(|n| n.to_str())).ok_or("it has no file name")?;
    let from = crate::fsutil::open_in_folder_no_follow(folder, file).map_err(|e| e.to_string())?;
    if !from.metadata().is_ok_and(|m| m.is_file() && m.len() == p.size) {
        return Err("the file of the vault is not the one the pointer names".to_string());
    }
    let temp = Temp::beside(media)?;
    crate::fsutil::create_new_scratch_with(&temp.0, |to| copy_checked(from, to, p)).map_err(|e| e.to_string())?;
    Ok(temp)
}

#[cfg(test)]
thread_local! {
    /// Tests only: the files that [`send`] was asked for by a server, on this thread.
    pub(crate) static UPLOADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Offer `files` to the server and send the ones it lacks. Any failure is the error: the commits must not be pushed then.
pub(super) fn send(git: &Git, vault: &Path, media: &Path, server: Server, files: Vec<Wanted>, branch: &str) -> Result<(), String> {
    let files = once(files);
    let mut session = Session::open(git, vault, server, "upload")?;
    for chunk in files.chunks(batch::MAX_OBJECTS) {
        let objects: Vec<Pointer> = chunk.iter().map(|(p, _)| p.clone()).collect();
        let answers = session.batch("upload", &objects, Some(branch))?;
        let mut uploads = Vec::new();
        // every file of the request is looked at before the first one is sent
        for ((p, name), answer) in chunk.iter().zip(answers) {
            let answer = answer.ok_or_else(|| not_sent(name, "the server did not answer for it"))?;
            if let Some(e) = &answer.error {
                return Err(not_sent(name, e));
            }
            if answer.upload.is_some() {
                whole_or_made_again(vault, media, p, name, &|_, _| Ok(())).map_err(|why| not_sent(name, &why))?;
                uploads.push((p, name, answer));
            }
        }
        #[cfg(test)]
        UPLOADS.with(|n| n.set(n.get() + uploads.len()));
        let sent = put_together(&session, media, &uploads);
        let (mut there, mut failed) = (Vec::with_capacity(uploads.len()), None);
        for (upload, sent) in uploads.into_iter().zip(sent) {
            if !sent {
                // after a failure nothing more is sent on its own; what a run has sent is still confirmed
                if failed.is_some() {
                    continue;
                }
                if let Err(why) = put(&session, media, upload.0, &upload.2) {
                    failed = Some(not_sent(upload.1, &why));
                    continue;
                }
            }
            there.push(upload);
        }
        let confirmed = confirm(&session, &there);
        failed.map_or(confirmed, Err)?;
    }
    Ok(())
}

/// Why an object of the store that could not be read whole cannot be sent.
fn unusable(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "the server lacks it and this computer does not have it (sync on the computer that added it)".to_string(),
        std::io::ErrorKind::InvalidData => e.to_string(),
        _ => format!("it could not be read from the LFS store ({e})"),
    }
}

/// The headers of the upload of one file.
fn put_headers(upload: &Action) -> Vec<String> {
    let mut headers = upload.headers.clone();
    if !headers.iter().any(|h| h.to_ascii_lowercase().starts_with("content-type:")) {
        headers.push("Content-Type: application/octet-stream".to_string());
    }
    headers
}

/// The uploads of one batch answer that can go together, a group by each run of curl; `true` at the files that are sent.
/// The caller has checked every file of `uploads` against its pointer.
fn put_together(session: &Session, media: &Path, uploads: &[(&Pointer, &String, Answered)]) -> Vec<bool> {
    let mut sent = vec![false; uploads.len()];
    let objects: Vec<PathBuf> = uploads.iter().map(|(p, ..)| object_of(media, p)).collect();
    let planned: Vec<Planned> = uploads
        .iter()
        .enumerate()
        .filter_map(|(at, (_, _, answer))| {
            let action = answer.upload.as_ref()?;
            let (origin, headers) = session.aim(action, &put_headers(action), true).ok()?;
            Some(Planned { at, action, origin, headers })
        })
        .collect();
    let keys: Vec<(&Origin, u64)> = planned.iter().map(|f| (&f.origin, uploads[f.at].0.size)).collect();
    for group in group::split(&keys) {
        let members: Vec<Member> = group
            .iter()
            .map(|&i| {
                let file = &planned[i];
                Member { url: &file.action.href, headers: &file.headers, payload: Payload::Put { from: &objects[file.at] }, size: uploads[file.at].0.size }
            })
            .collect();
        for (&i, done) in group.iter().zip(session.together(&members, &planned[group[0]].origin)) {
            sent[planned[i].at] = done;
        }
    }
    sent
}

/// Send one file on its own.
fn put(session: &Session, media: &Path, p: &Pointer, answer: &Answered) -> Result<(), String> {
    let Some(upload) = &answer.upload else { return Ok(()) };
    session.act(upload, &put_headers(upload), Payload::Put { from: &object_of(media, p) }).map(|_| ())
}

/// The confirmation that the server asks for after the upload of the file `name`.
struct Confirmation<'a> {
    name: &'a str,
    verify: &'a Action,
    headers: Vec<String>,
    body: String,
}

impl<'a> Confirmation<'a> {
    fn new(name: &'a str, p: &Pointer, verify: &'a Action) -> Confirmation<'a> {
        let mut headers = verify.headers.clone();
        for header in ["Accept", "Content-Type"] {
            if !headers.iter().any(|h| h.to_ascii_lowercase().starts_with(&format!("{}:", header.to_ascii_lowercase()))) {
                headers.push(format!("{header}: {}", batch::MEDIA_TYPE));
            }
        }
        let body = serde_json::json!({"oid": p.oid, "size": p.size}).to_string();
        Confirmation { name, verify, headers, body }
    }
}

/// Have the server confirm the files of `uploaded`, which it has, where it asks for that: together, and every one that is
/// not clearly done on its own. The first one that fails is the error.
fn confirm(session: &Session, uploaded: &[(&Pointer, &String, Answered)]) -> Result<(), String> {
    let asked: Vec<Confirmation> = uploaded.iter().filter_map(|(p, name, answer)| answer.verify.as_ref().map(|verify| Confirmation::new(name, p, verify))).collect();
    let done = confirm_together(session, &asked);
    for (c, done) in asked.iter().zip(done) {
        if !done {
            session.act(c.verify, &c.headers, Payload::Json(&c.body)).map_err(|e| not_sent(c.name, &format!("the server did not confirm the upload: {e}")))?;
        }
    }
    Ok(())
}

/// The confirmations of `asked` that can go together, a group by each run of curl; `true` at the ones that are done.
fn confirm_together(session: &Session, asked: &[Confirmation]) -> Vec<bool> {
    let mut done = vec![false; asked.len()];
    let planned: Vec<Planned> = asked
        .iter()
        .enumerate()
        .filter_map(|(at, c)| {
            let (origin, headers) = session.aim(c.verify, &c.headers, false).ok()?;
            Some(Planned { at, action: c.verify, origin, headers })
        })
        .collect();
    let keys: Vec<(&Origin, u64)> = planned.iter().map(|f| (&f.origin, asked[f.at].body.len() as u64)).collect();
    for group in group::split(&keys) {
        let members: Vec<Member> = group
            .iter()
            .map(|&i| {
                let request = &planned[i];
                let body = &asked[request.at].body;
                Member { url: &request.action.href, headers: &request.headers, payload: Payload::Json(body), size: body.len() as u64 }
            })
            .collect();
        for (&i, ok) in group.iter().zip(session.together(&members, &planned[group[0]].origin)) {
            done[planned[i].at] = ok;
        }
    }
    done
}
