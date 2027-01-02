//! A copy of the index that a job off the window's thread can change on its own (VAULT-072, #1429).

use super::Vault;

impl Vault {
    /// The index as it is, for a job that renames, moves or trashes while the window keeps its own. The notes are shared
    /// (`Arc`), so no note text is copied; drawings, formulas, bases and the maps of names and paths are. What belongs to
    /// the window starts empty: what a search kept, what is to be told of a note, and what changed since the last look.
    ///
    /// Every field is named, so a new field of [`Vault`] does not compile until somebody decided about it.
    pub(crate) fn detached(&self) -> Vault {
        let Vault {
            root,
            files,
            folders,
            links,
            folder_times,
            notes,
            drawings,
            formulas,
            bases,
            name_index,
            aliases,
            alias_index,
            titles,
            type_of,
            type_counts,
            types_epoch,
            path_index,
            conflicts,
            copies,
            file_pos,
            generation,
            plain_edits,
            modified_edits,
            region_edits,
            time_changes,
            own_run: _,
            uid,
            touched: _,
            rescan_epoch,
            applied_print,
            failed_rewrites: _,
            claims: _,
            unplaced: _,
            outside,
            prop_types,
            libraries,
            source_folders,
            snapshot: _,
            read_failures: _,
            read_told,
            failed_texts,
            diagrams,
            diagram_suffixes,
            diagram_print,
            diagram_epoch,
            #[cfg(test)]
                parses: _,
        } = self;
        Vault {
            root: root.clone(),
            files: files.clone(),
            folders: folders.clone(),
            links: links.clone(),
            folder_times: folder_times.clone(),
            notes: notes.clone(),
            drawings: drawings.clone(),
            formulas: formulas.clone(),
            bases: bases.clone(),
            name_index: name_index.clone(),
            aliases: aliases.clone(),
            alias_index: alias_index.clone(),
            titles: titles.clone(),
            type_of: type_of.clone(),
            type_counts: type_counts.clone(),
            types_epoch: *types_epoch,
            path_index: path_index.clone(),
            conflicts: conflicts.clone(),
            copies: copies.clone(),
            file_pos: file_pos.clone(),
            generation: *generation,
            plain_edits: *plain_edits,
            modified_edits: *modified_edits,
            region_edits: *region_edits,
            time_changes: *time_changes,
            own_run: None,
            uid: *uid,
            touched: Default::default(),
            rescan_epoch: *rescan_epoch,
            applied_print: *applied_print,
            failed_rewrites: Vec::new(),
            claims: None,
            unplaced: Default::default(),
            // the same marks, not a copy of them: one made while the job runs is not lost (DATA-047)
            outside: outside.clone(),
            prop_types: prop_types.clone(),
            libraries: libraries.clone(),
            source_folders: source_folders.clone(),
            snapshot: Default::default(),
            read_failures: Vec::new(),
            read_told: read_told.clone(),
            failed_texts: failed_texts.clone(),
            diagrams: diagrams.clone(),
            diagram_suffixes: diagram_suffixes.clone(),
            diagram_print: *diagram_print,
            diagram_epoch: *diagram_epoch,
            #[cfg(test)]
            parses: Default::default(),
        }
    }

    /// Make `done`, a detached copy that a job changed, the index of the window, and hand back the old one (which the caller drops off the
    /// window's thread). What belongs to the window stays: the settings of this device, what it has not taken or been told yet. Every counter
    /// goes on above both, so no list that was made from either index is taken to be current, and a scan under way is stale.
    pub(crate) fn take_over(&mut self, mut done: Vault) -> Vault {
        debug_assert_eq!(self.uid, done.uid);
        done.claims = None;
        done.unplaced.clone_from(&self.unplaced);
        done.outside.clone_from(&self.outside);
        done.libraries.clone_from(&self.libraries);
        done.source_folders.clone_from(&self.source_folders);
        done.diagram_suffixes.clone_from(&self.diagram_suffixes);
        // the window looks at its diagrams again (EXT-363)
        done.diagram_epoch = self.diagram_epoch.max(done.diagram_epoch) + 1;
        done.touched.append(&mut self.touched);
        done.read_failures.append(&mut self.read_failures);
        done.read_told.extend(self.read_told.iter().cloned());
        let plain = self.plain_edits.max(done.plain_edits);
        // the epoch of the index (`generation` without the plain edits) has to move too
        let epoch = self.index_epoch().max(done.index_epoch()) + 1;
        done.plain_edits = plain;
        done.generation = epoch + plain;
        done.types_epoch = self.types_epoch.max(done.types_epoch) + 1;
        done.time_changes = self.time_changes.max(done.time_changes) + 1;
        done.modified_edits = self.modified_edits.max(done.modified_edits) + 1;
        done.rescan_epoch = self.rescan_epoch.max(done.rescan_epoch) + 1;
        done.applied_print = None;
        done.own_run = None;
        std::mem::replace(self, done)
    }
}
