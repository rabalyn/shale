//! The files of an add-on's package that the core reads itself: its language files and, for other parts of the host, any
//! file named by a plain name. A downloaded add-on has its own folder (`<program folder>/<name>`, `i18n/<tag>.ftl`); a
//! shipped one shares the folder of the program, so there its files carry its name (`shale-source-<id>.<name>`,
//! `shale-source-<id>.i18n/<tag>.ftl`), as its data folders do (EXT-272). A package is untrusted: plain names only, no
//! link is followed, and a file has a size limit.

use crate::extension::package::installer::{shipped_data_name, Installer};
use crate::i18n::Failed;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The largest file of a package that is read here.
pub const MAX_PACKAGE_FILE: u64 = 1 << 20;
/// The most files of the person's own folder for one add-on.
const MAX_DROP_INS: usize = 64;
/// The longest file name, in bytes.
const MAX_NAME: usize = 128;
/// The folder of the language files.
const LANGUAGE_DIR: &str = "i18n";

/// Where the files of one add-on are.
#[derive(Debug, Clone)]
pub struct Package {
    dir: PathBuf,
    id: String,
    shipped: bool,
}

/// Whether `name` is a file name and nothing else.
fn plain_file_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && !name.starts_with('.') && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The bytes of the plain file at `path`, at most [`MAX_PACKAGE_FILE`]; none for a link, a folder or a larger file.
fn read_plain(path: &Path) -> Option<Vec<u8>> {
    let file = crate::fsutil::open_plain_file(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_PACKAGE_FILE + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MAX_PACKAGE_FILE).then_some(bytes)
}

/// Whether `path` is a folder itself, not a link to one.
fn is_real_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// The person's own language files for add-on `id` (LANG-022): `<config>/shale/i18n/addons/<id>/<tag>.ftl`.
fn drop_ins(id: &str) -> (Vec<(String, Vec<u8>)>, Vec<Failed>) {
    let (mut files, mut failed) = (Vec::new(), Vec::new());
    let Some(config) = crate::userdirs::config_dir().filter(|_| plain_file_name(id)) else { return (files, failed) };
    let Ok(entries) = std::fs::read_dir(config.join("shale").join(LANGUAGE_DIR).join("addons").join(id)) else { return (files, failed) };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ftl")).collect();
    paths.sort();
    for path in paths.into_iter().take(MAX_DROP_INS) {
        let tag = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match read_plain(&path) {
            Some(bytes) => files.push((tag, bytes)),
            None => failed.push(Failed { file: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), reason: "it is not a plain file of at most 1 MiB".to_string() }),
        }
    }
    (files, failed)
}

impl Package {
    /// The files of a helper that ships in `dir`, beside the program.
    pub fn shipped(dir: PathBuf, id: &str) -> Package {
        Package { dir, id: id.to_string(), shipped: true }
    }

    /// The files of a package that is unpacked in `dir`.
    pub fn downloaded(dir: PathBuf, id: &str) -> Package {
        Package { dir, id: id.to_string(), shipped: false }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(if self.shipped { shipped_data_name(&self.id, name) } else { name.to_string() })
    }

    /// The file `name` of the package, a plain name.
    pub fn file(&self, name: &str) -> Option<Vec<u8>> {
        if !plain_file_name(name) || !plain_file_name(&self.id) {
            return None;
        }
        read_plain(&self.path(name))
    }

    /// The file of the language `tag`.
    pub(super) fn language_file(&self, tag: &str) -> Option<Vec<u8>> {
        let name = format!("{tag}.ftl");
        let folder = self.path(LANGUAGE_DIR);
        if !plain_file_name(&name) || !plain_file_name(&self.id) || !is_real_folder(&folder) {
            return None;
        }
        read_plain(&folder.join(name))
    }

    /// The language files to make the space from, those of the package for `languages` and then the person's own, and the
    /// ones that cannot be read.
    pub(super) fn language_files(&self, languages: &[String]) -> (Vec<(String, Vec<u8>)>, Vec<Failed>) {
        let (mut files, mut failed) = (Vec::new(), Vec::new());
        for tag in languages.iter().take(shale_source_protocol::MAX_LANGUAGES) {
            match self.language_file(tag) {
                Some(bytes) => files.push((tag.clone(), bytes)),
                None => {
                    let tag: String = tag.chars().filter(|c| !c.is_control()).take(35).collect();
                    failed.push(Failed { file: format!("{tag}.ftl"), reason: "it is not in the package as a plain file of at most 1 MiB".to_string() });
                }
            }
        }
        let (own, own_failed) = drop_ins(&self.id);
        files.extend(own);
        failed.extend(own_failed);
        (files, failed)
    }
}

/// Where the files of the installed add-on `id` are.
pub fn package_of(installer: &dyn Installer, id: &str) -> Option<Package> {
    let dir = installer.helper(id)?.parent()?.to_path_buf();
    Some(if installer.ships(id) { Package::shipped(dir, id) } else { Package::downloaded(dir, id) })
}
