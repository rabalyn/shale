### Fixed

- **Text another program wrote into an open file can no longer be lost** (#1875): when you undid such a change and typed on, Shale saved over it and it was nowhere. Before Shale saves over a version it did not write, it now keeps it in the file history, or in the trash as `Name (from another program)`.
