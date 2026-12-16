# Spec: the draw.io add-on, the reader (DIO)

**IS NOW** = true of the code today · **SHOULD BE** = agreed target.
Format: [ADR-0001](../decisions/0001-spec-driven-development.md). Decision: [ADR-0083](../decisions/0083-addon-file-formats-and-diagrams.md). Issues: #1436 (the reader and the display list), #1354 (the epic).

The draw.io add-on is the crate `crates/shale-addon-drawio`. It knows the file format; Shale paints, edits, checks and writes (ADR-0083). **This first half is the reader**: bytes of a `.drawio`, `.dio`, `.drawio.svg` or `.drawio.png` file in, a checked model out (pages, layers, cells, geometry, styles, labels). It reads no file, opens no connection and starts no program. The second half (#1436) turns the model into the display list of the protocol crate and serves it; editing and writing come later (#1354). The rows name the tests by the start of their names; each test carries the ID of its row.

## What is read

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DIO-001 | **Bytes in, values out.** The crate depends on external crates only (`roxmltree`, `miniz_oxide`, `base64`; BUILD-056) and its code reads no file, opens no connection, starts no program, reads no environment and never unwraps or panics on purpose. A guard reads the source. | IS NOW | `crates/shale-addon-drawio/src/lib.rs` | `dio_001_` |
| DIO-002 | **The kind is decided by the content, never by a name.** A plain `<mxfile>` (with plain or compressed `<diagram>` elements, or a diagram whose text is escaped XML), a bare `<mxGraphModel>` (one page), an `<svg>` whose `content` attribute holds an mxfile, a PNG with an `mxfile` text chunk. Anything else, and an mxfile with no page, is "not a draw.io file". The result is the kind, the attributes of `<mxfile>` and the pages as text (id, name, XML, whether it was compressed). | IS NOW | `crates/shale-addon-drawio/src/container.rs` | `dio_002_` |
| DIO-003 | **UTF-8 with or without a byte order mark.** UTF-16 and UTF-32 (with a mark, or recognised by a zero byte in the first four) are refused with a reason that says to save as UTF-8; bytes that are not UTF-8 are refused. | IS NOW | `crates/shale-addon-drawio/src/container.rs` | `dio_003_` |
| DIO-004 | **A compressed page is `base64( deflateRaw( encodeURIComponent( xml ) ) )`.** White space in the base64 and missing padding are forgiven, a zlib-wrapped stream is read too, the percent-decoding follows `decodeURIComponent` (a broken `%` or a result that is not UTF-8 is an error) and the control characters that draw.io's `zapGremlins` removes are removed. Each failing step has its own sentence. | IS NOW | `crates/shale-addon-drawio/src/compress.rs` | `dio_004_` |
| DIO-005 | **A `.drawio.png` holds the file in a `tEXt`, `zTXt` or `iTXt` chunk with the keyword `mxfile`**, percent-encoded (text that is not percent-encoded is taken as it is). The chunks are walked with checked lengths and the CRC of every chunk that is passed is checked; a chunk longer than the file, a wrong CRC and a file that ends inside a chunk are errors. A PNG without the chunk is not a draw.io file. No image is decoded. | IS NOW | `crates/shale-addon-drawio/src/png.rs` | `dio_005_` |
| DIO-006 | **A `.drawio.svg` is read from the start tag of its root alone.** Its `content` attribute holds the mxfile (as text, entities decoded); the picture behind it is never parsed, so its size and depth do not matter. The standard `<!DOCTYPE svg PUBLIC …>` line is skipped (DIO-015). An svg whose content is no mxfile, or is an svg again, is not a draw.io file. | IS NOW | `crates/shale-addon-drawio/src/xml.rs`, `container.rs` | `dio_006_` |

## Hostile input

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DIO-010 | **Every limit is a field of one struct, `Limits`**, with the constant `Limits::STANDARD`: a file of 32 MiB, 128 MiB unpacked over all pages, 200 pages, 20,000 cells per page, 64 levels of XML, 10,000 characters for a label or any attribute, a style of 1 MiB, 64 parents above a cell, 1,000 waypoints per edge, 64 levels of HTML tags in a label. A test passes a small `Limits`. | IS NOW | `crates/shale-addon-drawio/src/limits.rs` | `dio_010_` |
| DIO-011 | **A file over the size limit and an empty file are refused** before anything is read. | IS NOW | `crates/shale-addon-drawio/src/container.rs` | `dio_011_` |
| DIO-012 | **Unpacking is bounded while it runs.** One budget of unpacked bytes covers all pages of a file together (the inflated bytes of compressed pages, the XML cut out of plain ones, the `content` of an svg, the text of a PNG). An inflate is stopped at the bytes the budget has left and never produces more; a deflate bomb is an error with a sentence and spends nothing. | IS NOW | `crates/shale-addon-drawio/src/compress.rs` | `dio_012_` |
| DIO-013 | **Percent-decoding is bounded the same way**, and follows the rules of `decodeURIComponent`. | IS NOW | `crates/shale-addon-drawio/src/compress.rs` | `dio_013_` |
| DIO-014 | **A file has at most 200 pages.** More is refused before a page is read. | IS NOW | `crates/shale-addon-drawio/src/container.rs` | `dio_014_` |
| DIO-015 | **No DTD, no entity declaration.** XML is parsed only through `xml::parse_with` (DEV-038). Before roxmltree runs, a DOCTYPE with an internal subset (`[`), one that does not end, a second one and one inside the document are refused; a DOCTYPE without a subset (the standard line of an SVG) is cut out of the text. An entity that is not declared is an XML error. | IS NOW | `crates/shale-addon-drawio/src/xml.rs` | `dio_015_` |
| DIO-016 | **Depth and size of the XML are checked before the tree is built.** One pass over the tags, with no stack, counts how deep they nest and refuses more than 64 levels (comments, CDATA, processing instructions, declarations, quoted values and `/>` do not count); roxmltree stops at a limit of nodes. | IS NOW | `crates/shale-addon-drawio/src/xml.rs` | `dio_016_` |
| DIO-017 | **A page has at most 20,000 cells**, the root cell and the layers included. More is refused as a page that cannot be read. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_017_` |
| DIO-018 | **Texts are cut, styles dropped, never refused.** A label, a tooltip, a link or any attribute over 10,000 characters is cut at a character and counted; a style over its limit is dropped (empty) and counted. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_018_` |
| DIO-019 | **An error is a plain English sentence** that a person can read: a fixed text with at most a limit, a page number or a line number. The text of the parser, which quotes the file, never reaches it. | IS NOW | `crates/shale-addon-drawio/src/error.rs` | `dio_019_` |
| DIO-020 | **Whatever the bytes are, the reader returns.** A good file cut at every place (plain, compressed, svg, png) and with single bytes changed never panics and never loops. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_020_` |

## The model

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DIO-030 | **The settings of a page** are those of `<mxGraphModel>` that matter: `dx`, `dy`, `grid` and `gridSize`, `page`, `pageWidth` and `pageHeight`, `background`, `math`, `shadow`. `grid` and `page` are on unless they are `0`; the page is 827 by 1169 when the file gives no size (assumed from draw.io's A4 default). | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_030_` |
| DIO-031 | **Layers and cells in document order.** The root cell is the first cell without a `parent` and is not a cell of the page; the layers are the cells whose parent is the root cell. A cell has `id`, `parent`, a kind (vertex, edge, plain; a cell that is both vertex and edge is an edge), `value`, `style`, `source`, `target`, geometry, `visible` and `collapsed`. Elements below `<root>` that are no cells are skipped and counted. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_031_` |
| DIO-032 | **`object`, `UserObject` and `XmlObject` wrappers** give the label (`label` replaces the `value`), `link`, `tooltip`, `tags`, `placeholders` and every other attribute, kept in file order; the cell is the `mxCell` inside. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_032_` |
| DIO-033 | **Ids are repaired, not refused.** A cell with no id stays and nothing can refer to it; with a duplicate id, the first cell is the one that is referred to. Each cell and each page gets an `item_id` for the protocol (at most 256 bytes, no control character, unique on the page): its own id when that is safe and the first of its kind, else `cell-<n>` or `page-<n>`, with `-1`, `-2` added while taken. The same file gives the same ids. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_033_` |
| DIO-034 | **Parents are repaired.** A parent that is missing or names no cell, a parent chain that loops and a chain deeper than 64 move the cell to the first layer (below the root cell when there is none); a page with no root cell works as if it had one. The walk is iterative and bounded. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_034_` |
| DIO-035 | **An edge end that names no cell stays free**: the id is kept, the cell it names is none. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_035_` |
| DIO-036 | **Geometry is finite.** A number that is `NaN`, infinite, `1e400`, text, or larger than 1e9 in size is read as 0 (a point that has one is dropped) and counted; a number that is missing is 0. A geometry has `x`, `y`, `width`, `height`, `relative`, `offset`, `sourcePoint`, `targetPoint`, the waypoints (at most 1,000) and the alternate bounds. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_036_` |
| DIO-037 | **A page has a name without control characters** (`Page-<n>` when the file has none), and a page with no content is an empty page. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_037_` |
| DIO-038 | **What was repaired is counted and said in plain sentences** that name the page, for the notes of `diagram/open`; a clean file has none. | IS NOW | `crates/shale-addon-drawio/src/model.rs` | `dio_038_` |

## Style

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DIO-040 | **A style string is a map.** The tokens are applied from left to right: a bare name puts in the keys of its entry in the stylesheet table, `key=value` sets a key, the later one wins; `key=` is an empty value and not a missing key; a token with no key is ignored; values are kept as written (no percent-decoding). | IS NOW | `crates/shale-addon-drawio/src/style.rs` | `dio_040_` |
| DIO-041 | **A data URI in `image=`** is read with its media type and whether it is base64: draw.io leaves out `;base64` because `;` separates the pairs, so a payload with no `%` and no `<` is base64; a style that does carry `;base64,` is put back together. | IS NOW | `crates/shale-addon-drawio/src/style.rs` | `dio_041_` |
| DIO-042 | **The defaults of the draw.io stylesheet** for vertices and edges are two documented tables that fill in the keys a style leaves out; the entries and the tables are written from memory of draw.io's stylesheet and are the first thing to check when a drawing looks different. | IS NOW | `crates/shale-addon-drawio/src/style.rs` | `dio_042_` |
| DIO-043 | **Typed getters**: a number is held in a range (none when it is not a finite number), a flag is `1`/`true` or `0`/`false`, and `fontStyle` is a bit mask (1 bold, 2 italic, 4 underline, 8 strike-through). | IS NOW | `crates/shale-addon-drawio/src/style.rs` | `dio_043_` |
| DIO-044 | **A colour** is `#rgb`, `#rrggbb`, `none` (and `transparent`), `default` (the colour of the theme), `light-dark(light, dark)` (the light one counts), `rgb(r, g, b)` or one of eighteen CSS names; anything else is no colour. | IS NOW | `crates/shale-addon-drawio/src/style.rs` | `dio_044_` |

## Labels

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DIO-050 | **A label that is not HTML is taken literally** with its line feeds and tabs; carriage returns and other control characters are dropped. | IS NOW | `crates/shale-addon-drawio/src/label.rs` | `dio_050_` |
| DIO-051 | **An HTML label (`html=1`) is reduced to runs of text** (text, bold, italic, underline, strike-through, size, colour, monospace) by one pass with a stack of looks: `b i u s font code pre`, the CSS of `style` attributes, `br`, blocks, lists, rules, headings and tables as lines and tabs; white space is collapsed as a browser does. The style of the cell (`fontStyle`, `fontSize`, `fontColor`, `fontFamily`) is the look under the tags. No markup reaches the host. | IS NOW | `crates/shale-addon-drawio/src/label.rs` | `dio_051_` |
| DIO-052 | **What is not text is dropped.** `script` and `style` with their content, comments, declarations and processing instructions, content hidden by `display:none`, images; unknown tags are dropped and their text kept; markup that arrives as entities is text. | IS NOW | `crates/shale-addon-drawio/src/label.rs` | `dio_052_` |
| DIO-053 | **Broken HTML is read as far as it goes and the label is bounded.** A `<` that starts no tag is text, an end tag closes the nearest open tag of its name, a tag or comment that does not end drops the rest, tags nest to 64 levels; input and output are cut at 10,000 characters and the label says it was cut. | IS NOW | `crates/shale-addon-drawio/src/label.rs` | `dio_053_` |
| DIO-054 | **Entities**: the five of XML, `nbsp` and a few more by name, and numeric ones for characters that are no control characters; an unknown or broken one stays as written. | IS NOW | `crates/shale-addon-drawio/src/label.rs` | `dio_054_` |
| DIO-055 | **Placeholders**: with `placeholders="1"` on the wrapper, `%name%` is replaced by the attribute of that name (also `id`, `label`, `link`, `tooltip`, `tags`); an unknown name stays as written, a value is not expanded again, and the result is bounded. | IS NOW | `crates/shale-addon-drawio/src/label.rs` | `dio_055_` |

## The second half and later

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| DIO-060 | **Shapes become display-list items** (EXT-345, EXT-346): the core shapes (rectangle, rounded, ellipse, rhombus, triangle, hexagon, cylinder, cloud, note, text, image) with fill, stroke, dash, opacity, rotation and the label as text runs. #1436 | SHOULD BE | — | — |
| DIO-061 | **Edges become items with a route**: the stored waypoints, the arrowheads, the edge label, the free ends. #1436 | SHOULD BE | — | — |
| DIO-062 | **Containers, groups, swimlanes and layers** keep their parents and their order; a hidden layer or cell is not shown. #1436 | SHOULD BE | — | — |
| DIO-063 | **What cannot be drawn is a placeholder item** (a dashed box with its label); a remote picture is never fetched. #1436 | SHOULD BE | — | — |
| DIO-064 | **The helper `shale-source-drawio` serves `diagram/open`, `diagram/page`, `diagram/index` and `diagram/close`** (EXT-343, EXT-344), with its manifest (`[[file_formats]]`, EXT-340) and the release wiring; the notes of `diagram/open` are the sentences of DIO-038. #1436 | SHOULD BE | — | — |
| DIO-065 | **Nothing is written in this phase**: opening, switching pages and layers leave the file as it is (EXT-354). #1436 | SHOULD BE | — | — |
| DIO-066 | **Later phases**: edit operations that patch the original XML and keep each page's compression, `.drawio.svg` with its picture, stencils, shape libraries. #1354 | SHOULD BE | — | — |
