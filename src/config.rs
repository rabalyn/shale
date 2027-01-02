//! App settings, saved as commented TOML in the user's config folder (~/.config/shale/config.toml, CFG-009).

pub mod text;

mod merge;

use crate::vault_state::{LegacyVaultFields, Versioned};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How the file tree is ordered.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FileSort {
    #[default]
    NameAsc,
    NameDesc,
    CreatedAsc,
    CreatedDesc,
    ModifiedAsc,
    ModifiedDesc,
}

impl FileSort {
    pub const ALL: [FileSort; 6] = [FileSort::NameAsc, FileSort::NameDesc, FileSort::ModifiedDesc, FileSort::ModifiedAsc, FileSort::CreatedDesc, FileSort::CreatedAsc];
    pub fn label(self) -> &'static str {
        match self {
            FileSort::NameAsc => "File name (A to Z)",
            FileSort::NameDesc => "File name (Z to A)",
            FileSort::ModifiedDesc => "Modified (new to old)",
            FileSort::ModifiedAsc => "Modified (old to new)",
            FileSort::CreatedDesc => "Created (new to old)",
            FileSort::CreatedAsc => "Created (old to new)",
        }
    }
}

/// How the properties (front matter) of a note are shown (CFG-050).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PropertiesView {
    /// one line: the type, the most telling properties and the tags (EDIT-060)
    Folded,
    /// a card by the type of the note (EDIT-062)
    #[default]
    Card,
    /// the raw lines of the front matter
    Raw,
}

impl PropertiesView {
    pub const ALL: [PropertiesView; 3] = [PropertiesView::Folded, PropertiesView::Card, PropertiesView::Raw];
    pub fn label(self) -> &'static str {
        match self {
            PropertiesView::Folded => "Folded (one line)",
            PropertiesView::Card => "Card",
            PropertiesView::Raw => "Raw (all lines)",
        }
    }
}

/// How many lines the card of the properties shows before it is clipped or scrolls (CFG-088).
pub const DEFAULT_CARD_LINES: usize = 8;
/// The fewest and the most lines the setting takes.
pub const CARD_LINES_RANGE: std::ops::RangeInclusive<usize> = 3..=40;

fn card_lines() -> usize {
    DEFAULT_CARD_LINES
}

fn folded() -> PropertiesView {
    PropertiesView::Folded
}

/// How a mail account signs in.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MailAuth {
    /// Password or app password, kept in the keyring.
    #[default]
    Password,
    /// OAuth2 (XOAUTH2 / OAUTHBEARER); the sign-in is in `mail/oauth.rs`.
    OAuth2,
}

/// Where an OAuth2 account signs in. Google and Microsoft have fixed endpoints; Custom has the
/// ones typed in the account settings (an own provider, or the local test environment).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OAuthProvider {
    #[default]
    Google,
    Microsoft,
    Custom,
}

/// How the connection to the mail server is secured. There is no plain-text choice.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MailSecurity {
    /// TLS from the first byte (port 993).
    #[default]
    ImplicitTls,
    /// Plain start, then the upgrade to TLS is mandatory (port 143); nothing is sent before it.
    StartTls,
}

impl MailSecurity {
    /// The usual port for this mode.
    pub fn default_port(self) -> u16 {
        match self {
            MailSecurity::ImplicitTls => 993,
            MailSecurity::StartTls => 143,
        }
    }

    /// The usual port of the mail submission service (SMTP) for this mode (MAIL-120).
    pub fn smtp_default_port(self) -> u16 {
        match self {
            MailSecurity::ImplicitTls => 465,
            MailSecurity::StartTls => 587,
        }
    }
}

/// The two standards for signing and encrypting mail (ADR-0011): OpenPGP (`gpg`) and S/MIME (`gpgsm`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum CryptoStandard {
    #[default]
    OpenPgp,
    Smime,
}

impl CryptoStandard {
    pub fn label(self) -> &'static str {
        match self {
            CryptoStandard::OpenPgp => "OpenPGP",
            CryptoStandard::Smime => "S/MIME",
        }
    }
    /// The GnuPG program that does it.
    pub fn program(self) -> &'static str {
        match self {
            CryptoStandard::OpenPgp => "gpg",
            CryptoStandard::Smime => "gpgsm",
        }
    }
}

impl MailAccount {
    /// The fingerprint of this account's key for a standard (empty: none).
    pub fn key_for(&self, s: CryptoStandard) -> &str {
        match s {
            CryptoStandard::OpenPgp => &self.pgp_key,
            CryptoStandard::Smime => &self.smime_key,
        }
    }
}

/// What a person has to type, exactly, to switch encryption on (ADR-0011 §3, OPEN-017).
pub const CONSENT_PHRASE: &str = "I agree to decrypted local storage";

/// One IMAP account. The password is not here: it is in the keyring (`secrets::mail_secret`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct MailAccount {
    /// Stable name of the account; used for its folder in the mail store (letters, digits, `-`, `_`).
    pub id: String,
    /// What the account is called in the window.
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: MailAuth,
    pub security: MailSecurity,
    /// OAuth2 only: the provider, and the client ID registered with it. Shale has no built-in
    /// client IDs. The client secret (some providers need one) is in the keyring.
    pub oauth_provider: OAuthProvider,
    pub oauth_client_id: String,
    /// OAuth2 with the Custom provider only: the authorization and token endpoints and the scope.
    pub oauth_auth_url: String,
    pub oauth_token_url: String,
    pub oauth_scope: String,
    /// Sending (phase 3, MAIL-120): the SMTP server. The sign-in is the one above (same
    /// password, or the same OAuth2 sign-in). Never plain text: 465 implicit TLS or 587 STARTTLS.
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_security: MailSecurity,
    /// The sender: name and address (empty address = the user name, if it is an address).
    pub from_name: String,
    pub from_address: String,
    /// Added below a new mail (and above the quote of a reply).
    pub signature: String,
    /// The server saves a copy of what is sent in Sent by itself (Gmail): Shale then does not append one.
    pub server_stores_sent: bool,
    /// Add a `User-Agent` header to sent mail (off: privacy).
    pub user_agent_header: bool,
    /// Signing and encrypting (phase 4, MAIL-190): the fingerprint of the OpenPGP key and of the S/MIME
    /// certificate in GnuPG that belong to this account (empty: none), sign new mail by default, and which
    /// standard a new mail uses.
    pub pgp_key: String,
    pub smime_key: String,
    pub sign_by_default: bool,
    pub preferred_standard: CryptoStandard,
    /// Folders whose new mail the notification center announces (NOTIF-091): names as the server spells them
    /// or as they read. Empty: the Inbox.
    pub notify_folders: Vec<String>,
}

impl Default for MailAccount {
    fn default() -> Self {
        MailAccount {
            id: String::new(),
            name: String::new(),
            host: String::new(),
            port: 993,
            user: String::new(),
            auth: MailAuth::Password,
            security: MailSecurity::ImplicitTls,
            oauth_provider: OAuthProvider::Google,
            oauth_client_id: String::new(),
            oauth_auth_url: String::new(),
            oauth_token_url: String::new(),
            oauth_scope: String::new(),
            smtp_host: String::new(),
            smtp_port: 465,
            smtp_security: MailSecurity::ImplicitTls,
            from_name: String::new(),
            from_address: String::new(),
            signature: String::new(),
            server_stores_sent: false,
            user_agent_header: false,
            pgp_key: String::new(),
            smime_key: String::new(),
            sign_by_default: false,
            preferred_standard: CryptoStandard::OpenPgp,
            notify_folders: Vec::new(),
        }
    }
}

/// Where the icons of the window are (LAY-001, LAY-002). The ids are the strings of `sidebar::Item`;
/// what they mean and how a stored list is repaired is in `sidebar.rs`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct SidebarCfg {
    /// The ribbon (left menubar), top to bottom. Empty: the default order.
    pub ribbon: Vec<String>,
    /// The views of the right sidebar, top to bottom. Empty: the default (one view with all panels).
    pub right: Vec<RightViewCfg>,
    /// Icons the user removed (LAY-013); the context menu brings them back.
    pub hidden: Vec<String>,
}

/// One view of the right sidebar: its menubar (icon ids, left to right) and the icon it shows.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct RightViewCfg {
    pub icons: Vec<String>,
    pub active: String,
    /// Share of the height of the right sidebar (LAY-012); 0: the equal share.
    pub weight: u32,
}

/// A value of the wrong shape (an old or hand-edited file) loads as the default instead of
/// making the whole settings file unreadable.
fn lenient<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_default())
}

/// Like `lenient`, for the cursor of vim's normal mode, whose default is the block.
fn lenient_normal_shape<'de, D: serde::Deserializer<'de>>(d: D) -> Result<crate::cursor_style::CursorShape, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or(crate::cursor_style::CursorShape::Block))
}

/// Which theme the window uses (CFG-062).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct ThemeCfg {
    /// The theme, by name (a built-in one or a file of the themes folder).
    pub name: String,
    /// Follow the system's light or dark mode: `light` or `dark` is used instead of `name`.
    pub follow_system: bool,
    /// The theme while the system is in light mode (with `follow_system`).
    pub light: String,
    /// The theme while the system is in dark mode (with `follow_system`).
    pub dark: String,
}

impl Default for ThemeCfg {
    fn default() -> Self {
        ThemeCfg { name: crate::themes::SHALE.into(), follow_system: false, light: "Catppuccin Latte".into(), dark: crate::themes::SHALE.into() }
    }
}

/// The retention settings of the caches (USE-020). `None` means "forever" for an age and "no
/// limit" for a size or count.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct CacheRetention {
    /// Social pictures: days since a picture was fetched.
    pub picture_days: Option<u32>,
    /// Social pictures: the size of the folder in MB.
    pub picture_mb: Option<u32>,
    /// Pictures from the web (EDIT-176): days since an image was fetched.
    pub web_picture_days: Option<u32>,
    /// Pictures from the web: the size of the folder in MB.
    pub web_picture_mb: Option<u32>,
    /// Social post index: days by the date of the post (SOC-032).
    pub post_days: Option<u32>,
    /// Social post index: posts per account (SOC-032).
    pub posts_per_account: Option<u32>,
    /// Mail index backups: how many of the newest are kept (MAIL-008).
    pub mail_backups: Option<u32>,
    /// Damaged mail index copies: days by the date in their name.
    pub broken_days: Option<u32>,
    /// Input debug log: its size in MB.
    pub debug_log_mb: Option<u32>,
    /// Undo histories: days since a step was made (EDIT-022).
    pub undo_days: Option<u32>,
    /// The retention of the caches that add-ons report (EXT-102, USE-029): one table for each cache under its key `<add-on id>/<cache id>`.
    /// Only a cache that reports a retention has an entry; it is kept as it is while the add-on is not installed.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub addons: std::collections::BTreeMap<String, AddonRetention>,
    // What the built-in Zammad kept here before it became the add-on (EXT-108): read only, to move into `addons`, then dropped.
    #[serde(rename = "zammad_months", skip_serializing_if = "Option::is_none")]
    pub legacy_zammad_months: Option<u32>,
    #[serde(rename = "zammad_action", skip_serializing_if = "Option::is_none")]
    pub legacy_zammad_action: Option<RetentionAction>,
    #[serde(rename = "zammad_confirmed", skip_serializing_if = "Option::is_none")]
    pub legacy_zammad_confirmed: Option<bool>,
    #[serde(rename = "zammad_fetch_months", skip_serializing_if = "Option::is_none")]
    pub legacy_zammad_fetch_months: Option<u32>,
}

/// The retention of one cache of an add-on (EXT-102, USE-029): how old an item may be, what happens to an older one, whether the
/// person said yes, and the data-collection window. A missing number is "forever" and "all": the default.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct AddonRetention {
    /// Months by the item's last update after which the add-on's retention removes it; none: off (ZAM-046).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub months: Option<u32>,
    /// What happens to an item older than `months` (ZAM-047, ZAM-048).
    pub action: RetentionAction,
    /// The person said yes to the retention: without it `months` does nothing (ZAM-046).
    pub confirmed: bool,
    /// The data-collection window, months by the item's last update; an older item is not fetched (ZAM-049); none: all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetch_months: Option<u32>,
}

impl AddonRetention {
    /// The age limit of the fetch that the add-on is told (ZAM-049): the narrower of the window and a confirmed retention.
    pub fn horizon(&self) -> Option<u32> {
        let kept = if self.confirmed { self.months } else { None };
        [self.fetch_months, kept].into_iter().flatten().min()
    }

    /// What the retention does now (EXT-102, EXT-412): the age limit in months and the action, only while the retention is on (`months` set) and the person said
    /// yes (`confirmed`); none otherwise. The one place that makes this pair, for the start of a retention and for the line of what waits.
    pub fn prune_job(&self) -> Option<(u32, shale_source_protocol::PruneAction)> {
        let months = self.months.filter(|_| self.confirmed)?;
        let action = match self.action {
            RetentionAction::Delete => shale_source_protocol::PruneAction::Delete,
            RetentionAction::Anonymize => shale_source_protocol::PruneAction::Anonymize,
        };
        Some((months, action))
    }
}

/// What a retention does with an item that is older than its limit (ZAM-046).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RetentionAction {
    /// The note and its files go to the vault's trash (ZAM-047).
    #[default]
    Delete,
    /// The note stays as a skeleton without the people, its files go to the trash (ZAM-048).
    Anonymize,
}

impl Default for CacheRetention {
    fn default() -> Self {
        CacheRetention {
            picture_days: Some(30),
            picture_mb: Some(500),
            web_picture_days: Some(30),
            web_picture_mb: Some(200),
            post_days: Some(365),
            posts_per_account: Some(10_000),
            mail_backups: Some(3),
            broken_days: None,
            debug_log_mb: Some(10),
            undo_days: Some(30),
            addons: Default::default(),
            legacy_zammad_months: None,
            legacy_zammad_action: None,
            legacy_zammad_confirmed: None,
            legacy_zammad_fetch_months: None,
        }
    }
}

/// The font colour presets of the formatting toolbar: red, orange, blue, green, purple (EDIT-028).
pub const DEFAULT_FONT_COLOURS: [[u8; 3]; 5] = [[0xE5, 0x3E, 0x3E], [0xF0, 0x8A, 0x1C], [0x2F, 0x80, 0xED], [0x2E, 0xA0, 0x4F], [0x8E, 0x4B, 0xD6]];

/// A colour the person chose for a type of the registry of the note types, as `[red, green, blue]`: one row of the `note_type_colours` of the
/// settings file (LINK-064). It lives here, with the file; `note_types::colours` works with it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TypeColour {
    /// The id of the type (`person`, `zammad/ticket`).
    pub id: String,
    pub colour: [u8; 3],
}

/// The list of shared lists the side bar showed last for one add-on, on this computer (EXT-570). All three are the ids the add-on
/// gave; they are never read as anything else.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SideList {
    pub addon: String,
    pub account: String,
    pub list: String,
}

/// The highlight presets of the formatting toolbar: neon yellow, green, cyan and magenta (EDIT-028).
pub const DEFAULT_HIGHLIGHT_COLOURS: [[u8; 3]; 4] = [[0xFF, 0xFF, 0x00], [0x39, 0xFF, 0x14], [0x00, 0xFF, 0xFF], [0xFF, 0x00, 0xFF]];

/// The settings of the interface that are not a theme or a font: the canvas, its cables, the language, the interface size and the
/// list of a panel. Flattened into [`Config`], so the file keeps the keys `dark_canvas`, `language`, `cable_colours`,
/// `cable_colours_by_kind`, `cable_hues`, `signal_tints`, `interface_size` and `shared_lists_side`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct InterfaceCfg {
    /// Draw on a dark canvas.
    pub dark_canvas: bool,
    /// The language of the interface (LANG-009): `"system"` or the tag of a language (`"en"`, `"de"`, a drop-in file's).
    pub language: String,
    /// A drawing that is opened shows its cables in colours (DRAW-056): what was last chosen.
    pub cable_colours: bool,
    /// ... one hue for each kind of wiring rather than each cable its own.
    pub cable_colours_by_kind: bool,
    /// The colours chosen for the hues of the kinds of cable (CFG-101): a table from the id of a group to a colour name or
    /// `#rrggbb`, only for what differs from the default. A group, name or value this version does not know stays as it is.
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub cable_hues: serde_json::Value,
    /// The boxes of devices in a drawing are tinted by their place in the signal way (DRAW-057).
    pub signal_tints: bool,
    /// The size of the whole window in percent (CFG-099), 80 to 200; corrected when used.
    pub interface_size: u16,
    /// The list the side bar showed last, for each add-on with shared lists (EXT-570). It names accounts, so it is kept on
    /// this computer and never in the vault. Left out of the file while empty.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Vec::is_empty")]
    pub shared_lists_side: Vec<SideList>,
}

/// The interface size of a settings file that has none (CFG-099), in percent.
pub const DEFAULT_INTERFACE_SIZE: u16 = 100;

impl Default for InterfaceCfg {
    fn default() -> Self {
        InterfaceCfg {
            dark_canvas: true,
            language: crate::i18n::SYSTEM.to_string(),
            cable_colours: false,
            cable_colours_by_kind: false,
            cable_hues: serde_json::Value::Null,
            signal_tints: true,
            interface_size: DEFAULT_INTERFACE_SIZE,
            shared_lists_side: Vec::new(),
        }
    }
}

impl InterfaceCfg {
    /// The text chosen for the hue of the group `id`; none when nothing, or no text, is written.
    pub fn cable_hue(&self, id: &str) -> Option<&str> {
        self.cable_hues.get(id)?.as_str()
    }

    /// Writes `text` for the group `id`, or takes its entry out; the other entries stay, and a table with none is left out.
    pub fn set_cable_hue(&mut self, id: &str, text: Option<String>) {
        let mut table = match std::mem::take(&mut self.cable_hues) {
            serde_json::Value::Object(table) => table,
            // (what is no table stays until a colour is chosen)
            other if text.is_none() => return self.cable_hues = other,
            _ => Default::default(),
        };
        match text {
            Some(text) => table.insert(id.to_string(), text.into()),
            None => table.remove(id),
        };
        if !table.is_empty() {
            self.cable_hues = table.into();
        }
    }
}

/// The widths that the person drags in the window. Flattened into [`Config`], so the file keeps the keys `left_sidebar_width`, `right_sidebar_width` and
/// `addon_tree_width`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct WidthsCfg {
    /// The width of the left sidebar in points (LAY-018); none: the default width.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_sidebar_width: Option<u32>,
    /// The width of the right sidebar in points (LAY-018); none: the default width.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_sidebar_width: Option<u32>,
    /// The width of the tree beside the reading pane of an add-on's view in points (EXT-123); none: the default width.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub addon_tree_width: Option<u32>,
}

/// The troubleshooting settings. Flattened into [`Config`], so the file keeps the keys `input_log` and `recent_actions`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TroubleshootCfg {
    /// Record the keys, the mouse and what the window shows to a file, without typed text (the event log, DEV-137).
    pub input_log: bool,
    /// Keep the last actions in memory for a bug report: no text of notes, none typed, never sent by Shale (DEV-155).
    pub recent_actions: bool,
}

/// The calendar's settings that are not its sources. Flattened into [`Config`], so the file keeps the keys `week_starts_monday` and
/// `calendar_own_addresses`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct CalendarCfg {
    /// Calendar weeks start on Monday (otherwise Sunday).
    pub week_starts_monday: bool,
    /// Extra addresses of the person for each CalDAV account, by `user@host` (CAL-047): shared or functional addresses that invitations go to. An event
    /// counts as declined only when every invited address of the person declined.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub calendar_own_addresses: std::collections::BTreeMap<String, Vec<String>>,
}

impl Default for CalendarCfg {
    fn default() -> Self {
        CalendarCfg { week_starts_monday: true, calendar_own_addresses: Default::default() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// Format version (CFG-004); see `Versioned for Config`.
    pub version: u64,
    /// The vault opened last.
    pub vault: Option<PathBuf>,
    /// The known vaults, the one opened last first (VAULT-029, CFG-075).
    pub vaults: crate::known_vaults::KnownVaults,
    /// Follow links only with Ctrl+click (plain click edits). Default: plain click follows.
    pub ctrl_to_follow: bool,
    /// Notes created from a red link go next to the current note instead of the vault root.
    pub new_notes_next_to_current: bool,
    /// Reopen the vault opened last at start (VAULT-006); off: the start screen shows every time.
    pub reopen_last_vault: bool,
    /// AI tools may use Shale through `shale mcp` (CLI-029); off by default.
    pub mcp_enabled: bool,
    /// Rewrite links in other notes when a note is renamed.
    pub update_links_on_rename: bool,
    /// How the interface looks and reads (stored flat in the file: `dark_canvas`, `language`, `interface_size`).
    #[serde(flatten)]
    pub interface: InterfaceCfg,
    /// The colour theme of the window (CFG-062).
    pub theme: ThemeCfg,
    /// The font and size of every area of the window (CFG-030).
    pub fonts: crate::fonts::FontsCfg,
    /// Keep the text in a comfortable column instead of the full width.
    pub readable_width: bool,
    pub show_left: bool,
    pub show_right: bool,
    /// The Forges icon was brought to the ribbon once (FRG-301): it is not brought back after the person takes it off.
    pub forge_icon_placed: bool,
    /// The order of the ribbon icons (and the views of the right sidebar).
    #[serde(deserialize_with = "lenient")]
    pub sidebars: SidebarCfg,
    /// Order of the file tree.
    pub file_sort: FileSort,
    /// Show embedded images as pictures inside the editor (the link shows when the cursor is on it).
    pub inline_images: bool,
    /// Show a gutter with line numbers in the editor (EDIT-018).
    pub line_numbers: bool,
    /// How the editor shows the properties of a note (CFG-050); folded by default.
    #[serde(default = "folded")]
    pub properties_in_editor: PropertiesView,
    /// How the reading view shows the properties of a note (CFG-050); a card by default.
    #[serde(default)]
    pub properties_in_reader: PropertiesView,
    /// The most lines of text the card of the properties is high before it is clipped (editor) or scrolls
    /// (editor and reading view), 3 to 40 (CFG-088, EDIT-084).
    #[serde(default = "card_lines")]
    pub properties_card_lines: usize,
    /// Number the headings of a note: `#` and deeper, as 1, 1.1, 1.2 (LINK-014, CFG-042).
    pub numbered_headings: bool,
    /// Name new notes `YYMMDD_<name>` with today's date (VAULT-025, CFG-043).
    pub date_prefix_new_notes: bool,
    /// Show the formatting toolbar above the text of a note (EDIT-026).
    pub format_toolbar: bool,
    /// Show the thesis bar under the formatting toolbar for every note (EDIT-130, CFG-078); off by default.
    pub thesis_toolbar: bool,
    /// The size of the toolbar's buttons in percent of the base size (EDIT-026), 80–200.
    pub toolbar_size: u32,
    /// The buttons chosen for the row of the formatting toolbar (EDIT-329), by name; none: the standard row, and the file has no key. A name of a newer
    /// version is kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toolbar_buttons: Option<Vec<String>>,
    /// The width of the link preview in points (EDIT-037); used within `link_preview::clamp_size`.
    pub link_preview_width: u32,
    /// The height of the link preview in points (EDIT-037).
    pub link_preview_height: u32,
    /// How long the pointer rests on a link to a note until its preview opens, in milliseconds; 0: off (EDIT-168, CFG-086).
    pub peek_hover_delay_ms: u32,
    /// The keyboard layout of the keymap view's key labels (KEY-066, rabalyn/shale#896): its id (`de`, `fr`, …); none: the default of
    /// the machine (read from the system, else its language, else US), so the file has the key only when the choice differs from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyboard_layout: Option<String>,
    /// The width of the tab list of the Settings dialog in points (CFG-041); none: as wide as its
    /// longest name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_tab_width: Option<u32>,
    /// The widths that the person drags (the sidebars, the tree of an add-on's view).
    #[serde(flatten)]
    pub widths: WidthsCfg,
    /// The preset font colours of the toolbar's palette (EDIT-028), as RGB.
    pub font_colours: Vec<[u8; 3]>,
    /// The preset highlight colours of the toolbar's palette (EDIT-028), as RGB.
    pub highlight_colours: Vec<[u8; 3]>,
    /// The colours the person chose for the note types of the graph (LINK-064, #1132), one row per type; a type that has no row has the colour of
    /// the colour scheme. A row stays while the add-on of its type is off or removed. Left out of the file while empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub note_type_colours: Vec<TypeColour>,
    /// Markdown preview in the editor: every line but the cursor's is drawn rendered (EDIT-016).
    pub live_preview: bool,
    /// Lines before and after the cursor line that stay raw in the preview (EDIT-017).
    pub preview_raw_lines: u32,
    /// A click on a table's grid edits the cell in place, for tables that do not say otherwise (EDIT-030).
    pub table_cell_edit: bool,
    /// The volume of the media players, 0.0–1.0 (MEDIA-006).
    pub media_volume: f32,
    /// How opaque the round play button over the artwork is, 0.0–1.0 (MEDIA-004).
    pub media_play_button_opacity: f32,
    /// The library folders of this computer (MEDIA-014): a name that links use (`![[@Videos/a.mp4]]`)
    /// and the folder on this device it stands for. Global, not in a vault, because the folder
    /// differs from one device to another.
    pub media_libraries: Vec<crate::media::outside::Library>,
    /// What a pick, paste or import does with a picture, PDF, sound or video from outside the vault
    /// (MEDIA-019, CFG-070): ask (the default), copy it into `z_media/` or link it where it is.
    pub outside_files: crate::media::intake::OutsideFiles,
    /// Choosing a file or folder opens the system's own dialog first (PICK-002, CFG-084); off: Shale's own picker.
    pub system_file_dialog: bool,
    /// Images from the web, `![](https://…)`, load when they are shown (EDIT-176, CFG-089); off: a box to click.
    pub web_images: bool,
    /// Calendars shown in the calendar panel (local .ics files and CalDAV calendars).
    pub calendars: Vec<crate::calendar::store::CalendarSource>,
    /// The logins registry (EXT-194): the name, server and user name of each login that add-ons' accounts can name; the password is in the keyring
    /// (`shale/login/<id>`), never here. Left out of the file while empty.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Vec::is_empty")]
    pub logins: Vec<crate::logins::Login>,
    /// The calendar's settings beside its sources: the first day of the week and the person's other addresses (keys `week_starts_monday`
    /// and `calendar_own_addresses`).
    #[serde(flatten)]
    pub calendar: CalendarCfg,
    /// The troubleshooting settings `input_log` and `recent_actions`.
    #[serde(flatten)]
    pub troubleshoot: TroubleshootCfg,
    /// Vim-style editing in notes: normal / insert / visual mode (off by default).
    pub vim_mode: bool,
    /// The cursor while typing (EDIT-039); an unknown word in the file is the default.
    #[serde(deserialize_with = "lenient")]
    pub cursor_shape: crate::cursor_style::CursorShape,
    /// The cursor in vim's normal mode (EDIT-040); an unknown word in the file is the default.
    #[serde(deserialize_with = "lenient_normal_shape")]
    pub normal_cursor_shape: crate::cursor_style::CursorShape,
    /// The cursor blinks (EDIT-041).
    pub cursor_blink: bool,
    /// Where Esc from vim's insert mode puts the cursor (EDIT-043); an unknown word in the file
    /// is the default.
    #[serde(deserialize_with = "lenient")]
    pub esc_cursor: crate::vim::EscCursor,
    /// IMAP accounts of the mail view.
    pub mail_accounts: Vec<MailAccount>,
    /// The mail view fetches new mail by itself every this many minutes while the app runs
    /// (0 = only with the Sync button).
    pub mail_sync_minutes: u32,
    /// Opening a message in the mail view marks it read on the server (MAIL-109).
    pub mail_mark_read: bool,
    /// ... after this many seconds (0 = at once).
    pub mail_mark_read_secs: u32,
    /// Seconds a sent mail waits in the outbox, where it can still be pulled back (0 = send at once) (MAIL-134).
    pub mail_undo_secs: u32,
    /// The date and time the person typed the consent to decrypted local storage (ADR-0011, MAIL-180);
    /// None = encryption is off: nothing is decrypted.
    pub mail_encryption_consent: Option<String>,
    /// Opening an Obsidian canvas converts it to an editable drawing without asking.
    pub auto_convert_canvas: bool,
    /// Import Word files (.docx) as notes through pandoc (IMP-036).
    pub docx_import: bool,
    /// The pandoc program for the Word import; empty: search `PATH` and the usual places.
    pub pandoc_path: String,
    /// Imported e-mails, events and posts also get their properties as a list below the title (IMP-052).
    pub import_header_list: bool,
    /// The Import dialog leaves out the signature parts and signature pictures of e-mails at first (IMP-061).
    pub import_skip_signatures: bool,
    /// The Import dialog leaves the quoted mails out of the text of e-mails at first (IMP-066).
    pub import_leave_out_quoted: bool,
    /// Mastodon and Bluesky accounts for the feed view (secrets are in the keyring).
    pub social_accounts: Vec<crate::social::SocialAccountEntry>,
    /// Matrix accounts for the chat view (the session is kept apart from this file).
    pub chat_accounts: Vec<crate::chat::ChatAccountEntry>,
    /// The folder of the vault that saved and archived chats go into, one folder per account and room below it (CHAT-412).
    pub chat_archive_folder: String,
    /// Also save the attachments of rooms that are archived automatically into `z_media/` (CHAT-420).
    pub chat_archive_attachments: bool,
    /// The largest file, in megabytes, the automatic archive saves by itself (CHAT-420); a larger one can be saved by hand.
    pub chat_archive_max_file_mb: u32,
    /// Chat archive notes (and the files they link) are left out of the file history and the sync commits until they
    /// were unchanged for this many hours; 0: off (CHAT-443).
    pub chat_hold_hours: u32,
    /// Also purge deleted chat messages from the synced history: rewrites it and force-pushes, each run asked (CHAT-448).
    pub chat_purge_synced: bool,
    /// The key that sends a message from the input box of a room: `ctrl_enter` (Cmd+Enter on macOS; Enter adds a line)
    /// or `enter` (Shift+Enter adds a line). Anything else is `ctrl_enter` (CHAT-508).
    pub chat_send_key: String,
    /// Seconds a sent message is held back so it can be undone, 0 to 30; 0: no hold (CHAT-509, with the guards of sending).
    pub chat_send_undo_seconds: u32,
    /// Read receipts: `off`, `private` or `public` (CHAT-517, with the guards of sending). Anything else is `off`.
    pub chat_read_receipts: String,
    /// Tell the room while you type (CHAT-518, with the guards of sending).
    pub chat_typing_notices: bool,
    /// Send messages only to devices that their owner has signed (CHAT-516, with the guards of sending).
    pub chat_exclude_insecure_devices: bool,
    /// The input box shows a preview of the message as it will be sent, until it is switched off there (CHAT-507).
    pub chat_preview: bool,
    /// The account and feed shown last in the feed view.
    pub social_last: Option<(String, String)>,
    /// Include replies from other people when saving a post (the last choice in the Import dialog).
    pub social_replies: bool,
    /// Minutes between looks for new posts in the feeds open in tabs (0 = never, SOC-025).
    pub social_check_minutes: u32,
    /// The language a new post starts with (ISO 639-1 such as "de"; "" = none): Settings → Add-ons → Feeds (SOC-065).
    pub social_post_language: String,
    /// How long each cache is kept (USE-020).
    #[serde(deserialize_with = "lenient")]
    pub caches: CacheRetention,
    /// The TeX that exports notes to PDF through LaTeX templates (TEX-001, CFG-044).
    #[serde(deserialize_with = "lenient")]
    pub tex: crate::pdf::tex::TexConfig,
    /// Which git Shale runs, and the opt-in check of the managed git (SYNC-024, SYNC-027, CFG-054).
    #[serde(deserialize_with = "lenient")]
    pub git: crate::git::managed::GitConfig,
    /// The file history: snapshots of the notes (SYNC-032, SYNC-033, CFG-066).
    #[serde(deserialize_with = "lenient")]
    pub history: crate::git::history::HistoryConfig,
    /// What Shale does about new releases (UPD-001).
    #[serde(deserialize_with = "lenient")]
    pub updates: crate::update::UpdateConfig,
    /// The focus timer: its sound and its presets of work and break phases (FOCUS-001).
    #[serde(deserialize_with = "lenient")]
    pub focus_timer: crate::focus_timer::FocusTimerConfig,
    /// Which sources of the notification center notify, and how often (NOTIF-061 to NOTIF-064).
    #[serde(deserialize_with = "lenient")]
    pub notifications: crate::notify::NotifyConfig,
    /// The settings of extensions: one table `[addons.<id>]` each (EXT-048, `addon_settings.rs`). Kept as it was read, so
    /// the table of an extension that is not installed, or a setting of a newer version of one, is written back unchanged.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "serde_json::Map::is_empty")]
    pub addons: serde_json::Map<String, serde_json::Value>,
    /// The add-ons that are switched on (EXT-086, Settings > Add-ons): their ids. An add-on starts only when it is in this list and
    /// something asks for it; the id of one that is not installed is kept. Left out of the file while empty.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Vec::is_empty")]
    pub enabled_addons: Vec<String>,
    /// The hints that the person dismissed "for good" on this device (TPL-026, TPL-046): their ids. Settings > Templates lists them and shows one
    /// again on request. Left out of the file while empty.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Vec::is_empty")]
    pub dismissed_hints: Vec<String>,
    /// The vaults whose source folders this device may move into the addons folder (ADDON-041, #1389): the resolved path of each
    /// ([`crate::known_vaults::canonical`]), written when the person says Move or clicks Move now. It is kept here and never in the vault, because a
    /// folder that comes from elsewhere can carry its own `.shale/`. Left out of the file while empty.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Vec::is_empty")]
    pub addons_move_yes: Vec<String>,
    /// The search over notes, mail and posts: the letters of the source prefixes and the default
    /// selection of the sources (NAV-050…NAV-054, CFG-067).
    #[serde(deserialize_with = "lenient")]
    pub search: crate::search_sources::SearchConfig,
    /// The web clipper's clip target: the clip vault, the folder in it and the revision (CLIP-057, CLIP-058).
    #[serde(deserialize_with = "lenient")]
    pub clipper: crate::clip::ClipperConfig,
    /// Keybindings the user changed: action id -> bindings as text (KEY-007). Missing = defaults.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub keybindings: std::collections::BTreeMap<String, Vec<String>>,
    // Per-vault fields of older versions, read only to move them into the vault that is opened
    // first (CFG-008); dropped from the file after that.
    #[serde(flatten)]
    pub legacy: LegacyVaultFields,
    /// Fields of a newer Shale, written back unchanged.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
    /// The file came from a newer Shale or could not be read: never overwrite it (CFG-007).
    #[serde(skip)]
    pub read_only: bool,
    /// The bytes of the settings file as these settings were loaded from it or last written to it (CFG-095, #1534): what a save compares the file with, and the base of
    /// the three-way merge when another program changed it. Never written to the file.
    #[serde(skip)]
    pub base: SettingsBase,
}

/// The bytes of the settings file that a [`Config`] stands on (`None`: there was no file). Not in the text of the file, not in a comparison, and not in the `Debug` output, which may
/// not show a password the file holds.
#[derive(Clone, Default)]
pub struct SettingsBase(Option<Vec<u8>>);

impl std::fmt::Debug for SettingsBase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(b) => write!(f, "SettingsBase({} bytes)", b.len()),
            None => f.write_str("SettingsBase(no file)"),
        }
    }
}

/// How many times a save of the settings reads the file and is made again when another program saved it between the read and the replace (CFG-095), as
/// many as a change of a note gets (`vault::NOTE_TRIES`, #1432); then it is an error that says nothing was written.
const SAVE_TRIES: usize = 3;

/// What a save of the settings did (CFG-095). The window follows it: tells the names, the copies and the file that does not parse, and uses what was taken in.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SaveOutcome {
    /// The file was replaced.
    pub written: bool,
    /// The file holds these settings now (CFG-096, #1547): it was replaced, or it already held them. `Ok(())` alone does not say it: a save of read-only settings, of a file that does not parse
    /// and without a settings path return it too. What waits for the settings to be in the file (the keyring entries of removed accounts) goes only when this is set.
    pub in_file: bool,
    /// The file had been changed by another program, and its changes were taken into the settings in memory.
    pub took_in: bool,
    /// The settings that were changed here and in the file to different values: the file's value is used (named so the person is told).
    pub file_won: Vec<String>,
    /// The file does not parse: it was not taken in and not written, and the settings are read-only until it is valid (CFG-014). The words of the problem.
    pub broken: Option<String>,
    /// Versions of the file that another program saved at the moment of the replace, and that are kept beside it (`config.toml.conflict-<date>`): where they are.
    pub kept: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: <Config as Versioned>::CURRENT,
            vault: None,
            vaults: Default::default(),
            ctrl_to_follow: false,
            new_notes_next_to_current: false,
            reopen_last_vault: true,
            mcp_enabled: false,
            update_links_on_rename: true,
            interface: InterfaceCfg::default(),
            theme: ThemeCfg::default(),
            fonts: crate::fonts::FontsCfg::default(),
            readable_width: true,
            show_left: true,
            show_right: true,
            sidebars: SidebarCfg::default(),
            file_sort: FileSort::NameAsc,
            inline_images: true,
            line_numbers: true,
            properties_in_editor: PropertiesView::Folded,
            properties_in_reader: PropertiesView::Card,
            properties_card_lines: DEFAULT_CARD_LINES,
            numbered_headings: true,
            date_prefix_new_notes: true,
            format_toolbar: true,
            thesis_toolbar: false,
            toolbar_size: 110,
            toolbar_buttons: None,
            link_preview_width: crate::link_preview::DEFAULT_WIDTH,
            link_preview_height: crate::link_preview::DEFAULT_HEIGHT,
            peek_hover_delay_ms: crate::link_preview::DEFAULT_HOVER_DELAY_MS,
            keyboard_layout: None,
            settings_tab_width: None,
            widths: WidthsCfg::default(),
            font_colours: DEFAULT_FONT_COLOURS.to_vec(),
            highlight_colours: DEFAULT_HIGHLIGHT_COLOURS.to_vec(),
            note_type_colours: vec![],
            live_preview: false,
            preview_raw_lines: 0,
            table_cell_edit: true,
            media_volume: 0.8,
            media_play_button_opacity: 0.6,
            media_libraries: vec![],
            outside_files: Default::default(),
            system_file_dialog: true,
            web_images: false,
            calendars: vec![],
            logins: vec![],
            calendar: CalendarCfg::default(),
            troubleshoot: TroubleshootCfg::default(),
            vim_mode: false,
            cursor_shape: crate::cursor_style::CursorShape::Bar,
            normal_cursor_shape: crate::cursor_style::CursorShape::Block,
            cursor_blink: true,
            esc_cursor: crate::vim::EscCursor::Stay,
            mail_accounts: vec![],
            mail_sync_minutes: 10,
            mail_mark_read: true,
            mail_mark_read_secs: 2,
            mail_undo_secs: 10,
            mail_encryption_consent: None,
            auto_convert_canvas: false,
            docx_import: false,
            pandoc_path: String::new(),
            import_header_list: false,
            import_skip_signatures: true,
            import_leave_out_quoted: false,
            social_accounts: vec![],
            chat_accounts: vec![],
            chat_archive_folder: "Chat".into(),
            chat_archive_attachments: true,
            chat_archive_max_file_mb: crate::chat::archive::files::DEFAULT_LIMIT_MB,
            chat_hold_hours: 24,
            chat_purge_synced: false,
            chat_send_key: "ctrl_enter".into(),
            chat_send_undo_seconds: 5,
            chat_read_receipts: "off".into(),
            chat_typing_notices: false,
            chat_exclude_insecure_devices: false,
            chat_preview: true,
            social_last: None,
            social_replies: false,
            social_check_minutes: 5,
            social_post_language: crate::social::language::system(),
            caches: CacheRetention::default(),
            tex: Default::default(),
            git: Default::default(),
            history: Default::default(),
            updates: Default::default(),
            focus_timer: Default::default(),
            notifications: Default::default(),
            addons: serde_json::Map::new(),
            enabled_addons: vec![],
            forge_icon_placed: false,
            dismissed_hints: vec![],
            addons_move_yes: vec![],
            search: Default::default(),
            clipper: Default::default(),
            keybindings: Default::default(),
            legacy: Default::default(),
            other: serde_json::Map::new(),
            read_only: false,
            base: SettingsBase::default(),
        }
    }
}

impl Versioned for Config {
    const CURRENT: u64 = 4;
    const WHAT: &'static str = "settings";
    fn step(json: &mut serde_json::Map<String, serde_json::Value>, from: u64) {
        match from {
            // 0 → 1: the first versioned format. The per-vault fields stay in the JSON; they
            // are moved into the first vault that is opened (`take_legacy`, CFG-008).
            0 => {}
            // 1 → 2: the one text size of the editor became the fonts of the areas (CFG-034).
            1 => move_font_size(json),
            // 2 → 3: the recent list became the known vaults (CFG-075).
            2 => crate::known_vaults::migrate_recent(json),
            // 3 → 4: the chat archive folder and the clip folder became relative to the addons folder (ADDON-039).
            3 => crate::addons::global::convert_json(json),
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// Migration 1 → 2 (CFG-034): `font_size` was the size of the editor's text. A size that is not the
/// old default makes the editor's two sizes and stops sharing one font, so every area keeps
/// its look; the old default needs nothing.
fn move_font_size(json: &mut serde_json::Map<String, serde_json::Value>) {
    let Some(size) = json.remove("font_size").and_then(|v| v.as_f64()).filter(|s| s.is_finite() && (*s - 15.5).abs() > 1e-6) else { return };
    if json.contains_key("fonts") {
        return;
    }
    let area = serde_json::json!({ "size": size });
    json.insert("fonts".into(), serde_json::json!({ "same_everywhere": false, "editor_raw": area, "editor_rendered": area }));
}

#[cfg(test)]
thread_local! {
    /// Tests: where the key recording of this thread goes (never the real cache folder).
    pub static INPUT_LOG_TEST_PATH: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Where the troubleshooting key recording goes (~/.cache/shale/input-events.jsonl, the event log of DEV-137).
pub fn input_log_path() -> PathBuf {
    #[cfg(test)]
    if let Some(p) = INPUT_LOG_TEST_PATH.with(|c| c.borrow().clone()) {
        return p;
    }
    crate::userdirs::cache_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("input-events.jsonl")
}

/// When this program was built, as "YYYY-MM-DD HH:MM UTC".
/// In screenshot mode with a frozen clock (DEV-007) it shows that time instead, so that the
/// pictures do not change with every build.
pub fn build_stamp() -> String {
    stamp_of(crate::time::frozen().unwrap_or_else(|| env!("SHALE_BUILD_SECS").parse().unwrap_or(0)))
}

fn stamp_of(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, rem % 3600 / 60)
}

/// Replace a private file in one step (owner-only, in an owner-only folder), so a crash never
/// leaves a half-written file. See `fsutil::write_atomic_private`.
pub fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        crate::fsutil::ensure_private_dir(dir)?;
    }
    crate::fsutil::write_atomic_private(path, data)
}

#[cfg(test)]
thread_local! {
    /// Tests: the settings file of this thread. A thread without one (another thread of the same
    /// test, or a test that set none) gets the file in the folder of the test process
    /// (`userdirs`, DEV-047), never the real one in ~/.config (raba/shale#685).
    pub static CONFIG_TEST_PATH: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

pub fn config_path() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(p) = CONFIG_TEST_PATH.with(|c| c.borrow().clone()) {
        return Some(p);
    }
    crate::userdirs::config_dir().map(|d| d.join("shale").join("config.toml"))
}

/// The settings file of the versions before CFG-009, next to the current one.
fn legacy_json_path(current: &Path) -> PathBuf {
    current.with_file_name("config.json")
}

/// The secret that `from` holds for the social account `like` (by server and handle), when it holds one.
fn social_secret_of(from: &Config, like: &crate::social::SocialAccountEntry) -> Option<crate::secret::Secret> {
    from.social_accounts.iter().find(|x| x.account.server == like.account.server && x.account.handle == like.account.handle && !x.secret.is_empty()).map(|x| x.secret.clone())
}

/// Does the file `disk` already hold what `text` says (CFG-095)? The same bytes, or a file of the current version with the same settings: then it stays as it is, comments and
/// all. A file of an older version is written anew (it moves to the current format).
fn same_file(disk: &[u8], text: &[u8]) -> bool {
    let meaning = |b: &[u8]| crate::vault_state::parse_with::<Config>(b, text::decode).ok().and_then(|(c, _)| serde_json::to_value(&c).ok());
    let current = text::decode(disk).ok().and_then(|m| m.get("version").and_then(serde_json::Value::as_u64)) == Some(<Config as Versioned>::CURRENT);
    disk == text || (current && meaning(disk).is_some() && meaning(disk) == meaning(text))
}

/// The names (dots between the keys of tables) of the settings that are changed in `ours` since `base` and that `now` does not hold.
fn unsaved_names(path: &str, base: Option<&serde_json::Value>, ours: Option<&serde_json::Value>, now: Option<&serde_json::Value>, names: &mut Vec<String>) {
    if ours == base || ours == now {
        return;
    }
    // a list of entries with an identity: the entries are told apart, not the list (CFG-095)
    if merge::unsaved(path, base, ours, now, names) {
        return;
    }
    let table = |v: Option<&serde_json::Value>| v.is_none_or(serde_json::Value::is_object);
    if !(table(base) && table(ours) && table(now)) || (base.is_none() && now.is_none()) {
        names.push(path.to_string());
        return;
    }
    let keys: std::collections::BTreeSet<&String> = [base, ours].into_iter().flatten().filter_map(serde_json::Value::as_object).flat_map(|m| m.keys()).collect();
    for k in keys {
        let at = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
        let get = |v: Option<&serde_json::Value>| v.and_then(|v| v.get(k)).cloned();
        unsaved_names(&at, get(base).as_ref(), get(ours).as_ref(), get(now).as_ref(), names);
    }
}

/// Move the version `found` that a checked replace left under a hidden name to `config.toml.conflict-<date>` beside the file (never over one); where it is now.
pub(crate) fn keep_aside(file: &Path, found: &Path) -> PathBuf {
    let to = crate::vault_state::aside_name(file, "conflict");
    match crate::fsutil::rename_noreplace(found, &to) {
        Ok(()) => to,
        Err(_) => found.to_path_buf(),
    }
}

/// What only Shale itself writes into the settings file (no person chooses it): a difference in these alone never makes a rescued
/// settings file (CFG-095, #1610).
pub const KEPT_BY_SHALE: &[&str] = &["forge_icon_placed", "updates.install_on_start", "updates.last_check"];

impl Config {
    /// The layout of the key labels of the keymap view: the setting, else `default`, the one the app read at startup (KEY-066).
    pub fn keyboard_layout(&self, default: crate::keymap_view::Layout) -> crate::keymap_view::Layout {
        self.keyboard_layout.as_deref().and_then(crate::keymap_view::Layout::from_id).unwrap_or(default)
    }

    /// Set the layout; the setting is left out of the file when it is the default one. True when the setting changed.
    pub fn set_keyboard_layout(&mut self, layout: crate::keymap_view::Layout, default: crate::keymap_view::Layout) -> bool {
        let before = self.keyboard_layout.clone();
        self.keyboard_layout = (layout != default).then(|| layout.id().to_string());
        self.keyboard_layout != before
    }

    /// Load the settings; a problem the user should hear about comes back too. A file that
    /// fails to parse is kept as `config.toml.broken-<date>` (CFG-004). Settings in the JSON
    /// file of an older Shale move into `config.toml` first (CFG-010).
    pub fn load() -> (Config, Option<String>) {
        let Some(p) = config_path() else { return (Config::default(), None) };
        let migrated = Self::migrate_json(&p);
        let (mut c, problem) = Self::load_from(&p);
        c.load_secrets();
        (c, migrated.or(problem))
    }

    /// The secrets that are not in the file: the keyring holds them.
    pub fn load_secrets(&mut self) {
        crate::secrets::load_passwords(&mut self.calendars);
        for e in self.social_accounts.iter_mut() {
            crate::secrets::social_move_to_keyring(&e.account.server, &e.account.handle, &mut e.secret);
        }
    }

    /// CFG-010: with no `config.toml`, the settings of `config.json` are written to it and the
    /// old file is renamed to `config.json.migrated`. Says what went wrong, if anything; a
    /// JSON file that cannot be read (or comes from a newer Shale) is left alone.
    fn migrate_json(path: &Path) -> Option<String> {
        let old = legacy_json_path(path);
        if path.exists() || !old.is_file() {
            return None;
        }
        let l = crate::vault_state::load::<Config>(&old);
        if !l.writable || !l.existed {
            return l.problem;
        }
        let mut c = l.value;
        c.read_only = false;
        if let Err(e) = c.save_to(path, &mut SaveOutcome::default()) {
            return Some(format!("The settings of {} could not move to {}: {e}", old.display(), path.display()));
        }
        let done = old.with_file_name("config.json.migrated");
        match crate::fsutil::rename_noreplace(&old, &done) {
            Ok(()) => None,
            Err(e) => Some(format!("The settings now are in {}, but {} could not be renamed to {}: {e}", path.display(), old.display(), done.display())),
        }
    }

    pub fn load_from(path: &Path) -> (Config, Option<String>) {
        let l = crate::vault_state::load_with::<Config>(path, text::decode);
        let mut c = l.value;
        c.read_only = !l.writable;
        // a file that is left alone is not written: the person hears that changes made in the window are not saved either (CFG-095)
        let problem = l.problem.map(|p| if l.writable { p } else { format!("{p} {}", crate::i18n::tr("settings-file-start-left-alone")) });
        // the bytes this was read from, not a second read: a change between the load and the first look of the window is then seen as one (CFG-095)
        c.base = SettingsBase(l.bytes);
        (c, problem)
    }

    /// The settings of a text (the settings file, or what is being typed into it); the second
    /// value says it was written by a newer Shale (CFG-007).
    pub fn parse_text(text: &str) -> Result<(Config, bool), String> {
        Self::parse_bytes(text.as_bytes())
    }

    /// [`parse_text`](Self::parse_text) for the bytes of a file (which must be UTF-8).
    pub fn parse_bytes(bytes: &[u8]) -> Result<(Config, bool), String> {
        crate::vault_state::parse_with::<Config>(bytes, text::decode)
    }

    /// The settings as the text of the file (CFG-009), calendar passwords as the keyring wants them: a password goes into the keyring, and **nothing is removed from it**
    /// (`secrets::forget_unused` does that, when the file holds the text, CFG-095), so this text may be made for show or as a fallback without a loss.
    pub fn file_text(&self) -> String {
        let mut out = self.clone();
        out.calendars = crate::secrets::for_file(&self.calendars);
        text::to_toml(&out)
    }

    /// The per-vault fields of an old config file, removed from this config (CFG-008).
    pub fn take_legacy(&mut self) -> LegacyVaultFields {
        std::mem::take(&mut self.legacy)
    }

    /// Put back what `take_legacy` took (the vault could not take it over).
    pub fn restore_legacy(&mut self, l: LegacyVaultFields) {
        self.legacy = l;
    }

    /// Write the settings. A failure is returned for the caller to show (DATA-009). A file that already holds this text, or that holds the same settings (comments
    /// and all), is not touched.
    ///
    /// **A change of another program is never overwritten** (CFG-095, #1534): the file is read first, and when it is not what these settings were loaded from or last
    /// written as, it is taken in ([`take_in`](Self::take_in)) before anything is written. The write is a checked replace that expects exactly the bytes that were read; when
    /// another program saved in between, the whole save is made again from that read, at most [`SAVE_TRIES`] times, then it is an error that says nothing was written (the change
    /// stays in memory). A file that does not parse is neither taken in nor written (`broken` of the outcome), and one that cannot be read is an error.
    /// What happened is told in `out` also when the save fails after a change of the file was taken in (the window follows it either way).
    pub fn save(&mut self, out: &mut SaveOutcome) -> Result<(), String> {
        if self.read_only {
            return Ok(());
        }
        let Some(p) = config_path() else { return Ok(()) };
        self.save_to(&p, out)
    }

    fn save_to(&mut self, p: &Path, out: &mut SaveOutcome) -> Result<(), String> {
        for _ in 0..SAVE_TRIES {
            let disk = match crate::fsutil::read(p) {
                Ok(b) => Some(b),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("could not save the settings, the file cannot be read: {e}")),
            };
            // a file that was deleted is made anew: nothing is taken in, and the replace expects no file
            if let Some(bytes) = disk.as_ref().filter(|b| self.base.0.as_ref() != Some(*b)) {
                match self.take_in(bytes) {
                    Ok(won) => {
                        out.took_in = true;
                        won.into_iter().for_each(|n| {
                            if !out.file_won.contains(&n) {
                                out.file_won.push(n);
                            }
                        });
                    }
                    Err(why) => {
                        // never written over, and never taken in, until it is valid again (CFG-014)
                        self.read_only = true;
                        out.broken = Some(why);
                        return Ok(());
                    }
                }
            }
            if self.read_only {
                // the file is of a newer Shale
                return Ok(());
            }
            let text = self.file_text();
            if let Some(d) = disk.as_deref().filter(|d| same_file(d, text.as_bytes())) {
                self.base.0 = Some(d.to_vec());
                out.in_file = true;
                // the file holds these settings: the keyring entries of the accounts no calendar uses any more go now, not before (CFG-095)
                crate::secrets::forget_unused(&self.calendars);
                return Ok(());
            }
            if self.replace_file(p, disk.as_deref(), &text, out)? {
                return Ok(());
            }
        }
        Err("The settings file was changed by another program again and again; nothing was written. This change stays in memory and is saved at the next save.".into())
    }

    /// One checked replace of the settings file by `text`, which expects `disk` (what was read). `Ok(false)`: another program saved in between, nothing of ours was written and the
    /// caller reads again. A version that came out of the replace as a third one, or that could not be put back, is kept as `config.toml.conflict-<date>` (never over a file) and
    /// is in `out.kept`; its values are only in that file, which the message says (the next save does not take them in: they are not the file).
    fn replace_file(&mut self, p: &Path, disk: Option<&[u8]>, text: &str, out: &mut SaveOutcome) -> Result<bool, String> {
        let fail = |e: std::io::Error| format!("could not save the settings: {e}");
        if let Some(dir) = p.parent() {
            crate::fsutil::ensure_private_dir(dir).map_err(fail)?;
        }
        match crate::fsutil::replace_if_unchanged_private(p, disk, text.as_bytes()).map_err(fail)? {
            crate::fsutil::Replaced::Done => {}
            crate::fsutil::Replaced::Changed { kept } => {
                out.kept.extend(kept.map(|k| keep_aside(p, &k)));
                return Ok(false);
            }
            // ours is at the path, theirs could not be put back
            crate::fsutil::Replaced::Swapped { theirs } => out.kept.push(keep_aside(p, &theirs)),
        }
        #[cfg(test)]
        testing::WRITES.with(|c| c.set(c.get() + 1));
        self.base.0 = Some(text.as_bytes().to_vec());
        out.written = true;
        out.in_file = true;
        // the file holds these settings: the keyring entries of the accounts no calendar uses any more go now, not before (CFG-095)
        crate::secrets::forget_unused(&self.calendars);
        Ok(true)
    }

    /// The bytes of the settings file that these settings stand on (None: there was no file).
    pub fn base_bytes(&self) -> Option<&[u8]> {
        self.base.0.as_deref()
    }

    /// The settings as JSON for the three-way merge: without the passwords of the calendars and the secrets of the social accounts, which the keyring holds and the file does not
    /// (a password that only memory has is no change on both sides).
    fn merge_view(&self) -> serde_json::Value {
        // as the file is written: every field of a registered add-on section is there, in memory only what was read or set (#1762)
        let mut as_written = self.without_passwords();
        crate::addon_settings::normalize(&crate::addon_settings::sections(), &mut as_written.addons);
        serde_json::to_value(as_written).unwrap_or(serde_json::Value::Null)
    }

    /// A copy without the passwords of the calendars and the secrets of the social accounts.
    fn without_passwords(&self) -> Config {
        use crate::secrets::PasswordAccount;
        let mut c = self.clone();
        c.calendars.iter_mut().for_each(|cal| {
            if let Some((_, _, password)) = cal.login() {
                password.clear();
            }
        });
        c.social_accounts.iter_mut().for_each(|e| e.secret.clear());
        c
    }

    /// The text to rescue when the program ends (CFG-095): these settings, when some that were changed since they were loaded or written are not what the file, which holds
    /// `disk` now, says (a file that is not there or does not parse says nothing of them). The first lines name the settings. Without passwords, and the keyring is not touched.
    pub fn unsaved_text(&self, disk: Option<&[u8]>) -> Option<String> {
        let view = |b: &[u8]| Self::parse_bytes(b).ok().map(|(c, _)| c.merge_view());
        let base = self.base.0.as_deref().and_then(view).unwrap_or_else(|| Config::default().merge_view());
        let now = disk.and_then(view).unwrap_or_else(|| base.clone());
        let mut names = Vec::new();
        unsaved_names("", Some(&base), Some(&self.merge_view()), Some(&now), &mut names);
        names.retain(|n| !KEPT_BY_SHALE.contains(&n.as_str()));
        if names.is_empty() {
            return None;
        }
        let head = "# These are the settings of the Shale window when the program ended. The settings named here were changed in the window\n# and are not in the settings file. Passwords are left out.";
        Some(format!("{head}\n# {}\n\n{}", names.join(", ").replace(['\n', '\r'], " "), text::to_toml(&self.without_passwords())))
    }

    /// Take the settings file, which another program changed and which holds `bytes`, into these settings (CFG-095, #1534): a three-way merge of what these settings were loaded
    /// from (`base`, the defaults when there was no file), what is in memory and the file. A value changed on one side only is that side's; **one changed on both sides to different
    /// values is the file's**, and its name is returned so the person is told (a table is merged key by key, a list whose entries have an identity entry by entry (`merge::LISTS`), any other list or a scalar is one value). A file that does not parse is an error and
    /// nothing changes. A file of a newer Shale is taken in as far as it is understood and the settings are then read-only. The base is then the file's bytes. The calendar
    /// passwords and social secrets are not merged (the keyring holds them): each account gets the file's when the file has one, else the one of memory; `for_file` is not called here.
    pub fn take_in(&mut self, bytes: &[u8]) -> Result<Vec<String>, String> {
        let (theirs, newer) = Self::parse_bytes(bytes)?;
        let base = self.base.0.as_deref().and_then(|b| crate::vault_state::parse_with::<Config>(b, text::decode).ok()).map(|(c, _)| c).unwrap_or_default();
        let (b, ours, t) = (base.merge_view(), self.merge_view(), theirs.merge_view());
        let mut clash = Vec::new();
        // the sides are swapped: `merge_value` takes its first side where both changed, and that is the file's
        let merged = merge::merge(&b, &t, &ours, &mut clash).ok_or("The settings could not be merged with the file.")?;
        let mut result: Config = serde_json::from_value(merged).map_err(|e| format!("The settings could not be merged with the file: {e}"))?;
        result.read_only = newer;
        result.base = SettingsBase(Some(bytes.to_vec()));
        // the file's passwords first (a password in the file is from the file), then the keyring's, then a password that only memory holds
        let (file_pw, memory_pw) = (crate::secrets::passwords_of(&theirs.calendars), crate::secrets::passwords_of(&self.calendars));
        crate::secrets::put_passwords(&mut result.calendars, &file_pw, &Default::default());
        let file_secrets: Vec<_> = result.social_accounts.iter().map(|e| social_secret_of(&theirs, e)).collect();
        for (e, s) in result.social_accounts.iter_mut().zip(file_secrets) {
            if let Some(s) = s {
                e.secret = s;
            }
        }
        // the time of the last update check is Shale's own: the later one holds, and neither side's is told as a loss (#1610)
        result.updates.last_check = self.updates.last_check.max(theirs.updates.last_check);
        clash.retain(|n| !KEPT_BY_SHALE.contains(&n.as_str()));
        result.load_secrets();
        crate::secrets::put_passwords(&mut result.calendars, &memory_pw, &file_pw);
        for e in result.social_accounts.iter_mut().filter(|e| e.secret.is_empty()) {
            if let Some(s) = social_secret_of(self, e) {
                e.secret = s;
            }
        }
        *self = result;
        Ok(clash)
    }

    pub fn remember_vault(&mut self, path: PathBuf) {
        self.vaults.add(&path);
        self.vault = Some(path);
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    thread_local! {
        /// How often this thread's settings file was replaced, for the tests that count writes (CFG-099).
        pub(super) static WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Points the settings file of this test thread at `dir/shale/config.toml`, and back at the
    /// end (also when the test fails).
    pub(crate) struct TestConfig(test_dir::TestDir);

    impl TestConfig {
        pub(crate) fn new(tag: &str) -> TestConfig {
            let dir = test_dir::TestDir::new(&format!("config-{tag}"));
            WRITES.with(|c| c.set(0));
            CONFIG_TEST_PATH.with(|c| *c.borrow_mut() = Some(dir.join("shale").join("config.toml")));
            TestConfig(dir)
        }
        /// The writes of the settings file since [`TestConfig::new`].
        pub(crate) fn writes(&self) -> usize {
            WRITES.with(|c| c.get())
        }
        pub(crate) fn file(&self) -> PathBuf {
            self.0.join("shale").join("config.toml")
        }
    }

    impl Drop for TestConfig {
        fn drop(&mut self) {
            CONFIG_TEST_PATH.with(|c| *c.borrow_mut() = None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::TestConfig;
    use super::*;

    /// Save and say what it did; a failure fails the test.
    fn save_ok(c: &mut Config) -> SaveOutcome {
        let mut out = SaveOutcome::default();
        c.save(&mut out).unwrap();
        out
    }

    // spec: DEV-007
    #[test]
    fn dev_007_the_build_stamp_is_the_build_time_unless_the_clock_is_frozen() {
        assert_eq!(stamp_of(crate::time::days_from_civil(2026, 11, 15) * 86_400 + 36_000), "2026-11-15 10:00 UTC");
        assert_eq!(crate::time::frozen(), None);
        assert_eq!(build_stamp(), stamp_of(env!("SHALE_BUILD_SECS").parse().unwrap()));
    }

    // spec: CFG-034
    #[test]
    fn cfg_034_the_old_text_size_becomes_the_sizes_of_the_editor() {
        use crate::fonts::{Area, FontChoice};
        // a size of its own: the editor has it, the other areas keep their look
        let (c, newer) = crate::vault_state::parse::<Config>(br#"{"font_size": 18.0, "vault": "/v"}"#).unwrap();
        assert!(!newer && c.version == 4 && c.vault == Some(PathBuf::from("/v")));
        assert!(!c.fonts.same_everywhere);
        assert_eq!((c.fonts.choice(Area::EditorRaw).size, c.fonts.choice(Area::EditorRendered).size), (18.0, 18.0));
        assert_eq!((c.fonts.choice(Area::Ui).size, c.fonts.choice(Area::Mail).size), (14.0, 14.0));
        assert!(!c.other.contains_key("font_size"), "it is not kept as an unknown setting");
        // the old default needs nothing
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"font_size": 15.5}"#).unwrap();
        assert_eq!(c.fonts, crate::fonts::FontsCfg::default());
        // something that is not a number is dropped, the fonts of a file that has them are kept
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"font_size": "big"}"#).unwrap();
        assert_eq!(c.fonts, crate::fonts::FontsCfg::default());
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"font_size": 20.0, "fonts": {"all": {"size": 17.0}}}"#).unwrap();
        assert_eq!(c.fonts.all, FontChoice { family: None, size: 17.0 });
        // a file of the current version is not touched
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"version": 2, "font_size": 20.0}"#).unwrap();
        assert_eq!((c.fonts.clone(), c.other.get("font_size").and_then(|v| v.as_f64())), (crate::fonts::FontsCfg::default(), Some(20.0)));
    }

    // spec: CFG-034
    #[test]
    fn cfg_034_a_settings_file_of_version_1_loads_and_is_written_with_fonts() {
        let t = TestConfig::new("fonts-migrate");
        write_private(&t.file(), b"version = 1\nfont_size = 19.0\nvim_mode = true\n").unwrap();
        let (mut c, problem) = Config::load();
        assert_eq!(problem, None);
        assert!(c.vim_mode && !c.fonts.same_everywhere && c.fonts.editor_raw.size == 19.0);
        save_ok(&mut c);
        let text = std::fs::read_to_string(t.file()).unwrap();
        assert!(!text.contains("font_size") && text.contains("version = 4") && text.contains("[fonts.editor_raw]\n# ") && text.contains("size = 19.0"), "{text}");
        assert_eq!(Config::load().0.fonts, c.fonts);
    }

    // spec: CFG-001, CFG-083, CFG-088, CFG-042, CFG-043, CFG-050, CFG-053, EDIT-016, EDIT-017, EDIT-018, EDIT-026, EDIT-030, KEY-066
    #[test]
    fn old_config_files_still_load() {
        let (c, newer) = crate::vault_state::parse::<Config>(br#"{"vault": "/tmp/v"}"#).unwrap();
        assert!(!newer);
        assert_eq!(c.version, 4);
        assert_eq!(c.vault, Some(PathBuf::from("/tmp/v")));
        assert!(c.update_links_on_rename);
        assert!(c.reopen_last_vault, "a file without the key reopens the last vault");
        assert!(!c.ctrl_to_follow);
        assert!(c.inline_images);
        assert!(c.line_numbers, "line numbers are on by default (EDIT-018)");
        // spec: CFG-042
        assert!(c.numbered_headings, "headings are numbered by default");
        let c: Config = serde_json::from_str(r#"{"numbered_headings": false}"#).unwrap();
        assert!(!c.numbered_headings);
        // spec: CFG-050, CFG-053
        assert_eq!((c.properties_in_editor, c.properties_in_reader), (PropertiesView::Folded, PropertiesView::Card));
        assert_eq!(c.properties_card_lines, DEFAULT_CARD_LINES, "a file without the key gets the default (CFG-088)");
        let c: Config = serde_json::from_str(r#"{"properties_in_editor": "Raw", "properties_in_reader": "Folded"}"#).unwrap();
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((back.properties_in_editor, back.properties_in_reader), (PropertiesView::Raw, PropertiesView::Folded));
        // spec: CFG-043
        let c: Config = serde_json::from_str("{}").unwrap();
        assert!(c.date_prefix_new_notes, "new notes get a date prefix by default");
        let c: Config = serde_json::from_str(r#"{"date_prefix_new_notes": false}"#).unwrap();
        assert!(!c.date_prefix_new_notes);
        // spec: EDIT-016, EDIT-017
        assert!(!c.live_preview);
        assert_eq!(c.preview_raw_lines, 0);
        let c: Config = serde_json::from_str(r#"{"live_preview": true, "preview_raw_lines": 2}"#).unwrap();
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((back.live_preview, back.preview_raw_lines), (true, 2));
        // spec: EDIT-030
        assert!(c.table_cell_edit, "cells are edited in the grid by default");
        let c: Config = serde_json::from_str(r#"{"table_cell_edit": false}"#).unwrap();
        assert!(!c.table_cell_edit);
        assert_eq!(c.file_sort, FileSort::NameAsc);
    }

    // spec: CFG-078, CFG-001
    #[test]
    fn cfg_078_the_thesis_toolbar_is_off_by_default_an_old_config_loads_as_off_and_the_setting_round_trips() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"vault": "/tmp/v", "format_toolbar": true}"#).unwrap();
        assert!(!c.thesis_toolbar, "a config without the key: off");
        assert_eq!(c.version, 4, "no version bump (CFG-001)");
        assert!(!Config::default().thesis_toolbar);
        let c: Config = serde_json::from_str(r#"{"thesis_toolbar": true}"#).unwrap();
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert!(back.thesis_toolbar);
    }

    // spec: EDIT-026, EDIT-028, CFG-001
    #[test]
    fn the_toolbar_settings_have_defaults_and_round_trip_without_a_version_bump() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"vault": "/tmp/v"}"#).unwrap();
        assert!(c.format_toolbar, "the toolbar is on by default");
        assert_eq!(c.toolbar_size, 110, "the buttons a bit bigger than the base size by default");
        assert_eq!(c.font_colours.len(), 5);
        assert_eq!(c.highlight_colours, vec![[255, 255, 0], [0x39, 0xFF, 0x14], [0, 255, 255], [255, 0, 255]], "neon yellow, green, cyan, magenta");
        assert_eq!(c.version, 4, "new fields with defaults need no migration (CFG-001)");
        let c: Config = serde_json::from_str(r#"{"format_toolbar": false, "toolbar_size": 150, "font_colours": [[1, 2, 3]], "highlight_colours": []}"#).unwrap();
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((back.format_toolbar, back.toolbar_size, back.font_colours, back.highlight_colours), (false, 150, vec![[1, 2, 3]], vec![]));
    }

    // spec: CFG-067, NAV-054
    #[test]
    fn cfg_067_the_search_settings_default_to_all_sources_round_trip_and_load_from_old_files() {
        use crate::search_sources::{Kind, Prefixes, SearchConfig, Selection};
        let c = Config::default();
        assert_eq!((c.search.prefixes(), c.search.selection()), (Prefixes::default(), Selection::all()));
        let (old, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert_eq!(old.search, SearchConfig::default(), "a file from before: f, m, s and all sources");
        assert_eq!(old.version, 4, "a new field with a default needs no migration (CFG-001)");
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"search": {"sources": ["mail"]}}"#).unwrap();
        assert_eq!((c.search.selection(), c.search.prefix_notes.as_str()), (Selection::only(Kind::MAIL), "f"), "a missing field takes its default");
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"search": {"sources": []}}"#).unwrap();
        assert_eq!(c.search.selection(), Selection::all(), "an empty list reads as all sources");
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"search": "everything"}"#).unwrap();
        assert_eq!(c.search, SearchConfig::default(), "a value of the wrong shape loads as the default");
        // the file: TOML and back
        let mut c = Config::default();
        c.search.prefix_notes = "n".into();
        c.search.set_selection(Selection::only(Kind::NOTES).toggled(Kind::POSTS).unwrap());
        let text = text::to_toml(&c);
        assert!(text.contains("[search]") && text.contains("prefix_notes = \"n\"") && text.contains("sources = [\"notes\", \"posts\"]"), "{text}");
        let (back, _) = Config::parse_text(&text).unwrap();
        assert_eq!(back.search, c.search);
        assert_eq!(back.search.selection().kinds().collect::<Vec<_>>(), [Kind::NOTES, Kind::POSTS]);
    }

    // spec: QUERY-026, CFG-001
    #[test]
    fn query_026_the_advanced_choice_of_the_form_defaults_to_the_form_round_trips_and_loads_from_old_files() {
        assert!(!Config::default().search.advanced, "the form to start with");
        let (old, _) = crate::vault_state::parse::<Config>(br#"{"search": {"sources": ["mail"]}}"#).unwrap();
        assert!(!old.search.advanced, "a file from before has the form, and its other keys are kept");
        assert_eq!(old.search.selection(), crate::search_sources::Selection::only(crate::search_sources::Kind::MAIL));
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"search": {"advanced": true}}"#).unwrap();
        assert!(c.search.advanced);
        let mut c = Config::default();
        c.search.advanced = true;
        let text = text::to_toml(&c);
        assert!(text.contains("advanced = true"), "{text}");
        let (back, _) = Config::parse_text(&text).unwrap();
        assert!(back.search.advanced);
    }

    // spec: CFG-068, NAV-058
    #[test]
    fn cfg_068_the_hit_display_defaults_to_follow_round_trips_and_loads_from_old_files() {
        use crate::search_sources::HitDisplay;
        assert_eq!(Config::default().search.display(), HitDisplay::Follow);
        let (old, _) = crate::vault_state::parse::<Config>(br#"{"search": {"sources": ["mail"]}}"#).unwrap();
        assert_eq!(old.search.display(), HitDisplay::Follow, "a file from before has the default");
        let (old, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert_eq!(old.search.display(), HitDisplay::Follow);
        for (word, want) in [("raw", HitDisplay::Raw), ("rendered", HitDisplay::Rendered), ("Rendered", HitDisplay::Rendered), ("follow", HitDisplay::Follow), ("nonsense", HitDisplay::Follow)] {
            let json = format!(r#"{{"search": {{"hit_display": "{word}", "prefix_notes": "n"}}}}"#);
            let (c, _) = crate::vault_state::parse::<Config>(json.as_bytes()).unwrap();
            assert_eq!((c.search.display(), c.search.prefix_notes.as_str()), (want, "n"), "{word}: the other settings are kept");
        }
        let mut c = Config::default();
        c.search.hit_display = HitDisplay::Rendered.id().into();
        let text = text::to_toml(&c);
        assert!(text.contains("hit_display = \"rendered\""), "{text}");
        let (back, _) = Config::parse_text(&text).unwrap();
        assert_eq!(back.search.display(), HitDisplay::Rendered);
    }

    // spec: NAV-058
    #[test]
    fn nav_058_follow_the_editor_is_rendered_with_the_preview_or_the_reading_view_and_raw_otherwise() {
        use crate::search_sources::HitDisplay::{Follow, Raw, Rendered};
        // (live_preview, reading view of the active note)
        for (preview, reading, follow) in [(false, false, false), (true, false, true), (false, true, true), (true, true, true)] {
            assert_eq!(Follow.rendered(preview, reading), follow, "preview {preview}, reading {reading}");
            assert!(!Raw.rendered(preview, reading));
            assert!(Rendered.rendered(preview, reading));
        }
    }

    // spec: EDIT-037, CFG-001
    #[test]
    fn the_link_preview_size_has_defaults_loads_from_old_files_and_round_trips() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert_eq!((c.link_preview_width, c.link_preview_height), (640, 480), "an old file has the default size");
        assert_eq!(c.version, 4, "new fields with defaults need no migration (CFG-001)");
        let c = Config { link_preview_width: 700, link_preview_height: 333, ..Config::default() };
        let text = text::to_toml(&c);
        assert!(text.contains("link_preview_width = 700") && text.contains("link_preview_height = 333"), "{text}");
        let (back, _) = Config::parse_text(&text).unwrap();
        assert_eq!((back.link_preview_width, back.link_preview_height), (700, 333));
    }

    // spec: CFG-041, CFG-001
    #[test]
    fn cfg_041_the_tab_width_has_no_value_by_default_loads_from_old_files_and_round_trips() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert_eq!(c.settings_tab_width, None, "an old file has no tab width");
        assert_eq!(c.version, 4, "a new field with a default needs no migration (CFG-001)");
        assert!(!text::to_toml(&Config::default()).contains("settings_tab_width ="), "no value: left out of the file");
        let c = Config { settings_tab_width: Some(140), ..Config::default() };
        let text = text::to_toml(&c);
        assert!(text.contains("settings_tab_width = 140"), "{text}");
        let (back, _) = Config::parse_text(&text).unwrap();
        assert_eq!(back.settings_tab_width, Some(140));
    }

    // spec: TPL-046, CFG-001
    #[test]
    fn tpl_046_the_dismissed_hints_are_empty_by_default_load_from_old_files_and_round_trip() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert!(c.dismissed_hints.is_empty(), "an old file has none");
        assert_eq!(c.version, 4, "a new field with a default needs no migration (CFG-001)");
        assert!(!text::to_toml(&Config::default()).contains("dismissed_hints"), "none: left out of the file");
        let c = Config { dismissed_hints: vec!["templates.sink-hint".into()], ..Config::default() };
        let text = text::to_toml(&c);
        assert!(text.contains("dismissed_hints"), "{text}");
        let (back, _) = Config::parse_text(&text).unwrap();
        assert_eq!(back.dismissed_hints, vec!["templates.sink-hint".to_string()]);
    }

    // spec: LAY-018, CFG-001
    #[test]
    fn lay_018_the_sidebar_widths_have_no_value_by_default_load_from_old_files_and_round_trip() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert_eq!((c.widths.left_sidebar_width, c.widths.right_sidebar_width), (None, None), "an old file has no widths");
        assert_eq!(c.version, 4, "a new field with a default needs no migration (CFG-001)");
        let none = text::to_toml(&Config::default());
        assert!(!none.contains("left_sidebar_width =") && !none.contains("right_sidebar_width ="), "no value: left out of the file");
        let c = Config { widths: WidthsCfg { left_sidebar_width: Some(300), right_sidebar_width: Some(350), ..Default::default() }, ..Config::default() };
        let text = text::to_toml(&c);
        assert!(text.contains("left_sidebar_width = 300") && text.contains("right_sidebar_width = 350"), "{text}");
        let (back, _) = Config::parse_text(&text).unwrap();
        assert_eq!((back.widths.left_sidebar_width, back.widths.right_sidebar_width), (Some(300), Some(350)));
    }

    // spec: IMP-036, CFG-001
    #[test]
    fn the_word_import_settings_are_off_and_empty_by_default_load_from_old_files_and_round_trip() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert!(!c.docx_import && c.pandoc_path.is_empty(), "an old file: off, searching");
        assert_eq!(c.version, 4, "new fields with defaults need no migration (CFG-001)");
        let c = Config { docx_import: true, pandoc_path: "/opt/pandoc/bin/pandoc".into(), ..Config::default() };
        let text = text::to_toml(&c);
        assert!(text.contains("docx_import = true") && text.contains("pandoc_path = \"/opt/pandoc/bin/pandoc\""), "{text}");
        let (back, _) = Config::parse_text(&text).unwrap();
        assert!(back.docx_import);
        assert_eq!(back.pandoc_path, "/opt/pandoc/bin/pandoc");
    }

    // spec: CFG-074, CFG-001
    #[test]
    fn the_skip_signatures_setting_is_on_by_default_loads_from_old_files_and_round_trips() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert!(c.import_skip_signatures, "an old file: on");
        let text = text::to_toml(&Config { import_skip_signatures: false, ..Config::default() });
        assert!(text.contains("import_skip_signatures = false"), "{text}");
        assert!(!Config::parse_text(&text).unwrap().0.import_skip_signatures);
    }

    // spec: CFG-089
    #[test]
    fn cfg_089_the_web_images_setting_is_off_by_default_loads_from_old_files_and_round_trips() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert!(!c.web_images, "an old file: off");
        assert!(!Config::default().web_images);
        let text = text::to_toml(&Config { web_images: true, ..Config::default() });
        assert!(text.contains("web_images = true"), "{text}");
        assert!(Config::parse_text(&text).unwrap().0.web_images);
    }

    // spec: CFG-084, CFG-001
    #[test]
    fn cfg_084_the_system_file_dialog_setting_is_on_by_default_loads_from_old_files_and_round_trips() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert!(c.system_file_dialog, "an old file: on");
        assert!(Config::default().system_file_dialog);
        let text = text::to_toml(&Config { system_file_dialog: false, ..Config::default() });
        assert!(text.contains("system_file_dialog = false"), "{text}");
        assert!(!Config::parse_text(&text).unwrap().0.system_file_dialog);
    }

    // spec: CFG-076, CFG-001
    #[test]
    fn the_leave_out_quoted_setting_is_off_by_default_loads_from_old_files_and_round_trips() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert!(!c.import_leave_out_quoted, "an old file: off");
        let text = text::to_toml(&Config { import_leave_out_quoted: true, ..Config::default() });
        assert!(text.contains("import_leave_out_quoted = true"), "{text}");
        assert!(Config::parse_text(&text).unwrap().0.import_leave_out_quoted);
    }

    // spec: CFG-060, CFG-001
    #[test]
    fn the_header_list_setting_is_off_by_default_loads_from_old_files_and_round_trips() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert!(!c.import_header_list, "an old file: off");
        let text = text::to_toml(&Config { import_header_list: true, ..Config::default() });
        assert!(text.contains("import_header_list = true"), "{text}");
        assert!(Config::parse_text(&text).unwrap().0.import_header_list);
    }

    // spec: MEDIA-004, MEDIA-006, CFG-001
    #[test]
    fn the_media_settings_have_defaults_and_round_trip_without_a_version_bump() {
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"vault": "/tmp/v"}"#).unwrap();
        assert_eq!((c.media_volume, c.media_play_button_opacity), (0.8, 0.6), "an older file gets the defaults");
        assert_eq!(c.version, 4, "new fields with defaults need no migration (CFG-001)");
        let c: Config = serde_json::from_str(r#"{"media_volume": 0.25, "media_play_button_opacity": 1.0}"#).unwrap();
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((back.media_volume, back.media_play_button_opacity), (0.25, 1.0));
    }

    // spec: CFG-069, CFG-001
    #[test]
    fn the_media_libraries_are_empty_by_default_load_from_old_files_and_round_trip() {
        use crate::media::outside::Library;
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert!(c.media_libraries.is_empty(), "an old file: no library");
        assert_eq!(c.version, 4, "a new field with a default needs no migration (CFG-001)");
        let libs = vec![Library { name: "Videos".into(), path: "/media/Videos".into() }, Library { name: "Pics".into(), path: "/home/ada/My Pictures".into() }];
        let text = text::to_toml(&Config { media_libraries: libs.clone(), ..Config::default() });
        assert!(text.contains("[[media_libraries]]") && text.contains("name = \"Videos\"") && text.contains("path = \"/media/Videos\""), "{text}");
        assert_eq!(Config::parse_text(&text).unwrap().0.media_libraries, libs);
        // typed by hand, a library without a folder is kept as it is
        let (hand, _) = Config::parse_text("[[media_libraries]]\nname = \"Music\"\n").unwrap();
        assert_eq!(hand.media_libraries, vec![Library { name: "Music".into(), path: Default::default() }]);
    }

    // spec: CFG-070, CFG-001
    #[test]
    fn the_outside_files_setting_asks_by_default_loads_from_old_files_and_round_trips() {
        use crate::media::intake::OutsideFiles;
        let (c, _) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 120}"#).unwrap();
        assert_eq!(c.outside_files, OutsideFiles::Ask, "an old file: Ask");
        assert_eq!(c.version, 4, "a new field with a default needs no migration (CFG-001)");
        assert_eq!(Config::default().outside_files, OutsideFiles::Ask);
        for (value, word) in [(OutsideFiles::Ask, "Ask"), (OutsideFiles::Copy, "Copy"), (OutsideFiles::Link, "Link")] {
            let text = text::to_toml(&Config { outside_files: value, ..Config::default() });
            assert!(text.contains(&format!("outside_files = \"{word}\"")), "{text}");
            assert_eq!(Config::parse_text(&text).unwrap().0.outside_files, value);
        }
        let (hand, _) = Config::parse_text("outside_files = \"Link\"\n").unwrap();
        assert_eq!(hand.outside_files, OutsideFiles::Link);
        assert!(Config::parse_text("outside_files = \"Sometimes\"\n").is_err());
    }

    // spec: MEDIA-007, CFG-001
    #[test]
    fn a_config_with_the_dropped_autoplay_setting_still_loads_and_keeps_it() {
        let (c, newer) = crate::vault_state::parse::<Config>(br#"{"toolbar_size": 18, "media_autoplay": true}"#).unwrap();
        assert!(!newer);
        assert_eq!(c.toolbar_size, 18);
        assert_eq!(c.other.get("media_autoplay"), Some(&serde_json::Value::Bool(true)), "an unknown field is kept as it is");
    }

    // spec: LAY-002
    #[test]
    fn lay_002_a_layout_of_the_wrong_shape_loads_as_the_default() {
        let c: Config = serde_json::from_str(r#"{"sidebars": "oops", "toolbar_size": 18}"#).unwrap();
        assert_eq!((c.sidebars, c.toolbar_size), (SidebarCfg::default(), 18), "the rest of the file still loads");
        let c: Config = serde_json::from_str(r#"{"sidebars": {"ribbon": [1, 2]}}"#).unwrap();
        assert_eq!(c.sidebars, SidebarCfg::default());
        let c: Config = serde_json::from_str(r#"{"sidebars": {"ribbon": ["mail", "files"]}}"#).unwrap();
        assert_eq!(c.sidebars.ribbon, ["mail", "files"]);
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.sidebars, c.sidebars);
        let old: Config = serde_json::from_str(r#"{"vault": "/tmp/v"}"#).unwrap();
        assert_eq!(old.sidebars, SidebarCfg::default(), "files from before the layout have the default");
    }

    // spec: MAIL-120
    #[test]
    fn mail_accounts_of_older_files_load_with_sensible_sending_defaults_and_never_a_plain_text_choice() {
        let c: Config = serde_json::from_str(r#"{"mail_accounts": [{"id": "a1", "host": "imap.example.com", "user": "ada@example.com"}]}"#).unwrap();
        let a = &c.mail_accounts[0];
        assert_eq!((a.smtp_host.as_str(), a.smtp_port, a.smtp_security, a.server_stores_sent, a.user_agent_header), ("", 465, MailSecurity::ImplicitTls, false, false));
        assert_eq!(c.mail_undo_secs, 10, "the undo-send time defaults to 10 seconds");
        assert_eq!((MailSecurity::ImplicitTls.smtp_default_port(), MailSecurity::StartTls.smtp_default_port()), (465, 587));
        assert!(serde_json::from_str::<Config>(r#"{"mail_accounts": [{"smtp_security": "Plain"}]}"#).is_err(), "there is no plain-text sending");
        let back = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&back).unwrap().mail_accounts, c.mail_accounts);
    }

    // spec: SOC-025
    // spec: SOC-003
    #[test]
    fn social_accounts_are_saved_without_secrets_that_the_keyring_holds() {
        use crate::social::{Account, Network, SocialAccountEntry};
        let in_keyring = SocialAccountEntry { account: Account::new(Network::Mastodon, "https://m.test", "ada@m.test", "Ada"), secret: Default::default() };
        let kept = SocialAccountEntry { account: Account::new(Network::Bluesky, "https://bsky.social", "ada.bsky.social", ""), secret: "app-pw-123".into() };
        let c = Config { social_accounts: vec![in_keyring.clone(), kept.clone()], social_last: Some(("a".into(), "home".into())), ..Config::default() };
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(json.matches("\"secret\"").count(), 1, "only the account without a keyring has a secret in the file: {json}");
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.social_accounts, vec![in_keyring, kept]);
        assert_eq!(back.social_last, Some(("a".into(), "home".into())));
        assert!(!format!("{:?}", back.social_accounts).contains("app-pw-123"), "never in debug output");
        // an old file has none
        let old: Config = serde_json::from_str(r#"{"vault": "/tmp/v"}"#).unwrap();
        assert!(old.social_accounts.is_empty() && old.social_last.is_none());
        assert_eq!(old.social_check_minutes, 5, "files from before the checks use the default");
    }

    // spec: CHAT-104
    #[test]
    fn chat_104_matrix_accounts_are_saved_with_the_settings_and_old_files_have_none() {
        let c = Config { chat_accounts: vec![crate::chat::fake::entry()], ..Config::default() };
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.chat_accounts, c.chat_accounts);
        let old: Config = serde_json::from_str(r#"{"vault": "/tmp/v"}"#).unwrap();
        assert!(old.chat_accounts.is_empty());
    }

    // spec: CHAT-512
    #[test]
    fn chat_512_the_sending_settings_round_trip_and_an_unknown_value_falls_back_to_the_default() {
        let d = Config::default();
        assert_eq!(
            (d.chat_send_key.as_str(), d.chat_send_undo_seconds, d.chat_read_receipts.as_str(), d.chat_typing_notices, d.chat_exclude_insecure_devices, d.chat_preview),
            ("ctrl_enter", 5, "off", false, false, true),
            "what decides who learns what is off"
        );
        let c = Config { chat_send_key: "enter".into(), chat_send_undo_seconds: 12, chat_read_receipts: "private".into(), chat_typing_notices: true, chat_exclude_insecure_devices: true, chat_preview: false, ..Config::default() };
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((back.chat_send_key.as_str(), back.chat_send_undo_seconds, back.chat_read_receipts.as_str(), back.chat_typing_notices, back.chat_exclude_insecure_devices, back.chat_preview), ("enter", 12, "private", true, true, false));
        // an old file has the defaults; a value that is none of the words is read as the default
        let old: Config = serde_json::from_str(r#"{"vault": "v"}"#).unwrap();
        assert_eq!((old.chat_send_key.as_str(), old.chat_preview, old.chat_send_undo_seconds), ("ctrl_enter", true, 5));
        let odd: Config = serde_json::from_str(r#"{"chat_send_key": "tab", "chat_read_receipts": "everyone"}"#).unwrap();
        assert_eq!(crate::chat::composer::SendKey::parse(&odd.chat_send_key), crate::chat::composer::SendKey::CtrlEnter);
        assert_eq!(crate::chat::accounts_ui::receipts_value(&odd.chat_read_receipts), "off");
    }

    // spec: CFG-002, DATA-014
    #[test]
    fn private_files_are_owner_only_and_replaced_whole() {
        let dir = test_dir::TestDir::new("private");
        let p = dir.join("sub").join("config.toml");
        write_private(&p, b"one").unwrap();
        write_private(&p, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "two");
        assert_eq!(std::fs::read_dir(dir.join("sub")).unwrap().count(), 1, "no temporary file left");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(p.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }

    // spec: MAIL-020
    // spec: MAIL-190, MAIL-180
    #[test]
    fn older_settings_load_without_keys_or_consent_and_the_new_ones_round_trip() {
        let c: Config = serde_json::from_str(r#"{"mail_accounts": [{"id": "a1", "host": "imap.example.com", "user": "ada"}]}"#).unwrap();
        let a = &c.mail_accounts[0];
        assert_eq!((a.pgp_key.as_str(), a.smime_key.as_str(), a.sign_by_default, a.preferred_standard), ("", "", false, CryptoStandard::OpenPgp));
        assert_eq!(c.mail_encryption_consent, None, "encryption is off until the consent is typed");
        assert_eq!((a.key_for(CryptoStandard::OpenPgp), a.key_for(CryptoStandard::Smime)), ("", ""));
        let mut c = c;
        c.mail_accounts[0].pgp_key = "0123456789ABCDEF0123456789ABCDEF01234567".into();
        c.mail_accounts[0].preferred_standard = CryptoStandard::Smime;
        c.mail_accounts[0].sign_by_default = true;
        c.mail_encryption_consent = Some("2026-11-14 12:00".into());
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.mail_accounts, c.mail_accounts);
        assert_eq!(back.mail_encryption_consent.as_deref(), Some("2026-11-14 12:00"));
        assert_eq!(CONSENT_PHRASE, "I agree to decrypted local storage");
        assert_eq!((CryptoStandard::OpenPgp.program(), CryptoStandard::Smime.program()), ("gpg", "gpgsm"));
    }

    // spec: MAIL-020
    #[test]
    fn mail_accounts_load_and_have_no_plain_text_mode() {
        let c: Config = serde_json::from_str(r#"{"mail_accounts": [{"id": "a1", "host": "imap.example.com", "user": "ada"}]}"#).unwrap();
        let a = &c.mail_accounts[0];
        assert_eq!((a.port, a.auth, a.security), (993, MailAuth::Password, MailSecurity::ImplicitTls));
        assert_eq!(MailSecurity::StartTls.default_port(), 143);
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.mail_accounts, c.mail_accounts);
        // there is no way to ask for an unencrypted connection, and no password field to leak
        assert!(serde_json::from_str::<Config>(r#"{"mail_accounts": [{"security": "Plain"}]}"#).is_err());
        assert!(!serde_json::to_string(&c).unwrap().contains("password"));
    }

    // spec: CFG-004, CFG-008
    #[test]
    fn config_migration_0_to_1_keeps_the_old_vault_fields_until_taken() {
        let old = br#"{"vault": "/v", "toolbar_size": 17, "people_dir": "Adressbuch", "open_files": ["a.md"], "recent_tags": ["x"], "last_import_folder": "In"}"#;
        let (mut c, _) = crate::vault_state::parse::<Config>(old).unwrap();
        assert_eq!(c.toolbar_size, 17);
        let out = serde_json::to_string(&c).unwrap();
        assert!(out.contains("\"people_dir\":\"Adressbuch\""), "{out}");
        let legacy = c.take_legacy();
        assert_eq!(legacy.people_dir.as_deref(), Some("Adressbuch"));
        assert_eq!(legacy.open_files, Some(vec!["a.md".to_string()]));
        assert_eq!(legacy.last_import_folder.as_deref(), Some("In"));
        assert_eq!(legacy.recent_tags, Some(vec!["x".to_string()]));
        let out = serde_json::to_string(&c).unwrap();
        for k in ["people_dir", "open_files", "recent_tags", "last_import_folder"] {
            assert!(!out.contains(k), "{k} still in {out}");
        }
        assert!(out.contains("\"version\":4"));
        assert!(c.take_legacy().is_empty());
        c.restore_legacy(legacy.clone());
        assert_eq!(c.take_legacy(), legacy);
    }

    // spec: CFG-004, CFG-007
    #[test]
    fn a_broken_config_is_kept_and_a_newer_one_is_not_overwritten() {
        let dir = test_dir::TestDir::new("config-broken");
        let p = dir.join("config.toml");
        write_private(&p, b"calendars = [oops").unwrap();
        let (c, problem) = Config::load_from(&p);
        assert!(!c.read_only);
        assert!(problem.unwrap().contains("config.toml.broken-"));
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].starts_with("config.toml.broken-"), "{kept:?}");
        write_private(&p, b"version = 7\ntoolbar_size = 20\nnew_thing = true\n").unwrap();
        let (c, problem) = Config::load_from(&p);
        assert!(c.read_only && problem.is_some());
        assert_eq!(c.toolbar_size, 20);
        assert_eq!(c.other.get("new_thing"), Some(&serde_json::Value::Bool(true)));
    }

    // spec: CFG-001
    #[test]
    fn cfg_001_the_settings_are_saved_to_the_config_folder_and_loaded_again() {
        let t = TestConfig::new("roundtrip");
        let (c, problem) = Config::load();
        assert!(problem.is_none() && !c.read_only, "a first start has no file and no problem");
        let mut c = c;
        c.toolbar_size = 21;
        c.remember_vault("/some/vault".into());
        save_ok(&mut c);
        assert!(t.file().exists());
        let (back, problem) = Config::load();
        assert!(problem.is_none());
        assert_eq!(back.toolbar_size, 21);
        assert_eq!(back.vault, Some(PathBuf::from("/some/vault")));
        assert_eq!(back.vaults.entries().iter().map(|e| e.path.clone()).collect::<Vec<_>>(), vec![PathBuf::from("/some/vault")]);
    }

    // spec: CFG-004
    #[test]
    fn cfg_004_load_reports_a_broken_file_and_save_still_works_afterwards() {
        let t = TestConfig::new("corrupt");
        write_private(&t.file(), b"[not toml").unwrap();
        let (mut c, problem) = Config::load();
        assert!(problem.unwrap().contains("config.toml.broken-"));
        assert!(!c.read_only, "a broken file is replaced by the defaults, the original is kept");
        c.toolbar_size = 19;
        save_ok(&mut c);
        assert_eq!(Config::load().0.toolbar_size, 19);
    }

    // spec: CFG-007
    #[test]
    fn cfg_007_a_config_of_a_newer_shale_is_not_overwritten_by_save() {
        let t = TestConfig::new("newer");
        let newer = b"version = 99\ntoolbar_size = 20\n";
        write_private(&t.file(), newer).unwrap();
        let (mut c, problem) = Config::load();
        assert!(c.read_only && problem.is_some());
        c.toolbar_size = 12;
        assert!(c.save(&mut SaveOutcome::default()).is_ok(), "nothing to report: saving is skipped on purpose");
        assert_eq!(std::fs::read(t.file()).unwrap(), newer);
    }

    // spec: CFG-010
    #[test]
    fn cfg_010_a_config_json_moves_into_config_toml() {
        let t = TestConfig::new("migrate");
        let old = t.file().with_file_name("config.json");
        write_private(&old, br#"{"vault": "/v", "toolbar_size": 17, "caches": {"picture_days": null, "picture_mb": 5}, "media_autoplay": true}"#).unwrap();
        let (c, problem) = Config::load();
        assert!(problem.is_none(), "nothing is said: {problem:?}");
        assert_eq!((c.toolbar_size, c.vault.clone(), c.caches.picture_days, c.caches.picture_mb), (17, Some(PathBuf::from("/v")), None, Some(5)));
        assert_eq!(c.other.get("media_autoplay"), Some(&serde_json::Value::Bool(true)));
        assert!(t.file().is_file() && !old.exists() && old.with_file_name("config.json.migrated").is_file());
        assert!(std::fs::read_to_string(t.file()).unwrap().contains("# The size of the toolbar's buttons"), "the new file has the descriptions");
        // the next start reads the new file, and the old one is not looked at again
        let (again, problem) = Config::load();
        assert!(problem.is_none());
        assert_eq!((again.toolbar_size, again.caches.picture_days, again.caches.picture_mb), (17, None, Some(5)));
        write_private(&old, br#"{"toolbar_size": 22}"#).unwrap();
        assert_eq!(Config::load().0.toolbar_size, 17);
        // a file that cannot be read is set aside as always, and one of a newer Shale is left alone
        let t = TestConfig::new("migrate-broken");
        let old = t.file().with_file_name("config.json");
        write_private(&old, b"{oops").unwrap();
        let (c, problem) = Config::load();
        assert!(problem.unwrap().contains("config.json.broken-") && !t.file().exists());
        assert_eq!(c.toolbar_size, Config::default().toolbar_size);
        let t = TestConfig::new("migrate-newer");
        let old = t.file().with_file_name("config.json");
        write_private(&old, br#"{"version": 9, "toolbar_size": 20}"#).unwrap();
        let (_, problem) = Config::load();
        assert!(problem.is_some() && old.is_file() && !t.file().exists(), "left alone");
    }

    // spec: DATA-009
    #[test]
    fn data_009_a_settings_file_that_cannot_be_written_is_an_error_for_the_caller() {
        let t = TestConfig::new("unwritable");
        // a folder where the file should be: the replacing rename cannot succeed
        std::fs::create_dir_all(t.file().join("in-the-way")).unwrap();
        let mut c = Config { toolbar_size: 17, ..Config::default() };
        let e = c.save(&mut SaveOutcome::default()).unwrap_err();
        assert!(e.starts_with("could not save the settings"), "{e}");
        assert!(t.file().is_dir(), "what was there is left alone");
        assert_eq!(std::fs::read_dir(t.file().parent().unwrap()).unwrap().count(), 1, "no temporary file left");
    }

    // spec: VAULT-006, VAULT-029
    #[test]
    fn recent_list_is_unique() {
        let mut c = Config::default();
        // folders that exist nowhere keep their path as it is, on every system ("/a" is "D:\\a" on a
        // Windows runner that has one)
        let (a, b) = (std::env::temp_dir().join("shale-recent-nowhere-a"), std::env::temp_dir().join("shale-recent-nowhere-b"));
        c.remember_vault(a.clone());
        c.remember_vault(b.clone());
        c.remember_vault(a.clone());
        assert_eq!(c.vaults.entries().iter().map(|e| e.path.clone()).collect::<Vec<_>>(), vec![a.clone(), b]);
        assert_eq!(c.vault, Some(a), "the vault opened last");
    }

    // spec: CFG-075
    #[test]
    fn cfg_075_a_config_with_recent_is_migrated_and_recent_is_not_written_again() {
        let t = TestConfig::new("migration-075");
        let (a, b) = (t.file().parent().unwrap().join("alpha"), t.file().parent().unwrap().join("beta"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let old = format!("version = 2\nvault = {:?}\nrecent = [{:?}, {:?}]\ntoolbar_size = 19\n", a.to_string_lossy(), a.to_string_lossy(), b.to_string_lossy());
        std::fs::write(t.file(), old).unwrap();
        let (mut c, problem) = Config::load();
        assert!(problem.is_none(), "{problem:?}");
        assert_eq!((c.version, c.toolbar_size, c.vault.clone()), (4, 19, Some(a.clone())));
        let listed: Vec<_> = c.vaults.entries().iter().map(|e| (e.name.clone(), e.path.clone())).collect();
        assert_eq!(listed, [("alpha".to_string(), crate::known_vaults::canonical(&a)), ("beta".to_string(), crate::known_vaults::canonical(&b))]);
        save_ok(&mut c);
        let text = std::fs::read_to_string(t.file()).unwrap();
        assert!(!text.contains("recent = ") && text.contains("[[vaults]]") && text.contains("name = \"alpha\""), "{text}");
        let (back, _) = Config::load();
        assert_eq!(back.vaults, c.vaults, "and the file reads back the same");
    }

    // ---- CFG-095 (#1534): a change of another program is never overwritten

    /// A settings file made by a first save, and the settings loaded from it.
    fn fresh(tag: &str) -> (TestConfig, Config) {
        let t = TestConfig::new(tag);
        let (mut c, problem) = Config::load();
        assert!(problem.is_none());
        save_ok(&mut c);
        (t, c)
    }

    fn disk(t: &TestConfig) -> String {
        std::fs::read_to_string(t.file()).unwrap()
    }

    fn caldav(id: &str, url: &str, user: &str, password: &str) -> crate::calendar::store::CalendarSource {
        use crate::calendar::store::{CalendarSource, SourceKind};
        CalendarSource { id: id.into(), name: id.into(), color: "#000000".into(), enabled: true, sync_minutes: 15, kind: SourceKind::Caldav { url: url.into(), username: user.into(), password: password.into() } }
    }

    fn password_of(c: &Config, i: usize) -> String {
        match &c.calendars[i].kind {
            crate::calendar::store::SourceKind::Caldav { password, .. } => password.expose().to_string(),
            _ => String::new(),
        }
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_an_edit_nobody_has_noticed_is_taken_in_by_the_next_save_and_both_changes_are_in_the_file() {
        let (t, mut c) = fresh("unnoticed");
        write_private(&t.file(), disk(&t).replace("toolbar_size = 110", "toolbar_size = 21").as_bytes()).unwrap();
        c.ctrl_to_follow = true;
        // the break: in `save_to` delete the `take_in` call (the file is replaced by the memory: "toolbar_size = 21" is gone)
        let out = save_ok(&mut c);
        let text = disk(&t);
        assert!(text.contains("toolbar_size = 21") && text.contains("ctrl_to_follow = true"), "{text}");
        assert_eq!((c.toolbar_size, c.ctrl_to_follow), (21, true), "memory follows the file");
        assert!(out.took_in && out.written && out.file_won.is_empty(), "{out:?}");
    }

    // spec: CFG-095, DATA-032
    #[test]
    fn cfg_095_an_edit_between_the_read_and_the_replace_is_taken_in_again_with_and_without_an_exchange() {
        use crate::vault::race_tests::{hidden_in, saves, their_moments};
        for plain in [false, true] {
            let (t, mut c) = fresh(&format!("race-{plain}"));
            let dir = t.file().parent().unwrap().to_path_buf();
            if !plain && !shale_fsio::exchange_supported(&dir) {
                continue;
            }
            let theirs = disk(&t).replace("toolbar_size = 110", "toolbar_size = 21");
            c.ctrl_to_follow = true;
            // the break: in `replace_file` read the `Changed` answer as done (`Ok(true)`): the program's version stays and ours is lost
            let armed = their_moments(&t.file(), &[saves(&theirs)], plain, 0);
            let out = save_ok(&mut c);
            drop(armed);
            let text = disk(&t);
            assert!(text.contains("toolbar_size = 21") && text.contains("ctrl_to_follow = true"), "plain {plain}: {text}");
            assert!(out.took_in && out.written, "plain {plain}: {out:?}");
            assert!(hidden_in(&dir).is_empty() && std::fs::read_dir(&dir).unwrap().count() == 1, "nothing is left beside the file, plain {plain}");
        }
    }

    // spec: CFG-095, DATA-032
    #[test]
    fn cfg_095_a_file_that_is_saved_at_every_try_is_an_error_the_change_stays_and_the_next_save_writes_it() {
        use crate::vault::race_tests::{saves, their_moments, Theirs};
        let (t, mut c) = fresh("every-try");
        if !shale_fsio::exchange_supported(t.file().parent().unwrap()) {
            return;
        }
        c.ctrl_to_follow = true;
        let theirs: Vec<Theirs> = (0..SAVE_TRIES).map(|i| saves(&disk(&t).replace("toolbar_size = 110", &format!("toolbar_size = {}", 20 + i)))).collect();
        // the break: in `save_to` read `for _ in 0..1`, or end the function with `Ok(())` after the loop
        let armed = their_moments(&t.file(), &theirs, false, 0);
        let mut out = SaveOutcome::default();
        let e = c.save(&mut out).unwrap_err();
        drop(armed);
        assert!(e.contains("again and again") && e.contains("nothing was written"), "{e}");
        assert!(c.ctrl_to_follow && out.took_in && !out.written, "the change stays in memory, the window is told what was taken in: {out:?}");
        let last = 20 + SAVE_TRIES - 1;
        assert!(disk(&t).contains(&format!("toolbar_size = {last}")), "their last version stays whole");
        save_ok(&mut c);
        let text = disk(&t);
        assert!(text.contains(&format!("toolbar_size = {last}")) && text.contains("ctrl_to_follow = true"), "{text}");
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_a_value_changed_here_and_in_the_file_to_different_values_is_the_files_and_told_by_name() {
        let (t, mut c) = fresh("clash");
        let theirs = disk(&t).replace("toolbar_size = 110", "toolbar_size = 21");
        write_private(&t.file(), theirs.as_bytes()).unwrap();
        c.toolbar_size = 15;
        // the break: in `take_in` give `merge_value` the sides in the other order (memory first): ours wins, the person's file edit is overwritten
        let out = save_ok(&mut c);
        assert_eq!(out.file_won, vec!["toolbar_size".to_string()]);
        assert_eq!(c.toolbar_size, 21);
        assert_eq!(disk(&t), theirs, "the file is as the other program left it");
        assert!(!out.written);
    }

    // spec: CFG-095, DATA-032
    #[test]
    fn cfg_095_a_version_that_cannot_be_put_back_is_kept_beside_the_file_and_told() {
        use crate::vault::race_tests::{hidden_in, saves, their_moments};
        use shale_fsio::fault::{self, Fault, Step};
        let (t, mut c) = fresh("swapped");
        let dir = t.file().parent().unwrap().to_path_buf();
        if !shale_fsio::exchange_supported(&dir) {
            return;
        }
        let theirs = disk(&t).replace("toolbar_size = 110", "toolbar_size = 21");
        c.ctrl_to_follow = true;
        let armed = their_moments(&t.file(), &[saves(&theirs)], false, 0);
        // the exchange that puts their version back fails
        fault::also(Step::Exchange, 1, Fault::Error);
        // the break: in `replace_file` ignore the `Swapped` answer (their version stays under a hidden name and nobody is told)
        let out = save_ok(&mut c);
        drop(armed);
        assert!(out.written && disk(&t).contains("ctrl_to_follow = true"), "{out:?}");
        assert_eq!(out.kept.len(), 1, "{out:?}");
        assert!(out.kept[0].file_name().unwrap().to_string_lossy().starts_with("config.toml.conflict-"), "{out:?}");
        assert_eq!(std::fs::read_to_string(&out.kept[0]).unwrap(), theirs, "their version is whole");
        assert!(hidden_in(&dir).is_empty());
    }

    // spec: CFG-095, CFG-007
    #[test]
    fn cfg_095_a_file_that_became_a_newer_shales_is_taken_in_as_far_as_understood_and_never_written() {
        let (t, mut c) = fresh("newer-later");
        let newer = b"version = 99\ntoolbar_size = 20\n";
        write_private(&t.file(), newer).unwrap();
        c.ctrl_to_follow = true;
        // the break: in `save_to` delete the `if self.read_only { return Ok(()) }` after the take-in
        let out = save_ok(&mut c);
        assert_eq!(std::fs::read(t.file()).unwrap(), newer);
        assert!(c.read_only && !out.written);
        assert_eq!(c.toolbar_size, 20, "used as far as understood");
    }

    // spec: CFG-095, CFG-014
    #[test]
    fn cfg_095_a_file_that_does_not_parse_is_neither_taken_in_nor_written_and_stays_byte_for_byte() {
        let (t, mut c) = fresh("broken-later");
        let broken = b"toolbar_size = [\n";
        write_private(&t.file(), broken).unwrap();
        c.ctrl_to_follow = true;
        // the break: in `save_to` let the `Err(why)` arm of the take-in fall through (the broken file is replaced)
        let out = save_ok(&mut c);
        assert_eq!(std::fs::read(t.file()).unwrap(), broken);
        assert!(out.broken.is_some() && c.read_only && !out.written && !out.took_in, "{out:?}");
        assert!(c.ctrl_to_follow && c.toolbar_size == 110, "memory is as it was");
        assert_eq!(std::fs::read_dir(t.file().parent().unwrap()).unwrap().count(), 1, "no copy, no set-aside");
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_a_file_with_comments_and_nothing_changed_here_stays_byte_for_byte() {
        let (t, _) = fresh("comments");
        let mine = format!("# my own note\n{}", disk(&t));
        write_private(&t.file(), mine.as_bytes()).unwrap();
        let (mut c, problem) = Config::load();
        assert!(problem.is_none());
        // the break: in `save_to` delete the `same_file` look (the file is written anew, without the comment)
        let out = save_ok(&mut c);
        assert_eq!(disk(&t), mine);
        assert!(!out.written);
        // a change that the file does not have is written
        c.ctrl_to_follow = true;
        assert!(save_ok(&mut c).written && disk(&t).contains("ctrl_to_follow = true"));
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_a_deleted_file_is_made_anew() {
        let (t, mut c) = fresh("deleted");
        std::fs::remove_file(t.file()).unwrap();
        c.toolbar_size = 13;
        // the break: in `save_to` let the `NotFound` arm of the read be an error
        let out = save_ok(&mut c);
        assert!(out.written && disk(&t).contains("toolbar_size = 13"));
    }

    // spec: CFG-095, CFG-002
    #[cfg(unix)]
    #[test]
    fn cfg_095_a_link_at_the_path_stays_a_link_its_target_gets_the_text_and_the_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let t = TestConfig::new("link");
        let real = t.file().with_file_name("dotfiles").join("real.toml");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        write_private(&real, Config::default().file_text().as_bytes()).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&real, t.file()).unwrap();
        let (mut c, problem) = Config::load();
        assert!(problem.is_none());
        c.toolbar_size = 13;
        // the break: in `replace_if_unchanged_private` call `replace_checked(Some(path.parent().unwrap()), ...)` (a link is refused); or `Perms::Normal` (the mode stays 0644)
        save_ok(&mut c);
        assert!(std::fs::symlink_metadata(t.file()).unwrap().file_type().is_symlink(), "still a link");
        assert!(std::fs::read_to_string(&real).unwrap().contains("toolbar_size = 13"), "its target got the text");
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
    }

    // spec: CFG-095, SEC-011
    #[test]
    fn cfg_095_a_password_that_only_memory_holds_survives_a_merge_and_an_account_in_the_keyring_keeps_its_entry() {
        let t = TestConfig::new("secrets-merge");
        let mut c = Config::default();
        c.calendars.push(caldav("a", "https://cfg095-merge.example.com/cal/", "ada095", "kept-pw"));
        save_ok(&mut c);
        assert!(!disk(&t).contains("kept-pw"), "the keyring took it");
        // a password typed in the window and not saved yet, and an edit of another program that nobody noticed
        c.calendars.push(caldav("n", "https://cfg095-new.example.com/cal/", "cy095", "typed-pw"));
        write_private(&t.file(), disk(&t).replace("toolbar_size = 110", "toolbar_size = 21").as_bytes()).unwrap();
        // the break: in `take_in` delete the `put_passwords(&mut result.calendars, &memory_pw, &file_pw)` line
        save_ok(&mut c);
        assert_eq!(c.toolbar_size, 21);
        assert_eq!((password_of(&c, 0), password_of(&c, 1)), ("kept-pw".to_string(), "typed-pw".to_string()));
        let text = disk(&t);
        assert!(!text.contains("kept-pw") && !text.contains("typed-pw"), "no password in the file");
        let (back, _) = Config::load();
        assert_eq!((password_of(&back, 0), password_of(&back, 1)), ("kept-pw".to_string(), "typed-pw".to_string()), "both are in the keyring");
    }

    // spec: CFG-095, SEC-011
    #[test]
    fn cfg_095_the_text_to_rescue_names_only_what_is_not_in_the_file_and_holds_no_password() {
        let (t, mut c) = fresh("unsaved-text");
        let loaded = disk(&t);
        assert!(c.unsaved_text(Some(loaded.as_bytes())).is_none() && c.unsaved_text(None).is_none(), "nothing was changed");
        c.toolbar_size = 15;
        c.interface.dark_canvas = false;
        c.calendars.push(caldav("a", "https://cfg095-unsaved.example.com/cal/", "ada095u", "secret-pw"));
        // the file has one of the changes, and another value for a second one
        let now = loaded.replace("dark_canvas = true", "dark_canvas = false").replace("toolbar_size = 110", "toolbar_size = 21");
        // the break: in `unsaved_names` delete `|| ours == now` (the change that is in the file is named too); in `unsaved_text` write `self` instead of `without_passwords()`
        let text = c.unsaved_text(Some(now.as_bytes())).unwrap();
        let names = text.lines().nth(2).unwrap();
        assert!(names.contains("toolbar_size") && names.contains("calendars") && !names.contains("dark_canvas"), "{names}");
        assert!(text.contains("toolbar_size = 15") && text.contains("cfg095-unsaved.example.com") && !text.contains("secret-pw"), "{text}");
        assert!(Config::parse_text(&text).is_ok(), "it can be used as a settings file");
        // a file that does not parse, or that is gone, has none of them
        for gone in [Some(&b"toolbar_size = [\n"[..]), None] {
            let names = c.unsaved_text(gone).unwrap().lines().nth(2).unwrap().to_string();
            assert!(names.contains("toolbar_size") && names.contains("dark_canvas") && names.contains("calendars"), "{names}");
        }
    }

    // spec: CFG-095, SEC-011
    #[test]
    fn cfg_095_a_password_is_no_change_on_both_sides() {
        use crate::calendar::store::{CalendarSource, SourceKind};
        let t = TestConfig::new("secrets-clash");
        let mut c = Config::default();
        let a = caldav("a", "https://cfg095-clash.example.com/cal/", "ada095c", "pw-only-here");
        c.calendars.push(a.clone());
        save_ok(&mut c);
        // another program adds a local calendar; the account's password is in the keyring, not in the file
        let mut other = Config::load().0;
        other.calendars = vec![
            caldav("a", "https://cfg095-clash.example.com/cal/", "ada095c", ""),
            CalendarSource { id: "l".into(), name: "l".into(), color: "#111111".into(), enabled: true, sync_minutes: 15, kind: SourceKind::Local { file: "x.ics".into() } },
        ];
        write_private(&t.file(), text::to_toml(&other).as_bytes()).unwrap();
        // the break: in `merge_view` delete the `password.clear()` (memory differs from the base by the password, the file by its list: "calendars" is a clash)
        let out = save_ok(&mut c);
        assert!(out.file_won.is_empty(), "{:?}", out.file_won);
        assert_eq!(c.calendars.len(), 2);
        assert_eq!(password_of(&c, 0), "pw-only-here");
    }

    /// The password the keyring holds for the CalDAV account `url` and `user`, as a calendar that has none would get it.
    fn keyring_password(url: &str, user: &str) -> String {
        let mut probe = Config::default();
        probe.calendars.push(caldav("probe", url, user, ""));
        probe.load_secrets();
        password_of(&probe, 0)
    }

    // spec: CFG-095, SEC-011
    #[test]
    fn cfg_095_a_save_that_fails_keeps_the_keyring_entry_of_a_removed_calendar_and_the_save_that_works_removes_it() {
        use shale_fsio::fault::{self, Fault, Step};
        let t = TestConfig::new("keyring-removed");
        let (url, user) = ("https://cfg095-forget.example.com/cal/", "ada095f");
        let mut c = Config::default();
        c.calendars.push(caldav("a", url, user, "forget-pw"));
        save_ok(&mut c);
        assert_eq!(keyring_password(url, user), "forget-pw");
        if !shale_fsio::exchange_supported(t.file().parent().unwrap()) {
            return;
        }
        c.calendars.clear();
        // the replace fails
        let armed = fault::arm(Step::Exchange, 0, Fault::Error);
        // the break: in `save_to` call `crate::secrets::forget_unused(&self.calendars)` before `replace_file` (or build the removal into `for_file` again)
        assert!(c.save(&mut SaveOutcome::default()).is_err());
        drop(armed);
        assert!(disk(&t).contains("[[calendars]]"), "the file still lists the calendar");
        assert_eq!(keyring_password(url, user), "forget-pw", "its password is still in the keyring");
        save_ok(&mut c);
        assert!(!disk(&t).contains("[[calendars]]"));
        assert_eq!(keyring_password(url, user), "", "the save that went through removed it");
    }

    // spec: CFG-095, SEC-011
    #[test]
    fn cfg_095_an_account_that_another_calendar_of_the_merged_list_uses_keeps_its_keyring_entry() {
        let t = TestConfig::new("keyring-shared");
        let (url, user) = ("https://cfg095-shared.example.com/cal/", "ada095s");
        let mut c = Config::default();
        c.calendars.push(caldav("a", url, user, "shared-pw"));
        c.calendars.push(caldav("b", url, user, "shared-pw"));
        save_ok(&mut c);
        c.calendars.remove(0);
        // the break: in `forget_unused` start `used` as an empty set (nothing counts as used)
        save_ok(&mut c);
        assert_eq!(disk(&t).matches("[[calendars]]").count(), 1);
        assert_eq!(keyring_password(url, user), "shared-pw");
        // the same when a calendar that another program added, and nobody here knows, is the one that uses it
        c.calendars.clear();
        let mut theirs = Config::load().0;
        theirs.calendars = vec![caldav("n", url, user, "")];
        write_private(&t.file(), text::to_toml(&theirs).as_bytes()).unwrap();
        save_ok(&mut c);
        assert_eq!(c.calendars.len(), 1, "it is taken in");
        assert_eq!(keyring_password(url, user), "shared-pw");
    }

    // spec: CFG-095, SEC-011
    #[test]
    fn cfg_095_a_file_that_does_not_parse_and_settings_that_are_read_only_leave_the_keyring_as_it_is() {
        let t = TestConfig::new("keyring-broken");
        let (url, user) = ("https://cfg095-broken.example.com/cal/", "ada095b");
        let mut c = Config::default();
        c.calendars.push(caldav("a", url, user, "broken-pw"));
        save_ok(&mut c);
        c.calendars.clear();
        write_private(&t.file(), b"toolbar_size = [\n").unwrap();
        // the break: in `save_to` call `forget_unused` before the take-in
        let out = save_ok(&mut c);
        assert!(out.broken.is_some());
        assert_eq!(keyring_password(url, user), "broken-pw");
        assert!(c.read_only);
        save_ok(&mut c);
        assert_eq!(keyring_password(url, user), "broken-pw", "read-only settings save nothing and remove nothing");
        // the text for show (the tab's fallback) removes nothing either
        let _ = Config::default().file_text();
        assert_eq!(keyring_password(url, user), "broken-pw");
    }

    // spec: CFG-096, CFG-095
    #[test]
    fn cfg_096_the_outcome_says_the_file_holds_the_settings_after_a_replace_and_when_it_already_did_and_not_otherwise() {
        use shale_fsio::fault::{self, Fault, Step};
        let (t, mut c) = fresh("in-file");
        // the file holds the settings and nothing is written
        // the break: in `save_to` leave out `out.in_file = true` of the branch of `same_file`
        let out = save_ok(&mut c);
        assert!(!out.written && out.in_file, "{out:?}");
        // a change: the file is replaced
        c.ctrl_to_follow = true;
        // the break: in `replace_file` leave out `out.in_file = true`
        let out = save_ok(&mut c);
        assert!(out.written && out.in_file, "{out:?}");
        // another program wrote the value that is in memory: taken in, the file holds the settings as it is, nothing is written
        c.toolbar_size = 21;
        write_private(&t.file(), disk(&t).replace("toolbar_size = 110", "toolbar_size = 21").as_bytes()).unwrap();
        let out = save_ok(&mut c);
        assert!(out.took_in && !out.written && out.in_file, "{out:?}");
        // the replace fails: the file does not hold them
        if shale_fsio::exchange_supported(t.file().parent().unwrap()) {
            c.ctrl_to_follow = false;
            let armed = fault::arm(Step::Exchange, 0, Fault::Error);
            let mut out = SaveOutcome::default();
            // the break: set `in_file` when the replace is only begun
            assert!(c.save(&mut out).is_err());
            drop(armed);
            assert!(!out.in_file && !out.written, "{out:?}");
        }
        // a file that does not parse, then the settings are read-only: neither is `Ok(())` a sign that the file holds the settings
        write_private(&t.file(), b"toolbar_size = [\n").unwrap();
        let out = save_ok(&mut c);
        assert!(out.broken.is_some() && !out.in_file && !out.written, "{out:?}");
        let out = save_ok(&mut c);
        assert!(c.read_only && !out.in_file && !out.written, "{out:?}");
    }

    /// The first lines of the rescued text name the settings that are not in the file.
    fn rescued_names(c: &Config, disk: &Config) -> Option<String> {
        c.unsaved_text(Some(text::to_toml(disk).as_bytes())).map(|t| t.lines().nth(2).unwrap_or_default().to_string())
    }

    // spec: CFG-095, CFG-015
    #[test]
    fn cfg_095_the_rescue_names_the_entries_that_the_file_does_not_have_and_not_those_it_has() {
        let t = TestConfig::new("rescue-entries");
        let (home, work, extra) = (caldav("a", "https://cfg095-r1.example.com/c/", "u1", ""), caldav("b", "https://cfg095-r2.example.com/c/", "u2", ""), caldav("c", "https://cfg095-r3.example.com/c/", "u3", ""));
        let mut c = Config { calendars: vec![home.clone()], ..Config::default() };
        save_ok(&mut c);
        assert!(t.file().exists());
        // an entry added here is in the file, which has another entry too: nothing is named
        c.calendars.push(work.clone());
        let mut file = Config { calendars: vec![extra.clone(), home.clone(), work.clone()], ..Config::default() };
        // the break: in `merge::unsaved` delete the `in_file.get(slot) != Some(e)` test (an entry that the file has is named too)
        assert_eq!(rescued_names(&c, &file), None);
        // the file has not this entry: it is named by its name
        file.calendars = vec![extra.clone(), home.clone()];
        let named = rescued_names(&c, &file).unwrap();
        assert!(named.contains("calendars: b"), "{named}");
        assert!(!named.contains("calendars: c"), "{named}");
        // an entry removed here that the file still has is named too
        c.calendars = vec![];
        file.calendars = vec![home.clone()];
        assert!(rescued_names(&c, &file).unwrap().contains("calendars: a"));
    }

    // spec: CFG-095, CFG-004
    #[test]
    fn cfg_095_a_file_that_is_left_alone_at_the_start_says_that_changes_in_the_window_are_not_saved() {
        let dir = test_dir::TestDir::new("start-left-alone");
        let p = dir.join("config.toml");
        // a file of a newer Shale that this one cannot read is not set aside: it is left alone
        write_private(&p, b"version = 99\ntoolbar_size = \"big\"\n").unwrap();
        let (c, problem) = Config::load_from(&p);
        let said = problem.unwrap();
        // the break: in `load_from` do not add `settings-file-start-left-alone` to the problem
        assert!(c.read_only && said.contains("Changes made in the settings window are not saved"), "{said}");
        // a file that is set aside is replaced by a new one, and saving works: nothing of the kind is said
        write_private(&p, b"[not toml").unwrap();
        let said = Config::load_from(&p).1.unwrap();
        assert!(!said.contains("are not saved"), "{said}");
    }
}
