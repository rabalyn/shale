//! The data model (EXT-009 to EXT-011, EXT-025). All ids are opaque strings owned by the extension. Unknown fields
//! are ignored (no `deny_unknown_fields`), every optional field has a default, and every enum has an `Other` arm.

use super::diagram::FileFormatDecl;
use super::engine::EngineDecl;
use super::flow::FlowStep;
use super::hello::ProtocolRange;
use super::importers::ImporterDecl;
use super::layout::NoteLayout;
use super::schema::{AccountSchema, CredentialDecl};
use super::sink::SinkDecl;
use super::templates::TemplateDecl;
use serde::{Deserialize, Serialize};
use serde_json::Value;

open_enum! {
    /// The kind of an item; picks the view the host draws (ADR-0056, decision 2).
    Family {
        Rfc5322 = "rfc5322",
        Icalendar = "icalendar",
        Vcard = "vcard",
        Post = "post",
        ChatEvent = "chat_event",
        Ticket = "ticket",
        Document = "document",
        /// No family of its own: the payload is any JSON, shown in the generic list and detail views.
        Generic = "other",
    }
}

open_enum! {
    AccountStatus {
        Ok = "ok",
        AuthNeeded = "auth_needed",
        Offline = "offline",
        Error = "error",
    }
}

open_enum! {
    CollectionKind {
        Mailbox = "mailbox",
        Calendar = "calendar",
        Room = "room",
        Feed = "feed",
        Queue = "queue",
        AddressBook = "addressbook",
    }
}

/// What an extension needs the host for (EXT-009). Every field is off unless set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    #[serde(default)]
    pub network: bool,
    #[serde(default)]
    pub oauth: bool,
    #[serde(default)]
    pub programs: bool,
    #[serde(default)]
    pub notify: bool,
    #[serde(default)]
    pub archive: bool,
    #[serde(default)]
    pub compose: bool,
    /// The manifest has a `[storage]` table (EXT-490): set by [`Manifest::granted`], never read from `[capabilities]`.
    #[serde(skip)]
    pub storage: bool,
}

/// An action as the manifest declares it (EXT-013): the host draws it and confirms a destructive one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub applies_to: AppliesTo,
    /// A JSON schema of the parameters; the host draws the form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params_schema: Option<Value>,
    #[serde(default)]
    pub destructive: bool,
    /// The result carries an undo token.
    #[serde(default)]
    pub undoable: bool,
    /// The action belongs to the account, not to an item: the form of an account draws a button with the `label` that sends it with the
    /// account's values (EXT-104, #1101). The answer's `summary` (or its `lines`) is shown under the button; an answer with `records`
    /// (`{"list": id, "items": [record]}`) puts one of its records that the list lacks into the list `id`, for the person to edit.
    #[serde(default, skip_serializing_if = "is_false")]
    pub account: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The items an action fits: a family and flags the item must have. Empty means all.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppliesTo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<Family>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub protocol: ProtocolRange,
    #[serde(default)]
    pub families: Vec<Family>,
    #[serde(default)]
    pub capabilities: Capabilities,
    /// A JSON schema of the extension's settings (stored as `[addons.<id>]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_schema: Option<Value>,
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Rust target triples the package is built for.
    #[serde(default)]
    pub targets: Vec<String>,
    /// The prefix of `[[` link completion fed by `remote_search` (ADR-0056, decision 7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_assist: Option<String>,
    /// The add-on's link source (feature `link-source`, EXT-434, TOML `[link_source]`); its letter after `[[` is `link_assist`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_source: Option<super::link_source::LinkSourceDecl>,
    /// The add-on only reads (EXT-442): the host's broker sends `GET` and `HEAD` for it, and `POST` to the paths of `read_posts`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// The paths below the account's address that a `read_only` add-on may `POST` to, word for word.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_posts: Vec<String>,
    /// The one letter that starts a query of the search over everything for this extension's items (`z:`); none: the
    /// extension's items are found by a query with no prefix only (EXT-021).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_prefix: Option<String>,
    /// Which sign-in field is the secret and how the host presents it (feature `credential-stored`, EXT-094).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<CredentialDecl>,
    /// How the add-on's notes are built (feature `vault-layout`, EXT-095).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_layout: Option<NoteLayout>,
    /// More families of notes after the one of `note_layout` (feature `vault-families`, EXT-111, TOML `[[note_layouts]]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_layouts: Vec<NoteLayout>,
    /// The fields of an account besides the host's own (feature `account-schema`, EXT-104).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_schema: Option<AccountSchema>,
    /// The sinks the add-on offers (feature `sinks`, EXT-132, TOML `[[sinks]]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sinks: Vec<SinkDecl>,
    /// The importers of the add-on (feature `importers`, EXT-144, TOML `[[importers]]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub importers: Vec<ImporterDecl>,
    /// What the add-on keeps on this computer (feature `device-state`, EXT-486, TOML `[[state]]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state: Vec<super::StateDecl>,
    /// The databases the add-on keeps in its own folder (EXT-490, TOML `[storage]`): without it the folder cannot be written; an older host ignores the table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<super::StorageDecl>,
    /// The engines of the add-on (feature `engines`, EXT-220, TOML `[[engines]]`); an older host ignores the table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub engines: Vec<EngineDecl>,
    /// The file formats of the add-on (feature `diagrams`, EXT-340, TOML `[[file_formats]]`); an older host ignores the table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_formats: Vec<FileFormatDecl>,
    /// The note templates of the add-on (EXT-127, TOML `[[templates]]`); an older host ignores the table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub templates: Vec<TemplateDecl>,
    /// The shape sets the add-on ships as package data (SHAPE-001, TOML `[[shape_sets]]`); an older host ignores the table.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shape_sets: Vec<super::shapes::ShapeSetDecl>,
    /// The catalogue of template sets the add-on ships as package data (EXT-272, TOML `[catalogue]`); an older host ignores the table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalogue: Option<super::catalogue::CatalogueDecl>,
    /// The links the add-on asks the host to draw in its places (EXT-238, TOML `[[links]]`), as the raw entries: they are checked one by one by
    /// [`Manifest::read_links`] and never refuse the manifest (EXT-240); an older host ignores the table.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "super::links::link_entries")]
    pub links: Vec<Value>,
    /// The add-on ships switched on: the host switches it on once, the first time it sees it installed (EXT-144).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default_enabled: bool,
    /// The name the host shows for the add-on ("DokuWiki"); none: the id as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Which of the host's icons the add-on has in the ribbon (EXT-417): a name the host knows ("ticket"); none or another: the
    /// neutral one. A value that is no text is ignored, so it never refuses the manifest.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "text_or_nothing")]
    pub icon: Option<String>,
    /// The note types of the add-on, as data only (EXT-157, TOML `[[note_types]]`): the host checks every entry and skips the bad ones (EXT-158).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_types: Vec<super::note_types::NoteTypeDecl>,
    /// The languages of the add-on's own files `i18n/<tag>.ftl` in its package (feature `texts`, EXT-581); an older host ignores it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// The add-on's shared lists (feature `shared-lists`, EXT-561, TOML `[shared_lists]`); an older host ignores the table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_lists: Option<super::shared_lists::SharedListsDecl>,
    /// The pictures the add-on's entries name (EXT-572, TOML `[icon_pack]`); an older host ignores the table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_pack: Option<super::shared_lists::IconPackDecl>,
}

fn text_or_nothing<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(s),
        _ => None,
    })
}

impl Manifest {
    /// Whether the add-on's accounts have something to sync (EXT-456): unless `account_schema.sync = false`.
    pub fn syncs_accounts(&self) -> bool {
        self.account_schema.as_ref().is_none_or(|s| s.sync)
    }

    /// What the add-on may do: the `[capabilities]` and whether it has a `[storage]` (EXT-490).
    pub fn granted(&self) -> Capabilities {
        Capabilities { storage: self.storage.is_some(), ..self.capabilities.clone() }
    }

    /// The declared families of the add-on (EXT-111): the `note_layout` when there is one, then the `note_layouts`, in order. The first is
    /// the main family, the one a request that names no family means.
    pub fn layouts(&self) -> Vec<&NoteLayout> {
        self.note_layout.iter().chain(&self.note_layouts).collect()
    }

    /// The ids of the sections of the add-on's page (EXT-232), in the order of the page: `status` always, `settings` with a settings schema or a family,
    /// `accounts` with an account schema or a credential, then `importer.<id>` and `sink.<id>` for each declaration. A link may name one of them (EXT-238).
    pub fn section_ids(&self) -> Vec<String> {
        let mut out = vec!["status".to_string()];
        if self.settings_schema.is_some() || !self.layouts().is_empty() {
            out.push("settings".to_string());
        }
        if self.account_schema.is_some() || self.credential.is_some() {
            out.push("accounts".to_string());
        }
        out.extend(self.importers.iter().map(|i| format!("importer.{}", i.id)));
        out.extend(self.sinks.iter().map(|s| format!("sink.{}", s.id)));
        out
    }

    /// The links of the manifest checked one by one (EXT-238 to EXT-240): the entries that passed and the ones that were refused with their reason.
    pub fn read_links(&self) -> super::Links {
        super::links::read_links(&self.links, Some(&self.section_ids()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub display: String,
    pub status: AccountStatus,
    /// The first step of the sign-in flow when the account needs one (EXT-012).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<FlowStep>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub unread: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionCaps {
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub write: bool,
    #[serde(default)]
    pub create: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub account: String,
    pub kind: CollectionKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default)]
    pub counts: Counts,
    #[serde(default)]
    pub caps: CollectionCaps,
    /// The sync token, held by the extension and echoed to the host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_token: Option<String>,
    /// Feature `collection-discovery` (EXT-192): the colour the source gives the collection, `#RRGGBB`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Feature `collection-discovery` (EXT-192): the collection's address on its server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
}

/// Times are milliseconds since the Unix epoch, UTC.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Times {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
}

/// What lists, search and notifications need without opening the payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub authors: Vec<Person>,
    #[serde(default)]
    pub participants: Vec<Person>,
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub times: Times,
    /// `unread`, `starred`, ...: an open set of names.
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Feature `item-versions` (EXT-192): an opaque version of the item (a CalDAV ETag, a revision), which only the extension
    /// reads and which the host sends back as `expected_version` of a write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// The body of an item, fetched with `fetch` when it is opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyRef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// A blob never travels in a message: it is a file below a spool folder that the host owns, with its size and its
/// SHA-256 (EXT-003).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobHandle {
    /// Relative to the spool folder; `/` separated, no `..`.
    pub path: String,
    pub size: u64,
    /// 64 lowercase hex digits.
    pub sha256: String,
}

/// The `document` family (EXT-025): a stored file; the host fetches `blob` and writes it into the vault.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentMeta {
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correspondent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "type")]
    pub doc_type: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<BlobHandle>,
}

/// The family payload of an item (EXT-010): `{"type": "...", "data": ...}`. A type this version does not know is
/// `Unknown` (its data is dropped; the envelope still gives lists and search).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Payload {
    /// The raw message.
    Rfc5322(String),
    Icalendar(String),
    Vcard(String),
    Post(Value),
    ChatEvent(Value),
    Ticket(Value),
    Document(DocumentMeta),
    Other(Value),
    /// A type this version does not know; its data is dropped.
    Unknown,
}

impl<'de> Deserialize<'de> for Payload {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            #[serde(rename = "type")]
            kind: String,
            #[serde(default)]
            data: Value,
        }
        fn data_of<T: serde::de::DeserializeOwned, E: serde::de::Error>(v: Value) -> Result<T, E> {
            serde_json::from_value(v).map_err(E::custom)
        }
        let Raw { kind, data } = Raw::deserialize(d)?;
        Ok(match kind.as_str() {
            "rfc5322" => Payload::Rfc5322(data_of(data)?),
            "icalendar" => Payload::Icalendar(data_of(data)?),
            "vcard" => Payload::Vcard(data_of(data)?),
            "post" => Payload::Post(data),
            "chat_event" => Payload::ChatEvent(data),
            "ticket" => Payload::Ticket(data),
            "document" => Payload::Document(data_of(data)?),
            "other" => Payload::Other(data),
            _ => Payload::Unknown,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub collection: String,
    pub family: Family,
    #[serde(default)]
    pub envelope: Envelope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<BodyRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<BlobHandle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<Payload>,
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use serde_json::json;

    pub fn blob() -> BlobHandle {
        BlobHandle { path: "spool/a1/file.bin".into(), size: 12, sha256: "ab".repeat(32) }
    }

    pub fn item(id: &str) -> Item {
        Item {
            id: id.into(),
            collection: "inbox".into(),
            family: Family::Rfc5322,
            envelope: Envelope {
                title: "Hello".into(),
                authors: vec![Person { name: Some("Ann".into()), address: Some("ann@example.org".into()) }],
                participants: vec![],
                snippet: "Hi there".into(),
                times: Times { created: Some(1), updated: Some(2), start: None, end: None },
                flags: vec!["unread".into()],
                thread_key: Some("t1".into()),
                reply_to: None,
                tags: vec!["work".into()],
                version: None,
            },
            body: Some(BodyRef { id: "b1".into(), mime: Some("text/plain".into()), size: Some(3) }),
            attachments: vec![blob()],
            payload: Some(Payload::Rfc5322("Subject: Hello\r\n\r\nHi".into())),
        }
    }

    pub fn manifest() -> Manifest {
        Manifest {
            id: "mail".into(),
            version: "0.1.0".into(),
            protocol: ProtocolRange { min: super::super::ProtocolVersion::new(1, 0), max: super::super::ProtocolVersion::new(1, 2) },
            families: vec![Family::Rfc5322, Family::Icalendar],
            capabilities: Capabilities { network: true, oauth: true, notify: true, ..Capabilities::default() },
            settings_schema: Some(json!({"type": "object"})),
            actions: vec![Action {
                id: "delete".into(),
                label: "Delete".into(),
                applies_to: AppliesTo { family: Some(Family::Rfc5322), flags: vec!["unread".into()] },
                params_schema: None,
                destructive: true,
                undoable: true,
                account: false,
            }],
            targets: vec!["x86_64-unknown-linux-gnu".into()],
            link_assist: Some("mail".into()),
            link_source: None,
            read_only: false,
            read_posts: vec![],
            search_prefix: Some("e".into()),
            credential: None,
            note_layout: None,
            note_layouts: vec![],
            account_schema: None,
            sinks: vec![],
            importers: vec![],
            state: vec![],
            storage: None,
            engines: vec![],
            file_formats: vec![],
            templates: vec![],
            shape_sets: vec![],
            catalogue: None,
            links: vec![],
            default_enabled: false,
            icon: None,
            name: None,
            note_types: vec![],
            languages: vec![],
            shared_lists: None,
            icon_pack: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use serde_json::json;

    fn round_trip<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
        let text = serde_json::to_string(v).unwrap();
        assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), v, "{text}");
    }

    // spec: EXT-104
    #[test]
    fn ext_104_an_action_of_the_account_form_is_marked_and_a_manifest_without_the_mark_is_unchanged() {
        let plain: Action = serde_json::from_value(json!({"id": "a", "label": "A"})).unwrap();
        assert!(!plain.account);
        assert!(serde_json::to_value(&plain).unwrap().get("account").is_none(), "the wire of an action that is not the form's is unchanged");
        let button: Action = serde_json::from_value(json!({"id": "check", "label": "Check the account", "account": true})).unwrap();
        assert!(button.account);
        round_trip(&button);
    }

    // spec: EXT-013
    #[test]
    fn ext_009_a_manifest_round_trips() {
        round_trip(&manifest());
        let m = manifest();
        assert!(m.capabilities.network && !m.capabilities.compose);
        let v = serde_json::to_value(&m).unwrap();
        for key in ["id", "version", "protocol", "families", "capabilities", "settings_schema", "actions", "targets", "link_assist", "search_prefix"] {
            assert!(v.get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn ext_009_a_minimal_manifest_has_defaults_and_unknown_fields_are_ignored() {
        let m: Manifest = serde_json::from_value(json!({"id": "x", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "from_the_future": [1]})).unwrap();
        assert_eq!(m.capabilities, Capabilities::default());
        assert!(m.families.is_empty() && m.actions.is_empty() && m.link_assist.is_none() && m.search_prefix.is_none());
    }

    #[test]
    fn ext_010_every_payload_round_trips() {
        let doc = DocumentMeta { title: "Invoice".into(), created: Some(5), correspondent: Some("ACME".into()), doc_type: Some("invoice".into()), tags: vec!["tax".into()], blob: Some(blob()) };
        for p in [
            Payload::Rfc5322("raw".into()),
            Payload::Icalendar("BEGIN:VCALENDAR".into()),
            Payload::Vcard("BEGIN:VCARD".into()),
            Payload::Post(json!({"text": "t"})),
            Payload::ChatEvent(json!({"kind": "message"})),
            Payload::Ticket(json!({"state": "open"})),
            Payload::Document(doc),
            Payload::Other(json!([1, 2])),
        ] {
            round_trip(&p);
        }
        round_trip(&item("i1"));
        let v = serde_json::to_value(Payload::Rfc5322("x".into())).unwrap();
        assert_eq!(v, json!({"type": "rfc5322", "data": "x"}));
    }

    #[test]
    fn ext_010_every_family_round_trips_and_an_unknown_one_is_other() {
        for (f, s) in [
            (Family::Rfc5322, "rfc5322"),
            (Family::Icalendar, "icalendar"),
            (Family::Vcard, "vcard"),
            (Family::Post, "post"),
            (Family::ChatEvent, "chat_event"),
            (Family::Ticket, "ticket"),
            (Family::Document, "document"),
            (Family::Generic, "other"),
        ] {
            assert_eq!(serde_json::to_value(&f).unwrap(), json!(s));
            assert_eq!(serde_json::from_value::<Family>(json!(s)).unwrap(), f);
        }
        assert_eq!(serde_json::from_value::<Family>(json!("hologram")).unwrap(), Family::Other("hologram".into()));
        round_trip(&Family::Other("hologram".into()));
    }

    #[test]
    fn ext_010_other_enums_tolerate_unknown_values() {
        assert_eq!(serde_json::from_value::<AccountStatus>(json!("paused")).unwrap(), AccountStatus::Other("paused".into()));
        assert_eq!(serde_json::from_value::<AccountStatus>(json!("auth_needed")).unwrap(), AccountStatus::AuthNeeded);
        assert_eq!(serde_json::from_value::<CollectionKind>(json!("hologram")).unwrap(), CollectionKind::Other("hologram".into()));
        assert_eq!(serde_json::from_value::<CollectionKind>(json!("addressbook")).unwrap(), CollectionKind::AddressBook);
        // an unknown payload type and an unknown family together still make a readable item
        let i: Item = serde_json::from_value(json!({"id": "1", "collection": "c", "family": "hologram", "payload": {"type": "hologram", "data": {"a": 1}}})).unwrap();
        assert_eq!(i.family, Family::Other("hologram".into()));
        assert_eq!(i.payload, Some(Payload::Unknown));
    }

    // spec: EXT-004, EXT-010
    #[test]
    fn ext_010_unknown_fields_are_ignored() {
        let i: Item = serde_json::from_value(json!({"id": "1", "collection": "c", "family": "post", "envelope": {"title": "t", "mood": "x"}, "new_field": {"a": 1}})).unwrap();
        assert_eq!(i.envelope.title, "t");
        assert!(i.attachments.is_empty() && i.payload.is_none());
        let a: Account = serde_json::from_value(json!({"id": "a", "display": "A", "status": "ok", "extra": 1})).unwrap();
        assert_eq!(a.status, AccountStatus::Ok);
    }

    #[test]
    fn ext_010_account_and_collection_round_trip() {
        round_trip(&Account { id: "a".into(), display: "Ann".into(), status: AccountStatus::AuthNeeded, login: Some(FlowStep::ShowCode { code: "1234".into(), hint: None }) });
        round_trip(&Collection {
            id: "c".into(),
            account: "a".into(),
            kind: CollectionKind::Mailbox,
            name: "Inbox".into(),
            parent: Some("root".into()),
            counts: Counts { total: 3, unread: 1 },
            caps: CollectionCaps { read: true, write: true, create: false },
            sync_token: Some("tok".into()),
            color: None,
            url: None,
        });
    }

    // spec: EXT-192
    #[test]
    fn ext_192_an_item_may_carry_a_version_and_a_1_0_item_is_unchanged_on_the_wire() {
        let mut i = fixtures::item("1");
        assert!(serde_json::to_value(&i).unwrap()["envelope"].get("version").is_none(), "not sent when there is none");
        i.envelope.version = Some("\"e1\"".into());
        round_trip(&i);
        assert_eq!(serde_json::to_value(&i).unwrap()["envelope"]["version"], json!("\"e1\""));
        let old: Item = serde_json::from_value(json!({"id": "1", "collection": "c", "family": "icalendar", "envelope": {"title": "t"}})).unwrap();
        assert_eq!(old.envelope.version, None);
        let c = Collection {
            id: "c".into(),
            account: "a".into(),
            kind: CollectionKind::Calendar,
            name: "Work".into(),
            parent: None,
            counts: Counts::default(),
            caps: CollectionCaps::default(),
            sync_token: None,
            color: Some("#336699".into()),
            url: Some("https://dav.example/cal/".into()),
        };
        round_trip(&c);
        let v = serde_json::to_value(Collection { color: None, url: None, ..c }).unwrap();
        assert!(v.get("color").is_none() && v.get("url").is_none());
    }

    #[test]
    fn ext_010_a_blob_is_a_handle_and_never_inline_bytes() {
        let v = serde_json::to_value(blob()).unwrap();
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["path", "sha256", "size"]);
        round_trip(&blob());
    }

    #[test]
    fn ext_025_a_document_has_title_created_correspondent_type_tags_and_a_blob() {
        let d: DocumentMeta = serde_json::from_value(json!({"title": "T", "created": 9, "correspondent": "C", "type": "letter", "tags": ["a"], "blob": {"path": "p", "size": 1, "sha256": "00"}})).unwrap();
        assert_eq!(d.doc_type.as_deref(), Some("letter"));
        assert_eq!(d.blob.unwrap().size, 1);
        assert_eq!(serde_json::to_value(DocumentMeta::default()).unwrap()["title"], json!(""));
    }
}
