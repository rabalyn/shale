The fixture of the recipe web-clip-modes (#873): clip-modes-page.html is the page, clip-modes-vault/ holds the two notes that
Shale makes from it, "Article" and "Whole page" (CLIP-078).

They were made with the real tools, not written by hand:
 1. The page is served on the loopback and saved twice by the real extension in the Chromium of tests/ext-env (the setting
    "A page is saved as" Article, then Whole page), through ext-env's stand-in native host, which records the clip messages.
 2. Each recorded message went through clip::import::write_clip (the importer of the spool), which writes the note and the
    pictures into the media folder.
Then only the page address (a made-up https://example.org/guides/sailing-the-harbour instead of 127.0.0.1:<port>), the capture
time (2026-11-15 09:41) and the file names (Harbour (Article), Harbour (Whole page)) were changed.

To make them again after the converter or the extension changed: repeat the two steps (see tests/ext-env/lib.mjs `launch` and `ext.clip`,
and src/clip/import_tests.rs `write_clip`), replace the two notes and the pictures, and run docs/screenshots/regen.sh web-clip-modes.
