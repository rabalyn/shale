---
title: Bases
language: en
---
A **base** is Obsidian's way to list the notes of a vault in a table: a `.base` file holds filters, and **views** that choose the columns, the order and the number of notes. Shale reads `.base` files from an Obsidian vault and shows them. Back to [[Start here]]; the query language the filters become is in [[Search syntax]], and the blocks that list notes in a note are in [[Query blocks]].

Shale only **reads** a base: it never writes a `.base` file, and a base cannot be edited in Shale yet.

# A base in a tab

Click a `.base` file in the file list (it is shown with the badge "base") and it opens in a tab. The names of the views of the file are along the top: click one to draw it. A table has the notes that match the filters of the base and of the view, as the search would find them, with the columns of the view: the headers are the display names the base gives its properties. The order is the view's `sort`, and a `limit` counts what is left out ("and 12 more"). **Double-click** a note to open it; the pointer resting on one previews it, as in [[Query blocks]]. The table follows the vault: change a note, or the file itself, and it is drawn again by itself.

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

# What is read

| Part of the file | Read as |
|---|---|
| `filters` | `and`, `or` and `not` over filters, each a line of the expression language; the filters of a view are added to those of the base |
| `views` | `type`, `name`, `filters`, `order` (the columns), `sort` (`property` and `direction`), `limit`; the table type is drawn |
| `properties` | the `displayName` of a property is the header of its column |
| `formulas`, `summaries`, `groupBy`, `image`, `cardSize` | read, but not drawn yet |

**Filters** that the query language can say exactly are turned into a query: `file.hasTag("a", "b")`, `file.inFolder("Projects")`, `file.name.contains("x")`, `tags.contains("x")`, comparisons of a property with a value (`status == "done"`, `price > 5`, `note.rank <= 3`), `== null` and `!= null`, and `&&`, `||` and `!` over them. A filter that needs more (a date against `today()`, `file.ext`, arithmetic, a function) makes **that view** say "This view needs a filter that is not read yet" with the text of the filter; the other views of the base are drawn. A view of a type Shale does not draw (a `map`, a `list`) says "A map view is not supported yet".

The columns of a view: `file.name` is the title column; `file.path`, `file.folder`, `file.ext`, `file.size`, `file.ctime`, `file.mtime` and `file.tags` are the properties of the file, `note.status` and `status` a property of the note's front matter. A formula column is empty for now.

Differences from Obsidian: the list has notes and drawings only (not the other files of the vault), at most 200 notes are listed, and a view is searched with the rules of [[Search syntax]], where `[status:done]` is equal without regard to case.
