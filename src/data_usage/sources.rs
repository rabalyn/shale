//! The external sources and what each must show in the data usage (USE-031, DEV-064): "Saved", "Caches", retention
//! settings, the scheduled cleanup and the data-collection window. **Every external source registers here**, and the
//! tests check the table against the caches, the lines of "Saved", the retention settings and the audit table of the
//! spec, so a source or a cache cannot be added without its rows. A point that is not built yet is a [`Point::Gap`]
//! (each is an open issue); a point that does not apply says why in [`Point::NotApplicable`] (and the spec says it too).

/// One of the five points of USE-031 for one source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    /// Built: the ids that carry it (label prefixes of "Saved", cache ids as in the file, `caches.*` keys).
    Has(&'static [&'static str]),
    /// Does not apply to this source, and why.
    NotApplicable(&'static str),
    /// Missing: what is missing (an open issue).
    Gap(&'static str),
}

/// What one source shows.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub name: &'static str,
    /// the lines of "Saved" (USE-004)
    pub saved: Point,
    /// the rows of "Caches" (USE-006), by `CacheId`
    pub caches: Point,
    /// the retention settings in `caches` (USE-020), by key
    pub retention: Point,
    /// the caches the scheduled cleanup prunes (USE-023, USE-024)
    pub cleanup: Point,
    /// the data-collection window (how far back it fetches), by key or as a word
    pub window: Point,
}

impl Source {
    /// The points that are gaps.
    pub fn gaps(&self) -> Vec<&'static str> {
        [self.saved, self.caches, self.retention, self.cleanup, self.window]
            .into_iter()
            .filter_map(|p| match p {
                Point::Gap(g) => Some(g),
                _ => None,
            })
            .collect()
    }
}

/// Every external source of Shale (USE-031).
pub const SOURCES: &[Source] = &[
    Source {
        name: "Mail",
        saved: Point::Has(&["Mail of ", "Mail drafts", "Mail outbox", "Mail trash"]),
        caches: Point::Has(&["mail_index", "mail_backups", "mail_broken"]),
        retention: Point::Has(&["caches.mail_backups", "caches.broken_days"]),
        cleanup: Point::Has(&["mail_backups", "mail_broken"]),
        window: Point::Has(&["mail_first_sync"]),
    },
    Source {
        name: "Calendar (CalDAV)",
        saved: Point::Has(&["Local calendars", "Calendar trash"]),
        caches: Point::NotApplicable("no cache on disk: the events are kept in memory and loaded again at every start (CAL-035)"),
        retention: Point::NotApplicable("no cache row"),
        cleanup: Point::NotApplicable("no cache row"),
        window: Point::Has(&["caldav_range"]),
    },
    Source {
        name: "Social",
        saved: Point::Has(&["Saved social posts", "Unsent post"]),
        caches: Point::Has(&["social_pictures", "post_index"]),
        retention: Point::Has(&["caches.picture_days", "caches.picture_mb", "caches.post_days", "caches.posts_per_account"]),
        cleanup: Point::Has(&["social_pictures", "post_index"]),
        window: Point::Has(&["caches.post_days"]),
    },
    Source {
        name: "Matrix",
        saved: Point::Has(&["Matrix store of ", "Chat messages that could not be sent"]),
        caches: Point::Gap("the media cache row of an account is not a `CacheId` (CHAT-426): no prune routine and no last-cleanup record on its row (USE-006, USE-007)"),
        retention: Point::Gap("1 GiB and 30 days are fixed in the client (CHAT-423), not in the `caches` settings or in Settings -> How long caches are kept (USE-020)"),
        cleanup: Point::Gap("the SDK cleans its media cache itself once a day; the scheduled cleanup (USE-023) and its record (USE-024) do not know it"),
        window: Point::Gap("how far back messages are fetched is not stated as a setting or shown with the retention settings"),
    },
    Source {
        name: "Zammad",
        saved: Point::Has(&["Zammad tickets of this vault"]),
        caches: Point::NotApplicable("the Zammad add-on reports its cache `zammad/tickets` while it runs and it is listed from then on (EXT-091); it is no built-in cache"),
        retention: Point::NotApplicable("the retention and the window of the add-on's cache are its table `caches.addons.\"zammad/tickets\"` (USE-029), the one every add-on cache with a retention has"),
        cleanup: Point::NotApplicable("the scheduled cleanup sends the add-on `usage/prune` (USE-029, EXT-102)"),
        window: Point::NotApplicable("`fetch_months` of the add-on's table `caches.addons.\"zammad/tickets\"` (ZAM-049)"),
    },
    Source {
        name: "Pictures from the web",
        saved: Point::NotApplicable("a cache only: a picture is fetched again when it is shown"),
        caches: Point::Has(&["web_pictures"]),
        retention: Point::Has(&["caches.web_picture_days", "caches.web_picture_mb"]),
        cleanup: Point::Has(&["web_pictures"]),
        window: Point::NotApplicable("a picture is fetched when it is shown"),
    },
    Source {
        name: "Typst templates",
        saved: Point::NotApplicable("a cache only: a template is downloaded again by Install"),
        caches: Point::Has(&["typst_packages"]),
        retention: Point::NotApplicable("downloaded on request and kept until cleared (USE-028)"),
        cleanup: Point::NotApplicable("kept until cleared (USE-028): the scheduled cleanup does not touch it"),
        window: Point::NotApplicable("downloaded on request"),
    },
    Source {
        name: "Mermaid diagrams",
        saved: Point::NotApplicable("a cache only: the font copies are made again when a diagram is drawn"),
        caches: Point::Has(&["mermaid_fonts"]),
        retention: Point::NotApplicable("made again on demand and kept until cleared (USE-035)"),
        cleanup: Point::NotApplicable("kept until cleared (USE-035): the scheduled cleanup does not touch it"),
        window: Point::NotApplicable("nothing is fetched"),
    },
    Source {
        name: "Web clipper",
        saved: Point::Has(&["Web clips"]),
        caches: Point::NotApplicable("the clipper keeps no cache: the spool is a queue that import empties (CLIP-089)"),
        retention: Point::NotApplicable("no cache"),
        cleanup: Point::NotApplicable("no cache"),
        window: Point::NotApplicable("a clip is taken on request"),
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_usage::{scan, CacheId, Places};

    fn cache_name(id: CacheId) -> String {
        serde_json::to_value(id).unwrap().as_str().unwrap().to_string()
    }

    fn ids(p: Point) -> Vec<&'static str> {
        match p {
            Point::Has(v) => v.to_vec(),
            _ => vec![],
        }
    }

    // spec: USE-031, DEV-094
    #[test]
    fn use_031_every_cache_belongs_to_a_source_and_every_source_names_its_caches_by_their_ids() {
        let all: Vec<String> = CacheId::all().iter().map(|id| cache_name(*id)).collect();
        let named: Vec<&str> = SOURCES.iter().flat_map(|s| ids(s.caches)).collect();
        for id in &all {
            // (the tag words, the undo histories and the debug log keep Shale's own data, not an outside source's)
            let own = ["tag_words", "undo_histories", "debug_log", "media_hashes", "crash_reports", "person_colours"];
            assert!(named.contains(&id.as_str()) || own.contains(&id.as_str()), "the cache {id} belongs to no source in data_usage/sources.rs");
        }
        for n in &named {
            assert!(all.iter().any(|a| a == n), "{n} is no cache");
        }
    }

    // spec: USE-031, DEV-094
    #[test]
    fn use_031_the_retention_settings_of_the_sources_are_the_keys_of_the_caches_settings_and_the_cleanup_prunes_their_caches() {
        let keys: Vec<String> = serde_json::to_value(crate::config::CacheRetention::default()).unwrap().as_object().unwrap().keys().map(|k| format!("caches.{k}")).collect();
        // (a window that is no setting is a word, listed in `dialog::fixed_windows`, USE-032)
        let words: Vec<&str> = crate::data_usage::dialog::fixed_windows().iter().map(|w| w.0).collect();
        let mut named: Vec<&str> = SOURCES.iter().flat_map(|s| ids(s.retention).into_iter().chain(ids(s.window))).filter(|n| !words.contains(n)).collect();
        for w in &words {
            assert!(SOURCES.iter().any(|s| ids(s.window).contains(w)), "the fixed window {w} belongs to no source");
        }
        // (the keys of Shale's own caches: the mail index backups' sibling, the undo histories and the debug log)
        named.extend(["caches.undo_days", "caches.debug_log_mb"]);
        for k in &keys {
            assert!(named.contains(&k.as_str()), "the setting {k} belongs to no source in data_usage/sources.rs");
        }
        for k in &named {
            assert!(keys.iter().any(|x| x == k), "{k} is no key of the caches settings");
        }
        for s in SOURCES {
            // the scheduled cleanup prunes exactly the caches of the source that have a retention
            let scheduled: Vec<String> = ids(s.caches).iter().filter(|n| CacheId::all().iter().any(|id| cache_name(*id) == **n && !id.kept_current())).map(|n| n.to_string()).collect();
            if let Point::Has(c) = s.cleanup {
                assert_eq!(c.iter().map(|x| x.to_string()).collect::<Vec<_>>(), scheduled, "{}", s.name);
            } else if matches!(s.caches, Point::Has(_)) {
                assert!(scheduled.is_empty(), "{} has caches with a retention but no cleanup", s.name);
            }
            if matches!(s.retention, Point::Has(_)) {
                assert!(matches!(s.caches, Point::Has(_)), "{}: a retention needs a cache row", s.name);
            }
        }
    }

    // spec: USE-031, DEV-094
    #[test]
    fn use_031_every_line_of_saved_outside_the_vault_belongs_to_a_source() {
        let d = test_dir::TestDir::new("usage-sources");
        let lines = scan::outside(&Places::in_folder(d.path()));
        let prefixes: Vec<&str> = SOURCES.iter().flat_map(|s| ids(s.saved)).collect();
        // (the lines of Shale's own data: recovered notes and file histories)
        let own = ["Recovered notes", "File history of this vault", scan::HELD_LABEL];
        for l in &lines {
            assert!(prefixes.iter().any(|p| l.label.starts_with(p)) || own.contains(&l.label.as_str()), "the line “{}” belongs to no source in data_usage/sources.rs", l.label);
        }
        // the lines in the vault have their labels as constants
        assert!(prefixes.contains(&"Web clips") && scan::CLIPS_LABEL.starts_with("Web clips"));
        assert!(prefixes.contains(&"Saved social posts") && scan::SOCIAL_LABEL.starts_with("Saved social posts"));
        assert!(prefixes.contains(&"Zammad tickets of this vault") && scan::ZAMMAD_LABEL.starts_with("Zammad tickets of this vault"));
    }

    // spec: USE-031, DEV-094, CLIP-089
    #[test]
    fn use_031_the_audit_table_of_the_spec_has_a_row_for_every_source_and_says_missing_where_the_table_has_a_gap() {
        let spec = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/spec/vault-and-files.md")).unwrap();
        for s in SOURCES {
            let row = spec.lines().find(|l| l.starts_with(&format!("| {} |", s.name))).unwrap_or_else(|| panic!("the audit table of USE-031 has no row for {}", s.name));
            assert_eq!(row.matches("missing").count(), s.gaps().len(), "the row of {}: {row}", s.name);
        }
    }

    // spec: USE-032, MAIL-032, CAL-035
    #[test]
    fn use_032_the_fixed_windows_of_mail_and_caldav_are_shown() {
        let w = crate::data_usage::dialog::fixed_windows();
        assert_eq!(w.iter().map(|w| (w.0, w.1)).collect::<Vec<_>>(), vec![("mail_first_sync", "Mail"), ("caldav_range", "Calendar (CalDAV)")]);
        let (_, _, text) = &w[0];
        // the number is the one the sync uses (MAIL-032), not a copy of it
        let years = crate::mail::imap_sync::SyncOptions::default().window_years;
        assert_eq!(years, 3);
        assert!(text.contains(&format!("last {years} years")), "{text}");
        assert_eq!(crate::data_usage::dialog::window_text(CacheId::MAIL_INDEX).as_deref(), Some(text.as_str()));
        assert!(CacheId::all().iter().filter(|c| **c != CacheId::MAIL_INDEX).all(|c| crate::data_usage::dialog::window_text(*c).is_none()));
        // the range is the one the sync loads (CAL-002), and the spec says that nothing of it is kept (CAL-035)
        assert_eq!((crate::calendar::store::SYNC_DAYS_BACK, crate::calendar::store::SYNC_DAYS_AHEAD), (120, 400));
        assert!(w[1].2.contains("120 days (4 months) back to 400 days (13 months) ahead") && w[1].2.contains("no copy"), "{}", w[1].2);
        let cal = SOURCES.iter().find(|s| s.name == "Calendar (CalDAV)").unwrap();
        assert_eq!((cal.window, cal.gaps().len()), (Point::Has(&["caldav_range"]), 0));
        assert!(matches!(cal.caches, Point::NotApplicable(_)));
        let mail = SOURCES.iter().find(|s| s.name == "Mail").unwrap();
        assert_eq!(mail.window, Point::Has(&["mail_first_sync"]));
    }
}
