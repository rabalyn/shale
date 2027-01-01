//! The site of a vault, written without a window (`shale export site <out>`, SITE-009, SITE-011…SITE-016,
//! CLI-021), and published (`shale publish site`, SITE-066, SITE-076). The command line is read by
//! `cli/parse.rs`; this is what the commands of `actions/export.rs` call.

use super::{plan, publish, write};
use crate::busy::Cancel;
use crate::git::{credentials, managed, Git};
use crate::media::outside::Library;
use crate::one_state::{self, Side};
use crate::shapes::makers::Lookup;
use crate::vault::Vault;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The side a command reads the vault from (DATA-040).
fn side(data_dir: &Option<PathBuf>) -> Side<'_> {
    data_dir.as_deref().map_or(Side::Window, Side::Command)
}

/// What an export is asked for (SITE-012): the vault, the output folder and whether it is a dry run.
#[derive(Debug, PartialEq)]
pub struct Args {
    /// The data folder of this computer when the command runs in a process of its own, none in the window (DATA-040).
    pub data_dir: Option<PathBuf>,
    pub vault: PathBuf,
    pub out: PathBuf,
    pub dry_run: bool,
    /// without the line of the makers below the drawings (SHAPE-113)
    pub no_notices: bool,
}

/// What an export wrote, or would write (SITE-015).
#[derive(Debug, PartialEq, Eq)]
pub struct Counts {
    pub notes: usize,
    pub media: usize,
    pub links: usize,
    pub plain: usize,
}

/// `path` made absolute with its existing part resolved (links, `..`), also when it does not exist yet.
fn resolved(path: &Path) -> PathBuf {
    let Ok(abs) = std::path::absolute(path) else { return path.to_path_buf() };
    let (mut head, mut tail) = (abs.clone(), Vec::new());
    loop {
        if let Ok(real) = head.canonicalize() {
            return tail.iter().rev().fold(real, |p, part| p.join(part));
        }
        match head.file_name().map(|n| n.to_os_string()) {
            Some(name) => {
                tail.push(name);
                head.pop();
            }
            None => return abs,
        }
    }
}

pub(super) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The summary line (SITE-015): what was written, and how many links became plain text.
pub fn summary(e: &plan::Export, dry_run: bool) -> String {
    counts(if dry_run { "Would write" } else { "Wrote" }, e.notes.len(), e.media.len(), e.links, e.plain)
}

/// "Wrote 2 notes, 0 media files and 1 link; 1 link became plain text." for the verb and the counts.
pub(super) fn counts(verb: &str, notes: usize, media: usize, links: usize, plain: usize) -> String {
    format!("{verb} {}, {} and {}; {} became plain text.", plural(notes, "note", "notes"), plural(media, "media file", "media files"), plural(links, "link", "links"), plural(plain, "link", "links"),)
}

/// Run the export: the plan, then the listing or the files. Says what it did on `out`, the warnings on `err`.
/// `web_images` includes the images from the web whatever `publish.web_images` of the vault says: the command line's `--web-images` (EDIT-186, CLI-036).
pub fn export(args: &Args, libraries: &[Library], makers: &Lookup, web_images: bool, cancel: &Cancel, out: &mut dyn Write, err: &mut dyn Write) -> Result<Counts, String> {
    if !args.vault.is_dir() {
        return Err(format!("{} is not a folder", args.vault.display()));
    }
    let (vault_dir, target) = (resolved(&args.vault), resolved(&args.out));
    if target.starts_with(&vault_dir) {
        return Err(format!("the output folder {} is in the vault, which an export never changes", args.out.display()));
    }
    // the plan and every file it copies are from one state of the vault (DATA-040); the output folder is touched only after that
    let waiting = |err: &mut dyn Write| {
        let _ = writeln!(err, "shale: waiting for the files of the vault, which are busy");
    };
    let err_cell = std::cell::RefCell::new(&mut *err);
    let (export, staged) = one_state::read(&vault_dir, side(&args.data_dir), &|| cancel.is_cancelled(), &|| waiting(&mut **err_cell.borrow_mut()), || {
        let mut vault = Vault::open_existing(&vault_dir).map_err(|e| format!("could not open {}: {e}", args.vault.display()))?;
        vault.set_libraries(libraries);
        // no window gives the colours of the people here (PPL-019)
        crate::people::colour::export::use_vault(&vault);
        let mut export = plan::build_with(&vault, web_images, makers, cancel)?;
        if args.no_notices {
            export.leave_out_notices();
        }
        let staged = if args.dry_run { None } else { Some(write::stage(&export, &args.out)?) };
        Ok::<_, String>((export, staged))
    })?;
    for w in &export.warnings {
        let _ = writeln!(err, "shale: warning: {w}");
    }
    if let Some(why) = &export.empty_because {
        let _ = writeln!(out, "{why}.");
    }
    if let Some(staged) = staged {
        // the last look before an earlier export is replaced
        plan::refuse_stopped(cancel)?;
        staged.move_in(&export)?;
    } else {
        for (note, content) in &export.notes {
            let _ = writeln!(out, "note {note} -> content/{content}");
        }
        for media in &export.media {
            let _ = writeln!(out, "media {media}");
        }
        // a site without a note has the generated hello-world page (SITE-001)
        if export.notes.is_empty() {
            for f in export.files.iter().filter(|f| f.path.starts_with("content/")) {
                let _ = writeln!(out, "page {}", f.path);
            }
        }
    }
    let _ = writeln!(out, "{}", summary(&export, args.dry_run));
    Ok(Counts { notes: export.notes.len(), media: export.media.len(), links: export.links, plain: export.plain })
}

/// What a publish is asked for (SITE-066): the vault, and whether it takes over a target that
/// another vault published to (SITE-074).
#[derive(Debug, PartialEq)]
pub struct PublishArgs {
    /// As [`Args::data_dir`].
    pub data_dir: Option<PathBuf>,
    pub vault: PathBuf,
    pub take_over: bool,
    /// The person wants a site without a note to replace the published one (SITE-109).
    pub without_notes: bool,
    /// The person confirms on this computer that the vault publishes to the address of its
    /// settings, which come with the vault (SEC-030).
    pub confirm_target: bool,
    /// The person checked the personal data in the notes (SITE-092), so the publish does not stop for it.
    pub personal_data_checked: bool,
    /// Without the line of the makers below the drawings, for this publish only (SHAPE-113).
    pub no_notices: bool,
    /// Only look: say what the check for personal data finds and what would be published, write and push nothing (SITE-101).
    pub dry_run: bool,
}

/// Why `shale publish site` did not publish: refused because of personal data nobody checked or a site without notes over an earlier
/// one (the exit code of a refusal, SITE-101, SITE-109), or failed.
#[derive(Debug, PartialEq, Eq)]
pub enum PublishError {
    /// the notes hold what looks like personal data and the flag `--personal-data-checked` was not given, or the site has no note and
    /// `--without-notes` was not given
    Refused(String),
    Failed(String),
}

impl std::fmt::Display for PublishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PublishError::Refused(m) | PublishError::Failed(m) => f.write_str(m),
        }
    }
}

impl From<String> for PublishError {
    fn from(m: String) -> PublishError {
        PublishError::Failed(m)
    }
}

/// Publish the vault (SITE-066): the progress and the warnings on `err`, the summary on `out`.
pub fn publish(args: &PublishArgs, git: &Git, (libraries, makers): (&[Library], &Lookup), base: &Path, cancel: &Cancel, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), PublishError> {
    if !args.vault.is_dir() {
        return Err(format!("{} is not a folder", args.vault.display()).into());
    }
    let vault = resolved(&args.vault);
    if args.dry_run {
        return personal_dry_run(&vault, libraries, makers, base, out, err);
    }
    if let Some((url, branch)) = publish::unconfirmed_target(&vault, base)? {
        if !args.confirm_target {
            return Err(format!("{} Publish again with --confirm-target if the address is yours.", publish::unconfirmed_words(&url, &branch)).into());
        }
        publish::confirm_target(&vault, base, &url, &branch)?;
    }
    // no window gives the colours of the people here (PPL-019)
    crate::people::colour::export::use_root(&vault)?;
    let request = publish::Request {
        vault: &vault,
        libraries,
        makers,
        base,
        device: &crate::git::host_name(),
        take_over: args.take_over,
        without_notes: args.without_notes,
        checked: args.personal_data_checked,
        notices: !args.no_notices,
        side: side(&args.data_dir),
    };
    let err = std::cell::RefCell::new(err);
    let step = |s: &str| {
        let _ = writeln!(err.borrow_mut(), "shale: {s}");
    };
    let done = publish::publish(git, &request, cancel, &step).map_err(|f| match f {
        publish::Failure::Personal(_) | publish::Failure::NoNotes(_) => PublishError::Refused(f.words()),
        other => PublishError::Failed(other.words()),
    })?;
    let err = err.into_inner();
    for w in &done.summary.warnings {
        let _ = writeln!(err, "shale: warning: {w}");
    }
    if let Some(why) = &done.summary.empty_because {
        let _ = writeln!(out, "{why}.");
    }
    let _ = writeln!(out, "{}", done.summary.line());
    Ok(())
}

/// The git of this device as the window runs it (SYNC-024) with Shale as its askpass helper (SYNC-054).
pub(crate) fn device_git(choice: managed::GitChoice) -> Git {
    let mut git = managed::selected_git(choice, crate::userdirs::data_dir().as_deref(), std::env::var_os("PATH").as_deref());
    if let Ok(exe) = std::env::current_exe() {
        credentials::attach(&mut git, &exe);
    }
    git
}

/// `shale publish site --dry-run` (SITE-101): the notes that would be published and what the check for personal data finds
/// in them, each finding with whether it was allowed before. Nothing is written, nothing is pushed, no address is contacted.
fn personal_dry_run(vault: &Path, libraries: &[Library], makers: &Lookup, base: &Path, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), PublishError> {
    let request = publish::Request { vault, libraries, makers, base, device: &crate::git::host_name(), take_over: false, without_notes: false, checked: false, notices: true, side: Side::Window };
    let err = std::cell::RefCell::new(err);
    let step = |s: &str| {
        let _ = writeln!(err.borrow_mut(), "shale: {s}");
    };
    let (notes, found) = publish::personal_dry_run(&request, &Cancel::default(), &step).map_err(|f| f.words())?;
    let open = found.iter().filter(|(_, allowed)| !allowed).count();
    for (f, allowed) in &found {
        let _ = writeln!(out, "{}{}", f.words(), if *allowed { " (checked before)" } else { "" });
    }
    let _ = writeln!(
        out,
        "Would publish {}. {}, {} not checked yet. The check looks for e-mail addresses, phone numbers, IBANs, card numbers, postal addresses and the names and addresses of the contacts of this vault; it does not look into pictures or PDFs, and it does not find everything.",
        plural(notes, "note", "notes"),
        plural(found.len(), "finding", "findings"),
        open
    );
    Ok(())
}
