### Internal

- **The engine service of the host** (#1026): Shale can now hand an engine add-on a prepared, read-only folder (files hard-linked, not copied), start its helper in the sandbox without network, wait for its PDF with a time limit that ends the helper, and check the file before it takes it. Nothing uses it yet; the Typst export will.
