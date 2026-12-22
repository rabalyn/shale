//! The state of the compose box (a new post, a reply or a quote, SOC-051) and what happens around
//! it: counting the characters the way each network does (SOC-052), opening it with the
//! mention of the replied-to author, sending it in a background job, and what the feed shows
//! when the post is out. The box itself is drawn by `compose_ui.rs`.

use super::actions::*;
use super::poll::ComposePoll;
use super::schedule::ScheduleInput;
use super::state::{run, Msg, SocialState};
use super::video::{self, DraftVideo};
use super::*;
use eframe::egui::Context;
use std::path::{Path, PathBuf};

/// Where the box is in its steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Edit,
    /// "Post this?" waits for Post or Cancel (SOC-055)
    Confirm,
    /// the job runs: the box cannot be changed or sent again
    Sending,
}

/// Who a box posts as, as it was when the box was opened or restored: the network (its key), the server and the handle of its account. The box keeps it so that the
/// file and the notice of a parked post (SOC-085, #1511) know the account even when the account is not in the settings any more. Empty: not known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Identity {
    pub network: String,
    pub server: String,
    pub handle: String,
}

impl Identity {
    pub fn of(a: &Account) -> Identity {
        Identity { network: a.network.key().to_string(), server: a.server.clone(), handle: a.handle.clone() }
    }

    /// Is this the identity of `a` (no strings are made).
    pub fn is(&self, a: &Account) -> bool {
        self.network == a.network.key() && self.server == a.server && self.handle == a.handle
    }

    /// Is `a` another network or another server than the box was opened for? A box without a known identity cannot say, and says no.
    pub fn other_server(&self, a: &Account) -> bool {
        !self.network.is_empty() && (self.network != a.network.key() || self.server != a.server)
    }
}

/// A post being written.
#[derive(Clone, Debug)]
pub struct Compose {
    /// the Feeds tab the box is shown in
    pub tab: u64,
    pub account: String,
    /// who the account was when the box was opened (`Compose::posts_as`)
    pub identity: Identity,
    /// the feed of that tab (the post is indexed with it)
    pub feed: String,
    pub reply: Option<Box<Post>>,
    pub quote: Option<Box<Post>>,
    pub text: String,
    /// Mastodon: the content warning field is open
    pub cw_on: bool,
    pub cw: String,
    pub visibility: Visibility,
    pub pictures: Vec<DraftPicture>,
    /// the video (SOC-066; one, not with pictures or a poll)
    pub video: Option<DraftVideo>,
    /// Mastodon: the poll being written (SOC-061; not with pictures or a video)
    pub poll: Option<ComposePoll>,
    /// Mastodon: the date and time typed to send the post later (SOC-063)
    pub schedule: Option<ScheduleInput>,
    /// the language of the post, ISO 639-1; "" names none (SOC-065)
    pub language: String,
    /// the path of a picture or video being typed
    pub path: String,
    /// pictures pasted from the clipboard: their temporary files (SOC-058)
    pub pasted: Vec<PathBuf>,
    pub stage: Stage,
    pub error: Option<String>,
    /// the text field takes the keyboard when the box opens
    pub focus: bool,
    /// the key of the draft sent last and what it was (`draft`, SOC-057)
    pub attempt: Option<(String, String)>,
    /// the box was kept from a send that had begun (SOC-085): the post may be out already
    pub maybe_out: bool,
    /// the post that is answered or quoted is only a reference (a box that was kept, SOC-085): its text is not here, and not asked for until the box is open
    pub unloaded: bool,
    /// why the post that is answered could not be loaded
    pub answer_error: Option<String>,
    /// the post that is answered is being loaded
    pub answer_loading: bool,
}

/// Which post of the box a reference stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Reply,
    Quote,
}

/// The most characters of the description of a picture, and of a Mastodon video (the fields of the box and what a restored post keeps).
pub const ALT_CHARS: usize = 1500;
/// The most characters of the description of a Bluesky video.
pub const ALT_CHARS_BLUESKY_VIDEO: usize = 10_000;

/// The limit of the description field of a video.
pub fn video_alt_limit(network: Network) -> usize {
    if network == Network::Bluesky {
        ALT_CHARS_BLUESKY_VIDEO
    } else {
        ALT_CHARS
    }
}

/// Characters of a text as Mastodon counts them: an address counts 23, a mention `@user@host` only `@user`.
pub fn mastodon_length(text: &str) -> usize {
    text.split_inclusive(char::is_whitespace)
        .map(|word| {
            let bare = word.trim_end_matches(char::is_whitespace);
            let tail = word.chars().count() - bare.chars().count();
            let lead = bare.chars().take_while(|c| matches!(c, '(' | '[' | '{' | '"' | '\'')).count();
            let tok: String = bare.chars().skip(lead).collect();
            let url = tok.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\'']);
            let n = if url.starts_with("https://") || url.starts_with("http://") {
                lead + 23 + (tok.chars().count() - url.chars().count())
            } else if tok.starts_with('@') && tok[1..].contains('@') {
                // @user@host counts as @user
                lead + 1 + tok[1..].split('@').next().unwrap_or("").chars().count()
            } else {
                bare.chars().count()
            };
            n + tail
        })
        .sum()
}

impl Compose {
    pub fn new(tab: u64, account: &str, feed: &str) -> Compose {
        Compose {
            tab,
            account: account.to_string(),
            identity: Identity::default(),
            feed: feed.to_string(),
            reply: None,
            quote: None,
            text: String::new(),
            cw_on: false,
            cw: String::new(),
            visibility: Visibility::Public,
            pictures: vec![],
            video: None,
            poll: None,
            schedule: None,
            language: String::new(),
            path: String::new(),
            pasted: vec![],
            stage: Stage::Edit,
            error: None,
            attempt: None,
            maybe_out: false,
            unloaded: false,
            answer_error: None,
            answer_loading: false,
            focus: true,
        }
    }

    /// The box posts as `a`: its network, server and handle are remembered (a box that is opened or restored).
    pub fn posts_as(&mut self, a: &Account) {
        self.identity = Identity::of(a);
    }

    /// Whether anything is written (closing it would lose something).
    pub fn has_content(&self) -> bool {
        !self.text.trim().is_empty() || !self.pictures.is_empty() || self.video.is_some() || !self.cw.trim().is_empty() || self.poll.as_ref().is_some_and(|p| p.options.iter().any(|o| !o.trim().is_empty()))
    }

    /// The text that is sent: on Mastodon a quote the server cannot make carries the post's address (SOC-054).
    pub fn final_text(&self, network: Network, info: &InstanceInfo) -> String {
        let text = self.text.trim_end().to_string();
        match (&self.quote, network, info.quotes) {
            (Some(q), Network::Mastodon, false) if !q.url.is_empty() => {
                if text.is_empty() {
                    q.url.clone()
                } else {
                    format!("{text}\n\n{}", q.url)
                }
            }
            _ => text,
        }
    }

    /// Whether the quote is made with the server's own quote (Bluesky always; Mastodon when the server can).
    pub fn real_quote(&self, network: Network, info: &InstanceInfo) -> bool {
        self.quote.is_some() && (network == Network::Bluesky || info.quotes)
    }

    /// How long the post is in the unit of its network (SOC-052); a Mastodon content warning counts too.
    pub fn length(&self, network: Network, info: &InstanceInfo) -> usize {
        let text = self.final_text(network, info);
        match network {
            Network::Mastodon => mastodon_length(&text) + if self.cw_on { self.cw.trim().chars().count() } else { 0 },
            Network::Bluesky => bluesky::grapheme_count(&text),
        }
    }

    /// The id of the post that the box answers or quotes, by role.
    pub fn answer_id(&self, role: Role) -> Option<&str> {
        match role {
            Role::Reply => self.reply.as_deref(),
            Role::Quote => self.quote.as_deref(),
        }
        .map(|p| p.id.as_str())
    }

    /// A box kept from an earlier run holds its answered post as a reference: it can be sent as an answer only when the reference is enough for what the network sends
    /// (Mastodon: the id of a reply; the id of a quote, or its web address for a server that cannot quote; Bluesky: the id and the content id of both). Never silently as a new post.
    pub fn answer_problem(&self, network: Network, info: &InstanceInfo) -> Option<String> {
        if !self.unloaded {
            return None;
        }
        let missing = |p: &Post, quote: bool| -> Option<&'static str> {
            match network {
                Network::Mastodon if quote && !info.quotes => p.url.is_empty().then_some("its web address"),
                Network::Mastodon => p.id.is_empty().then_some("its id"),
                Network::Bluesky => (p.id.is_empty() || p.cid.is_empty()).then_some("its address and content id"),
            }
        };
        let gap = self.reply.as_deref().and_then(|p| missing(p, false)).or_else(|| self.quote.as_deref().and_then(|p| missing(p, true)))?;
        Some(format!("The post you are answering is not known well enough ({gap} is missing). Load it again, or make this a new post."))
    }

    /// The person turned an answer that could not be sent into a new post. Who may see it does not change.
    pub fn make_new_post(&mut self) {
        self.reply = None;
        self.quote = None;
        self.unloaded = false;
        self.answer_error = None;
        self.answer_loading = false;
    }

    /// The post that was answered arrived: it takes the place of the reference (the web address stays as it was, so the key of a draft that may be out already does not change).
    /// Who may see the post, the text and everything else are not touched.
    pub fn fill_answer(&mut self, role: Role, mut post: Post) {
        let slot = match role {
            Role::Reply => &mut self.reply,
            Role::Quote => &mut self.quote,
        };
        if let Some(stub) = slot.take() {
            if !stub.url.is_empty() {
                post.url = stub.url.clone();
            }
            post.reply_root = post.reply_root.take().or(stub.reply_root.clone());
        }
        post.reposted_by = None;
        *slot = Some(Box::new(post));
        self.unloaded = false;
        self.answer_error = None;
        self.answer_loading = false;
    }

    /// Why the post cannot be sent now; None when it can.
    pub fn problem(&self, network: Network, info: &InstanceInfo) -> Option<String> {
        if let Some(why) = self.answer_problem(network, info) {
            return Some(why);
        }
        let text_empty = self.text.trim().is_empty();
        if text_empty && self.pictures.is_empty() && self.video.is_none() && self.poll.is_none() {
            return Some("Write something or add a picture".into());
        }
        if self.length(network, info) > info.max_chars {
            return Some("The post is too long".into());
        }
        if let Some(p) = self.poll.as_ref().filter(|_| network == Network::Mastodon) {
            if let Some(why) = p.problem(&info.poll) {
                return Some(why);
            }
        }
        if let Some(s) = self.schedule.as_ref().filter(|_| network == Network::Mastodon) {
            if let Err(why) = s.parse(crate::time::now()) {
                return Some(why);
            }
        }
        None
    }

    /// The moment the post is scheduled for (UTC seconds), when it is and the input is a usable time.
    pub fn scheduled_at(&self, network: Network) -> Option<i64> {
        self.schedule.as_ref().filter(|_| network == Network::Mastodon).and_then(|s| s.parse(crate::time::now()).ok())
    }

    /// Add the picture whose path is typed: a path of the vault (relative to its root) or any file (SOC-053).
    pub fn add_picture(&mut self, vault: Option<&Path>, info: &InstanceInfo) -> Result<(), String> {
        let typed = self.path.trim().trim_matches(['"', '\'']).to_string();
        if typed.is_empty() {
            return Err("Type the path of a picture first.".into());
        }
        let mut path = PathBuf::from(&typed);
        if path.is_relative() {
            path = vault.ok_or("Open a vault first, or type the full path of the picture.")?.join(&path);
        }
        self.attach(path, &typed, info)?;
        self.path.clear();
        Ok(())
    }

    /// Add one picture or video file (typed, chosen in the dialog, dropped or pasted; SOC-053, SOC-058,
    /// SOC-066): it must be readable, a JPEG, PNG, GIF or WebP picture or an MP4, QuickTime, WebM or
    /// MPEG video, not in the post yet, and the post must have room: up to 4 pictures, or one
    /// video, never both, and neither with a poll. `shown` is how the message names it.
    fn attach(&mut self, path: PathBuf, shown: &str, info: &InstanceInfo) -> Result<(), String> {
        let mut head = [0u8; 32];
        let n = crate::fsutil::open_read(&path).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).map_err(|e| format!("{shown} cannot be read ({e})"))?;
        let is_picture = matches!(image::guess_format(&head[..n]), Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::Gif | image::ImageFormat::WebP));
        let is_video = !is_picture && video::sniff(&head[..n]).is_some();
        if !is_picture && !is_video {
            return Err(format!("{shown} is not a JPEG, PNG, GIF or WebP picture or an MP4, QuickTime, WebM or MPEG video."));
        }
        if self.poll.is_some() {
            return Err("A poll and pictures or a video cannot be in one post. Remove the poll first.".into());
        }
        if is_video {
            if !self.pictures.is_empty() {
                return Err(format!("{shown} is a video; a post has pictures or a video, not both."));
            }
            if self.video.is_some() {
                return Err("A post can have one video.".into());
            }
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let limit = info.video_bytes.min(video::MAX_VIDEO_BYTES);
            if size > limit {
                return Err(format!("{shown} is {:.1} MB; videos can be up to {:.1} MB here.", size as f64 / 1e6, limit as f64 / 1e6));
            }
            self.video = Some(DraftVideo { path, alt: String::new() });
            return Ok(());
        }
        if self.video.is_some() {
            return Err(format!("{shown} is a picture; a post has pictures or a video, not both."));
        }
        if self.pictures.len() >= info.max_pictures {
            return Err(format!("A post can have at most {} pictures.", info.max_pictures));
        }
        if self.pictures.iter().any(|p| p.path == path) {
            return Err("This picture is in the post already.".into());
        }
        self.pictures.push(DraftPicture { path, alt: String::new() });
        Ok(())
    }

    /// Add the files a dialog chose or a drop brought (SOC-058): every picture or video that fits is added, in
    /// order; the answer names what was refused (not a picture, unreadable, no room left).
    pub fn attach_files(&mut self, files: &[PathBuf], info: &InstanceInfo) -> Result<(), String> {
        let mut refused: Vec<String> = vec![];
        for f in files {
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| f.display().to_string());
            if let Err(e) = self.attach(f.clone(), &format!("“{name}”"), info) {
                refused.push(e);
            }
        }
        match refused.len() {
            0 => Ok(()),
            _ => Err(refused.join(" ")),
        }
    }

    /// Add a picture pasted from the clipboard (SOC-058): saved as a PNG file in a private temporary
    /// folder, which is removed with the picture (`forget_pasted`).
    pub fn attach_pasted(&mut self, img: &eframe::egui::ColorImage, info: &InstanceInfo) -> Result<(), String> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        if self.pictures.len() >= info.max_pictures {
            return Err(format!("A post can have at most {} pictures.", info.max_pictures));
        }
        if self.video.is_some() || self.poll.is_some() {
            return Err("A post has pictures, a video or a poll, not a mix.".into());
        }
        let png = crate::media::png_bytes(img).map_err(|e| format!("The pasted picture could not be used ({e})."))?;
        let dir = crate::fsutil::private_temp_root("shale-compose").map_err(|e| format!("The pasted picture could not be saved ({e})."))?;
        let path = dir.join(format!("pasted-{}-{}.png", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        crate::fsutil::create_new(&path, &png).map_err(|e| format!("The pasted picture could not be saved ({e})."))?;
        self.pasted.push(path.clone());
        self.pictures.push(DraftPicture { path, alt: String::new() });
        Ok(())
    }

    /// Remove the picture at `i`; a pasted one loses its temporary file too.
    pub fn remove_picture(&mut self, i: usize) {
        let p = self.pictures.remove(i);
        if let Some(k) = self.pasted.iter().position(|f| *f == p.path) {
            let _ = std::fs::remove_file(self.pasted.remove(k));
        }
    }

    /// Delete the temporary files of pasted pictures (the box was closed or the post is out).
    pub fn forget_pasted(&mut self) {
        for f in self.pasted.drain(..) {
            let _ = std::fs::remove_file(f);
        }
    }

    /// The post as it is sent.
    /// The same draft sent again (after a failure or a timeout) has the same key; any change makes a new one (SOC-057).
    pub fn draft(&mut self, network: Network, info: &InstanceInfo) -> Draft {
        let mut d = Draft {
            text: self.final_text(network, info),
            cw: if network == Network::Mastodon && self.cw_on { self.cw.trim().to_string() } else { String::new() },
            visibility: self.visibility,
            reply_to: self.reply.as_deref().cloned(),
            quote: if self.real_quote(network, info) { self.quote.as_deref().cloned() } else { None },
            pictures: self.pictures.clone(),
            poll: self.poll.as_ref().filter(|_| network == Network::Mastodon).map(ComposePoll::draft),
            schedule: self.scheduled_at(network),
            language: self.language.clone(),
            video: self.video.clone(),
            info: info.clone(),
            vault: None,
            key: String::new(),
        };
        let what = format!("{:?}", (&d.text, &d.cw, d.visibility, d.reply_to.as_ref().map(|p| &p.id), d.quote.as_ref().map(|p| &p.id), &d.pictures, &d.poll, d.schedule, &d.language, &d.video));
        d.key = match &self.attempt {
            Some((key, same)) if *same == what => key.clone(),
            _ => new_key(),
        };
        self.attempt = Some((d.key.clone(), what));
        d
    }
}

impl SocialState {
    /// What the account's server allows (the defaults until its answer is in).
    pub fn info_for(&self, account: &Account) -> InstanceInfo {
        self.writes.info.get(&account.id).cloned().unwrap_or_else(|| InstanceInfo::defaults(account.network))
    }

    /// Ask a Mastodon server what it allows (once per account and run).
    pub(super) fn ensure_info(&mut self, ctx: &Context, e: &SocialAccountEntry) {
        let id = e.account.id.clone();
        if e.account.network != Network::Mastodon || self.writes.info.contains_key(&id) || !self.writes.asking.insert(id.clone()) {
            return;
        }
        let (client, src) = (self.client_source(e), self.source.clone());
        let id2 = id.clone();
        run(
            ctx,
            &self.tx,
            move || {
                let (client, result) = match src {
                    Some(s) => (None, s.instance()),
                    None => {
                        let mut c = client();
                        let r = c.instance_info();
                        (Some(c), r)
                    }
                };
                Msg::Instance { account: id, client, result }
            },
            move |m| Msg::Instance { account: id2, client: None, result: Err(m) },
        );
    }

    /// Open the compose box in a tab: a new post, a reply to `reply`, or a quote of `quote`. A
    /// Mastodon account that cannot write is sent to its sign-in first (SOC-056). A box with
    /// something written is kept.
    pub fn open_compose(&mut self, ctx: &Context, e: &SocialAccountEntry, tab: u64, feed: &str, reply: Option<&Post>, quote: Option<&Post>) {
        if e.account.may_write() == Some(false) {
            self.need_write(&e.account.id);
            return;
        }
        if self.compose.as_ref().is_some_and(|c| c.stage == Stage::Sending || c.has_content()) {
            self.messages.push("Finish or cancel the post you are writing first".into());
            return;
        }
        // a post that was kept waits for its answer, like a box with something written (SOC-085)
        if self.kept.is_some() {
            self.messages.push("Continue writing or discard the kept post first".into());
            return;
        }
        self.ensure_info(ctx, e);
        let mut c = Compose::new(tab, &e.account.id, feed);
        c.posts_as(&e.account);
        c.visibility = self.writes.last_visibility;
        c.language = e.account.post_language.clone().unwrap_or_else(|| self.post_language.clone());
        if let Some(p) = reply {
            if e.account.network == Network::Mastodon {
                if !p.author.handle.eq_ignore_ascii_case(&e.account.handle) {
                    c.text = format!("@{} ", p.author.handle);
                }
                // a reply is not more public than what it answers
                if let Some(v) = p.visibility.as_deref().and_then(Visibility::from_key).filter(|v| *v != Visibility::Public) {
                    c.visibility = v;
                }
            }
            c.reply = Some(Box::new(Post { reposted_by: None, ..p.clone() }));
        }
        if let Some(q) = quote {
            c.quote = Some(Box::new(Post { reposted_by: None, ..q.clone() }));
        }
        self.compose = Some(c);
    }

    /// Load the post that a kept box answers or quotes (SOC-085; the result arrives as `Msg::Answer` and is put in by `answered`), with the fetch of one post that the search uses. Only after the box is open, never at the start.
    pub fn fetch_answer(&mut self, ctx: &Context, e: &SocialAccountEntry, role: Role) {
        let Some(c) = self.compose.as_mut().filter(|c| c.unloaded && c.account == e.account.id) else { return };
        let Some(id) = c.answer_id(role).map(str::to_string).filter(|id| !id.is_empty()) else { return };
        c.answer_loading = true;
        c.answer_error = None;
        let (client, src, account) = (self.client_source(e), self.source.clone(), e.account.id.clone());
        let (account2, id2) = (account.clone(), id.clone());
        run(
            ctx,
            &self.tx,
            move || {
                let (client, result) = match src {
                    Some(s) => (None, s.post(&id).map(Box::new)),
                    None => {
                        let mut c = client();
                        let r = c.fetch_post(&id).map(Box::new);
                        (Some(c), r)
                    }
                };
                Msg::Answer { account, role, id, client, result }
            },
            move |m| Msg::Answer { account: account2, role, id: id2, client: None, result: Err(m) },
        );
    }

    /// "Try again" of a box whose answered post could not be loaded.
    pub fn retry_answer(&mut self, ctx: &Context, e: &SocialAccountEntry) {
        let role = if self.compose.as_ref().is_some_and(|c| c.reply.is_some()) { Role::Reply } else { Role::Quote };
        self.fetch_answer(ctx, e, role);
    }

    /// The answered post arrived, or could not be loaded: it fills the box only when the box still holds that same reference.
    pub(super) fn answered(&mut self, account: &str, role: Role, id: &str, result: Result<Box<Post>, String>) {
        let Some(c) = self.compose.as_mut().filter(|c| c.unloaded && c.account == account && c.answer_id(role) == Some(id)) else { return };
        match result {
            Ok(post) => c.fill_answer(role, *post),
            Err(e) => {
                c.answer_loading = false;
                c.answer_error = Some(format!("The post you are answering could not be loaded ({e})."));
            }
        }
    }

    /// Send what the box holds, in a background job (SOC-051). The box waits, disabled, until
    /// the job ends; a failure puts it back with the message and the text kept.
    pub fn send_compose(&mut self, ctx: &Context, e: &SocialAccountEntry) {
        let info = self.info_for(&e.account);
        let Some(c) = self.compose.as_mut().filter(|c| c.account == e.account.id && c.stage != Stage::Sending) else { return };
        if c.problem(e.account.network, &info).is_some() {
            return;
        }
        c.stage = Stage::Sending;
        c.error = None;
        let (mut draft, feed) = (c.draft(e.account.network, &info), c.feed.clone());
        draft.vault = self.vault.clone();
        // the file says "may be out already" before the job starts: a crash before the answer must not lead to a second post without a warning (SOC-085)
        let told = self.keep.save_now(c, std::slice::from_ref(e), crate::scheduler::now());
        self.messages.extend(told);
        let (client, src) = (self.client_source(e), self.source.clone());
        let account = e.account.id.clone();
        let (account2, feed2) = (account.clone(), feed.clone());
        run(
            ctx,
            &self.tx,
            move || {
                let (client, result) = match src {
                    Some(s) => (None, s.send(&draft)),
                    None => {
                        let mut c = client();
                        let r = c.send(&draft);
                        (Some(c), r)
                    }
                };
                Msg::Sent { account, feed, client, result }
            },
            move |m| Msg::Sent { account: account2, feed: feed2, client: None, result: Err(ActionError::Failed(m)) },
        );
    }

    /// The send ended. A new post waits in the account's own feed (it is not put into the list, so the
    /// view stays still, SOC-027); a reply goes into the conversation that is open (SOC-057).
    pub(super) fn sent(&mut self, account: &str, feed: &str, result: Result<Sent, ActionError>) {
        match result {
            Ok(sent) => {
                if let Some(mut c) = self.compose.take_if(|c| c.account == account) {
                    c.forget_pasted();
                    // the server has confirmed: the kept copy goes (SOC-085)
                    self.keep_forget();
                    if account.starts_with("mastodon:") {
                        self.writes.last_visibility = c.visibility;
                    }
                    self.writes.language_to_save.push((account.to_string(), c.language.clone()));
                }
                let post = match sent {
                    Sent::Posted(post) => *post,
                    // the server keeps it until its time: nothing goes into the feed (SOC-063)
                    Sent::Scheduled(s) => {
                        self.messages.push(format!("Scheduled for {}", s.when()));
                        return;
                    }
                };
                self.index.add(account, feed, std::slice::from_ref(&post));
                if let Some(parent) = post.reply_to.clone() {
                    self.update_post(account, &parent, |p| p.reply_count = p.reply_count.saturating_add(1));
                    self.threads.add_reply(account, &post);
                }
                for ((a, f), t) in self.timelines.iter_mut() {
                    if a == account && matches!(f.as_str(), "home" | "timeline" | super::notifications::OWN) && t.loaded && !t.waiting.iter().chain(&t.posts).any(|p| p.id == post.id) {
                        t.waiting.insert(0, post.clone());
                    }
                }
                self.messages.push("Posted".into());
            }
            Err(e) => {
                if let Some(c) = self.compose.as_mut().filter(|c| c.account == account) {
                    c.stage = Stage::Edit;
                    c.error = Some(e.to_string());
                }
                if e == ActionError::NeedsWrite {
                    self.writes.needs_write.push(account.to_string());
                }
            }
        }
    }
}
