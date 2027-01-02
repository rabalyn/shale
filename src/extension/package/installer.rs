//! The installer behind a trait (EXT-037): the in-app one downloads on Linux and Windows (EXT-081) and also lists the
//! helpers that ship next to the executable (EXT-083), and the one for a
//! build that ships its add-ons (the app bundle on macOS, EXT-036; Flatpak extensions later) refuses an install and
//! lists what the build ships (EXT-083). Which one a system gets is a value ([`Kind::choose`]).

#[cfg(test)]
use super::file::{Context, Downloaded, Expected};
use super::plain_id;
use super::store::Store;
#[cfg(test)]
use super::store::{Installed, Outcome, Staged};
use super::target::Target;
use crate::extension::texts;
use crate::update::kind::Os;
use shale_source_protocol::Manifest;
use std::path::PathBuf;

/// The most bytes of the manifest file that ships beside a helper (the store reads a downloaded one with the same limit).
const MAX_MANIFEST: usize = 256 << 10;

/// The name of the manifest that ships beside the helper `shale-source-<id>` (EXT-106): `shale-source-<id>.toml`, in the folder of the
/// helper. The crate's build puts it there (`crates/shale-addon-<id>/build.rs`) and the packaging scripts copy both.
pub fn shipped_manifest_name(id: &str) -> String {
    format!("shale-source-{id}.toml")
}

/// The name of the data folder that ships beside the helper `shale-source-<id>` for the `[catalogue]` table of its manifest (EXT-272):
/// `shale-source-<id>.<dir>`. A shipped helper shares its folder with the program and with the other helpers, so the folder carries the
/// helper's name; the crate's build puts it there and the packaging scripts copy it with the helper.
pub fn shipped_data_name(id: &str, dir: &str) -> String {
    format!("shale-source-{id}.{dir}")
}

/// The data folder `dir` (a plain name, checked by the caller) of add-on `id`: beside a shipped helper it is [`shipped_data_name`], in the
/// package folder of a downloaded add-on it is `dir` itself. `None` when the add-on has no helper. The folder may not exist, and nothing in
/// it is trusted (EXT-272).
pub fn data_dir(installer: &dyn Installer, id: &str, dir: &str) -> Option<PathBuf> {
    let parent = installer.helper(id)?.parent()?.to_path_buf();
    Some(if installer.ships(id) { parent.join(shipped_data_name(id, dir)) } else { parent.join(dir) })
}

/// How add-ons come to a system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Downloaded from the signed index and installed by the app (Linux and Windows).
    InApp,
    /// The helpers are in the app bundle and update with the app (macOS).
    MacBundle,
    /// The build is a Flatpak: add-ons are Flatpak extensions and the in-app installer is off.
    Flatpak,
}

impl Kind {
    /// Flatpak wins over the system, then macOS ships in the bundle, everything else installs in the app.
    pub fn choose(os: Os, flatpak: bool) -> Kind {
        if flatpak {
            Kind::Flatpak
        } else if os == Os::Mac {
            Kind::MacBundle
        } else {
            Kind::InApp
        }
    }

    /// Why this kind installs nothing, or none when it does.
    pub fn refusal(self) -> Option<&'static str> {
        match self {
            Kind::InApp => None,
            Kind::MacBundle => Some("on macOS the add-ons are part of the app and update with it, so nothing is downloaded or installed here"),
            Kind::Flatpak => Some("this build gets its add-ons from Flatpak: install and update them with Flatpak"),
        }
    }
}

/// An add-on that is installed or shipped, at its version.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Shipped {
    pub id: String,
    pub version: String,
}

/// One install: the package to expect, the three downloaded files, the checks' context, and whether the person already
/// agreed to what an update adds (EXT-028). Built for tests only until the download of #1028 (EXT-027).
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub expected: Expected<'a>,
    pub files: Downloaded<'a>,
    pub context: Context<'a>,
    pub consent: bool,
}

pub trait Installer {
    fn kind(&self) -> Kind;
    /// Install the downloaded package (index entries only: there is no other way in), or ask again. Built for tests only
    /// until the download of #1028 (EXT-027), as are `confirm` and `cancel`.
    #[cfg(test)]
    fn install(&self, request: &Request) -> Result<Outcome, String>;
    /// Install a package that asked again, after the person agreed.
    #[cfg(test)]
    fn confirm(&self, staged: Staged) -> Result<Installed, String>;
    /// Drop a package that asked again, after the person said no.
    #[cfg(test)]
    fn cancel(&self, staged: Staged);
    /// What is installed (in-app) or shipped (the other kinds).
    fn installed(&self) -> Vec<Shipped>;
    /// The helper executable of add-on `id`: where the launcher gets its program from.
    fn helper(&self, id: &str) -> Option<PathBuf>;
    /// Whether add-on `id` is one of the helpers that ship with the app (EXT-083), as against a downloaded one.
    fn ships(&self, id: &str) -> bool;
    /// The manifest of an installed add-on (its capabilities, EXT-009): a downloaded one's, or for a shipped helper the file
    /// `shale-source-<id>.toml` next to it (EXT-106, so what it may do and its account schema are known before it runs); none
    /// for an add-on that is not installed, or a shipped helper without a readable manifest of its own id.
    fn manifest(&self, id: &str) -> Option<Manifest>;
    /// [`Installer::manifest`] with its labels in English, for a manifest with texts of its own; none else (LANG-028).
    fn english_manifest(&self, _id: &str) -> Option<Manifest> {
        None
    }
}

/// The helpers `shale-source-<id>` in one folder, built from the same tag as the app and so at Shale's own version
/// (EXT-083).
struct Shipping {
    dir: PathBuf,
    shale_version: String,
    target: Target,
}

impl Shipping {
    fn new(dir: PathBuf, shale_version: &str, target: Target) -> Shipping {
        Shipping { dir, shale_version: shale_version.to_string(), target }
    }

    /// The shipped add-ons, by id.
    fn list(&self) -> Vec<Shipped> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut found: Vec<Shipped> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_prefix("shale-source-")?;
                let id = id.strip_suffix(".exe").filter(|_| self.target.os == Os::Windows).unwrap_or(id);
                (plain_id(id) && self.target.helper_name(id) == name && e.path().is_file()).then(|| Shipped { id: id.to_string(), version: self.shale_version.clone() })
            })
            .collect();
        found.sort();
        found
    }

    fn helper(&self, id: &str) -> Option<PathBuf> {
        let helper = self.dir.join(self.target.helper_name(id));
        (plain_id(id) && helper.is_file()).then_some(helper)
    }

    /// The manifest beside the helper of `id` (EXT-106): it must be a manifest, and of this add-on.
    fn manifest(&self, id: &str) -> Option<Manifest> {
        let (text, package) = self.manifest_text(id)?;
        texts::read_manifest(&text, &package).ok().filter(|m| m.id == id)
    }

    fn english_manifest(&self, id: &str) -> Option<Manifest> {
        let (text, package) = self.manifest_text(id)?;
        texts::english_manifest(&text, &package).filter(|m| m.id == id)
    }

    fn manifest_text(&self, id: &str) -> Option<(String, texts::Package)> {
        self.helper(id)?;
        let text = crate::fsutil::read_small_to_string(self.dir.join(shipped_manifest_name(id)), MAX_MANIFEST)?;
        Some((text, texts::Package::shipped(self.dir.clone(), id)))
    }
}

/// Downloads into [`Store`]. A helper that ships next to the app's executable (EXT-083) is listed as installed at
/// Shale's version, wins over a downloaded version of the same id, and is not installed over.
pub struct InAppInstaller {
    store: Store,
    target: Target,
    shipping: Shipping,
}

impl InAppInstaller {
    /// `shipped_dir` is the folder of the app's executable.
    pub fn new(store: Store, target: Target, shipped_dir: PathBuf, shale_version: &str) -> InAppInstaller {
        InAppInstaller { store, target, shipping: Shipping::new(shipped_dir, shale_version, target) }
    }
}

impl Installer for InAppInstaller {
    fn kind(&self) -> Kind {
        Kind::InApp
    }

    #[cfg(test)]
    fn install(&self, request: &Request) -> Result<Outcome, String> {
        if self.shipping.helper(request.expected.id).is_some() {
            return Err(format!("{} ships with the app and updates with it, so it is not installed here", request.expected.id));
        }
        self.store.install(&request.expected, &request.files, &request.context, request.consent)
    }

    #[cfg(test)]
    fn confirm(&self, staged: Staged) -> Result<Installed, String> {
        self.store.commit(staged)
    }

    #[cfg(test)]
    fn cancel(&self, staged: Staged) {
        self.store.discard(staged);
    }

    fn installed(&self) -> Vec<Shipped> {
        let mut found = self.shipping.list();
        let downloaded = self.store.state().map(|s| s.installed).unwrap_or_default();
        let new: Vec<Shipped> = downloaded.into_iter().filter(|(id, _)| !found.iter().any(|s| &s.id == id)).map(|(id, version)| Shipped { id, version }).collect();
        found.extend(new);
        found.sort();
        found
    }

    fn helper(&self, id: &str) -> Option<PathBuf> {
        self.shipping.helper(id).or_else(|| self.store.helper(id, self.target))
    }

    fn ships(&self, id: &str) -> bool {
        self.shipping.helper(id).is_some()
    }

    fn manifest(&self, id: &str) -> Option<Manifest> {
        if self.ships(id) {
            return self.shipping.manifest(id);
        }
        self.store.manifest_of(id)
    }

    fn english_manifest(&self, id: &str) -> Option<Manifest> {
        if self.ships(id) {
            return self.shipping.english_manifest(id);
        }
        self.store.english_manifest_of(id)
    }
}

/// A build that ships all its helpers in one folder: refuses installs.
pub struct BundledInstaller {
    kind: Kind,
    shipping: Shipping,
}

impl BundledInstaller {
    /// `dir` is the folder with the `shale-source-<id>` files of the build (EXT-083); they are built from the same tag as
    /// the app, so they are at `shale_version`.
    pub fn new(kind: Kind, dir: PathBuf, shale_version: &str, target: Target) -> BundledInstaller {
        BundledInstaller { kind, shipping: Shipping::new(dir, shale_version, target) }
    }

    #[cfg(test)]
    fn reason(&self) -> String {
        self.kind.refusal().unwrap_or("this build ships its add-ons").to_string()
    }
}

impl Installer for BundledInstaller {
    fn kind(&self) -> Kind {
        self.kind
    }

    #[cfg(test)]
    fn install(&self, _: &Request) -> Result<Outcome, String> {
        Err(self.reason())
    }

    #[cfg(test)]
    fn confirm(&self, _: Staged) -> Result<Installed, String> {
        Err(self.reason())
    }

    #[cfg(test)]
    fn cancel(&self, _: Staged) {}

    fn installed(&self) -> Vec<Shipped> {
        self.shipping.list()
    }

    fn helper(&self, id: &str) -> Option<PathBuf> {
        self.shipping.helper(id)
    }

    fn ships(&self, id: &str) -> bool {
        self.shipping.helper(id).is_some()
    }

    fn manifest(&self, id: &str) -> Option<Manifest> {
        self.shipping.manifest(id)
    }

    fn english_manifest(&self, id: &str) -> Option<Manifest> {
        self.shipping.english_manifest(id)
    }
}

/// The installer of `kind`: the in-app one on `store`, or one that ships its helpers in `bundled_dir` (for the in-app
/// one: the helpers next to the app's executable, EXT-083).
pub fn installer(kind: Kind, store: Store, target: Target, shale_version: &str, bundled_dir: PathBuf) -> Box<dyn Installer + Send> {
    match kind {
        Kind::InApp => Box::new(InAppInstaller::new(store, target, bundled_dir, shale_version)),
        Kind::MacBundle | Kind::Flatpak => Box::new(BundledInstaller::new(kind, bundled_dir, shale_version, target)),
    }
}
