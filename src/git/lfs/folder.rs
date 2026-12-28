//! The LFS store of a remote that is a folder (SYNC-250). `git lfs push` hard links or copies the objects there and keeps
//! one of the right size as it is, so a damaged one would stay for good while the push says it succeeded. An object of the
//! push that was damaged here is therefore looked at there too.

use super::server;
use super::transfer::Temp;
use super::*;

/// The copy of the object of `p` in the remote's store, after the one here was damaged: one that is missing or whole stays,
/// a damaged one is replaced by a checked copy of `from` (a temporary file beside it, renamed over it, so the remote is
/// never without the object). Anything that cannot be looked at or written is the error.
pub(super) fn mend(git: &Git, vault: &Path, p: &Pointer, from: &Path) -> Result<(), String> {
    let unknown = |e: String| format!("the copy of it in the remote folder may be damaged and could not be checked: {e}");
    let store = store(git, vault).map_err(unknown)?;
    let object = object_of(&store.join("objects"), p);
    // no link on the way below the store
    crate::fsutil::ensure_no_links(&store, &object).map_err(|e| unknown(e.to_string()))?;
    let parent = object.parent().unwrap_or(&store);
    let found = crate::fsutil::open_in_folder_no_follow(parent, &p.oid).and_then(|file| copy_checked(file, &mut std::io::sink(), p));
    match found {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => replace(&store, &object, p, from).map_err(|e| format!("the copy of it in the remote folder is damaged and could not be replaced: {e}")),
        Err(e) => Err(unknown(e.to_string())),
    }
}

fn replace(store: &Path, object: &Path, p: &Pointer, from: &Path) -> Result<(), String> {
    crate::fsutil::ensure_no_links(store, &store.join("tmp")).map_err(|e| e.to_string())?;
    let temp = Temp::beside(&store.join("objects"))?;
    let from = crate::fsutil::open_read(from).map_err(|e| e.to_string())?;
    crate::fsutil::create_new_scratch_with(&temp.0, |to| copy_checked(from, to, p)).map_err(|e| e.to_string())?;
    crate::fsutil::sync_file(&temp.0).map_err(|e| e.to_string())?;
    crate::fsutil::rename_replace(&temp.0, object).map_err(|e| e.to_string())?;
    crate::fsutil::sync_folder(object.parent().unwrap_or(store));
    Ok(())
}

/// The LFS folder of the repository that the push goes to, as git-lfs 3.8 finds it for a folder: its git directory, then
/// `lfs.storage` of its configuration (a relative one is below the git directory), else `lfs`.
fn store(git: &Git, vault: &Path) -> Result<PathBuf, String> {
    let (address, _) = server::address(git, vault, true)?;
    let dir = git_dir(&folder_of(&address, vault))?;
    let config = crate::fsutil::read_to_string(dir.join("config")).map_err(|e| format!("its configuration could not be read ({e})"))?;
    let own = storage_in(&config).ok_or("its configuration has an include or a value that Shale does not read")?;
    let set = own.or_else(|| person_storage(git, vault)).filter(|s| !s.is_empty());
    Ok(dir.join(set.as_deref().unwrap_or("lfs")))
}

/// `lfs.storage` of the person's or the system's configuration, which holds for the remote's repository too.
fn person_storage(git: &Git, vault: &Path) -> Option<String> {
    let of = |scope: &str| git.run(vault, args!["config", scope, "--includes", "--get", "lfs.storage"]).ok().filter(|o| o.ok).map(|o| o.text());
    of("--global").or_else(|| of("--system"))
}

/// The folder that the address of a folder remote names.
fn folder_of(address: &str, vault: &Path) -> PathBuf {
    let address = address.trim();
    let is_url = address.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("file://"));
    if !is_url {
        return vault.join(address);
    }
    let rest = &address[7..];
    let path = crate::markdown::percent_decode(rest.strip_prefix("localhost").unwrap_or(rest));
    let path = match path.as_bytes() {
        [b'/', drive, b':', ..] if cfg!(windows) && drive.is_ascii_alphabetic() => &path[1..],
        _ => path.as_str(),
    };
    vault.join(path)
}

/// The git directory of the repository at `folder`: of a work tree (`.git`, a folder or a `gitdir:` file) or a bare one;
/// of a linked work tree the one that all its work trees share.
fn git_dir(folder: &Path) -> Result<PathBuf, String> {
    let dot_git = folder.join(".git");
    let dir = if dot_git.is_dir() {
        dot_git
    } else if dot_git.is_file() {
        let text = crate::fsutil::read_to_string(&dot_git).map_err(|e| e.to_string())?;
        folder.join(text.trim().strip_prefix("gitdir:").ok_or("its .git file has no gitdir line")?.trim())
    } else {
        folder.to_path_buf()
    };
    if !dir.join("HEAD").is_file() {
        return Err("its git repository is not found".to_string());
    }
    let dir = match crate::fsutil::read_to_string(dir.join("commondir")) {
        Ok(common) => dir.join(common.trim()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => dir,
        Err(e) => return Err(e.to_string()),
    };
    std::fs::canonicalize(&dir).map(crate::fsutil::plain_path).map_err(|e| e.to_string())
}

/// `lfs.storage` of the text of a configuration file. `None`: it cannot be told from this file alone.
fn storage_in(config: &str) -> Option<Option<String>> {
    let (mut in_lfs, mut found) = (false, None);
    for line in config.lines() {
        let mut line = line.trim();
        if let Some(rest) = line.strip_prefix('[') {
            let (section, after) = rest.split_once(']')?;
            let section = section.trim().to_ascii_lowercase();
            if section.starts_with("include") {
                return None;
            }
            in_lfs = section == "lfs";
            line = after.trim();
        }
        match line.split_once('=') {
            Some((key, value)) if in_lfs && key.trim().eq_ignore_ascii_case("storage") => found = Some(value_of(value)?),
            _ => {}
        }
    }
    Some(found)
}

/// A value as git reads it: quotes, the two escapes `\\` and `\"`, and a comment after it.
fn value_of(value: &str) -> Option<String> {
    let (mut out, mut quoted) = (String::new(), false);
    let mut chars = value.trim().chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' => out.push(chars.next().filter(|n| matches!(n, '\\' | '"'))?),
            '#' | ';' if !quoted => break,
            c => out.push(c),
        }
    }
    (!quoted).then(|| out.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SYNC-250
    #[test]
    fn sync_250_the_store_of_a_folder_remote_is_read_from_its_configuration() {
        assert_eq!(storage_in("[core]\n\tbare = true\n"), Some(None));
        assert_eq!(storage_in("[lfs]\n\tstorage = ../media # here\n"), Some(Some("../media".into())));
        assert_eq!(storage_in("[LFS] Storage=\"a ; b\"\n"), Some(Some("a ; b".into())));
        assert_eq!(storage_in("[lfs \"https://example.org\"]\n\tstorage = x\n"), Some(None));
        assert_eq!(storage_in("[include]\n\tpath = more\n"), None);
        assert_eq!(storage_in("[lfs]\n\tstorage = a\\\n"), None);
    }

    // spec: SYNC-250
    #[test]
    fn sync_250_the_git_directory_of_a_folder_remote_is_found() {
        let root = test_dir::TestDir::new("lfs-folder-gitdir");
        let make = |dir: &Path| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        };
        let real = |dir: &Path| crate::fsutil::plain_path(std::fs::canonicalize(dir).unwrap());
        make(&root.join("bare"));
        make(&root.join("tree").join(".git"));
        make(&root.join("store"));
        std::fs::create_dir_all(root.join("linked")).unwrap();
        std::fs::write(root.join("linked").join(".git"), "gitdir: ../store\n").unwrap();
        assert_eq!(git_dir(&root.join("bare")).unwrap(), real(&root.join("bare")));
        assert_eq!(git_dir(&root.join("tree")).unwrap(), real(&root.join("tree").join(".git")));
        assert_eq!(git_dir(&root.join("linked")).unwrap(), real(&root.join("store")));
        assert!(git_dir(&root.join("nothing")).is_err());
    }
}
