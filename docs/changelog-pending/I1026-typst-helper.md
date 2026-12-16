### Internal

- **The Typst compiler as an add-on program** (#1026): `shale-source-typst` is the helper of a new Typst add-on. It compiles a prepared folder to one PDF with the same compiler, the same bundled fonts and the same page and size limits as before, reads nothing outside that folder, writes only the PDF, has no network, and stops a run that goes over its time, page or size limit. Shale itself does not use it yet.
