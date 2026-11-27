# Bundled CSL styles and locales

The citation styles and locale terms that Shale's built-in exports format with (EDIT-127, EDIT-166,
ADR-0039 §5 and §6). They are read by `src/bibliography/format.rs` with the `citationberg` crate and
replace the archive of the `hayagriva` crate (91 styles and 64 locales, about 6 MB), of which Shale used
five styles and two locales.

The files are the styles and locales of the `hayagriva` 0.10.1 archive, which has them from the
[Citation Style Language](https://citationstyles.org/) repositories
([styles](https://github.com/citation-style-language/styles),
[locales](https://github.com/citation-style-language/locales)), written out again as XML. A style file
keeps the authors, contributors and rights of its `<info>` element.

| File | Style | Used for the property `citation-style:` | Licence |
|---|---|---|---|
| `springer-mathphys.csl` | Springer MathPhys (numeric, brackets) | `numeric` | CC BY-SA 3.0 |
| `chicago-author-date.csl` | Chicago Manual of Style 18th edition (author-date) | `authoryear` (default) | CC BY-SA 3.0 |
| `alphanumeric.csl` | Alphanumeric (the label style of Typst's hayagriva) | `alphabetic` | MIT OR Apache-2.0 |
| `ieee.csl` | IEEE Reference Guide | `ieee` | CC BY-SA 3.0 |
| `apa.csl` | APA Style 7th edition | `apa` | CC BY-SA 3.0 |

The styles under **CC BY-SA 3.0** (<https://creativecommons.org/licenses/by-sa/3.0/>) are the work of
the authors named in each file; they are shared unchanged in content. The CSL file that the Word export
hands to pandoc (`--csl`, DOCX-014) is one of these.

| File | Locale (terms such as "and"/"und", "p."/"S.") | Licence |
|---|---|---|
| `locales-de-DE.xml` | `de-DE` | CC BY-SA 3.0 |
| `locales-en-US.xml` | `en-US` | CC BY-SA 3.0 |
