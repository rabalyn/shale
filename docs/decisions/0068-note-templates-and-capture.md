# ADR-0068: Note templates and capture, folder rules, and the XWiki template set

- **Status**: Accepted (owner decisions of 2026-12-10, #1149)
- **Date**: 2026-12-10
- **Specs**: [TPL-001 and following](../spec/templates.md), XWIKI-053 and following in [xwiki-export.md](../spec/xwiki-export.md), EXT-127 to EXT-131 in [addon-api.md](../spec/addon-api.md) (the add-ons lead writes those rows)
- **Issues**: rabalyn/shale#1149 (epic), #1150 (template core), #1151 (capture), #1152 (folder rules), #1153 (XWiki layouts and syntax gaps), #1154 (XWiki template set), #1155 (status colours), #1111 (XWiki home folder), #1052, #1112, #1113 (XWiki export follow-ups)

## Context

Shale has no note templates. The one thing that looks like it is the LaTeX starters: "New document from a template…"
in the file list's menus (TEX-071 to TEX-074, `templates/tex/<set>/`), which make a note for a PDF export, nothing else.
New notes are "Untitled" (VAULT-010).

Three things came together on 2026-12-10:

- The office XWiki has five official page templates (Enzyklopädie, Besprechungsprotokoll, Artikel, Einfache Seite,
  Technische Dokumentation). The owner wants them as Markdown templates that push as the same pages (ADR-0062).
- The owner wants templates for notes in general.
- A colleague asked for "press a key and create or insert a template for X" (meeting minutes, journal, todos), as
  org-mode's capture does.

### What the research found

**org-capture** (the manual of `org-capture-templates`). An entry has a key (one letter, or several: a prefix opens a
sub-menu), a description, a type (entry, item, check item, table line, plain text), a **target** and a template text.
The target is part of the template: a file, a heading (`file+headline`, or an outline path, `file+olp`), a date tree
(`file+olp+datetree`, today's day under year and month, made when missing), "here" (the current buffer), a function.
The text has `%`-escapes: the time and date (`%t %T %u %U`), the **selection** (`%i`), a **link back** to where you
were (`%a`), the clipboard (`%c`), **prompts** (`%^{Prompt|default|a|b}`, with choices; `%\N` uses an answer again),
a tag prompt, a date prompt, a file (`%[file]`), Lisp (`%(…)`), and the **cursor** (`%?`). The flow is: a one-key
dispatcher, a buffer with only the new entry, `C-c C-c` finishes and returns to where you were, `C-c C-k` aborts.
Contexts limit which keys are offered where. What matters for Shale: the one-key menu, the target inside the template,
capture into an existing note (a journal day, a todo inbox) and not only into new files, prompts with choices, and the
return to where you were.

**Obsidian.** The core Templates plug-in has `{{title}}`, `{{date}}`, `{{time}}`, a template folder and "Insert
template". "Default location for new notes" is a setting. Daily notes have a folder, a name format and a template.
**Templater** adds folder templates (a note made in a folder gets a template), prompts and suggesters, and JavaScript.
**QuickAdd** makes "choices" (Template, Capture, Macro), each a command with its own hotkey. Everything is also in the
command palette, Ctrl+P.

## Decision

1. **A template is a Markdown note** in the vault's `templates/notes/` (beside `templates/tex/`). Its own front matter
   block `template:` (name, key, kind, folder, file name pattern, capture target) is taken out; the rest of the front
   matter and the body are filled in. The placeholders are Obsidian's style: `{{title}}`, `{{date}}`,
   `{{date:YYYY-MM-DD}}`, `{{time}}`, `{{cursor}}`, `{{selection}}`, `{{clipboard}}`, `{{link}}`, `{{prompt:Label}}`,
   `{{prompt:Label|a|b|c}}` (a choice) and `{{prompt:1}}` (the answer of an earlier prompt again). **There are no scripts,
   ever**: a vault may come from someone else, and a template is data. Each value is escaped for the place where it
   lands (front matter, a link target, a heading, a file name), and a value is never read for placeholders again.
2. **"New note from template ▸"** in the file list's menus (in that folder) lists the templates **grouped by source**: the
   vault's own, the LaTeX starters (TEX-071 moves into this menu) and each add-on's group. **"Insert template"** puts one
   at the cursor of the open note.
3. **Capture** is as #1151 says: a one-key menu (its own definable key; prefix keys group templates), the target is part of
   the template (a new note, a heading of a note, today's entry of a journal note), a small window shows only the new
   text, "Done" writes it and returns to where you were, "Cancel" writes nothing. `shale capture <key> [text]` starts it from
   a system-wide shortcut, through the instance socket (ADR-0050).
4. **Folder rules** (#1152): a vault setting maps a folder to a template; a note the person makes in that folder gets it,
   the deepest folder wins. A place named by an add-on, such as the XWiki home folder, is **designed together with the
   folder rules, later**: `folder_rule` is left out of EXT-127 v1 and comes back as one design.
5. **Add-on templates** go through EXT-127 to EXT-131 (the add-ons lead writes those rows). In short: the add-on's manifest
   has `[[templates]]` (id, name, group, file); a template is data, at most 256 KB a file, 64 a package and 4 MB a package,
   checked at install. It is **offered only while the add-on is enabled**. When the person edits one, the host makes a copy
   in the vault, `templates/notes/<addon-id>/<id>.md`, with `template-origin` and `template-base` (the hash of the original)
   in its front matter; **Restore original** deletes the copy; when the original changed, "a newer original exists" with a
   diff. An edited copy stays as the person's own template after the add-on is disabled or removed. A hint "set up the
   add-on" comes from the signed or the bundled index (`offers`), names no add-on in code, and can be dismissed for good,
   per device. The core module `templates` merges `addon_templates::offered` with the vault's own.
6. **The XWiki home folder is the target space** (#1111, which changed on 2026-12-10). One folder of the vault is the
   XWiki's space: a note at `<home>/Infra/Note.md` becomes the page `<space path>/Infra/Note`. The vault no longer copies
   the wiki's tree, and only notes inside the home folder are pushed. The target is a path of names below the wiki, typed
   or pasted as a page address.
7. **Page layouts come from front matter** (`xwiki-layout:`), and callouts get a place in a layout (#1153). The writer's
   missing mappings (sub- and superscript, definition lists, hard breaks, figures, includes, children, attachment list,
   gallery, the grid table class) are added one by one. **There is no raw ` ```xwiki ` block.** Reasons: it brings back
   `{{html}}` and the script macros that XWIKI-037 keeps out; the note has no preview of it in Shale; a wrong block makes
   a broken page. What it would add (tabs, chart, liveData, mention, custom style) is of low value. An allow-listed block
   (named macros, `(% %)` with class, id and style only, checked before the push) may come later if a real need appears.
8. **The five office templates ship with the XWiki add-on.** Until the extraction (#810) they ship inside Shale and are
   offered only while the vault's XWiki export is switched on. They are editable like any add-on template.
9. **Status colours** (#1155): the notes of the XWiki home folder show their push state in the file list, in the manner of
   git: new (green, N), changed (yellow, M), not chosen (grey), gone from the vault but in the wiki (red, D, a ghost
   row), changed in the wiki by somebody else (red, !), nothing for sent. A letter stands beside every colour, a folder
   takes the strongest state of its notes, and the local states are told apart from the remote ones, which are as fresh as
   the last check. The file list reads a **source-neutral status** (a time and a list of entries, each with a key, a
   state `in_sync`, `refused`, `failed` or `orphan`, the hash of the plan entry as it was sent, a URL and a text), so the
   XWiki add-on can feed it after the move (EXT-138, written by the add-ons lead); the host derives the colours. Before
   the move the core export writes it per vault, to `.shale/xwiki-status.json`.
10. **Who does what.** The command palette (Ctrl+Shift+P), the location of Ctrl+N and the VS Code keymap belong to the
    performance orchestrator (`dev/palette-keys`), who owns the palette's action registry. **The owner decided that
    VS Code's default keys win and that other actions are rebound where they clash**: the palette is Ctrl+Shift+P, so the
    focus timer moves. The template and capture entries go into that registry (KEY-002). The template core, capture,
    folder rules and the XWiki template set are the xwiki orchestrator's batch (`dev/templates`); the XWiki export changes
    are `dev/xwiki-push`; the add-on side is the add-ons lead's.

The XWiki export follow-ups #1052 (a Basic login proved before the first write), #1112 (delete the attachments Shale sent
that a note no longer uses) and #1113 (mermaid as pictures made in memory) are rows of the XWiki spec and need no decision
of their own here.

## Consequences

- One template format serves the vault, the LaTeX starters' menu, the XWiki add-on and capture. A template written for
  one place needs no change for another.
- A template can do nothing a note's text cannot do. A vault from a stranger, and an add-on's templates, are safe to list
  and to use; the person sees the note that is made.
- The XWiki export changes more than the templates: with the home folder, XWIKI-002, XWIKI-021, XWIKI-041, XWIKI-044,
  XWIKI-045 and XWIKI-046 are changed by new rows (the old rows stay as the record of what is true until the code
  changes), and XWIKI-004 (attachments only), XWIKI-032 and XWIKI-045's known limit are changed too.
- The page layouts mean an office page and its template are written in plain Markdown with a few properties and callouts,
  and the XWiki's own structure macros come from Shale, not from the person's text.
- The macros of the layouts must be checked on the stock 18.4.8 stack, since xwiki.org refuses automated readers and the
  macro list is from a mirror.
- Template-making is an ongoing cost for the add-ons: the host must read, check and offer templates at install, with
  limits, and keep the person's copies apart from the originals.

## Alternatives considered

- **A templates engine with scripts, like Templater.** Rejected: JavaScript in a template is code from a vault or an
  add-on. It would need a sandbox of its own, and the placeholders cover what the office and the colleague asked for.
- **A raw ` ```xwiki ` block** for what the writer cannot produce. Rejected (decision 7).
- **A template folder per device instead of per vault.** Rejected: the owner chose the vault. Templates travel with the
  notes (sync, the office's shared vault), and a second device has them at once.
- **org-mode's contexts** (a template offered only in some buffers or modes) and its Lisp escapes: not taken. The
  `kind` of a template and the folder rules cover the need.
- **Templates for add-ons by a helper process** (the add-on answers "list the templates" over the Source Protocol).
  Rejected for v1: data in the package needs no helper to run, and works while the helper is not running.
