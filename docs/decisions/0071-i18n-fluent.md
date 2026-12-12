# ADR-0071: Interface languages with Fluent: one crate, one file per language, drop-in files as untrusted text

- **Status**: **Accepted** (2026-12-12). The owner decided on 2026-12-12: "Yes, fluent-bundle (Recommended)".
- **Date**: 2026-12-12
- **Specs**: to be written first (ADR-0001), in the change that adds the mechanism
- **Issues**: #1216 (this feature; the owner decided on 2026-12-12 that i18n comes before the new UI features); #1118 (size)
- **Builds on**: ADR-0001 (spec first)

## Context

Shale's texts are English strings in the code. The owner wants English and German as first-class languages and other
languages as plain files, so that a user can add one without a build. The texts need plurals and variables, and a
language file from outside is untrusted input. Binary size matters (#1118): no big data for languages we do not ship.

The research (2026-12-12, crates.io and GitHub, nothing built) compared the candidates below.

## Decision

### 1. One crate: `fluent-bundle`

`fluent-bundle` 0.16.0 (2025-05-22; MIT or Apache-2.0; 28.5M downloads) with its dependencies `fluent-syntax` 0.12.0,
`intl-memoizer` 0.5.3, `intl_pluralrules` 7.0.2 and `fluent-langneg` 0.14.2. It is the only candidate with CLDR plural
categories, selectors, variables, a text format and a parser that recovers from errors. `unic-langid`, `type-map`,
`self_cell`, `smallvec`, `rustc-hash` and `memchr` are already in the tree. This is the one crate for the domain.

### 2. Files and languages

- One file per language: `i18n/<tag>.ftl`. `en` is the source of truth and the default; `de` is first-class. A test fails
  on a key missing in `de`, on an `en` key no code uses, and on a key the code uses that `en` lacks.
- `en` and `de` are embedded in the binary. Further languages come from the repo's `i18n/` (also embedded at build, shipped
  with the next release) and from `<config>/shale/i18n/`, loaded at start.
- Not translated: note content, names the user made, spec IDs, log lines.

### 3. Drop-in files are untrusted text

A file from `<config>/shale/i18n/` is data, never code:

- at most `MAX_I18N_FILE_BYTES` = 256 KiB (a constant) and valid UTF-8, else the file is refused; a cap on the number of
  messages per file;
- parser errors become `Junk` and are skipped, the valid messages stay; unknown keys are ignored;
- a missing key falls back per key to English; a resolver error (`Cyclic`, `TooManyPlaceables`, `Reference`) also uses the
  English text for that key;
- no custom Fluent functions, and none that touch the system;
- a fuzz or robustness test with hostile input (oversize, invalid UTF-8, cycles, deep nesting, huge plural lists) is
  required and must show no panic and bounded output.

### 4. Fallback and language setting

- Per key: chosen language, then its base language when it is a region tag (`de-AT` then `de`), then `en`.
- Setting `Language`: **System** (OS locale from `sys-locale`, already in the tree via `egui_system_font_provider`,
  negotiated against the loaded languages with `fluent-langneg`), **English**, **Deutsch**, and every loaded extra file
  by its own name (a `language-name` message in the file). A change applies at once: swap the bundle, request a repaint.
- The single-threaded `FluentBundle` lives on the UI thread. `set_use_isolating(false)`: egui's fonts may lack U+2068 and
  U+2069, which would show as boxes.

### 5. Dates and numbers are not Fluent's job

`NUMBER()` is not locale-aware in `fluent-bundle` 0.16 (`as_string` is `value.to_string()`; grouping and fraction options
are parsed but not applied), and there is no `DATETIME()`. So:

- no `NUMBER()`, no `DATETIME()`; month and weekday names (long and short), date patterns and the decimal and thousands
  separators are messages in each `.ftl`, composed by one small Shale formatter;
- numbers go to Fluent only as plural selectors; every other value is formatted first and passed as a string;
- no ICU4X formatters (`icu_datetime`, `icu_decimal`, `icu_plurals`): their compiled data is large and covers only
  languages known at build, which clashes with drop-in files;
- `week_starts_monday` stays a separate setting.

## Consequences

- A new language costs one file; the binary grows only by the crates. Estimate 150 to 300 KB. Measured size delta (2026-12-12, `size-report` profile: no LTO, Linux x86-64, from the linker map of c83529c97): **about 233 KiB**: the new crates 164.7 KiB (`fluent_bundle` 110.4, `intl_pluralrules` 25.4, `fluent_syntax` 23.8, `fluent_langneg` 4.9, `intl_memoizer` 0.2), Shale's own `i18n` module 66.6 KiB and the two embedded files 1.9 KB. `unic_langid` and `type_map` (89.6 and 59.7 KiB in the map) were in the build already, through `hayagriva`/`typst` and `egui-wgpu`. The totals of the two reports cannot be compared: the base moved between them (other changes of `dev/integration`), and the binary of the second report is 0.74 MiB smaller than the first. The shipped `dist` build (fat LTO) is smaller still.
- Maintenance risk, accepted: fluent-rs passed from Mozilla to community maintainers (a handover); the last releases are
  May 2025, the repo is still pushed (2026-09). Fallback: **vendor the crates**, as Shale does for others (`vendor/`). The
  Fluent format is a stable spec. The state of the project is watched in issue #1217.
- `intl_pluralrules` 7.0.2 (2022-10-19) has CLDR data of 2022; later plural changes do not arrive. Fallback: vendor it, or
  fork it onto `icu_plurals`.
- Translators must supply the date and number tables; patterns are simple (no eras, calendars or other numeral systems).
- Rule of the owner: one crate per domain; this ADR adds no second i18n crate.

## Rejected

- **`fluent` 0.17.0 (2025-05-23)**: a re-export of `fluent-bundle`; nothing to gain.
- **`fluent-templates` 0.15.1 (2026-08-05)**: static, build-time loader with `walkdir` and `flume`; the untrusted folder
  needs our own loader anyway.
- **`i18n-embed` 0.16.0 (2025-07-09)**: convenience layer with `rust-embed` and a watcher; we load files ourselves.
- **`es-fluent` 0.22.0 (2026-11)**: 20K downloads, created 2025-07; too young.
- **`rust-i18n` 4.2.4 (2026-09-29)**: flat key-to-string map, no plurals, a global locale, `serde-saphyr` as a second YAML
  parser next to our own, built for trusted data.
- **`gettext-rs` 0.9.0 (2026-11-29)**: C libintl, process-global state, build pain on macOS and Windows, binary `.mo`
  parsed in C, plural forms as expressions.
- **`gettext` 0.4.0 (2019-06-04)**: unmaintained, binary `.mo`, no variables.
- **`tr` 0.1.11 (2025-06-23)**: English text as key, only `ngettext` plurals, sits on the gettext backends.
- **ICU4X formatters 2.4.0**: see section 5.
