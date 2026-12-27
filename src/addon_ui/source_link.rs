//! "Open in <add-on>" (EXT-125, ZAM-126, #1108): a family of a layout-note add-on may name the owned key that holds the web address of the
//! item at its source (`source_url_key`). The host draws a link from it at the top of the note, a button in the reading pane, an entry
//! in the menu of the tree and a command; the add-on draws nothing and nothing is written into the note.
//!
//! The note is synced, so the address is hostile input. [`address`] is the one place that decides what is an address: only `http://` and
//! `https://`, no control or invisible character, no user name before the host, a bounded length. It gives the text that the opening
//! (`opener::open_url`) checks again, so a link here opens like any web link of a note.
//!
//! [`ShaleApp::source_link_of`] finds the link of the note that is open: the note's front matter is read once per changed note (the cache
//! is by the `Arc` of the vault's index and by the add-ons that are on), never per frame.

use crate::app::{Action, ShaleApp, View};
use crate::extension::app::page::title_of;
use crate::extension::app::AddonsApp;
use crate::markdown::front_matter_values;
use crate::theme;
use crate::vault::NoteIndex;
use eframe::egui::{self, RichText, Ui};
use shale_source_protocol::NoteLayout;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The longest address that is opened, in bytes.
pub const MAX_ADDRESS: usize = 2000;

/// The address in `value` when it is one that may be opened from a note: `http://` or `https://` (any case) with a host, at most
/// [`MAX_ADDRESS`] bytes, no control character, blank or invisible character, no user name or password before the host. None otherwise.
pub fn address(value: &str) -> Option<String> {
    let v = value.trim();
    if v.is_empty() || v.len() > MAX_ADDRESS {
        return None;
    }
    let lower = v.get(..8).unwrap_or(v).to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &v[8..]
    } else if lower.starts_with("http://") {
        &v[7..]
    } else {
        return None;
    };
    // a host, and nothing but a path, a query or a fragment after it
    if rest.split(['/', '?', '#']).next().is_none_or(|host| host.is_empty()) {
        return None;
    }
    crate::opener::check_url(v).ok()
}

/// The address a note holds under `key`: the first non-empty value of the key (a list gives its first entry), checked by [`address`].
pub fn address_in(values: &[(String, Vec<String>)], key: &str) -> Option<String> {
    let value = values.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, v)| v.iter().find(|s| !s.trim().is_empty()))?;
    address(value)
}

/// The address of the item that a note of the family `layout` stands for: the family declares the key, the note has every identity key
/// with a value (the way `family_notes` knows a note of the family) and the key holds an address.
pub fn of_values(layout: &NoteLayout, values: &[(String, Vec<String>)]) -> Option<String> {
    let key = layout.source_url_key.as_deref()?;
    crate::addons::layout_note::find::identity_of(layout, values)?;
    address_in(values, key)
}

/// The link of one note: the name of the add-on it belongs to, as the page shows it ("Zammad"), and the checked address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    pub url: String,
}

impl Link {
    /// The words of the link, the button and the menu entry.
    pub fn label(&self) -> String {
        format!("Open in {}", self.name)
    }
}

/// The link of a note with the front matter `values`, among the add-ons that are on (`wired`, in order): the first add-on with a family
/// that the note belongs to and that declares the key.
fn find(addons: &AddonsApp, wired: &[String], text: &str) -> Option<Link> {
    let values = front_matter_values(text);
    if values.is_empty() {
        return None;
    }
    wired.iter().find_map(|id| {
        let (families, _) = addons.note_families(id)?;
        families.names().into_iter().filter_map(|n| families.get(Some(n)).ok()).find_map(|layout| of_values(layout, &values)).map(|url| Link { name: title_of(id), url })
    })
}

/// What the window keeps of the link of the open note between frames.
#[derive(Default)]
pub struct Cache {
    rel: PathBuf,
    note: Option<Arc<NoteIndex>>,
    wired: Vec<String>,
    link: Option<Link>,
    /// How many times a note was read for its link: a frame with the same note reads none.
    #[cfg(test)]
    pub parsed: usize,
}

impl ShaleApp {
    /// The link of the note `rel` (EXT-125): none for a note of no family, of an add-on that is off, or without an address. The note's front
    /// matter is read when the note (the `Arc` of the vault's index) or the set of add-ons that are on changed, not otherwise.
    pub(crate) fn source_link_of(&mut self, rel: &Path) -> Option<Link> {
        let note = Arc::clone(self.vault.as_ref()?.notes.get(rel)?);
        let wired = self.addons_app.wired_ids();
        let cache = &mut self.addon_ui.source;
        if cache.rel == rel && cache.wired == wired && cache.note.as_ref().is_some_and(|n| Arc::ptr_eq(n, &note)) {
            return cache.link.clone();
        }
        let link = if note.unreadable.is_some() { None } else { find(&self.addons_app, &wired, &note.text) };
        let cache = &mut self.addon_ui.source;
        #[cfg(test)]
        {
            cache.parsed += 1;
        }
        *cache = Cache {
            rel: rel.to_path_buf(),
            note: Some(note),
            wired,
            link: link.clone(),
            #[cfg(test)]
            parsed: cache.parsed,
        };
        link
    }

    /// The command "Open the note's item in its source" (EXT-125): opens the address of the open note, or says that it has none.
    pub(crate) fn open_note_source(&mut self) {
        let Some(View::Note(rel)) = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.view.clone()) else {
            self.toast("This is not a note with an address in its source".to_string());
            return;
        };
        match self.source_link_of(&rel) {
            Some(link) => self.actions.push(Action::OpenUrl(link.url)),
            None => self.toast("This note has no address in its source".to_string()),
        }
    }
}

/// Draws the link in the row of its own and says whether it was clicked (a click, or the middle button); the hover text is the real address.
pub fn show(ui: &mut Ui, link: &Link) -> bool {
    let r = crate::clickable::clickable(ui, egui::Label::new(RichText::new(link.label()).color(theme::palette().link)));
    let r = r.on_hover_ui(|ui| {
        ui.label(RichText::new(&link.url).color(theme::palette().link));
        ui.label(RichText::new("Opens in your browser").small().color(theme::palette().muted));
    });
    r.clicked() || r.middle_clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::{contact_layout, zammad_layout};

    fn values(pairs: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect())).collect()
    }

    // spec: EXT-125
    #[test]
    fn ext_125_only_a_plain_http_or_https_address_is_given() {
        assert_eq!(address("https://zammad.example/#ticket/zoom/4711").as_deref(), Some("https://zammad.example/#ticket/zoom/4711"), "the fragment stays");
        assert_eq!(address("  http://zammad.example/#ticket/zoom/1 \n").as_deref(), Some("http://zammad.example/#ticket/zoom/1"));
        assert_eq!(address("HTTPS://Zammad.example/x").as_deref(), Some("HTTPS://Zammad.example/x"), "the scheme is not case sensitive");
        assert_eq!(address("https://127.0.0.1:3000/#ticket/zoom/1").as_deref(), Some("https://127.0.0.1:3000/#ticket/zoom/1"));
        for refused in [
            "",
            "   ",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "mailto:a@example.org",
            "ftp://example.org/x",
            "www.example.org",
            "zammad.example/#ticket/zoom/1",
            "//zammad.example/x",
            "https://",
            "http:///path",
            "https:///#ticket",
            "https://user:secret@zammad.example/",
            "https://zammad.example/\u{1}x",
            "https://zammad.example/\nx",
            "https://zammad.example/x\u{0}",
            "https://zammad.example/ x",
            "https://zammad.example/\u{200b}x",
            "https://zammad.example/\u{202e}x",
            "data:text/html,<script>1</script>",
            "https:example.org",
        ] {
            assert_eq!(address(refused), None, "{refused:?}");
        }
        // a value that is too long is no address, one at the bound is
        let long = format!("https://zammad.example/{}", "a".repeat(MAX_ADDRESS));
        assert_eq!(address(&long), None);
        let fits = format!("https://zammad.example/{}", "a".repeat(MAX_ADDRESS - "https://zammad.example/".len()));
        assert_eq!(address(&fits).as_deref(), Some(fits.as_str()));
        // a multi-byte character where the scheme is looked for does not panic
        assert_eq!(address("\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}"), None);
        assert_eq!(address("htt\u{e4}://x"), None);
    }

    // spec: EXT-125
    #[test]
    fn ext_125_a_note_of_the_family_gives_its_address_and_no_other_note_does() {
        let url = "https://zammad.example/#ticket/zoom/4711";
        let mut layout = zammad_layout();
        let ticket = values(&[("zammad-account", &["Work"]), ("zammad-id", &["4711"]), ("zammad-url", &[url])]);
        assert_eq!(of_values(&layout, &ticket).as_deref(), Some(url));
        // a list gives its first entry that is not empty; the key is found without case
        let listed = values(&[("zammad-account", &["Work"]), ("zammad-id", &["4711"]), ("Zammad-URL", &["", url, "https://other.example/"])]);
        assert_eq!(of_values(&layout, &listed).as_deref(), Some(url));
        // no family key, no link: a family that names no key, a note that lacks an identity key, a key without an address
        assert_eq!(of_values(&contact_layout(), &ticket), None, "the contact family names no key");
        assert_eq!(of_values(&layout, &values(&[("zammad-id", &["4711"]), ("zammad-url", &[url])])), None, "no account: not a note of the family");
        assert_eq!(of_values(&layout, &values(&[("zammad-account", &["Work"]), ("zammad-id", &["4711"])])), None);
        assert_eq!(of_values(&layout, &values(&[("zammad-account", &["Work"]), ("zammad-id", &["4711"]), ("zammad-url", &["javascript:alert(1)"])])), None);
        assert_eq!(of_values(&layout, &[]), None);
        layout.source_url_key = None;
        assert_eq!(of_values(&layout, &ticket), None, "a family that names no key has no link");
        assert_eq!(Link { name: "Zammad".into(), url: url.into() }.label(), "Open in Zammad");
    }

    // spec: ZAM-126
    #[test]
    fn zam_126_zammads_manifest_names_zammad_url_and_the_note_the_add_on_writes_gives_the_link() {
        let m: shale_source_protocol::Manifest = toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the Zammad add-on");
        let layout = m.note_layout.expect("the ticket layout");
        assert_eq!(layout.source_url_key.as_deref(), Some("zammad-url"));
        let text = include_str!("../addon_zammad/golden/links/01/addons/Zammad-Tickets/2026/11/10001 Ticket 1 about printers.md");
        assert_eq!(of_values(&layout, &front_matter_values(text)).as_deref(), Some("http://zammad.test/#ticket/zoom/1"));
        // the contacts the add-on writes are no tickets: they have no link
        let contact = m.note_layouts.first().expect("the contact layout");
        assert_eq!(of_values(contact, &front_matter_values(text)), None);
    }
}
