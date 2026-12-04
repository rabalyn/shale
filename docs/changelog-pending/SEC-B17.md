### Security

- **Typst export hardening**: the PDF made through Typst turns the text of a note, including its formulas, into plain text and math only, and prints only links to web, mail, phone and in-document addresses (other addresses show the link text with a warning). It puts only the vault's own pictures into the compile (not through links, not from outside the vault, at most 64 MiB each) and the web pictures it fetched itself, without PDF and SVG files from outside the vault. The compile gives up after 60 seconds or when the export is cancelled (SEC-079, SEC-080, SEC-081, SEC-082).
