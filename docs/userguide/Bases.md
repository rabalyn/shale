---
title: Bases
language: en
created: 2026-11-27T18:44:24+01:00
---
A **base** is Obsidian's way to list the notes of a vault in a table or as cards: a `.base` file holds filters, and **views** that choose the columns, the order and the number of notes. Shale reads `.base` files from an Obsidian vault and shows them. Back to [[Start here]]; the query language the filters become is in [[Search syntax]], and the blocks that list notes in a note are in [[Query blocks]].

Shale only **reads** a base: it never writes a `.base` file, and a base cannot be edited in Shale yet.

# A base in a tab

Click a `.base` file in the file list (it is shown with the badge "base") and it opens in a tab. The names of the views of the file are along the top: click one to draw it. The tab keeps the view you chose while Shale runs, also when you rename or move the file. A table has the notes that match the filters of the base and of the view, as the search would find them, with the columns of the view: the headers are the display names the base gives its properties. The order is the view's `sort`, and a `limit` counts what is left out ("and 12 more"). A view with `groupBy` has a heading for each group, in the direction of the view (the notes with no value last) or in the order of its `groupOrder`, which lists the groups that are shown. A table that names `summaries` has a **Summary** row under it. **Double-click** a note to open it; the pointer resting on one previews it, as in [[Query blocks]]. The table follows the vault: change a note, or the file itself, and it is drawn again by itself.

# A base in a note

- `![[Tasks.base]]` on a line of its own draws the first view of the base in the note, and `![[Tasks.base#Open projects]]` the view of that name. The note keeps its line: nothing is written into it.
- A fenced block `base` holds a base of its own, and its first view is drawn:

````
```base
filters:
  and:
    - file.hasTag("project")
views:
  - type: table
    name: Projects
    order:
      - file.name
      - status
```
````

Both are drawn in the reading view, in the editor with the preview on ([[Editor]]), and written as a table of the notes at the moment of the export in the PDF, the Word file, the LaTeX export and the site ([[PDF]], [[Publishing a vault]]). A base or a view that is not there, or a base that cannot be read, is said in the frame; the rest of the note is drawn.

# Renaming a base

A `.base` file is a file like any other for links: renaming or moving it rewrites `![[Tasks.base]]`, `![[Tasks.base#Open projects]]` and `[[Tasks.base]]` in your notes (when "update links" is on), and the base lists the notes that embed it among its backlinks. A canvas that has the base as a file card follows too, as for any file ([[Drawings]]).

# What is read

| Part of the file | Read as |
|---|---|
| `filters` | `and`, `or` and `not` over filters, each a line of the expression language; the filters of a view are added to those of the base |
| `formulas` | a formula is an expression, used as `formula.name` in `order`, `sort`, `groupBy` and filters |
| `views` | `type`, `name`, `filters`, `order` (the columns), `sort` (`property` and `direction`), `groupBy` (`property`, `direction`) with `groupOrder`, `summaries`, `limit`, and for cards `image`; the table and cards types are drawn |
| `properties` | the `displayName` of a property is the header of its column |
| `summaries` | the name of a custom summary and its formula over `values` (`values.mean().round(2)`) |

**Filters** that the query language can say exactly are turned into a query and found by the search worker: `file.hasTag("a", "b")`, `file.inFolder("Projects")`, `file.name.contains("x")`, `tags.contains("x")`, comparisons of a property with a value (`status == "done"`, `price > 5`, `note.rank <= 3`), `== null` and `!= null`, and `&&`, `||` and `!` over them. **Every other filter is run on each note** that the rest finds, by Shale's own evaluator of the expression language: a date against `today()`, `file.ext`, arithmetic, functions. (Up to 2000 notes are run; more says "the search was cut short".) A filter that is not read, or that calls a function Shale does not have, makes **that view** say "This view has a filter that is not read" with its text; the other views of the base are drawn. A view of a type Shale does not draw (a `map`, a `list`) says "A map view is not supported yet".

The columns of a view: `file.name` is the title column; `file.path`, `file.folder`, `file.ext`, `file.size`, `file.ctime`, `file.mtime` and `file.tags` are the properties of the file, `note.status` and `status` a property of the note's front matter, and `formula.name` a formula.

# Formulas

A formula reads the expression language of Obsidian's *Bases syntax* page: numbers, text, `true` and `false`, lists, `+ - * / %`, comparisons, `&& || !`, properties (`price`, `note.price`, `file.name`, `formula.other`, `this.name`), and these functions:

- **global**: `if`, `now`, `today`, `date`, `duration`, `number`, `min`, `max`, `list`, `link`, `image`;
- **any**: `isTruthy`, `toString`, `isType`;
- **text**: `contains`, `containsAll`, `containsAny`, `startsWith`, `endsWith`, `isEmpty`, `lower`, `title`, `trim`, `replace`, `repeat`, `reverse`, `slice`, `split`;
- **numbers**: `abs`, `ceil`, `floor`, `round`, `toFixed`;
- **dates**: `format`, `date`, `time`, `relative`, `year`, `month`, `day`…, and `date + "1M"` and the difference of two dates, which is a duration (`.days`, `.hours`);
- **lists**: `contains`, `containsAll`, `containsAny`, `filter`, `flat`, `join`, `map`, `reduce` (`value`, `index` and `acc` name the item), `reverse`, `slice`, `sort`, `unique`, `isEmpty`, and `sum`, `mean`, `median`, `min`, `max`;
- **files and links**: `asLink`, `hasLink`, `hasProperty`, `hasTag`, `inFolder`, `asFile`, `linksTo`; **objects**: `keys`, `values`; **patterns**: `/re/.matches(text)`.

A formula that fails in one note (an unknown function, text where a number is needed, a division by zero) shows a muted **error** in that cell, with the reason when the pointer rests on it; the rest of the table is drawn. A date has no time zone (it is read as written), and a month in a duration is a calendar month when it is added to a date.

# Cards

A `cards` view draws a card for each note: the title, the properties of `order` that the note has, and a **cover image** at the left, the picture named by the view's `image` property (`image: note.cover`, or the name of a property; a formula works too). The value can be a picture of the vault (`cover.png`, `[[cover.png]]`) or an address on the web. A picture of the vault is shown as an embed shows it. A web address follows the setting **Load images from the web** (Settings → Editor): off, the card has a small box "Load from <host>" that loads that one picture when you click it, and nothing is fetched until then. Groups work as in a table; summaries are for tables only.

Differences from Obsidian: the list has notes and drawings only (not the other files of the vault), at most 200 notes are listed, and a view is searched with the rules of [[Search syntax]], where `[status:done]` is equal without regard to case.
