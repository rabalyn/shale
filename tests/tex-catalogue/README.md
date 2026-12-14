# Template catalogue test ground

Evidence, not readings, for what Shale's template-set model covers (#706, #703, TEX-061, TEX-062): one
thesis-shaped sample note is exported through real-world LaTeX templates with Shale's real writer
(`writer::write`) and compile path (`compile_with_set`), in the podman TeX image of `tests/tex-env/`.

## A fixture

`crates/shale-addon-latex/sets/<id>/` holds only the adapter, committed:

- `set.toml`, `settings.toml`, `kinds/*.toml`: Shale's normal template set files;
- optional `tex/…`: adapter TeX files (a wrapper `.sty` that makes an example document a package);
- `upstream.toml`:

```toml
name = "TU Dresden: TUD-Script"
repo = "https://github.com/owner/repo"      # git repository
commit = "<full 40-hex sha>"                 # pinned
copy = [["path/in/repo", "tex/dest"], ["logos", "tex/logos"]]   # files or folders, any type (images too), copied into the set
ins = ["tex/tudscr.ins"]                     # optional: .ins files (paths in the set after the copy), run with `tex` in the image, in their folder (docstrip)
packages = ["setspace", "glossaries"]        # optional: TeX Live packages the template needs beyond the image
expect = "pass"                              # "pass" or "known-fail"
reference_pdf = "https://…/main.pdf"         # optional: the template's own sample PDF (URL or path in the repository)
notes = "…"
```

Instead of `repo` and `commit` a fixture may name a pinned archive, `zip = "https://latextemplates.com/downloads/<slug>.zip"`
and `sha256 = "<hex>"`: `fetch` refuses it when the checksum differs or a member path is absolute or has `..`, and the
`copy` paths are relative to the unzipped root (latextemplates.com: index `https://latextemplates.com/index.json`,
preview PDFs `https://latextemplates.com/pdfs/<slug>.pdf` for `reference_pdf`).

A third form, `ctan = "mitthesis"` with no `repo`, `zip` or `copy`, is a class that TeX Live has: nothing is fetched, the
`packages` list installs it. `.ins` files run with `pdftex` (the image has no `tex`).

Optional `starters/<kind>.md` (#707): a fill-in note made for that kind (front matter with `latex-template: <set-id>/<kind>`
and the kind's fields as placeholders, plus the body skeleton the template expects). It is exported too and must be
*made for* its kind (`fit::fit`, TEX-063); `summary.md` has the fit matrix of every starter and the sample note against every kind.

A fixture that has a `catalogue.toml` (`description`, `licence`, optional `logo_file`, `signature`, `version_class`
and an `[accent]` with a `label` and `options = [["value", "text"], …]`) is also **offered to people** (#703, TEX-080): the
program carries its `upstream.toml`, `catalogue.toml`, `settings.toml`, `kinds/` and `tex/` (see `src/pdf/tex/catalogue.rs`),
so what Shale imports is the adapter exported and compiled here. Add the fixture to `RAW` there only when the
template's licence allows it (#729 lists the ones that do not).

The upstream files are **never committed** (licences, logos): `fetch` brings them in.

## Commands

```sh
scripts/tex-catalogue.sh fetch [id…]   # shallow fetch of the pinned commits into target/tex-catalogue-src/<id>, assembled in target/tex-catalogue/<id>/
scripts/tex-catalogue.sh image         # image shale-tex-catalogue: shale-tex-env plus the packages of all fixtures (needs `tests/tex-env/tex-env.sh build` first)
scripts/tex-catalogue.sh run [id…]     # the ignored test; SHALE_BUILD_SLOT wraps its cargo call
```

`fetch` and `image` need the network; `image` names the packages TeX Live does not know (the build does
not stop for them). The test is `src/pdf/tex/catalogue_env_tests.rs`, `tex_catalogue_…`: its name and module path do
not contain `tex_env`, so the `tex_env` suite that `scripts/land.sh` runs never starts it. By hand:
`SHALE_TEX_ENV_IMAGE=shale-tex-catalogue cargo test --bin shale -- --ignored tex_catalogue --nocapture`
(`SHALE_TEX_CATALOGUE=<folder>` changes where the fetched sets are, `SHALE_TEX_CATALOGUE_ONLY=a,b` limits the ids).

## Results

Written to `target/tex-catalogue-out/`: `summary.md` (set, kind, ok or fail, pages, first error) and, per set,
`<kind>.pdf`, `<kind>.tex`, `<kind>.log-tail.txt`, `<kind>-1.png` to `-3.png` (and the same with `.required` and `.starter` after the kind) (first pages at 50 dpi, when
`pdftoppm` is installed) and `reference-1.png`. The test fails only when a set with `expect = "pass"` fails in some kind;
sets with `expect = "known-fail"` are reported.

**Only the required fields** (TEX-100, #768, #769): every kind is exported a second time with a note that has a title and an
author in its front matter (no subtitle, no date) and only the kind's `required` fields set, so that every optional
field is empty (`<kind>.required.pdf`, row `required` of `summary.md`). That export fails for a set with `expect = "pass"`
when LuaLaTeX stops or a page of the first six has a template's own error text for an empty field (`not specified`,
`required!`), a label the checks know to be lone (`Thema B`) or a year that is neither this one nor the next. The rule for
an adapter: an optional field left empty prints no error text, no lone label and no dangling separator; a field the template
cannot do without is `required = true`; no default is a year; links have no frames (`hidelinks`) unless the template
colours them; no blank page after a cover unless the template's print layout asks for it (the HsH thesis keeps the blank back
side of its title page).

**The ß check** (TEX-108, #784): the text of every page of every export (sample, required-only and starter) is searched for a ß turned into SS ("GröSSe", "MaSSe", "StraSSe", TEX-106). The sample note has ß words in its last heading and in a cited bibliography entry, so a font that is wrong only in a later part is found.

The sample note is `SAMPLE_NOTE` of `src/pdf/tex/catalogue_tests.rs`; the fields of a kind that its front
matter (title, subtitle, author, date) does not give are filled with the first of their `choices` (TEX-065), else with
`Sample <label>`; an optional field with a default keeps it. The other files of `starters/` (a `refs.bib`) go into the vault of the
starter export.
