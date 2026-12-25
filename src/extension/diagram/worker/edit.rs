//! Editing in the worker (EXT-349, EXT-355, EXT-360, EXT-366): the ops are sent and kept, so that a helper that is started again gets them again on the bytes the session was opened with, and the file
//! the helper makes is **not trusted**: it is read under the limits of the format, opened in a session of its own and compared with what is on screen and with the file it was made from, before the
//! window may write it. The worker writes no file of the vault.

use super::*;
use crate::extension::diagram::service::{Built, Edited};
use shale_source_protocol::{DiagramEdit, DiagramEdited, DiagramSave, DiagramSaved, DisplayPage, EditOp, DIAGRAM_EDIT, DIAGRAM_SAVE};
use std::collections::HashSet;

/// One edit that was applied.
#[derive(Clone)]
pub(super) struct Entry {
    page: String,
    ops: Vec<EditOp>,
    removed: Vec<String>,
    inverse: Vec<EditOp>,
}

impl State {
    pub(super) fn new(format: Format, file: String, kept: Vec<u8>, editing: bool) -> State {
        State { format, file, kept, opened: None, open_in: None, editing, new: false, revision: 0, log: Vec::new(), outputs: 0 }
    }
}

/// The display lists of all pages.
type Shown = Vec<DisplayPage>;

fn refused(why: &str) -> DiagramError {
    DiagramError::Rejected(format!("The file the add-on made was not taken: {why}"))
}

/// The page without the names of its picture files, which are the helper's own.
fn comparable(mut page: DisplayPage) -> DisplayPage {
    for picture in page.items.iter_mut().filter_map(|i| i.picture.as_mut()) {
        picture.file.clear();
    }
    page
}

/// The file made from `old` and shown as `new` lost no page, and no item that no edit removed (EXT-355).
fn nothing_lost(old: &Shown, new: &Shown, removed: &HashSet<&str>) -> Result<(), DiagramError> {
    if old.len() != new.len() || old.iter().zip(new).any(|(a, b)| a.id != b.id) {
        return Err(refused("it does not have the pages of the original."));
    }
    for (a, b) in old.iter().zip(new) {
        let there: HashSet<&str> = b.items.iter().map(|i| i.id.as_str()).collect();
        if let Some(gone) = a.items.iter().find(|i| !there.contains(i.id.as_str()) && !removed.contains(i.id.as_str())) {
            return Err(refused(&format!("it lost the item {:?}.", inert(&gone.id))));
        }
    }
    Ok(())
}

impl Worker {
    pub(super) fn edit(&mut self, session: &str, page: &str, ops: &[EditOp], cancel: &Cancel) -> Result<Edited, DiagramError> {
        if !self.sessions.get(session).ok_or(DiagramError::Closed)?.editing {
            return Err(DiagramError::Rejected("The diagram is open for reading only.".to_string()));
        }
        self.call(session, cancel, |w| {
            let answer = w.edit_once(session, page, ops, cancel)?;
            let state = w.sessions.get_mut(session).ok_or(DiagramError::Closed)?;
            // (ops that changed nothing are no step: the window keeps none either, and the two logs have to be of one length)
            if !answer.inverse.is_empty() {
                state.log.push(Entry { page: page.to_string(), ops: ops.to_vec(), removed: answer.removed, inverse: answer.inverse.clone() });
            }
            Ok(Edited { inverse: answer.inverse })
        })
    }

    /// The session anew from `base` with `steps` applied, whatever the helper and the log held. A step that is refused ends it: the answer then says how many were applied, and why.
    pub(super) fn rebase(&mut self, session: &str, base: &[u8], steps: &[(String, Vec<EditOp>)], cancel: &Cancel) -> Result<Option<(usize, String)>, DiagramError> {
        self.close_in_helper(session);
        let state = self.sessions.get_mut(session).ok_or(DiagramError::Closed)?;
        state.open_in = None;
        state.kept = base.to_vec();
        state.log.clear();
        self.call(session, cancel, |_| Ok(()))?;
        for (at, (page, ops)) in steps.iter().enumerate() {
            match self.edit(session, page, ops, cancel) {
                Ok(_) => {}
                Err(DiagramError::Helper(why) | DiagramError::Rejected(why)) => {
                    // (what the helper made of the refused step is not known: the next call opens the session anew with the log)
                    self.forget_in_helper(session);
                    if let Some(state) = self.sessions.get_mut(session) {
                        state.open_in = None;
                    }
                    return Ok(Some((at, why)));
                }
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    fn edit_once(&mut self, session: &str, page: &str, ops: &[EditOp], cancel: &Cancel) -> Result<DiagramEdited, DiagramError> {
        let revision = self.sessions.get(session).ok_or(DiagramError::Closed)?.revision;
        let params = DiagramEdit { session: session.to_string(), revision, page: page.to_string(), ops: ops.to_vec() };
        params.validate().map_err(|e| DiagramError::Rejected(format!("The diagram cannot be changed like this: {e}")))?;
        let value = self.request(DIAGRAM_EDIT, json!(params), cancel)?;
        let answer: DiagramEdited = serde_json::from_value(value).map_err(|e| rejected_answer(&e.to_string()))?;
        answer.validate().map_err(|e| rejected_answer(&e.to_string()))?;
        self.sessions.get_mut(session).ok_or(DiagramError::Closed)?.revision = answer.revision;
        Ok(answer)
    }

    /// The edits of the session again, after it was opened in a helper that is new (EXT-360).
    pub(super) fn replay(&mut self, session: &str, cancel: &Cancel) -> Result<(), DiagramError> {
        let log = self.sessions.get(session).ok_or(DiagramError::Closed)?.log.clone();
        for entry in &log {
            if let Err(e) = self.edit_once(session, &entry.page, &entry.ops, cancel) {
                // (a session that holds only a part of the edits is not one: the next call opens it anew)
                self.forget_in_helper(session);
                if let Some(state) = self.sessions.get_mut(session) {
                    state.open_in = None;
                }
                return Err(e);
            }
        }
        Ok(())
    }

    /// The bytes of an empty diagram of `format` (EXT-514): the add-on makes it (`diagram/open` with `new`) and saves it, and the file is taken only when a session
    /// of its own opens it, shows the one page the first showed and can be changed. The worker writes no file of the vault.
    pub(super) fn make(&mut self, session: String, format: Format, suffix: &str, cancel: &Cancel) -> Result<Arc<[u8]>, DiagramError> {
        if cancel.is_cancelled() {
            return Err(DiagramError::Cancelled);
        }
        let file = format!("diagram{suffix}");
        let mut state = State::new(format.clone(), file.clone(), Vec::new(), true);
        state.new = true;
        self.sessions.insert(session.clone(), state);
        let made = self.make_in(&session, format, file, cancel);
        self.close(&session);
        made.map(Arc::from)
    }

    fn make_in(&mut self, session: &str, format: Format, file: String, cancel: &Cancel) -> Result<Vec<u8>, DiagramError> {
        let max = format.decl.limits.max_bytes;
        let (bytes, shown) = self.call(session, cancel, |w| {
            let bytes = w.saved_file(session, None, max, cancel)?;
            Ok((bytes, w.all_pages(session, cancel)?))
        })?;
        if shown.len() != 1 {
            return Err(refused("an empty diagram has one page."));
        }
        let again = self.in_check_session(format!("{session}-check"), State::new(format, file, bytes.clone(), true), cancel, |w, id| {
            let read_only = w.sessions.get(id).and_then(|s| s.opened.as_ref()).and_then(|o| o.read_only.clone());
            match read_only {
                Some(why) => Err(refused(&why)),
                None => w.all_pages(id, cancel),
            }
        })?;
        if again != shown {
            return Err(refused("it does not show the same when it is opened again."));
        }
        Ok(bytes)
    }

    pub(super) fn build(&mut self, session: &str, now: &str, way_back: bool, cancel: &Cancel) -> Result<Built, DiagramError> {
        self.call(session, cancel, |w| w.build_once(session, now, way_back, cancel))
    }

    fn build_once(&mut self, session: &str, now: &str, way_back: bool, cancel: &Cancel) -> Result<Built, DiagramError> {
        let (format, file, kept, log) = {
            let s = self.sessions.get(session).ok_or(DiagramError::Closed)?;
            (s.format.clone(), s.file.clone(), s.kept.clone(), s.log.clone())
        };
        let bytes = self.saved_file(session, Some(now.to_string()), format.decl.limits.max_bytes, cancel)?;
        let edited = self.all_pages(session, cancel)?;
        let check = format!("{session}-check");
        let new = self.in_check_session(check.clone(), State::new(format.clone(), file.clone(), bytes.clone(), false), cancel, |w, id| w.all_pages(id, cancel))?;
        if edited != new {
            return Err(refused("it does not show what is on the screen."));
        }
        let old = self.in_check_session(check.clone(), State::new(format.clone(), file.clone(), kept.clone(), false), cancel, |w, id| w.all_pages(id, cancel))?;
        nothing_lost(&old, &new, &log.iter().flat_map(|e| e.removed.iter().map(String::as_str)).collect())?;
        let refused =
            if way_back && !self.way_back(check, State::new(format, file, kept, true), &log, cancel)? { Some("Undoing the changes does not give the original file back, so the original is not replaced.".to_string()) } else { None };
        Ok(Built { bytes: bytes.into(), covered: log.len(), refused })
    }

    /// `diagram/save` of the session, read from its output folder under the limit of the format.
    fn saved_file(&mut self, session: &str, now: Option<String>, max: u64, cancel: &Cancel) -> Result<Vec<u8>, DiagramError> {
        let revision = self.sessions.get(session).ok_or(DiagramError::Closed)?.revision;
        let params = DiagramSave { session: session.to_string(), revision, now };
        params.validate().map_err(|e| DiagramError::Rejected(format!("The diagram cannot be saved: {e}")))?;
        let value = self.request(DIAGRAM_SAVE, json!(params), cancel)?;
        let saved: DiagramSaved = serde_json::from_value(value).map_err(|e| rejected_answer(&e.to_string()))?;
        saved.validate().map_err(|e| rejected_answer(&e.to_string()))?;
        if saved.revision != revision {
            return Err(refused("it is of another revision."));
        }
        let dir = self.space.as_ref().ok_or(DiagramError::Closed)?.session_out(session);
        let bytes = read_output(&dir, &saved.file, saved.bytes, max).map_err(|e| refused(&inert(&e)))?;
        if let Some(state) = self.sessions.get_mut(session) {
            state.outputs = state.outputs.saturating_add(saved.bytes);
        }
        if bytes.is_empty() {
            return Err(refused("it is empty."));
        }
        Ok(bytes)
    }

    fn all_pages(&mut self, session: &str, cancel: &Cancel) -> Result<Shown, DiagramError> {
        let ids: Vec<String> = self.sessions.get(session).and_then(|s| s.opened.as_ref()).ok_or(DiagramError::Closed)?.pages.iter().map(|p| p.id.clone()).collect();
        ids.iter().map(|id| self.page_once(session, id, cancel).map(|p| comparable(p.page))).collect()
    }

    /// Runs `f` in a session of its own, opened with `bytes`, which is closed again.
    fn in_check_session<T>(&mut self, id: String, state: State, cancel: &Cancel, f: impl FnOnce(&mut Worker, &str) -> Result<T, DiagramError>) -> Result<T, DiagramError> {
        self.sessions.insert(id.clone(), state);
        let result = self.ensure_open(&id, cancel).and_then(|()| f(self, &id));
        // (a helper that failed is ended by the call: there is nothing to tell it)
        if !result.as_ref().is_err_and(DiagramError::helper_failed) {
            self.close(&id);
        } else {
            self.sessions.remove(&id);
        }
        result
    }

    /// Applying the edits to the original and then undoing them all gives its bytes (EXT-366).
    fn way_back(&mut self, check: String, original: State, log: &[Entry], cancel: &Cancel) -> Result<bool, DiagramError> {
        let (max, kept) = (original.format.decl.limits.max_bytes, original.kept.clone());
        let back = self.in_check_session(check, original, cancel, |w, id| {
            for entry in log {
                w.edit_once(id, &entry.page, &entry.ops, cancel)?;
            }
            for entry in log.iter().rev().filter(|e| !e.inverse.is_empty()) {
                w.edit_once(id, &entry.page, &entry.inverse, cancel)?;
            }
            w.saved_file(id, None, max, cancel)
        })?;
        Ok(back == kept)
    }

    pub(super) fn written(&mut self, session: &str, bytes: &[u8], covered: usize) {
        if let Some(state) = self.sessions.get_mut(session) {
            state.kept = bytes.to_vec();
            state.log.drain(..covered.min(state.log.len()));
        }
    }
}
