//! One compile (TYP-003, ADR-0053, ADR-0073, EXT-222, EXT-225, EXT-226): the file `entry` of the input folder becomes `out.pdf` in the
//! output folder, under the limits of the run, and the answer is the [`EngineResult`] with the compiler's diagnostics.
//!
//! The limits: the page count is checked before the PDF is made, the byte count after it; the wall time is the deadline the world enforces
//! (it refuses every file and font after it) while the host ends the process at the same time (EXT-225); a cancel stops the same way.
//! Typst cannot be interrupted, so a document that only computes runs until the host ends the process.

use crate::folder::Folder;
use crate::world::{FolderWorld, STOPPED};
use crate::{fonts, ENGINE};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{Diagnostic, DiagnosticLevel, EngineCompile, EngineOutcome, EngineResult, MAX_DIAGNOSTICS, MAX_DIAGNOSTIC_FILE, MAX_DIAGNOSTIC_TEXT, OUT_FILE};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use typst::diag::{Severity, SourceDiagnostic};
use typst::foundations::Datetime;
use typst::{World, WorldExt};
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;

/// The one option the helper reads: `today`, a date `YYYY-MM-DD` for `datetime.today()`. Without it the day is today's date in UTC. Any other
/// key is refused, so a host that asks for something this helper cannot do hears it.
pub const OPTION_TODAY: &str = "today";

/// The civil date (year, month, day) of a day count since 1970-01-01 (proleptic Gregorian calendar).
pub fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year as i32, month as u8, day as u8)
}

/// Today's date in UTC.
pub fn today_utc() -> (i32, u8, u8) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    civil_from_days(i64::try_from(secs / 86_400).unwrap_or(0))
}

/// A date `YYYY-MM-DD` that exists.
pub fn parse_date(text: &str) -> Option<(i32, u8, u8)> {
    let mut parts = text.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let date = (y.parse::<i32>().ok()?, m.parse::<u8>().ok()?, d.parse::<u8>().ok()?);
    Datetime::from_ymd(date.0, date.1, date.2).map(|_| date)
}

/// The text cut to at most `max` characters.
fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// A result of the outcome `outcome` with one error text and no file.
fn ended(outcome: EngineOutcome, text: &str) -> EngineResult {
    let mut r = EngineResult::failed(text);
    r.outcome = outcome;
    r
}

/// The diagnostics of the compiler, as the protocol has them: the file (a file of the project), the line counted from 1 and the text.
fn diagnostics(world: &FolderWorld, list: &[SourceDiagnostic]) -> Vec<Diagnostic> {
    list.iter()
        .map(|d| {
            let id = d.span.id();
            let file = id.and_then(FolderWorld::name).filter(|f| f.chars().count() <= MAX_DIAGNOSTIC_FILE);
            let line = id.zip(world.range(d.span)).and_then(|(id, range)| world.source(id).ok()?.lines().byte_to_line(range.start)).and_then(|l| u32::try_from(l + 1).ok());
            let level = if d.severity == Severity::Error { DiagnosticLevel::Error } else { DiagnosticLevel::Warning };
            Diagnostic { level, file, line, text: clip(&d.message, MAX_DIAGNOSTIC_TEXT), missing: None }
        })
        .collect()
}

/// Compile under the limits of the run: its own wall time from now, and `cancel` (set by `tasks/cancel`).
pub fn compile(req: &EngineCompile, cancel: Arc<AtomicBool>) -> EngineResult {
    compile_until(req, Instant::now() + Duration::from_secs(req.wall_seconds), cancel)
}

/// [`compile`] with the `deadline` it has to be over at (a test gives one that has passed already, so that no test waits for the clock).
pub fn compile_until(req: &EngineCompile, deadline: Instant, cancel: Arc<AtomicBool>) -> EngineResult {
    if let Err(e) = req.validate() {
        return EngineResult::failed(&clip(&format!("the compile request is refused: {e}"), MAX_DIAGNOSTIC_TEXT));
    }
    if req.engine != ENGINE {
        return EngineResult::failed(&format!("this add-on has no engine {:?}", clip(&req.engine, 64)));
    }
    if let Some(key) = req.options.keys().find(|k| k.as_str() != OPTION_TODAY) {
        return EngineResult::failed(&format!("the option {:?} is not one this engine reads", clip(key, 64)));
    }
    let today = match req.options.get(OPTION_TODAY) {
        None => today_utc(),
        Some(value) => match value.as_str().and_then(parse_date) {
            Some(date) => date,
            None => return EngineResult::failed("the option \"today\" is not a date as YYYY-MM-DD"),
        },
    };
    let folder = match Folder::open(&req.in_dir) {
        Ok(f) => f,
        Err(e) => return EngineResult::failed(&clip(&e, MAX_DIAGNOSTIC_TEXT)),
    };
    let out_dir = Path::new(&req.out_dir);
    if !std::fs::symlink_metadata(out_dir).is_ok_and(|m| m.is_dir()) {
        return EngineResult::failed("the output folder is not a folder");
    }
    let fonts = fonts::all(&folder);
    let Some(world) = FolderWorld::new(folder, &req.entry, fonts, today, deadline, Arc::clone(&cancel)) else {
        return EngineResult::failed("the entry is no file name Typst accepts");
    };
    run(&world, req, out_dir, &cancel)
}

/// The compile of `world`, the checks of the limits and the file.
fn run(world: &FolderWorld, req: &EngineCompile, out_dir: &Path, cancel: &AtomicBool) -> EngineResult {
    let done = typst::compile::<PagedDocument>(world);
    let warnings = diagnostics(world, &done.warnings);
    let cancelled = || cancel.load(Ordering::Relaxed);
    let doc = match done.output {
        Ok(doc) => doc,
        Err(errors) => {
            if cancelled() {
                return ended(EngineOutcome::Cancelled, "the compile was cancelled");
            }
            if world.stopped() {
                return ended(EngineOutcome::Limit, &format!("{STOPPED} ({} seconds)", req.wall_seconds));
            }
            let mut all = diagnostics(world, &errors);
            all.extend(warnings);
            all.truncate(MAX_DIAGNOSTICS);
            return EngineResult { outcome: EngineOutcome::Failed, pages: None, diagnostics: all, files: Vec::new(), runs: None, font_cache_built: None };
        }
    };
    let pages = doc.pages().len();
    if pages as u64 > req.max_pages {
        return ended(EngineOutcome::Limit, &format!("the document has {pages} pages, more than the limit of {}", req.max_pages));
    }
    let pdf = match typst_pdf::pdf(&doc, &PdfOptions::default()) {
        Ok(bytes) => bytes,
        Err(errors) => {
            let mut all = diagnostics(world, &errors);
            all.truncate(MAX_DIAGNOSTICS);
            return EngineResult { outcome: EngineOutcome::Failed, pages: None, diagnostics: all, files: Vec::new(), runs: None, font_cache_built: None };
        }
    };
    if pdf.len() as u64 > req.max_bytes {
        return ended(EngineOutcome::Limit, &format!("the PDF has {} bytes, more than the limit of {}", pdf.len(), req.max_bytes));
    }
    if cancelled() {
        return ended(EngineOutcome::Cancelled, "the compile was cancelled");
    }
    // a file that is there already (a link planted in the folder, a leftover) is never written through, and the PDF appears whole or not at all
    // (the file crate that the program uses too, #1366; the output folder is the run's own, so the file is not synced to disk)
    let written = shale_fsio::create_new_scratch(&out_dir.join(OUT_FILE), &pdf);
    if let Err(e) = written {
        return EngineResult::failed(&clip(&format!("{OUT_FILE} could not be written ({e})"), MAX_DIAGNOSTIC_TEXT));
    }
    let mut all = warnings;
    all.truncate(MAX_DIAGNOSTICS);
    EngineResult::done(u32::try_from(pages).unwrap_or(u32::MAX), all)
}
