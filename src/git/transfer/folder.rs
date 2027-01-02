//! The private folder of one transfer (SEC-121): the bare repository that Shale writes for it, and its temporary folder.

use super::super::confine;
use super::positions::Refs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// How old a transfer folder is that a stopped Shale left behind: no transfer takes that long.
pub(super) const LEFT_BEHIND: Duration = Duration::from_secs(2 * 24 * 3600);

/// The private folder of a transfer; it goes with the value.
pub(super) struct Folder(PathBuf);

/// The folder of the transfer repository for copies of objects of the vault; not its `objects`, whose packs are what the server sent.
const LENT: &str = "lent";

/// Where the folders of the transfers are: on the disk, because the first download of a big vault is as big as the vault. On Windows the
/// temporary folder is that (it is in the person's profile); elsewhere it can be a part of the memory, so it is the person's cache folder.
fn root() -> &'static Path {
    #[cfg(windows)]
    {
        confine::temp_dir()
    }
    #[cfg(not(windows))]
    {
        static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        DIR.get_or_init(|| crate::userdirs::cache_dir().and_then(|c| crate::fsutil::private_temp_root_in(&c, "shale-git").ok()).unwrap_or_else(|| confine::temp_dir().to_path_buf()))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    pub fn new() -> Result<Folder, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let random = crate::random::random_bytes(8).map_err(|e| e.to_string())?;
        let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
        sweep(root(), SystemTime::now());
        let dir = root().join(format!("transfer-{}-{name}", NEXT.fetch_add(1, Ordering::Relaxed)));
        crate::fsutil::create_private_dir_new(&dir).map_err(|e| format!("the folder of the transfer could not be made ({}: {e})", dir.display()))?;
        Ok(Folder(dir))
    }

    pub fn repository(&self) -> PathBuf {
        self.0.join("r")
    }

    pub fn temp(&self) -> PathBuf {
        self.0.join("t")
    }

    /// A git configuration of Shale's own for the run, beside its temporary files.
    pub fn configuration(&self, text: &str) -> Result<PathBuf, String> {
        let file = self.temp().join("config");
        crate::fsutil::create_new_scratch(&file, text.as_bytes()).map_err(|e| format!("the settings of the transfer could not be written ({e})"))?;
        Ok(file)
    }

    /// The files of a bare repository. No name or text of the vault goes into `config`; `partial` is a partial clone of the remote.
    pub fn fill(&self, sha256: bool, partial: bool, objects: &Path, refs: &Refs, shallow: Option<&[u8]>) -> Result<(), String> {
        let path = objects.to_str().filter(|p| !p.contains(['\n', '\r'])).ok_or("the path of the vault cannot be given to git (it has a line break or is not UTF-8)")?;
        let repo = self.repository();
        let extensions = [sha256.then_some("\tobjectformat = sha256\n".to_string()), partial.then(|| format!("\tpartialclone = {}\n", super::REMOTE))].into_iter().flatten().collect::<String>();
        let config = format!("[core]\n\trepositoryformatversion = {}\n\tbare = true\n[extensions]\n{extensions}", u8::from(!extensions.is_empty()));
        let packed: String = refs.iter().map(|(name, id)| format!("{id} {name}\n")).collect();
        #[cfg(test)]
        let _aside = shale_fsio::fault::aside();
        let write = || -> std::io::Result<()> {
            for dir in [repo.join("objects").join("info"), repo.join("objects").join("pack"), repo.join("refs"), self.temp()] {
                std::fs::create_dir_all(dir)?;
            }
            // the folder is new and private, and no program has run in it yet: nothing may be there already, a link too, and a run that is
            // interrupted starts again with a new folder, so nothing is synced
            let file = |name: &str, bytes: &[u8]| crate::fsutil::create_new_scratch(&repo.join(name), bytes);
            file("HEAD", b"ref: refs/heads/shale-transfer\n")?;
            file("config", config.as_bytes())?;
            file("packed-refs", packed.as_bytes())?;
            if let Some(bytes) = shallow {
                file("shallow", bytes)?;
            }
            // what the sandbox cannot show git of the vault's objects is copied: a local clone shares its files with the repository it was made from
            let lent = repo.join(LENT);
            std::fs::create_dir_all(&lent)?;
            for shared in crate::sandbox::unreadable_below(objects)? {
                let copy = lent.join(shared.strip_prefix(objects).map_err(std::io::Error::other)?);
                std::fs::create_dir_all(copy.parent().unwrap_or(&lent))?;
                crate::fsutil::copy_new_scratch(&shared, &copy)?;
            }
            file("objects/info/alternates", format!("{}\n../{LENT}\n", path.replace('\\', "/")).as_bytes())
        };
        write().map_err(|e| format!("the transfer repository could not be made ({e})"))
    }
}

/// Remove the transfer folders in `root` that a Shale which was ended in the middle left behind ([`LEFT_BEHIND`]).
pub(super) fn sweep(root: &Path, now: SystemTime) {
    let old = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).is_ok_and(|m| now.duration_since(m).is_ok_and(|age| age > LEFT_BEHIND));
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with("transfer-") && old(&entry) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-121
    #[test]
    fn sec_121_what_lies_in_the_folder_already_is_not_written_through() {
        let dir = test_dir::TestDir::new("transfer-fill");
        let (objects, outside) = (dir.join("objects"), dir.join("outside"));
        std::fs::create_dir_all(&objects).unwrap();
        std::fs::write(&outside, "mine\n").unwrap();
        type Link = fn(&Path, &Path) -> std::io::Result<()>;
        let links: &[Link] = &[
            |target, link| std::fs::hard_link(target, link),
            #[cfg(unix)]
            |target, link| std::os::unix::fs::symlink(target, link),
        ];
        for link in links {
            let folder = Folder::new().unwrap();
            std::fs::create_dir_all(folder.repository()).unwrap();
            link(&outside, &folder.repository().join("config")).unwrap();
            assert!(folder.fill(false, false, &objects, &Refs::new(), None).is_err());
            assert_eq!(std::fs::read_to_string(&outside).unwrap(), "mine\n");
        }
    }
}
