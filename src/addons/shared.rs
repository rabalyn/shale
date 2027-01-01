//! The neutral folder for a file that a cleanup must keep (ADDON-032 to ADDON-034, ADR-0063 §6 and §7, #999).
//!
//! A cleanup that the person switched on (the Zammad retention, ZAM-046 to ZAM-049) trashes a source's file only when
//! no other note links to it. A file that another note still links to goes to
//! `<addons folder>/shared/data/<YYYY>/<MM>/<sha256 hex>.<ext>` (the month of the move, ADDON-032), and every link to
//! it in the vault is rewritten with the routine of rename (VAULT-016, ADDON-033).
//!
//! The move is **per file** and in this order, so a crash loses nothing and a rerun finishes the job (ADDON-022,
//! ADR-0003): a copy under a temporary name, a check of size and SHA-256, the copy given its name, the links
//! rewritten ([`Vault::redirect_links`]), a last look that no note still links to the original and that it still has the
//! bytes of the copy, and only then the original goes to the vault's trash (a file saved meanwhile stays where it is, #1877). **This module is the second exception to ADDON-024** (a source never moves, deletes or
//! trashes a file; ADDON-034): the one place besides `addons/migrate.rs`, `addons/retire.rs` (the `vault/retire` of an add-on,
//! EXT-102) and `zammad/retention.rs` (until the app switches to the add-on).
//!
//! `shared` is a reserved name below the addons folder (ADDON-037, [`SHARED_DIR`]): no source folder is called so.

use super::layout::{self, Month};
use crate::git::TreeGuard;
use crate::vault::{rel_to_string, Vault};
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

/// The folder below the addons folder that no source may use (ADDON-037).
pub const SHARED_DIR: &str = "shared";

/// The ending of a copy that is not checked yet; a leftover of a crash is removed by the next move of the file.
const TMP_SUFFIX: &str = ".shale-copy";

/// The folder of the shared files of one month below the addons folder `addons` (vault-relative):
/// `<addons>/shared/data/<YYYY>/<MM>` (ADDON-032).
pub fn shared_dir(addons: &Path, month: Month) -> PathBuf {
    layout::data_dir(&addons.join(SHARED_DIR), month)
}

/// The name of a shared file: the SHA-256 and the extension the file had (`<hash>.pdf`, ADDON-032).
pub fn shared_name(hash: &str, original: &Path) -> String {
    match original.extension() {
        Some(ext) => format!("{hash}.{}", ext.to_string_lossy()),
        None => hash.to_string(),
    }
}

/// Whether the vault-relative `rel` lies in the shared folder of the addons folder `addons`.
pub fn is_shared(addons: &Path, rel: &Path) -> bool {
    rel.starts_with(addons.join(SHARED_DIR))
}

/// Whether a note other than `except` links to the file `file` (the link index decides, not the folder, ADR-0063 §6).
pub fn linked_by_others(vault: &Vault, file: &Path, except: &Path) -> bool {
    vault.backlinks(file).iter().any(|(src, _)| src != except)
}

/// The size and the SHA-256 (lower case hex) of a file, read in blocks.
fn size_and_hash(path: &Path) -> io::Result<(u64, String)> {
    let mut file = crate::fsutil::open_read(path)?;
    let mut ctx = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let (mut buf, mut size) = (vec![0u8; 64 * 1024], 0u64);
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, ctx.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect()))
}

/// Move the file `rel` (vault-relative) to the shared folder of the addons folder `addons` for `month` and point every
/// link to it at the new place (ADDON-032, ADDON-033). Returns the file's path afterwards; a file that lies in the shared
/// folder already stays where it is. An error says why the file stayed or was left half moved; the original is removed
/// last, so a rerun finishes the move and nothing is lost (a note that could not be rewritten, because another program
/// changed it meanwhile, keeps the original in place).
pub fn move_to_shared(tree: &TreeGuard, vault: &mut Vault, rel: &Path, addons: &Path, month: Month) -> Result<PathBuf, String> {
    if is_shared(addons, rel) {
        return Ok(rel.to_path_buf());
    }
    let root = vault.root.clone();
    let name = rel.display();
    let abs = vault.abs_checked(rel).map_err(|e| format!("{name}: {e}"))?;
    if !fs::symlink_metadata(&abs).is_ok_and(|m| m.is_file()) {
        return Err(format!("{name} is not a file in the vault"));
    }
    let (size, hash) = size_and_hash(&abs).map_err(|e| format!("could not read {name}: {e}"))?;
    let target = shared_dir(addons, month).join(shared_name(&hash, rel));
    let target_abs = vault.abs_checked(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    if let Some(dir) = target_abs.parent() {
        crate::vault::write_path(&root, dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        crate::fsutil::make_dirs_in(&root, dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    }
    if target_abs.exists() {
        // an earlier run got this far (or the same bytes were shared before): the name is the hash, so it must still be it
        let (have, got) = size_and_hash(&target_abs).map_err(|e| format!("could not read {}: {e}", target.display()))?;
        if (have, got.as_str()) != (size, hash.as_str()) {
            return Err(format!("{} is there already but is not the same file, so {name} stays", target.display()));
        }
    } else {
        let tmp = PathBuf::from(format!("{}{TMP_SUFFIX}", rel_to_string(&target)));
        let tmp_abs = root.join(&tmp);
        // a leftover of a crash is ours and incomplete
        if tmp_abs.exists() {
            fs::remove_file(&tmp_abs).map_err(|e| format!("could not remove {}: {e}", tmp.display()))?;
        }
        crate::fsutil::copy_new(&abs, &tmp_abs).map_err(|e| format!("could not copy {name}: {e}"))?;
        let checked = size_and_hash(&tmp_abs).is_ok_and(|(s, h)| (s, h.as_str()) == (size, hash.as_str()));
        if !checked {
            let _ = fs::remove_file(&tmp_abs);
            return Err(format!("the copy of {name} differs from the original, so it was not kept"));
        }
        crate::fsutil::rename_noreplace(&tmp_abs, &target_abs).map_err(|e| format!("could not name the copy of {name}: {e}"))?;
    }
    // the copy is of the bytes hashed above: a file saved since then keeps its place and its links (#1877)
    let same = |p: &Path| size_and_hash(p).map(|(s, h)| (s, h.as_str()) == (size, hash.as_str()));
    if !same(&abs).map_err(|e| format!("could not read {name}: {e}"))? {
        return Err(format!("{name} was changed while it was copied, so it stays"));
    }
    vault.redirect_links(tree, rel, &target).map_err(|e| format!("could not rewrite the links to {name}: {e}"))?;
    if let Some((note, why)) = vault.failed_rewrites.first() {
        return Err(format!("the link in {} to {name} could not be rewritten ({why}), so {name} stays", note.display()));
    }
    if let Some((note, _)) = vault.backlinks(rel).first() {
        return Err(format!("{} still links to {name}, so it stays", note.display()));
    }
    // the last look, right before the original goes: into the trash, so that a save in this very moment is kept too
    let changed = || format!("{name} was changed while it was moved, so it stays with its new content; the links lead to {}, which has the content of before", target.display());
    if !same(&abs).map_err(|e| format!("could not read {name}: {e}"))? {
        return Err(changed());
    }
    // no way into the trash (the folder is a mount of its own): put aside, compared once more, and only then removed
    let gone = crate::vault::move_to_trash(tree, &root, rel).is_ok() || crate::fsutil::remove_if_in(&root, &abs, same).map_err(|e| format!("could not remove {name} after the copy: {e}"))?;
    if !gone {
        return Err(changed());
    }
    vault.rescan();
    // the file Shale wrote is in the hash index at once (IMP-100); the entry of the removed original is dropped by the
    // next scan's `observe`, and until then `lookup` finds the file gone and drops it too (IMP-101)
    crate::media::dedup::record(&root, &target);
    let _ = crate::media::dedup::flush(&root);
    Ok(target)
}
