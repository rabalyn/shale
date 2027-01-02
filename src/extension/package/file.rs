//! Reading one package file, which is hostile input until it has passed every check (EXT-026, EXT-032): the size, the
//! checksum, the signature of the owner's key, then an unpacking that cannot write outside its folder, then the
//! manifest and the helper. Nothing here installs: it leaves a verified, unpacked folder, or nothing.

use super::compat;
use super::target::Target;
use crate::digest::sha256_hex;
use crate::unpack::{self as archive, Limits};
use crate::update::check::{parse_checksum, safe_name, Version};
use crate::update::sshsig;
use shale_source_protocol::{Manifest, ProtocolVersion};
use std::path::{Path, PathBuf};

/// The most bytes of a package file (the compressed archive).
pub const MAX_PACKAGE: u64 = 64 << 20;
/// What a package may unpack to (EXT-026): per file, in all and the number of entries.
pub const LIMITS: Limits = Limits { total: 256 << 20, file: 128 << 20, entries: 2000 };
/// The most bytes of `manifest.toml` and of a `.sha256` file.
const MAX_MANIFEST: usize = 256 << 10;
const MAX_SUM: usize = 4 << 10;

pub use super::plain_id;

/// What a package must be, as the index (or the caller) says: its file name and its signature's namespace follow from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expected<'a> {
    pub id: &'a str,
    pub version: &'a str,
    pub target: Target,
}

impl Expected<'_> {
    /// `shale-addon-<id>-<ver>-<os>-<arch>.tar.gz`
    pub fn file_name(&self) -> String {
        format!("shale-addon-{}-{}-{}.tar.gz", self.id, self.version, self.target.name())
    }

    /// `shale-addon/<id>/<ver>/<target>`: a signature of another add-on, version or system does not fit.
    pub fn namespace(&self) -> String {
        format!("shale-addon/{}/{}/{}", self.id, self.version, self.target.name())
    }

    /// The id and the version become part of file and folder names, so they are checked before any is made.
    pub fn check(&self) -> Result<(), String> {
        if !plain_id(self.id) {
            return Err(format!("{:?} is not an add-on id (a-z, 0-9, - and _)", self.id));
        }
        if !safe_name(self.version) || Version::parse(self.version).is_none() {
            return Err(format!("{:?} is not a version", self.version));
        }
        Ok(())
    }
}

/// What the checks need besides the package: the key, the running Shale and the protocols this host speaks.
#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    /// The owner's key (the updater's `sshsig::release_key()`; tests pass their own).
    pub key: &'a [u8; 32],
    pub shale_version: &'a str,
    pub host_protocol: &'a [ProtocolVersion],
}

/// The three files that were downloaded for one package.
#[derive(Clone, Copy, Debug)]
pub struct Downloaded<'a> {
    pub package: &'a Path,
    pub sum: &'a Path,
    pub sig: &'a Path,
}

impl Downloaded<'_> {
    /// Delete the download (what is not there is not an error).
    pub fn delete(&self) {
        for f in [self.package, self.sum, self.sig] {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// A package that passed every check, unpacked.
#[derive(Debug)]
pub struct Unpacked {
    pub manifest: Manifest,
    /// The folder it was unpacked into.
    pub dir: PathBuf,
    /// The helper in it.
    pub helper: PathBuf,
}

/// Check the files of a download for `exp` and unpack them into `dest`, a folder that does not exist yet. On an
/// error nothing is left in `dest` and the error says in words what is wrong; the download is the caller's to delete.
pub fn verify_and_unpack(exp: &Expected, files: &Downloaded, ctx: &Context, dest: &Path) -> Result<Unpacked, String> {
    exp.check()?;
    let name = exp.file_name();
    let bytes = read_package(files.package, &name)?;
    let sum = crate::fsutil::read_small_to_string(files.sum, MAX_SUM).ok_or_else(|| format!("the checksum file of {name} cannot be read"))?;
    let want = parse_checksum(&sum, &name).map_err(|e| format!("{e}: {name} is not installed"))?;
    let got = sha256_hex(&bytes);
    if got != want {
        return Err(format!("{name} is damaged: its SHA-256 is {got}, the checksum file says {want}"));
    }
    let sig = crate::fsutil::read_small_to_string(files.sig, sshsig::MAX_SIG as usize).ok_or_else(|| format!("the signature file of {name} cannot be read"))?;
    sshsig::verify_bytes(&bytes, &sig, ctx.key, &exp.namespace()).map_err(|e| format!("{name} is not signed by the owner of Shale's key: {e}"))?;
    if dest.exists() {
        return Err(format!("{} exists already", dest.display()));
    }
    std::fs::create_dir_all(dest).map_err(|e| format!("{} could not be made ({e})", dest.display()))?;
    unpack(exp, &bytes, ctx, dest).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(dest);
    })
}

fn read_package(path: &Path, name: &str) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("{name} cannot be read ({e})"))?.len();
    if size > MAX_PACKAGE {
        return Err(format!("{name} is larger than {} MB: refused", MAX_PACKAGE >> 20));
    }
    crate::fsutil::read(path).map_err(|e| format!("{name} cannot be read ({e})"))
}

/// The part after the signature: the archive, the manifest against the name, the helper.
fn unpack(exp: &Expected, bytes: &[u8], ctx: &Context, dest: &Path) -> Result<Unpacked, String> {
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Err("a package is a .tar.gz file".into());
    }
    archive::extract_with(bytes, dest, LIMITS)?;
    let text = crate::fsutil::read_small_to_string(dest.join("manifest.toml"), MAX_MANIFEST).ok_or("the package has no readable manifest.toml")?;
    let manifest: Manifest = crate::extension::texts::check_manifest(&text, &crate::extension::texts::Package::downloaded(dest.to_path_buf(), exp.id))?;
    if manifest.id != exp.id {
        return Err(format!("manifest.toml is of the add-on {:?}, the file name says {:?}", manifest.id, exp.id));
    }
    if manifest.version != exp.version {
        return Err(format!("manifest.toml is of version {}, the file name says {}", manifest.version, exp.version));
    }
    if !exp.target.triples().iter().any(|t| manifest.targets.iter().any(|m| m == t)) {
        return Err(format!("manifest.toml does not name a target of {} (it names {:?})", exp.target.name(), manifest.targets));
    }
    shale_source_protocol::check_sinks(&manifest.sinks).map_err(|e| format!("manifest.toml declares a sink that is not valid ({e})"))?;
    compat::same_tag(&manifest.version, ctx.shale_version)?;
    if !compat::speaks(&manifest.protocol, ctx.host_protocol) {
        return Err(format!("it speaks the protocol {} to {}, which this Shale does not: the installed version stays", manifest.protocol.min, manifest.protocol.max));
    }
    // the importers are checked here too (EXT-144): a package whose importer asks for the network, or is declared twice, is not installed
    shale_source_protocol::check_importers(&manifest.importers).map_err(|e| format!("manifest.toml: {e}"))?;
    // and the engines (EXT-220): an unknown output, a limit above its ceiling or an id twice is not installed
    shale_source_protocol::check_engines(&manifest.engines).map_err(|e| format!("manifest.toml: {e}"))?;
    // and the file formats (EXT-340, EXT-342): a bad suffix, a suffix Shale owns, a limit above its ceiling or an id twice is not installed
    shale_source_protocol::check_file_formats(&manifest.file_formats).map_err(|e| format!("manifest.toml: {e}"))?;
    let helper = dest.join(exp.target.helper_name(exp.id));
    match std::fs::symlink_metadata(&helper) {
        Ok(m) if m.is_file() => {}
        _ => return Err(format!("the package has no helper {}", exp.target.helper_name(exp.id))),
    }
    make_executable(&helper)?;
    Ok(Unpacked { manifest, dir: dest.to_path_buf(), helper })
}

/// The helper runs (the modes in the archive are never used); elsewhere than on Unix a file needs nothing.
#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("the helper could not be made a program ({e})"))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<(), String> {
    Ok(())
}
