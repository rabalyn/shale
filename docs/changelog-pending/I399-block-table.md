### Internal

- **The cut rule of the editor's blocks is one scan, and a block table for the windowed editor** (#399, ADR-0035 step 3, part A): `block_cuts::CutScan` is the single rule that cuts a note into blocks (it reads a text line by line and asks ahead at each opener whether it is closed), used by the editor's format (`format::cuts`) and by the new block table (`note_blocks`, not yet used by the editor), which keeps each block's size, name and height and updates only the blocks an edit touches. The format of the editor reads the same cuts as before for every text (EDIT-230 to EDIT-237).
