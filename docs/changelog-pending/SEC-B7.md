### Security

- **Files and answers from outside are decoded within limits**: Excalidraw drawing files, `.bib` files (their `@string` expansions and brace nesting), PDF pages and streams, pictures (at most 64 megapixels, textures at most 4096 px a side), chat files and web addresses with ranges are read, drawn or refused within a size and time budget instead of using all the memory (SEC-045, DEV-060).
- **Scanners of text from outside do bounded work**: the links of a long line, the HTML of a mail, an IMAP answer, the highlighting of code blocks and repeat rules with a very large interval; a PDF page that never finishes drawing stops after 20 seconds; the media player reports a crash of a decoder instead of showing a spinner for ever (SEC-046).
