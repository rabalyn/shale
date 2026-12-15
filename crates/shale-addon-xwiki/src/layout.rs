//! The page layouts of the XWiki export (XWIKI-073, XWIKI-079 to XWIKI-083, ADR-0068 decision 7): the five office templates, written around
//! a note that the writer already converted. Pure text in, text out. The `(% … %)` and `((( )))` of a page come only from here and from
//! callouts, never from the person's text (XWIKI-074): the classes are fixed in this file.

/// A layout the front matter names with `xwiki-layout:`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Einfache Seite (XWIKI-079)
    Simple,
    /// Artikel (XWIKI-080)
    Article,
    /// Enzyklopädie (XWIKI-081)
    Encyclopedia,
    /// Besprechungsprotokoll (XWIKI-082)
    Minutes,
    /// Technische Dokumentation (XWIKI-083)
    Techdoc,
}

/// The values `xwiki-layout:` takes, for the report.
pub const NAMES: &str = "simple, article, encyclopedia, minutes, techdoc";

/// The properties of the technical documentation's table, as `(front matter key, header cell)` (XWIKI-083).
pub const PROPERTIES: [(&str, &str); 5] = [("dokumenttyp", "Dokumenttyp"), ("service", "Service"), ("servicekoordinator", "Servicekoordinator:in"), ("team", "Verantwortliches Team (ggf. Triade)"), ("status", "Status der Dokumentation")];

impl Layout {
    /// The layout a word names, in any case.
    pub fn parse(word: &str) -> Option<Layout> {
        match word.trim().to_lowercase().as_str() {
            "simple" => Some(Layout::Simple),
            "article" => Some(Layout::Article),
            "encyclopedia" => Some(Layout::Encyclopedia),
            "minutes" => Some(Layout::Minutes),
            "techdoc" => Some(Layout::Techdoc),
            _ => None,
        }
    }

    /// Whether the layout has a place for a `[!lead]` and an `[!infobox]` callout (XWIKI-075).
    pub fn has_lead_and_infobox(self) -> bool {
        matches!(self, Layout::Article | Layout::Encyclopedia)
    }

    /// Whether the layout has a place for a `[!summary]` callout (XWIKI-075, XWIKI-083).
    pub fn has_summary(self) -> bool {
        self == Layout::Techdoc
    }

    /// Whether the note's own `#` heading stays in the page (the minutes: the title is that heading, XWIKI-082).
    pub fn keeps_title_heading(self) -> bool {
        self == Layout::Minutes
    }

    /// Whether the pictures that have a caption go to the side column (XWIKI-080).
    pub fn moves_figures_aside(self) -> bool {
        self == Layout::Article
    }
}

/// What a layout wraps: every part is XWiki 2.1 text already, with no blank line at its end.
#[derive(Debug, Default)]
pub struct Parts {
    /// the note's title as written text, when it has one
    pub title: Option<String>,
    /// `toc-start:` of the front matter
    pub toc_start: Option<u8>,
    /// the converted note
    pub body: String,
    pub lead: Option<String>,
    pub infobox: Option<String>,
    /// the `[!summary]` callout: its written title and its body
    pub summary: Option<(Option<String>, String)>,
    /// the pictures with a caption, for the side column of the article
    pub figures: Vec<String>,
    /// the five cells of the technical documentation, in the order of [`PROPERTIES`]
    pub properties: Vec<String>,
}

/// The table of contents macro in the form the XWiki editor keeps: `{{toc/}}`, or from a level on `{{toc start="2"/}}` (XWIKI-077, XWIKI-165).
pub fn toc(start: Option<u8>) -> String {
    match start {
        Some(n) => format!("{{{{toc start=\"{n}\"/}}}}"),
        None => "{{toc/}}".to_string(),
    }
}

/// The index of the child pages: a macro of the default flavor, which every normal XWiki has (XWIKI-089).
pub const CHILDREN: &str = "{{children/}}";

/// The same index with no "Attachments" node, for a page that lists its files itself (XWIKI-102, #1172). `children` has no parameter for that: it is
/// the wiki macro `XWiki.ChildrenMacro` (xwiki-platform, `xwiki-platform-index-tree-macro/src/main/resources/XWiki/ChildrenMacro.xml`), whose code is
///
/// ```text
/// #set ($sort = $xcontext.macro.params.sort.replaceAll('([~"])', '~$1'))
/// #if ("$!xcontext.macro.params.root" != '')
///   #set ($root = $xcontext.macro.params.root.replaceAll('([~"])', '~$1'))
/// #else
///   #set ($root = 'document:')
/// #end
/// {{documentTree root="$root" sortDocumentsBy="$!sort" /}}
/// ```
///
/// and `documentTree` shows attachments by default (`showAttachments`, `XWiki/DocumentTree.xml`). With no `root` and no `sort` that is
/// `root="document:"` and an empty `sortDocumentsBy`; this adds `showAttachments="false"`. `documentTree` is on the office's macro list.
pub const CHILDREN_WITHOUT_ATTACHMENTS: &str = "{{documentTree root=\"document:\" sortDocumentsBy=\"\" showAttachments=\"false\"/}}";

/// A picture with its caption, as plain XWiki 2.1 that needs no macro (XWIKI-087): a group of the class `figure` that holds the image
/// and, below it, the caption in italics.
pub fn figure(image: &str, caption: &str) -> String {
    group("figure", &[image, &format!("//{caption}//")])
}

/// The list of the page's attachments as plain bullets of links under a bold label, or `None` when there are none (XWIKI-090).
/// Each of `links` is a written `[[label>>attach:name]]`.
pub fn attachment_list(links: &[String]) -> Option<String> {
    if links.is_empty() {
        return None;
    }
    let items: Vec<String> = links.iter().map(|l| format!("* {l}")).collect();
    Some(format!("**Attachments**\n\n{}", items.join("\n")))
}

/// The non-empty parts, each without the line ends at its end (a space stays: the last cell of a table can be empty, XWIKI-165), with one blank line
/// between them.
fn blank_join(parts: &[&str]) -> String {
    parts.iter().map(|p| p.trim_end_matches('\n')).filter(|p| !p.trim().is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// A group `(% class="…" %)((( … )))` of the parts, in the form the XWiki editor keeps (XWIKI-165): the parameters and the three brackets on two
/// lines, and no blank line before the closing brackets.
fn group(class: &str, parts: &[&str]) -> String {
    format!("(% class=\"{class}\" %)\n(((\n{}\n)))", blank_join(parts))
}

/// A box of the stock XWiki with a fixed title and the table of contents in it, on three lines as the XWiki editor keeps it (XWIKI-165).
fn contents_box(css: Option<&str>, title: &str, toc: &str) -> String {
    match css {
        Some(css) => format!("{{{{box cssClass=\"{css}\" title=\"**{title}**\"}}}}\n{toc}\n{{{{/box}}}}"),
        None => format!("{{{{box title=\"**{title}**\"}}}}\n{toc}\n{{{{/box}}}}"),
    }
}

/// The lead text of a layout: the jumbotron of the office's templates.
fn jumbotron(inner: &[&str]) -> String {
    group("jumbotron", &[&group("container", inner)])
}

/// The note in the layout. A layout always has its table of contents (`toc-start` only moves its start).
pub fn wrap(layout: Layout, p: &Parts) -> String {
    let heading = p.title.as_deref().map(|t| format!("= {t} =")).unwrap_or_default();
    let lead = p.lead.as_deref().unwrap_or("");
    let infobox = p.infobox.as_deref().unwrap_or("");
    let out = match layout {
        Layout::Simple => blank_join(&[&contents_box(Some("floatinginfobox"), "Contents", &toc(p.toc_start)), &p.body]),
        Layout::Minutes => blank_join(&[&contents_box(Some("box floatinginfobox"), "Summary", &toc(p.toc_start.or(Some(2)))), &p.body]),
        Layout::Article => {
            let top = if lead.is_empty() { String::new() } else { jumbotron(&[&heading, lead]) };
            let contents = contents_box(None, "Contents", &toc(p.toc_start));
            let mut side: Vec<&str> = vec![&contents, infobox];
            side.extend(p.figures.iter().map(String::as_str));
            let main = group("col-xs-12 col-sm-8", &[&p.body]);
            let aside = group("col-xs-12 col-sm-4", &side);
            blank_join(&[&top, &group("row", &[&main, &aside])])
        }
        Layout::Encyclopedia => {
            let title_box = group("box", &[&heading, infobox]);
            let contents = group("box", &["**Contents**", &toc(p.toc_start)]);
            let aside = group("col-xs-12 col-sm-4 col-sm-push-8", &[&title_box, &contents]);
            let top = if lead.is_empty() { String::new() } else { jumbotron(&[lead]) };
            let main = group("col-xs-12 col-sm-8 col-sm-pull-4", &[&top, &p.body]);
            group("row", &[&aside, &main])
        }
        Layout::Techdoc => {
            let table: String = PROPERTIES.iter().enumerate().map(|(i, (_, head))| format!("|={head}|{}\n", p.properties.get(i).map(String::as_str).filter(|v| !v.is_empty()).unwrap_or(" "))).collect();
            let summary = match &p.summary {
                Some((title, body)) => {
                    let head = title.as_deref().map(|t| format!("**{t}**")).unwrap_or_default();
                    group("box infomessage", &[&head, body])
                }
                None => String::new(),
            };
            blank_join(&[&table, &summary, &p.body])
        }
    };
    format!("{out}\n")
}
