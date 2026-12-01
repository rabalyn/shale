//! The seeding itself: users, encrypted rooms, history, key backup and the backup-only room.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use matrix_sdk::Client;
use matrix_sdk::attachment::{AttachmentConfig, AttachmentInfo, BaseFileInfo, BaseImageInfo};
use matrix_sdk::room::Room;
use matrix_sdk::ruma::api::client::room::create_room::v3::{CreationContent, Request as CreateRoom, RoomPreset};
use matrix_sdk::ruma::api::error::{ErrorKind, RetryAfter};
use matrix_sdk::ruma::events::room::encryption::RoomEncryptionEventContent;
use matrix_sdk::ruma::events::room::message::{Relation, ReplacementMetadata, RoomMessageEventContent};
use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::ruma::events::{InitialStateEvent, reaction::ReactionEventContent, relation::Annotation};
use matrix_sdk::ruma::room::RoomType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId, UInt};

use crate::client::{Dirs, Opened, open, settle, write_private};
use crate::envfile::Env;
use crate::manifest::{Manifest, RoomEntry, UserEntry};
use crate::mas::Mas;

pub(crate) const ALICE: &str = "alice";
pub(crate) const BOB: &str = "bob";
const CAROL: &str = "carol";
pub const DEVICES: [(&str, &str); 3] = [(ALICE, "SEEDALICE"), (BOB, "SEEDBOB"), (CAROL, "SEEDCAROL")];
const TMP_DEVICE: &str = "SEEDALICETMP";
const LARGE_FILE_BYTES: usize = 20 * 1024 * 1024;

pub(crate) struct Who {
    pub(crate) name: &'static str,
    pub(crate) opened: Opened,
}

impl Who {
    pub(crate) fn client(&self) -> &Client {
        &self.opened.client
    }
    pub(crate) fn user(&self) -> OwnedUserId {
        self.opened.user_id.parse().expect("user id from the server")
    }
}

pub(crate) fn step(message: &str) {
    println!("seed: {message}");
}

async fn send(room: &Room, content: RoomMessageEventContent) -> Result<OwnedEventId> {
    Ok(room.send(content).await?.response.event_id)
}

pub(crate) async fn new_room(who: &Who, name: &str, topic: &str, invite: &[&Who], preset: RoomPreset, is_direct: bool, space: bool) -> Result<Room> {
    let mut request = CreateRoom::new();
    if !is_direct {
        request.name = Some(name.to_string());
        request.topic = Some(topic.to_string());
    }
    request.preset = Some(preset);
    request.is_direct = is_direct;
    request.invite = invite.iter().map(|w| w.user()).collect();
    if space {
        let mut content = CreationContent::new();
        content.room_type = Some(RoomType::Space);
        request.creation_content = Some(Raw::new(&content)?);
    } else {
        let encryption = InitialStateEvent::with_empty_state_key(RoomEncryptionEventContent::with_recommended_defaults());
        request.initial_state = vec![encryption.to_raw_any()];
    }
    create(who, request, name).await
}

/// Makes the room of `request` as `who`.
pub(crate) async fn create(who: &Who, request: CreateRoom, name: &str) -> Result<Room> {
    // The server limits how fast one user makes rooms (Synapse `rc_room_creation`: a burst, then about one a minute) and
    // says when to come back (`retry_after_ms`): wait as it asks, for at most `MAX_RATE_LIMIT_WAIT` in all.
    let mut waited = Duration::ZERO;
    loop {
        match who.client().create_room(request.clone()).await {
            Ok(room) => return Ok(room),
            Err(e) => match retry_delay(&e) {
                Some(delay) if waited + delay <= MAX_RATE_LIMIT_WAIT => {
                    eprintln!("the server limits room creation: waiting {} s as it asks", delay.as_secs());
                    tokio::time::sleep(delay).await;
                    waited += delay;
                }
                _ => return Err(e).with_context(|| format!("cannot create room {name}")),
            },
        }
    }
}

/// The longest a command waits for the server's rate limit in all (a full suite makes a dozen rooms).
const MAX_RATE_LIMIT_WAIT: Duration = Duration::from_secs(900);

/// How long the server asks to wait (`M_LIMIT_EXCEEDED` with `retry_after_ms`, a second more for the rounding), if it does.
fn retry_delay(error: &matrix_sdk::Error) -> Option<Duration> {
    match error.client_api_error_kind()? {
        ErrorKind::LimitExceeded(data) => match data.retry_after.as_ref()? {
            RetryAfter::Delay(d) => Some(*d + Duration::from_secs(1)),
            RetryAfter::DateTime(t) => Some(t.duration_since(SystemTime::now()).unwrap_or_default() + Duration::from_secs(1)),
        },
        _ => None,
    }
}

pub(crate) async fn join_all(room: &Room, others: &[&Who]) -> Result<Vec<Room>> {
    let mut rooms = Vec::new();
    for other in others {
        rooms.push(other.client().join_room_by_id(room.room_id()).await?);
    }
    Ok(rooms)
}

pub(crate) fn entry(room: &Room, name: Option<&str>, topic: Option<&str>, encrypted: bool, members: &[&str]) -> RoomEntry {
    RoomEntry { room_id: room.room_id().to_string(), name: name.map(str::to_string), topic: topic.map(str::to_string), encrypted, members: members.iter().map(|m| m.to_string()).collect(), ..Default::default() }
}

pub(crate) async fn say(room: &Room, who: &str, e: &mut RoomEntry, key: &str, kind: &str, content: RoomMessageEventContent, body: &str) -> Result<OwnedEventId> {
    let id = send(room, content).await?;
    e.record(key, who, kind, Some(body), id.as_str());
    Ok(id)
}

async fn react(room: &Room, who: &str, e: &mut RoomEntry, key: &str, target: &OwnedEventId, emoji: &str) -> Result<()> {
    let id = room.send(ReactionEventContent::new(Annotation::new(target.clone(), emoji.to_string()))).await?.response.event_id;
    e.record(key, who, "reaction", Some(emoji), id.as_str());
    Ok(())
}

/// A reply to `target` (the original message is not needed: only the relation is set).
fn reply_to(text: &str, target: &OwnedEventId) -> RoomMessageEventContent {
    let mut content = RoomMessageEventContent::text_plain(text);
    content.relates_to = Some(Relation::Reply(matrix_sdk::ruma::events::relation::Reply::with_event_id(target.clone())));
    content
}

fn in_thread(text: &str, root: &OwnedEventId, latest: &OwnedEventId) -> RoomMessageEventContent {
    let mut content = RoomMessageEventContent::text_plain(text);
    content.relates_to = Some(Relation::Thread(matrix_sdk::ruma::events::relation::Thread::plain(root.clone(), latest.clone())));
    content
}

/// What a client reads of an attachment before it loads it: its size (the content type goes with `send_attachment`).
fn file_info(bytes: &[u8]) -> AttachmentConfig {
    AttachmentConfig::new().info(AttachmentInfo::File(BaseFileInfo { size: UInt::try_from(bytes.len() as u64).ok() }))
}

fn image_info(bytes: &[u8], side: u32) -> AttachmentConfig {
    AttachmentConfig::new().info(AttachmentInfo::Image(BaseImageInfo { height: Some(side.into()), width: Some(side.into()), size: UInt::try_from(bytes.len() as u64).ok(), blurhash: None, is_animated: None }))
}

/// The group room: formatted text, reply, edit, redaction, reactions, thread and files.
async fn group_room(a: &Who, b: &Who, c: &Who) -> Result<RoomEntry> {
    let name = "Seed: Group";
    let topic = "Seeded group room of alice, bob and carol (matrix-seed)";
    let ra = new_room(a, name, topic, &[b, c], RoomPreset::PrivateChat, false, false).await?;
    let joined = join_all(&ra, &[b, c]).await?;
    let (rb, rc) = (&joined[0], &joined[1]);
    settle(&[a.client(), b.client(), c.client()]).await?;
    let mut e = entry(&ra, Some(name), Some(topic), true, &[ALICE, BOB, CAROL]);

    let m1 = say(&ra, ALICE, &mut e, "plain", "text", RoomMessageEventContent::text_plain("Hello everyone, this is a plain text message."), "Hello everyone, this is a plain text message.").await?;
    let html = "<p>Hello <strong>alice</strong> and <em>carol</em>, a list:</p><ul><li>one</li><li>two</li></ul><p><code>inline code</code> and <a href=\"https://github.com/rabalyn/shale\">a link</a></p>";
    let plain = "Hello alice and carol, a list: one, two. inline code and a link";
    let m2 = say(rb, BOB, &mut e, "formatted", "html", RoomMessageEventContent::text_html(plain, html), plain).await?;
    say(rc, CAROL, &mut e, "reply", "reply", reply_to("This is carol's reply to alice's first message.", &m1), "This is carol's reply to alice's first message.").await?;

    let to_edit = say(&ra, ALICE, &mut e, "to-edit", "text", RoomMessageEventContent::text_plain("This message will be edited."), "This message will be edited.").await?;
    let edit = RoomMessageEventContent::text_plain("This message was edited.").make_replacement(ReplacementMetadata::new(to_edit.clone(), None));
    say(&ra, ALICE, &mut e, "edit", "edit", edit, "This message was edited.").await?;

    let to_redact = say(rb, BOB, &mut e, "to-redact", "text", RoomMessageEventContent::text_plain("This message will be redacted."), "This message will be redacted.").await?;
    let redaction = rb.redact(&to_redact, Some("seeded redaction"), None).await?.event_id;
    e.record("redaction", BOB, "redaction", Some("seeded redaction"), redaction.as_str());

    // reactions: several keys, several senders
    react(&ra, ALICE, &mut e, "reaction-alice-thumbs", &m1, "\u{1F44D}").await?;
    react(rb, BOB, &mut e, "reaction-bob-thumbs", &m1, "\u{1F44D}").await?;
    react(rc, CAROL, &mut e, "reaction-carol-heart", &m1, "\u{2764}\u{FE0F}").await?;
    react(rb, BOB, &mut e, "reaction-bob-party", &m2, "\u{1F389}").await?;
    react(&ra, ALICE, &mut e, "reaction-alice-smile", &m2, "\u{1F600}").await?;

    // a thread: root by alice, replies by bob, carol, alice, bob
    let root = say(&ra, ALICE, &mut e, "thread-root", "thread-root", RoomMessageEventContent::text_plain("Thread root: who is up for a test run?"), "Thread root: who is up for a test run?").await?;
    let mut latest = root.clone();
    for (i, (room, who, text)) in [(rb, BOB, "Thread reply 1 from bob"), (rc, CAROL, "Thread reply 2 from carol"), (&ra, ALICE, "Thread reply 3 from alice"), (rb, BOB, "Thread reply 4 from bob")].into_iter().enumerate() {
        latest = say(room, who, &mut e, &format!("thread-reply-{}", i + 1), "thread-reply", in_thread(text, &root, &latest), text).await?;
    }

    // files
    let png = crate::testfiles::png(64);
    let config = image_info(&png, 64);
    let id = ra.send_attachment("seed-image.png", &mime::IMAGE_PNG, png, config).await?.event_id;
    e.record("image", ALICE, "image", Some("seed-image.png"), id.as_str());
    let pdf = crate::testfiles::pdf("Shale Matrix seed PDF");
    let config = file_info(&pdf);
    let id = rb.send_attachment("seed-document.pdf", &mime::APPLICATION_PDF, pdf, config).await?.event_id;
    e.record("pdf", BOB, "pdf", Some("seed-document.pdf"), id.as_str());
    let big = crate::testfiles::deterministic_bytes(LARGE_FILE_BYTES, 757);
    let config = file_info(&big);
    let id = rc.send_attachment("seed-large-20mb.bin", &mime::APPLICATION_OCTET_STREAM, big, config).await?.event_id;
    e.record("large-file", CAROL, "file", Some("seed-large-20mb.bin"), id.as_str());
    e.notes.insert("large_file_bytes".into(), LARGE_FILE_BYTES.to_string());
    e.notes.insert("large_file_seed".into(), "757 (testfiles::deterministic_bytes)".into());
    Ok(e)
}

async fn dm_room(a: &Who, b: &Who) -> Result<RoomEntry> {
    let ra = new_room(a, "", "", &[b], RoomPreset::TrustedPrivateChat, true, false).await?;
    let joined = join_all(&ra, &[b]).await?;
    let rb = &joined[0];
    settle(&[a.client(), b.client()]).await?;
    // the `is_direct` of the create request only marks the invitation: each side lists the room in its own `m.direct`
    ra.set_is_direct(true).await.context("marking the direct chat in alice's m.direct")?;
    rb.set_is_direct(true).await.context("marking the direct chat in bob's m.direct")?;
    let mut e = entry(&ra, None, None, true, &[ALICE, BOB]);
    let first = say(&ra, ALICE, &mut e, "dm-1", "text", RoomMessageEventContent::text_plain("Hi bob, this is the seeded direct chat."), "Hi bob, this is the seeded direct chat.").await?;
    say(rb, BOB, &mut e, "dm-2", "html", RoomMessageEventContent::text_html("Hi alice, **bold** reply", "<p>Hi alice, <strong>bold</strong> reply</p>"), "Hi alice, **bold** reply").await?;
    say(&ra, ALICE, &mut e, "dm-3", "reply", reply_to("Replying to my own first message.", &first), "Replying to my own first message.").await?;
    Ok(e)
}

async fn space_rooms(a: &Who, b: &Who, c: &Who, server_name: &str) -> Result<BTreeMap<String, RoomEntry>> {
    let (sname, stopic) = ("Seed: Space", "Seeded space with two child rooms (matrix-seed)");
    let space = new_room(a, sname, stopic, &[b, c], RoomPreset::PrivateChat, false, true).await?;
    join_all(&space, &[b, c]).await?;
    let mut out = BTreeMap::new();
    // the server decides (a private room is encrypted by default on this stack): the manifest says what the SDK says
    let encrypted = space.latest_encryption_state().await.context("asking whether the space is encrypted")?.is_encrypted();
    let mut space_entry = entry(&space, Some(sname), Some(stopic), encrypted, &[ALICE, BOB, CAROL]);
    space_entry.notes.insert("space_encryption".into(), "read from the server after creation (not set by the seeder)".into());
    out.insert("space".to_string(), space_entry);

    for (key, name, topic, who_first) in [("space_child_1", "Seed: Space child 1", "First child room of the seeded space", ALICE), ("space_child_2", "Seed: Space child 2", "Second child room of the seeded space", BOB)] {
        let ra = new_room(a, name, topic, &[b, c], RoomPreset::PrivateChat, false, false).await?;
        let joined = join_all(&ra, &[b, c]).await?;
        let child_id = ra.room_id().to_owned();
        let via = vec![matrix_sdk::ruma::ServerName::parse(server_name)?];
        space.send_state_event_for_key(&child_id, SpaceChildEventContent::new(via)).await?;
        settle(&[a.client(), b.client(), c.client()]).await?;
        let mut e = entry(&ra, Some(name), Some(topic), true, &[ALICE, BOB, CAROL]);
        e.notes.insert("parent_space".into(), space.room_id().to_string());
        let first_text = format!("First message in {name}, by {who_first}.");
        let first_room = if who_first == ALICE { &ra } else { &joined[0] };
        let m = say(first_room, who_first, &mut e, "first", "text", RoomMessageEventContent::text_plain(&first_text), &first_text).await?;
        say(&joined[1], CAROL, &mut e, "second", "reply", reply_to(&format!("Carol answers in {name}."), &m), &format!("Carol answers in {name}.")).await?;
        react(&joined[0], BOB, &mut e, "reaction", &m, "\u{1F44D}").await?;
        out.insert(key.to_string(), e);
    }
    Ok(out)
}

/// A room only alice is in, written by a second alice device that is deleted afterwards: its
/// keys exist only in the server-side key backup.
async fn backup_only_room(env: &Env, mas: &Mas, dirs: &Dirs, recovery_key: &str) -> Result<RoomEntry> {
    let dir = dirs.user_state("alice-tmp");
    let _ = std::fs::remove_dir_all(&dir);
    let tmp = open(env, Some(mas), ALICE, TMP_DEVICE, &dir, true).await?;
    tmp.client.sync_once(Default::default()).await?;
    tmp.client.encryption().recovery().recover(recovery_key).await?;
    let who = Who { name: ALICE, opened: tmp };
    let (name, topic) = ("Seed: Backup only", "Keys of this room exist only in the key backup (matrix-seed)");
    let room = new_room(&who, name, topic, &[], RoomPreset::PrivateChat, false, false).await?;
    let mut e = entry(&room, Some(name), Some(topic), true, &[ALICE]);
    let m1 = say(&room, ALICE, &mut e, "first", "text", RoomMessageEventContent::text_plain("Only the key backup can decrypt this message."), "Only the key backup can decrypt this message.").await?;
    say(&room, ALICE, &mut e, "second", "html", RoomMessageEventContent::text_html("Formatted: backup only", "<p>Formatted: <strong>backup only</strong></p>"), "Formatted: backup only").await?;
    say(&room, ALICE, &mut e, "third", "reply", reply_to("A reply, still backup only.", &m1), "A reply, still backup only.").await?;
    who.client().encryption().backups().wait_for_steady_state().await.context("backup upload of the backup-only room")?;
    let session_id = who.opened.personal_session_id.clone();
    drop(who);
    mas.revoke(&session_id).await?;
    let _ = std::fs::remove_dir_all(&dir);
    e.notes.insert("backup_only".into(), "true".into());
    e.notes.insert("sender_device".into(), TMP_DEVICE.into());
    e.notes.insert("sender_device_deleted".into(), "true".into());
    Ok(e)
}

fn wipe(dirs: &Dirs) {
    let _ = std::fs::remove_dir_all(&dirs.state);
    for path in [dirs.manifest(), dirs.seed_env(), dirs.recovery_key(ALICE)] {
        let _ = std::fs::remove_file(path);
    }
}

pub async fn seed(env: &Env, dirs: &Dirs, force: bool) -> Result<()> {
    if dirs.manifest().exists() && !force {
        // already seeded: only check that the state still belongs to this server
        match open(env, None, ALICE, DEVICES[0].1, &dirs.user_state(ALICE), false).await {
            Ok(_) => {
                step("already seeded, nothing to do (--force after a reset starts over)");
                return Ok(());
            }
            Err(error) => bail!("the seed marker exists but alice's session is gone ({error:#}): run `matrix-seed seed --force`"),
        }
    }
    wipe(dirs);
    let mas = Mas::connect(env).await?;

    step("users and devices");
    let mut people = Vec::new();
    for (name, device) in DEVICES {
        let opened = open(env, Some(&mas), name, device, &dirs.user_state(name), true).await?;
        people.push(Who { name, opened });
    }
    let (a, b, c) = (&people[0], &people[1], &people[2]);
    let all = [a.client(), b.client(), c.client()];
    settle(&all).await?;

    step("alice: cross-signing, secret storage, key backup");
    a.client().encryption().bootstrap_cross_signing_if_needed(None).await.context("cross-signing bootstrap")?;
    let recovery_key = a.client().encryption().recovery().enable().await.context("enabling recovery")?;
    write_private(&dirs.recovery_key(ALICE), &format!("{recovery_key}\n"))?;

    let mut rooms = BTreeMap::new();
    step("direct chat alice-bob");
    rooms.insert("dm".to_string(), dm_room(a, b).await?);
    step("group room");
    rooms.insert("group".to_string(), group_room(a, b, c).await?);
    step("space with two child rooms");
    rooms.extend(space_rooms(a, b, c, &env.server_name).await?);
    step("notification rooms (muted, mentions only)");
    crate::notify::add_rooms(a, b, &mut rooms).await?;

    step("sending tests (verified bob, second device, second room, unencrypted room)");
    let mut extra_users: BTreeMap<String, UserEntry> = BTreeMap::new();
    crate::send::add(env, &mas, dirs, a, b, &mut extra_users, &mut rooms).await?;

    step("letting alice receive everyone's room keys and back them up");
    settle(&all).await?;
    a.client().encryption().backups().wait_for_steady_state().await.context("key backup upload")?;

    step("backup-only room (second alice device, deleted afterwards)");
    rooms.insert("backup_only".to_string(), backup_only_room(env, &mas, dirs, &recovery_key).await?);
    settle(&all).await?;

    let manifest = Manifest {
        version: 1,
        homeserver: env.homeserver.clone(),
        server_name: env.server_name.clone(),
        seeded_at_unix: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        users: people.iter().map(|w| (w.name.to_string(), UserEntry { user_id: w.opened.user_id.clone(), device_id: w.opened.device_id.clone() })).chain(extra_users).collect(),
        rooms,
        notes: vec![
            "All messages are sent before any Shale test device signs in; a device must get the keys from the key backup (recovery key file).".into(),
            "origin_server_ts is the real send time: Synapse only lets an appservice set it, so there are no messages on different days; events are only ordered (manifest `order`).".into(),
            "Room `backup_only`: written by alice's device SEEDALICETMP, which was deleted afterwards; no device can forward its keys.".into(),
            "Alice's seeding device SEEDALICE stays for `matrix-seed verify-responder`.".into(),
            crate::notify::NOTE.into(),
            crate::send::NOTE.into(),
        ],
    };
    manifest.write(&dirs.manifest())?;
    write_private(
        &dirs.seed_env(),
        &format!(
            "# Written by matrix-seed (rabalyn/shale#757); next to matrix-env.env, which gaia-ansible writes.\nSHALE_MATRIX_TEST_ALICE_RECOVERY_KEY_FILE={}\nSHALE_MATRIX_TEST_SEED_MANIFEST={}\n",
            dirs.recovery_key(ALICE).display(),
            dirs.manifest().display()
        ),
    )?;
    step(&format!("done; manifest {}", dirs.manifest().display()));
    Ok(())
}
