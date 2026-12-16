//! The input folder of a run (EXT-134): one entry is copied into it when the helper asks (`sink/open`), never the whole plan. The helper reads
//! it only (the sandbox makes it read-only, EXT-136); the host removes it when the run ends, also after an error or a cancel. The total of copied bytes of a run is capped.

use super::plan::{Content, Plan};
use shale_source_protocol::{EntryKind, SinkOpen, SinkOpened};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The copies of one run.
#[derive(Debug)]
pub struct Spool {
    dir: PathBuf,
    plan: Plan,
    cap: u64,
    copied: u64,
    /// The entries copied so far: (key, block) to the name of the copy.
    opened: HashMap<(String, Option<u32>), String>,
    /// How many copies were made (the count of work the tests assert on).
    pub copies: usize,
    /// A push of only some notes (EXT-151): the only keys `sink/open` serves, the chosen notes and the files they show.
    only: Option<HashSet<String>>,
}

impl Spool {
    /// The spool of a run whose input folder is `dir` (made when the first entry is opened). `cap` is the most bytes the run copies:
    /// [`MAX_COPIED_BYTES`] for a real run, a small number in a test.
    pub fn new(dir: PathBuf, plan: Plan, cap: u64) -> Spool {
        Spool { dir, plan, cap, copied: 0, opened: HashMap::new(), copies: 0, only: None }
    }

    /// The plan of the run, for `sink/entries`.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Limits the run to a push of only the notes `only` (EXT-151): `sink/open` then serves those notes, their `render` entries and the files
    /// they show, and refuses any other key with a reason. The plan stays whole for `sink/entries`.
    pub fn restrict(&mut self, only: &[String]) {
        self.only = Some(self.plan.open_only(only));
    }

    /// Answers `sink/open`: copies the entry into the input folder and says where. A key outside the plan is refused, so is a copy that would
    /// take the run over its cap; an entry opened twice is copied once. The copy is checked against the hash of the plan: a file that changed
    /// since the plan was made is refused, so the helper never sends something the host did not offer.
    pub fn open(&mut self, req: &SinkOpen) -> Result<SinkOpened, String> {
        if self.only.as_ref().is_some_and(|allowed| !allowed.contains(&req.key)) {
            return Err(format!("{} is not one of the notes of this push, nor a file one of them shows", req.key));
        }
        let id = (req.key.clone(), req.block);
        if let Some(name) = self.opened.get(&id) {
            return Ok(SinkOpened { spool_path: name.clone() });
        }
        let (index, entry) = self.plan.find(&req.key, req.block).ok_or_else(|| format!("{} is not in the plan of this run", req.key))?;
        let (size, kind, hash) = (entry.entry.size, entry.entry.kind.clone(), entry.entry.sha256.clone());
        if self.copied.saturating_add(size) > self.cap {
            return Err(format!("this run has copied its {} MB: {} is not copied", self.cap >> 20, req.key));
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("the input folder cannot be made ({e})"))?;
        let name = format!("{index:05}.{}", extension(&kind, entry.entry.format.as_deref()));
        let target = self.dir.join(&name);
        let got = match &entry.content {
            Content::File(path) => copy_hashing(path, &target)?,
            Content::Memory(bytes) => {
                crate::fsutil::write_atomic(&target, bytes).map_err(|e| format!("the copy of {} cannot be written ({e})", req.key))?;
                (bytes.len() as u64, crate::digest::sha256_hex(bytes))
            }
        };
        if got.1 != hash || got.0 != size {
            let _ = std::fs::remove_file(&target);
            return Err(format!("{} changed after the plan was made: push again", req.key));
        }
        self.copied += size;
        self.copies += 1;
        self.opened.insert(id, name.clone());
        Ok(SinkOpened { spool_path: name })
    }

    /// Whether `sink/open` made the copy called `name` in this run (the `spool_path` it answered with).
    pub fn made(&self, name: &str) -> bool {
        self.opened.values().any(|n| n == name)
    }

    /// The bytes copied so far.
    #[cfg(test)]
    pub fn copied(&self) -> u64 {
        self.copied
    }

    /// Ends the run's spool: the copies are removed, after success, error and cancel alike.
    pub fn finish(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn extension(kind: &EntryKind, format: Option<&str>) -> &'static str {
    match (kind, format) {
        (EntryKind::Note, _) => "md",
        (EntryKind::Render, Some("png")) => "png",
        (EntryKind::Render, _) => "svg",
        _ => "bin",
    }
}

/// Copies `from` to `to` and gives the size and the SHA-256 of what was copied.
fn copy_hashing(from: &Path, to: &Path) -> Result<(u64, String), String> {
    let mut input = crate::fsutil::open_read(from).map_err(|e| e.to_string())?;
    let mut ctx = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let mut size = 0u64;
    // (the spool is the run's own folder and goes with it, `finish`: the copy appears whole or not at all and never over a file, but it is not synced to disk,
    // which would cost a flush for every file of a push, DATA-004)
    crate::fsutil::create_new_scratch_with(to, |output| {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = input.read(&mut buf).map_err(|e| std::io::Error::new(e.kind(), format!("{} cannot be read ({e})", from.display())))?;
            if n == 0 {
                break;
            }
            ctx.update(&buf[..n]);
            output.write_all(&buf[..n])?;
            size += n as u64;
        }
        Ok(())
    })
    .map_err(|e| format!("the copy of {} cannot be made ({e})", from.display()))?;
    Ok((size, ctx.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect()))
}
