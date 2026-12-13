//! What the Matrix accounts keep on disk (CHAT-427): the size of each account's store and, apart from it, of the
//! SDK's cache of media in it. Only the files are looked at (their names and sizes): no store is opened, no key is
//! needed, so Data usage can count while no account is running.

use shale_addon_matrix::accounts::Layout;
use std::path::{Path, PathBuf};

/// The file of the SDK's cache of media in an account's store (`matrix-sdk-sqlite`'s `media_store`), with its
/// `-wal` and `-shm` files. The other files of the store (state, event cache, crypto) are what is *not* a cache that
/// may be emptied: the event cache is the timelines in use and the crypto store holds the keys.
pub const MEDIA_FILE: &str = "matrix-sdk-media.sqlite3";

/// One account's local data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoreUsage {
    /// Shale's id of the account (what the clear command takes)
    pub account: String,
    pub user_id: String,
    /// the folder of the store
    pub dir: PathBuf,
    /// every file of the store, the cache of media included
    pub files: u64,
    pub bytes: u64,
    /// the cache of media alone (part of `bytes`)
    pub media_bytes: u64,
    /// what could not be read, if anything
    pub problem: Option<String>,
}

/// The accounts of the folder `root` (`<data>/shale/matrix`) with the size of their stores. A folder without
/// accounts is an empty list; an account whose store is not there yet has zero bytes.
pub fn measure(root: &Path) -> Result<Vec<StoreUsage>, String> {
    let records = Layout::new(root.to_path_buf()).accounts()?;
    Ok(records
        .into_iter()
        .map(|r| {
            let dir = root.join(&r.id);
            let mut usage = StoreUsage { account: r.id, user_id: r.user_id, dir, ..StoreUsage::default() };
            match std::fs::read_dir(&usage.dir) {
                Ok(entries) => {
                    for e in entries.flatten() {
                        let Ok(meta) = e.metadata() else { continue };
                        if !meta.is_file() {
                            continue;
                        }
                        usage.files += 1;
                        usage.bytes += meta.len();
                        if e.file_name().to_string_lossy().starts_with(MEDIA_FILE) {
                            usage.media_bytes += meta.len();
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => usage.problem = Some(format!("could not read {}: {e}", usage.dir.display())),
            }
            usage
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use shale_addon_matrix::accounts::{Layout, Method, Record};

    pub(crate) fn record(id: &str, user: &str) -> Record {
        Record { id: id.into(), user_id: user.into(), device_id: "D".into(), homeserver: "https://x.org".into(), method: Method::OAuth, client_id: Some("c".into()), hosts: Vec::new() }
    }

    // spec: CHAT-427
    #[test]
    fn chat_427_each_account_has_its_store_and_its_media_cache_counted_apart() {
        let dir = test_dir::TestDir::new("matrix-usage");
        assert_eq!(measure(&dir.join("none")).unwrap(), vec![], "no folder, no accounts");
        let layout = Layout::new(dir.to_path_buf());
        layout.save(&record("a1", "@ada:x.org")).unwrap();
        layout.save(&record("b2", "@ben:x.org")).unwrap();
        let store = dir.join("a1");
        std::fs::create_dir_all(&store).unwrap();
        for (name, len) in [("matrix-sdk-state.sqlite3", 100), ("matrix-sdk-crypto.sqlite3", 50), ("matrix-sdk-event-cache.sqlite3", 30), (MEDIA_FILE, 1000), ("matrix-sdk-media.sqlite3-wal", 7), ("matrix-sdk-media.sqlite3-shm", 3)] {
            std::fs::write(store.join(name), vec![0u8; len]).unwrap();
        }
        let all = measure(&dir).unwrap();
        assert_eq!(all.len(), 2);
        let ada = &all[0];
        assert_eq!((ada.account.as_str(), ada.user_id.as_str(), ada.files, ada.bytes, ada.media_bytes), ("a1", "@ada:x.org", 6, 1190, 1010));
        assert_eq!(ada.dir, store);
        // an account whose store is not there yet takes nothing and is no problem
        assert_eq!((all[1].files, all[1].bytes, all[1].media_bytes, all[1].problem.clone()), (0, 0, 0, None));
    }
}
