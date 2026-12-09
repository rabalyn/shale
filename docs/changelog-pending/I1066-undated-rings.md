### Fixed

- **The year rings say when no note has a date** (#1066): in a vault where no note has a date (no `created:`, no date at the start of the file name) every note lay in the middle and no ring was drawn, so the graph looked like the normal one. Both graphs (the graph tab and the side panel's) now write a short message in the picture that none of these notes has a date yet and where a date comes from (LINK-037). The notes of the user guide carry the day they were written in `created:`, so its year rings show them.
