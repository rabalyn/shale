//! The look of a Word file (IMP-040, IMP-041, rabalyn/shale#338): pandoc keeps the text and its
//! structure, not the page setup, the fonts and sizes, the spacing, the alignment or the colours.
//! This module reads them from the file itself with roxmltree. The page and the body text go to the
//! note's properties (`print-*`, which the PDF export reads); the colours of runs go into the text
//! through a tagged copy of the file: pandoc's reader drops direct run formatting and a Lua filter
//! cannot read the file, so each coloured run gets private-use sentinels around its text in
//! `word/document.xml`, which survive pandoc as plain characters and become HTML afterwards
//! ([`colours_to_html`]). Page breaks (IMP-044) go the same way with a sentinel paragraph at the
//! place of each break ([`mark_breaks`], [`breaks_to_html`]). Nothing here fails the import: a file that cannot be read gives no look
//! and no colours.

use crate::unpack as archive;
use roxmltree::{Document, Node};
use std::path::{Path, PathBuf};

/// The namespace of `w:` (WordprocessingML).
pub(crate) const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// Marks the start of a tag (`c:RRGGBB` or `h:RRGGBB`, then [`TAG_END`]).
const OPEN: char = '\u{E000}';
const TAG_END: char = '\u{E001}';
/// Ends a text colour.
const CLOSE_COLOUR: char = '\u{E002}';
/// Ends a highlight.
const CLOSE_MARK: char = '\u{E003}';

/// Stands for a page break (IMP-044): in a paragraph of its own, or where a manual break was.
const BREAK: char = '\u{E004}';
/// What a break becomes in the note (the contract with the PDF export).
const BREAK_HTML: &str = "<div style=\"page-break-after: always;\"></div>";

/// Starts the sentinel of a paragraph's alignment (IMP-046): then a letter (`l`, `c`, `r`, `j`) and [`ALIGN_END`].
const ALIGN: char = '\u{E005}';
const ALIGN_END: char = '\u{E006}';

/// Paper sizes in twips (portrait) and how close a page must be to match (IMP-040).
const PAPERS: [(&str, u32, u32); 4] = [("A4", 11906, 16838), ("A5", 8391, 11906), ("Letter", 12240, 15840), ("Legal", 12240, 20160)];
const PAPER_TOLERANCE: u32 = 20;

/// What was read from a Word file: each field is `None` when the file does not say.
#[derive(Debug, Default, PartialEq)]
pub struct Look {
    paper: Option<String>,
    margins: Option<String>,
    font: Option<&'static str>,
    font_size: Option<String>,
    line_spacing: Option<String>,
    paragraph_spacing: Option<String>,
    align: Option<&'static str>,
    heading_color: Option<String>,
    /// `normal` or `bold`, from Heading 1 (#366)
    heading_weight: Option<&'static str>,
    /// pt of Heading 1 to 6, joined by spaces; none when a level has no size (#366)
    heading_sizes: Option<String>,
    /// whether Heading 1 has numbering; `None` when there are no styles to tell (#366)
    headings_numbered: Option<bool>,
    /// the deepest level of the run of Heading styles from 1 that all start a page (IMP-044)
    break_before: Option<u8>,
    /// the width of the text of the last section in twips: the page less the left and right margins (IMP-037)
    text_width: Option<f64>,
    /// the document part was read: a Word import never prints a title of its own, and has a table of contents or not
    title_off: bool,
    toc: bool,
}

impl Look {
    /// The width of the text of the Word page in inches, for the share a picture has of it (IMP-037); Word's default
    /// of 6.5 inches (Letter with margins of one inch) when the file does not say.
    pub fn text_width_in(&self) -> f64 {
        self.text_width.filter(|w| *w > 0.0).map_or(6.5, |w| w / 1440.0)
    }

    /// The properties in the order of IMP-040, values without units. Empty for a file that could not be read.
    pub fn props(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        let mut put = |k: &'static str, v: Option<String>| out.extend(v.map(|v| (k, v)));
        put("print-paper", self.paper.clone());
        put("print-margins", self.margins.clone());
        put("print-font", self.font.map(String::from));
        put("print-font-size", self.font_size.clone());
        put("print-line-spacing", self.line_spacing.clone());
        put("print-paragraph-spacing", self.paragraph_spacing.clone());
        put("print-align", self.align.map(String::from));
        // a colour starts with `#`, which YAML reads as a comment unless it is quoted
        put("print-heading-color", self.heading_color.as_deref().map(super::yaml));
        put("print-heading-weight", self.heading_weight.map(String::from));
        put("print-heading-sizes", self.heading_sizes.as_deref().map(super::yaml));
        put("print-break-before", self.break_before.map(|n| n.to_string()));
        put("print-title", self.title_off.then(|| "false".to_string()));
        put("print-toc", (self.title_off && !self.toc).then(|| "false".to_string()));
        // CFG-042: Word does not number headings unless the style does
        put("numbered-headings", (self.headings_numbered == Some(false)).then(|| "false".to_string()));
        out
    }
}

/// A number of at most two decimals without trailing zeros (`8`, `1.15`, `10.5`).
fn trim_num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Twips as millimetres with one decimal, `.0` dropped (`1134` → `20`, `12240` → `215.9`).
fn mm(twips: f64) -> String {
    let v = (twips * 25.4 / 1440.0 * 10.0).round() / 10.0;
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// The paper as the contract writes it: a known size by name when it stands upright, else `<W>x<H>mm`.
fn paper(w: f64, h: f64) -> String {
    let near = |a: f64, b: u32| (a - b as f64).abs() <= PAPER_TOLERANCE as f64;
    let known = PAPERS.iter().find(|(_, pw, ph)| (near(w, *pw) && near(h, *ph)) || (near(w, *ph) && near(h, *pw)));
    match known {
        Some((name, ..)) if w <= h => (*name).to_string(),
        _ => format!("{}x{}mm", mm(w), mm(h)),
    }
}

pub(crate) fn is_w(n: Node, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(W)
}

/// The first child of `n` named `name` in `w:`.
pub(crate) fn child<'a, 'i>(n: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| is_w(*c, name))
}

pub(crate) fn val<'a>(n: Node<'a, '_>, attr: &str) -> Option<&'a str> {
    n.attribute((W, attr))
}

/// The font names of a theme: (major, minor) `a:latin typeface`.
fn theme_fonts(theme: &Document) -> (Option<String>, Option<String>) {
    let face = |part: &str| {
        let p = theme.descendants().find(|n| n.is_element() && n.tag_name().name() == part)?;
        let latin = p.children().find(|n| n.is_element() && n.tag_name().name() == "latin")?;
        latin.attribute("typeface").filter(|t| !t.is_empty()).map(String::from)
    };
    (face("majorFont"), face("minorFont"))
}

/// A colour of a theme (`accent1`, `dk2`, …; Word's `text1` and `background1` names too) as `RRGGBB`.
fn theme_colour(theme: &Document, name: &str) -> Option<String> {
    let slot = match name {
        "text1" => "dk1",
        "background1" => "lt1",
        "text2" => "dk2",
        "background2" => "lt2",
        n => n,
    };
    let scheme = theme.descendants().find(|n| n.is_element() && n.tag_name().name() == "clrScheme")?;
    let entry = scheme.children().find(|n| n.is_element() && n.tag_name().name() == slot)?;
    let c = entry.children().find(|n| n.is_element())?;
    // a system colour (`sysClr`) has a name in `val` and its colour in `lastClr`
    let hex = c.attribute("lastClr").or_else(|| c.attribute("val"))?;
    hex6(hex)
}

/// `hex` (`RRGGBB`) as hue, saturation and lightness, each in 0..=1.
fn to_hsl(hex: &str) -> (f64, f64, f64) {
    let ch = |i: usize| f64::from(u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0)) / 255.0;
    let (r, g, b) = (ch(0), ch(2), ch(4));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

/// Hue, saturation and lightness (0..=1) as `RRGGBB`; a channel is cut down to its whole value,
/// which is how Word's own values come out (accent1 `156082` with shade `BF` is `0F4761`).
fn from_hsl(h: f64, s: f64, l: f64) -> String {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h * 6.0).floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let byte = |v: f64| ((v + m) * 255.0 + 1e-6).floor().clamp(0.0, 255.0) as u8;
    format!("{:02X}{:02X}{:02X}", byte(r), byte(g), byte(b))
}

/// A theme colour lightened or darkened as Word does (IMP-041): in HSL, `w:themeTint` (`t`, a hex
/// byte, `t / 255` of the colour is kept) lifts the lightness towards white, `L = L * t + (1 - t)`,
/// and `w:themeShade` (`s`) pulls it towards black, `L = L * s`; hue and saturation stay.
fn tint_shade(hex: &str, tint: Option<u8>, shade: Option<u8>) -> String {
    if tint.is_none() && shade.is_none() {
        return hex.to_string();
    }
    let (h, s, mut l) = to_hsl(hex);
    if let Some(t) = tint {
        let t = f64::from(t) / 255.0;
        l = l * t + (1.0 - t);
    }
    if let Some(sh) = shade {
        l *= f64::from(sh) / 255.0;
    }
    from_hsl(h, s, l)
}

/// `hex` as upper case `RRGGBB` when it is six hex digits.
fn hex6(hex: &str) -> Option<String> {
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| hex.to_ascii_uppercase())
}

/// The generic family of a font name: mono, then sans, then serif; `None` for a name not known.
pub fn font_family(name: &str) -> Option<&'static str> {
    let n = name.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if any(&["courier", "consolas", "menlo", "monaco", "mono", "lucida console", "cascadia"]) {
        Some("mono")
    } else if any(&[
        "calibri",
        "arial",
        "aptos",
        "helvetica",
        "segoe",
        "verdana",
        "tahoma",
        "open sans",
        "sans",
        "trebuchet",
        "candara",
        "corbel",
        "lato",
        "roboto",
        "franklin",
        "gill",
        "century gothic",
        "avenir",
        "futura",
        "ubuntu",
        "inter",
    ]) {
        Some("sans")
    } else if any(&["times", "cambria", "georgia", "garamond", "book antiqua", "palatino", "serif", "constantia", "baskerville", "bookman", "century schoolbook", "minion", "charter", "didot"]) {
        Some("serif")
    } else {
        None
    }
}

/// Run and paragraph properties as they add up: the defaults of the document, then the style Normal.
#[derive(Default)]
struct Base {
    font: Option<String>,
    /// half points
    size: Option<f64>,
    line: Option<f64>,
    line_rule: Option<String>,
    after: Option<f64>,
    jc: Option<String>,
}

impl Base {
    /// Lay the `w:rPr` and `w:pPr` found in `holder` over what is there.
    fn apply(&mut self, holder: Node, fonts: &(Option<String>, Option<String>)) {
        if let Some(r) = child(holder, "rPr") {
            if let Some(f) = child(r, "rFonts") {
                // a theme font wins over a name, as in Word
                let themed = ["asciiTheme", "hAnsiTheme"].iter().find_map(|a| val(f, a)).map(|t| {
                    let major = t.starts_with("major");
                    if major {
                        fonts.0.clone()
                    } else {
                        fonts.1.clone()
                    }
                });
                let named = ["ascii", "hAnsi"].iter().find_map(|a| val(f, a)).map(|s| Some(s.to_string()));
                if let Some(font) = themed.or(named) {
                    self.font = font;
                }
            }
            if let Some(s) = child(r, "sz").and_then(|s| val(s, "val")).and_then(|v| v.parse().ok()) {
                self.size = Some(s);
            }
        }
        if let Some(p) = child(holder, "pPr") {
            if let Some(s) = child(p, "spacing") {
                if let Some(l) = val(s, "line").and_then(|v| v.parse().ok()) {
                    self.line = Some(l);
                    self.line_rule = val(s, "lineRule").map(String::from);
                }
                if let Some(a) = val(s, "after").and_then(|v| v.parse().ok()) {
                    self.after = Some(a);
                }
            }
            if let Some(j) = child(p, "jc").and_then(|j| val(j, "val")) {
                self.jc = Some(j.to_string());
            }
        }
    }
}

/// The look from the text of `word/document.xml`, `word/styles.xml` and `word/theme/theme1.xml`
/// (the last two optional). A part that does not parse counts as missing.
pub fn read(document: &str, styles: Option<&str>, theme: Option<&str>) -> Look {
    let mut look = Look::default();
    let Ok(doc) = crate::xml_limits::parse(document) else { return look };
    look.title_off = true;
    look.toc = has_toc(&doc);
    // the last section holds the page setup of the document
    if let Some(sect) = doc.descendants().rfind(|n| is_w(*n, "sectPr")) {
        let num = |n: Node, a: &str| val(n, a).and_then(|v| v.parse::<f64>().ok());
        if let Some(pg) = child(sect, "pgSz") {
            if let (Some(mut w), Some(mut h)) = (num(pg, "w"), num(pg, "h")) {
                if val(pg, "orient") == Some("landscape") && w < h {
                    std::mem::swap(&mut w, &mut h);
                }
                look.paper = Some(paper(w, h));
            }
        }
        if let (Some(w), Some(left), Some(right)) = (child(sect, "pgSz").and_then(|pg| num(pg, "w")), child(sect, "pgMar").and_then(|m| num(m, "left")), child(sect, "pgMar").and_then(|m| num(m, "right"))) {
            look.text_width = Some(w - left - right);
        }
        if let Some(m) = child(sect, "pgMar") {
            let sides: Option<Vec<String>> = ["top", "right", "bottom", "left"].iter().map(|a| num(m, a).map(mm)).collect();
            look.margins = sides.map(|s| s.join(" "));
        }
    }
    let theme = theme.and_then(|t| crate::xml_limits::parse(t).ok());
    let Some(styles) = styles.and_then(|s| crate::xml_limits::parse(s).ok()) else { return look };
    let fonts = theme.as_ref().map(theme_fonts).unwrap_or((None, None));
    let mut base = Base::default();
    if let Some(defaults) = styles.descendants().find(|n| is_w(*n, "docDefaults")) {
        for part in ["rPrDefault", "pPrDefault"] {
            if let Some(d) = child(defaults, part) {
                base.apply(d, &fonts);
            }
        }
    }
    let style = |id: &str| styles.descendants().find(|n| is_w(*n, "style") && val(*n, "styleId") == Some(id));
    if let Some(normal) = style("Normal") {
        base.apply(normal, &fonts);
    }
    look.font = base.font.as_deref().and_then(font_family);
    look.font_size = base.size.map(|s| trim_num(s / 2.0));
    let size_pt = base.size.map(|s| s / 2.0);
    look.line_spacing = match (base.line, base.line_rule.as_deref()) {
        (Some(l), None | Some("auto")) => Some(trim_num(l / 240.0)),
        (Some(l), Some(_)) => size_pt.filter(|s| *s > 0.0).map(|s| trim_num(l / 20.0 / s)),
        _ => None,
    };
    look.paragraph_spacing = base.after.map(|a| trim_num(a / 20.0));
    look.align = Some(if matches!(base.jc.as_deref(), Some("both" | "distribute")) { "justify" } else { "left" });
    let palette = Palette { styles: Some(&styles), theme: theme.as_ref() };
    look.heading_color = palette.of_style("Heading1").and_then(|(c, _)| c);
    look.heading_color = look.heading_color.map(|c| format!("#{c}"));
    let heading = |n: u8| styles.descendants().find(|s| is_w(*s, "style") && heading_level(*s) == Some(n));
    if let Some(h1) = heading(1) {
        let default_rpr = styles.descendants().find(|n| is_w(*n, "rPrDefault")).and_then(|d| child(d, "rPr"));
        let chain = style_chain(&styles, h1);
        let bold = chain.iter().find_map(|s| child(*s, "rPr").and_then(|r| child(r, "b"))).or_else(|| default_rpr.and_then(|r| child(r, "b"))).is_some_and(flag);
        look.heading_weight = Some(if bold { "bold" } else { "normal" });
        let numbering = chain.iter().find_map(|s| child(*s, "pPr").and_then(|p| child(p, "numPr")));
        look.headings_numbered = Some(numbering.and_then(|n| child(n, "numId")).and_then(|i| val(i, "val")).is_some_and(|id| id.trim() != "0"));
    } else {
        look.headings_numbered = Some(false);
    }
    // a level without a size of its own has the size of the document defaults, as in Word
    let default_size = styles.descendants().find(|n| is_w(*n, "rPrDefault")).and_then(|d| child(d, "rPr")).and_then(|r| child(r, "sz")).and_then(|z| val(z, "val")).and_then(|v| v.parse::<f64>().ok());
    let sizes: Option<Vec<String>> = (1..=6)
        .map(|n| {
            let size = style_chain(&styles, heading(n)?).iter().find_map(|s| child(*s, "rPr").and_then(|r| child(r, "sz")).and_then(|z| val(z, "val")).and_then(|v| v.parse::<f64>().ok())).or(default_size);
            size.filter(|s| *s > 0.0).map(|s| trim_num(s / 2.0))
        })
        .collect();
    look.heading_sizes = sizes.map(|s| s.join(" "));
    look.break_before = break_level(&styles);
    look
}

/// `style` and the styles it is based on, nearest first (a loop or a missing style ends the list).
fn style_chain<'a, 'i>(styles: &'a Document<'i>, style: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    let mut out = vec![style];
    while out.len() < CHAIN {
        let Some(parent) = child(out[out.len() - 1], "basedOn").and_then(|b| val(b, "val")) else { break };
        let Some(next) = styles.descendants().find(|n| is_w(*n, "style") && val(*n, "styleId") == Some(parent)) else { break };
        if out.iter().any(|s| s.id() == next.id()) {
            break;
        }
        out.push(next);
    }
    out
}

/// Whether the document has a table of contents: a `TOC` field or the content control of one.
fn has_toc(doc: &Document) -> bool {
    let toc = |instruction: &str| format!(" {} ", instruction.trim()).contains(" TOC ") || instruction.split_whitespace().next() == Some("TOC");
    doc.descendants().any(|n| {
        if is_w(n, "instrText") {
            return toc(n.text().unwrap_or(""));
        }
        if is_w(n, "fldSimple") {
            return toc(val(n, "instr").unwrap_or(""));
        }
        is_w(n, "docPartGallery") && val(n, "val") == Some("Table of Contents")
    })
}

/// Word's highlight names as hex.
fn highlight_hex(name: &str) -> Option<&'static str> {
    Some(match name {
        "yellow" => "FFFF00",
        "green" => "00FF00",
        "cyan" => "00FFFF",
        "magenta" => "FF00FF",
        "blue" => "0000FF",
        "red" => "FF0000",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "C0C0C0",
        "black" => "000000",
        "white" => "FFFFFF",
        _ => return None,
    })
}

/// A change to the text of `document.xml`: the bytes `start..end` become `with`.
pub(crate) struct Edit {
    pub start: usize,
    pub end: usize,
    pub with: String,
}

/// The colours of a file: its styles and its theme (either may be missing).
struct Palette<'a, 'i> {
    styles: Option<&'a Document<'i>>,
    theme: Option<&'a Document<'i>>,
}

/// The style chain is followed at most this far (a loop in `w:basedOn` ends there).
const CHAIN: usize = 24;

/// Heading 1 to 9, Title and Subtitle: their colour is the look of the heading (IMP-040), not a span.
fn is_heading_like(style: Node) -> bool {
    let named = |s: &str| {
        let n = s.to_lowercase().replace(' ', "");
        n == "title" || n == "subtitle" || n.strip_prefix("heading").is_some_and(|d| d.len() == 1 && d.chars().all(|c| ('1'..='9').contains(&c)))
    };
    val(style, "styleId").is_some_and(named) || child(style, "name").and_then(|n| val(n, "val")).is_some_and(named)
}

/// The style Hyperlink, which the app styles itself.
fn is_hyperlink(style: Node) -> bool {
    val(style, "styleId").is_some_and(|i| i.eq_ignore_ascii_case("hyperlink")) || child(style, "name").and_then(|n| val(n, "val")).is_some_and(|n| n.eq_ignore_ascii_case("hyperlink"))
}

/// `w:val` of the child `tag` of `holder`.
fn style_of<'a>(holder: Option<Node<'a, '_>>, tag: &str) -> Option<&'a str> {
    holder.and_then(|h| child(h, tag)).and_then(|s| val(s, "val"))
}

impl<'a, 'i> Palette<'a, 'i> {
    fn style(&self, id: &str) -> Option<Node<'a, 'i>> {
        self.styles?.descendants().find(|n| is_w(*n, "style") && val(*n, "styleId") == Some(id))
    }

    /// The colour of a `w:color` as `RRGGBB`: `w:themeColor`, when it is there and the theme has
    /// it, wins over `w:val` (as in Word), with `w:themeTint` and `w:themeShade` applied
    /// ([`tint_shade`]); else `w:val`. `auto`, black and what cannot be read are `None`.
    fn resolve(&self, c: Node) -> Option<String> {
        let byte = |a: &str| val(c, a).and_then(|v| u8::from_str_radix(v, 16).ok());
        let themed = val(c, "themeColor").and_then(|t| theme_colour(self.theme?, t)).map(|hex| tint_shade(&hex, byte("themeTint"), byte("themeShade")));
        themed.or_else(|| val(c, "val").and_then(hex6)).filter(|c| c != "000000")
    }

    /// The colour a `w:rPr` sets: `None` when it sets none, `Some(None)` when it sets auto or black.
    fn of_rpr(&self, rpr: Node) -> Option<Option<String>> {
        child(rpr, "color").map(|c| self.resolve(c))
    }

    /// The colour of a style or the nearest style it is based on that sets one, and that style.
    fn of_style(&self, id: &str) -> Option<(Option<String>, Node<'a, 'i>)> {
        let mut at = id.to_string();
        for _ in 0..CHAIN {
            let style = self.style(&at)?;
            if let Some(c) = child(style, "rPr").and_then(|r| self.of_rpr(r)) {
                return Some((c, style));
            }
            at = child(style, "basedOn").and_then(|b| val(b, "val"))?.to_string();
        }
        None
    }

    /// The colour of the body text: the document defaults with the style Normal over them.
    fn body(&self) -> Option<String> {
        let defaults = self.styles?.descendants().find(|n| is_w(*n, "rPrDefault")).and_then(|d| child(d, "rPr")).and_then(|r| self.of_rpr(r)).flatten();
        match self.of_style("Normal") {
            Some((c, _)) => c,
            None => defaults,
        }
    }

    /// The colour a run gets, to be written as a span (IMP-041): its own, else that of its
    /// character style, else that of its paragraph's style, else that of its table's style; each
    /// style with the styles it is based on. Not the colour of the body, not a colour that a
    /// heading style or the style Hyperlink gives, and not a colour a heading's text has by itself.
    fn of_run(&self, run: Node) -> Option<String> {
        let para = run.ancestors().find(|n| is_w(*n, "p"));
        let para_style = style_of(para.and_then(|p| child(p, "pPr")), "pStyle").and_then(|id| self.of_style(id));
        let direct = child(run, "rPr").and_then(|r| self.of_rpr(r));
        let colour = if let Some(own) = direct {
            let in_heading = para_style.as_ref().filter(|(_, s)| is_heading_like(*s));
            own.filter(|c| in_heading.is_none_or(|(h, _)| h.as_ref() != Some(c)))
        } else if let Some((c, s)) = style_of(child(run, "rPr"), "rStyle").and_then(|id| self.of_style(id)) {
            c.filter(|_| !is_hyperlink(s))
        } else if let Some((c, s)) = para_style {
            c.filter(|_| !is_heading_like(s))
        } else {
            let table = run.ancestors().find(|n| is_w(*n, "tbl"));
            style_of(table.and_then(|t| child(t, "tblPr")), "tblStyle").and_then(|id| self.of_style(id)).and_then(|(c, _)| c)
        };
        colour.filter(|c| self.body().as_ref() != Some(c))
    }
}

/// The text of `document` with sentinels around the text of every run that has a text colour of
/// its own, from a style or from a table (`styles` and `theme` are the text of `word/styles.xml`
/// and `word/theme/theme1.xml`, when there are such parts), or a highlight, and that highlight's
/// element taken out so that pandoc does not also mark it. Whitespace at the ends of a text stays
/// outside, so that Markdown emphasis still works. `None` when there is nothing to tag or the text
/// does not parse.
pub fn tag_runs(document: &str, styles: Option<&str>, theme: Option<&str>) -> Option<String> {
    let doc = crate::xml_limits::parse(document).ok()?;
    let (styles, theme) = (styles.and_then(|s| crate::xml_limits::parse(s).ok()), theme.and_then(|t| crate::xml_limits::parse(t).ok()));
    let palette = Palette { styles: styles.as_ref(), theme: theme.as_ref() };
    let mut edits: Vec<Edit> = Vec::new();
    for run in doc.descendants().filter(|n| is_w(*n, "r")) {
        let pr = child(run, "rPr");
        let colour = palette.of_run(run);
        let named = pr.and_then(|p| child(p, "highlight")).and_then(|h| val(h, "val").map(|v| (h, v)));
        let highlight = match named {
            // every named colour, yellow too (FFFF00), becomes a mark of its real colour
            Some((h, name)) if highlight_hex(name).is_some() => {
                edits.push(Edit { start: h.range().start, end: h.range().end, with: String::new() });
                highlight_hex(name).map(String::from)
            }
            _ => pr.and_then(|p| child(p, "shd")).and_then(|s| val(s, "fill")).and_then(hex6),
        };
        let (mut open, mut close) = (String::new(), String::new());
        if let Some(c) = &colour {
            open.push_str(&format!("{OPEN}c:{c}{TAG_END}"));
            close.insert(0, CLOSE_COLOUR);
        }
        if let Some(h) = &highlight {
            open.push_str(&format!("{OPEN}h:{h}{TAG_END}"));
            close.insert(0, CLOSE_MARK);
        }
        if open.is_empty() {
            continue;
        }
        for t in run.children().filter(|c| is_w(*c, "t")) {
            let Some(text) = t.first_child().filter(|c| c.is_text()) else { continue };
            let range = text.range();
            let raw = &document[range.clone()];
            let body = raw.trim();
            if body.is_empty() {
                continue;
            }
            let lead = raw.len() - raw.trim_start().len();
            let from = range.start + lead;
            edits.push(Edit { start: from, end: from + body.len(), with: format!("{open}{body}{close}") });
        }
    }
    apply(document, edits)
}

/// `document` with the edits made, `None` when there are none.
pub(crate) fn apply(document: &str, mut edits: Vec<Edit>) -> Option<String> {
    if edits.is_empty() {
        return None;
    }
    // from the end, so the places of the others stay; of two at one place the longer first (an insertion after a removal)
    edits.sort_by_key(|e| std::cmp::Reverse((e.start, e.end)));
    let mut out = document.to_string();
    for e in edits {
        out.replace_range(e.start..e.end, &e.with);
    }
    Some(out)
}

/// The paragraph that stands for a break in the tagged copy.
fn break_paragraph() -> String {
    format!("<w:p><w:r><w:t>{BREAK}</w:t></w:r></w:p>")
}

/// Whether a `w:pageBreakBefore`-like toggle is on: no `w:val` means on.
fn flag(n: Node) -> bool {
    !matches!(val(n, "val"), Some("0" | "false" | "off"))
}

/// `Heading1` … `Heading9`, or `heading 1` … as a name: the level.
fn level_of(s: &str) -> Option<u8> {
    let rest = s.to_lowercase().strip_prefix("heading")?.trim().to_string();
    rest.parse::<u8>().ok().filter(|n| (1..=9).contains(n) && rest.len() == 1)
}

/// The level of a style that is one of Word's Heading styles, by its id or its name.
fn heading_level(style: Node) -> Option<u8> {
    let named = child(style, "name").and_then(|n| val(n, "val")).and_then(level_of);
    val(style, "styleId").and_then(level_of).or(named)
}

/// The deepest level N (1 to 9) such that Heading 1 to N all start a page (the property
/// `print-break-before`, read by the PDF export as "every heading up to N"); `None` when Heading 1 does not (IMP-044).
fn break_level(styles: &Document) -> Option<u8> {
    let breaks = |n: u8| styles.descendants().any(|s| is_w(s, "style") && heading_level(s) == Some(n) && style_page_break(styles, s) == Some(true));
    (1..=9).take_while(|n| breaks(*n)).last()
}

/// Whether a paragraph style has `pageBreakBefore`, itself or through `basedOn` (the nearest
/// statement wins); `None` when no style on the way says.
fn style_page_break(styles: &Document, style: Node) -> Option<bool> {
    let mut at = style;
    for _ in 0..16 {
        if let Some(f) = child(at, "pPr").and_then(|p| child(p, "pageBreakBefore")) {
            return Some(flag(f));
        }
        let parent = child(at, "basedOn").and_then(|b| val(b, "val"))?;
        at = styles.descendants().find(|n| is_w(*n, "style") && val(*n, "styleId") == Some(parent))?;
    }
    None
}

/// The text of `document` with a sentinel paragraph at each place that starts a new page (IMP-044):
/// a `w:br` of type page (the run is split so that the sentinel stands between two runs and keeps
/// out of any emphasis), a paragraph with `w:pageBreakBefore` (directly or through its style, except
/// a Heading style up to the level `print-break-before` covers) and a paragraph whose `w:pPr` holds the
/// `w:sectPr` of a section that begins on a new page. Not in tables, text boxes and deleted text,
/// which have no page of their own. `None` when there is none or the text does not parse.
pub fn mark_breaks(document: &str, styles: Option<&str>) -> Option<String> {
    let doc = crate::xml_limits::parse(document).ok()?;
    let styles = styles.and_then(|s| crate::xml_limits::parse(s).ok());
    let covered_to = styles.as_ref().and_then(break_level).unwrap_or(0);
    let nested = |n: Node| n.ancestors().any(|a| is_w(a, "tc") || is_w(a, "txbxContent") || is_w(a, "del"));
    let mut edits: Vec<Edit> = Vec::new();
    for n in doc.descendants().filter(|n| is_w(*n, "br") && val(*n, "type") == Some("page")) {
        let Some(run) = n.parent().filter(|r| is_w(*r, "r")) else { continue };
        if nested(n) {
            continue;
        }
        let rpr = child(run, "rPr").map(|p| document[p.range()].to_string()).unwrap_or_default();
        edits.push(Edit { start: n.range().start, end: n.range().end, with: format!("</w:r>{}<w:r>{rpr}", break_paragraph_run()) });
    }
    for p in doc.descendants().filter(|n| is_w(*n, "p")) {
        if nested(p) {
            continue;
        }
        let ppr = child(p, "pPr");
        let style = ppr.and_then(|pr| child(pr, "pStyle")).and_then(|s| val(s, "val")).and_then(|id| styles.as_ref()?.descendants().find(|n| is_w(*n, "style") && val(*n, "styleId") == Some(id)));
        let from_style = style.and_then(|s| style_page_break(styles.as_ref()?, s));
        let direct = ppr.and_then(|pr| child(pr, "pageBreakBefore")).map(flag);
        // a Heading style that starts a page is the property `print-break-before`, not a marker each
        let covered = from_style == Some(true) && style.and_then(heading_level).is_some_and(|l| l <= covered_to);
        if !covered && direct.or(from_style).unwrap_or(false) {
            edits.push(Edit { start: p.range().start, end: p.range().start, with: break_paragraph() });
        }
        let new_page = ppr.and_then(|pr| child(pr, "sectPr")).is_some_and(|s| matches!(child(s, "type").and_then(|t| val(t, "val")), None | Some("nextPage" | "oddPage" | "evenPage")));
        if new_page {
            edits.push(Edit { start: p.range().end, end: p.range().end, with: break_paragraph() });
        }
    }
    apply(document, edits)
}

/// The sentinel as a run of its own, for the middle of a paragraph.
fn break_paragraph_run() -> String {
    format!("<w:r><w:t>{BREAK}</w:t></w:r>")
}

/// The Markdown that pandoc made from a tagged copy with every sentinel of [`mark_breaks`] turned
/// into a line `<div style="page-break-after: always;"></div>` of its own with a blank line before
/// and after. Breaks side by side become one, and one at the very start or end is dropped.
pub fn breaks_to_html(text: &str) -> String {
    if !text.contains(BREAK) {
        return text.to_string();
    }
    let parts: Vec<&str> = text.split(BREAK).map(str::trim).filter(|p| !p.is_empty()).collect();
    let mut out = parts.join(&format!("\n\n{BREAK_HTML}\n\n"));
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// How a paragraph is aligned in Word: the value of `w:jc`, by what Shale can show (IMP-046).
fn jc_align(jc: &str) -> crate::markdown::Align {
    use crate::markdown::Align;
    match jc {
        "center" => Align::Center,
        "right" | "end" => Align::Right,
        "both" | "distribute" | "thaiDistribute" => Align::Justify,
        _ => Align::Left,
    }
}

/// The letter that stands for an alignment in a sentinel, and back.
fn align_letter(a: crate::markdown::Align) -> char {
    use crate::markdown::Align;
    match a {
        Align::Left => 'l',
        Align::Center => 'c',
        Align::Right => 'r',
        Align::Justify => 'j',
    }
}

fn letter_align(c: char) -> Option<crate::markdown::Align> {
    use crate::markdown::Align;
    [Align::Left, Align::Center, Align::Right, Align::Justify].into_iter().find(|a| align_letter(*a) == c)
}

/// The alignment a paragraph has in Word: its own `w:jc`, else that of its style or the styles it
/// is based on (the default paragraph style when it names none), else that of the document
/// defaults, else left.
fn paragraph_align(p: Node, styles: Option<&Document>) -> crate::markdown::Align {
    let jc_of = |holder: Node| child(holder, "pPr").and_then(|pr| child(pr, "jc")).and_then(|j| val(j, "val")).map(jc_align);
    if let Some(a) = jc_of(p) {
        return a;
    }
    let Some(styles) = styles else { return crate::markdown::Align::Left };
    let named = child(p, "pPr").and_then(|pr| child(pr, "pStyle")).and_then(|s| val(s, "val")).and_then(|id| styles.descendants().find(|n| is_w(*n, "style") && val(*n, "styleId") == Some(id)));
    let style = named.or_else(|| styles.descendants().find(|n| is_w(*n, "style") && val(*n, "type") == Some("paragraph") && val(*n, "default") == Some("1")));
    let from_style = style.and_then(|s| style_chain(styles, s).into_iter().find_map(jc_of));
    let defaults = || styles.descendants().find(|n| is_w(*n, "pPrDefault")).and_then(|d| child(d, "pPr")).and_then(|pr| child(pr, "jc")).and_then(|j| val(j, "val")).map(jc_align);
    from_style.or_else(defaults).unwrap_or(crate::markdown::Align::Left)
}

/// The text of `document` with a sentinel (`ALIGN`, a letter, `ALIGN_END`) as a run of its own at
/// the start of each paragraph whose alignment differs from the body's (IMP-046): `body_justify`
/// says the body is justified (else it is left). Only paragraphs with text count, not those in
/// tables, text boxes and deleted text, the lines of a table of contents, nor a heading that is
/// left in a justified body (a heading is never justified). `None` when there is none or the
/// text does not parse.
pub fn mark_aligns(document: &str, styles: Option<&str>, body_justify: bool) -> Option<String> {
    use crate::markdown::Align;
    let doc = crate::xml_limits::parse(document).ok()?;
    let styles = styles.and_then(|s| crate::xml_limits::parse(s).ok());
    let body = if body_justify { Align::Justify } else { Align::Left };
    let mut edits: Vec<Edit> = Vec::new();
    for p in doc.descendants().filter(|n| is_w(*n, "p")) {
        if p.ancestors().any(|a| is_w(a, "tc") || is_w(a, "txbxContent") || is_w(a, "del")) {
            continue;
        }
        let align = paragraph_align(p, styles.as_ref());
        if align == body {
            continue;
        }
        let style = child(p, "pPr").and_then(|pr| child(pr, "pStyle")).and_then(|s| val(s, "val"));
        let style_node = style.and_then(|id| styles.as_ref()?.descendants().find(|n| is_w(*n, "style") && val(*n, "styleId") == Some(id)));
        let heading = style_node.is_some_and(|s| heading_level(s).is_some());
        if style.is_some_and(|id| id.to_lowercase().starts_with("toc")) || (heading && align == Align::Left) {
            continue;
        }
        let has_text = p.descendants().any(|n| is_w(n, "t") && n.text().is_some_and(|t| !t.trim().is_empty()));
        // the run goes after the paragraph's properties, before its first content
        let Some(first) = p.children().find(|c| c.is_element() && !is_w(*c, "pPr")) else { continue };
        if has_text {
            edits.push(Edit { start: first.range().start, end: first.range().start, with: format!("<w:r><w:t>{ALIGN}{}{ALIGN_END}</w:t></w:r>", align_letter(align)) });
        }
    }
    apply(document, edits)
}

/// The Markdown that pandoc made from a tagged copy with the sentinels of [`mark_aligns`] turned
/// into wrappers (IMP-046): a paragraph or heading that starts with one is put between a
/// `<div align="center">` (or `right`, `justify`, `left`) line and a `</div>` line, a blank line
/// inside next to each; paragraphs side by side with the same alignment share one wrapper. A
/// sentinel anywhere else (in a list, a table, a quote) is taken out and does nothing.
pub fn aligns_to_html(text: &str) -> String {
    use crate::markdown::Align;
    if !text.contains(ALIGN) {
        return text.to_string();
    }
    // the paragraphs and headings with the alignment that wraps them, in order
    let mut blocks: Vec<(Option<Align>, String)> = Vec::new();
    for block in text.trim_end_matches('\n').split("\n\n") {
        let first = block.trim_start_matches('\n').lines().next().unwrap_or("");
        let at = first.find(ALIGN).filter(|at| first[..*at].chars().all(|c| matches!(c, '#' | '*' | '_' | ' ')));
        let align = at.and_then(|at| first[at + ALIGN.len_utf8()..].chars().next()).and_then(letter_align);
        blocks.push((align, strip_aligns(block)));
    }
    let mut out = String::new();
    let mut open: Option<Align> = None;
    for (align, block) in &blocks {
        if open.is_some() && open != *align {
            out.push_str("\n\n</div>\n\n");
            open = None;
        } else if !out.is_empty() {
            out.push_str("\n\n");
        }
        if let (Some(a), None) = (align, open) {
            out.push_str(&format!("{}\n\n", a.open_line()));
            open = Some(*a);
        }
        out.push_str(block);
    }
    if open.is_some() {
        out.push_str("\n\n</div>");
    }
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// `text` without the alignment sentinels.
fn strip_aligns(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(ALIGN) {
        out.push_str(&rest[..at]);
        let tail = &rest[at + ALIGN.len_utf8()..];
        // the letter and the end
        rest = match tail.find(ALIGN_END).filter(|e| *e <= 1) {
            Some(e) => &tail[e + ALIGN_END.len_utf8()..],
            None => tail,
        };
    }
    out.push_str(rest);
    out
}

/// One piece of text with sentinels.
enum Piece<'a> {
    Text(&'a str),
    /// (is a highlight, `RRGGBB`)
    Open(bool, String),
    Close(bool),
}

fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find([OPEN, CLOSE_COLOUR, CLOSE_MARK]) {
        if at > 0 {
            out.push(Piece::Text(&rest[..at]));
        }
        let c = rest[at..].chars().next().expect("found");
        rest = &rest[at + c.len_utf8()..];
        match c {
            CLOSE_COLOUR => out.push(Piece::Close(false)),
            CLOSE_MARK => out.push(Piece::Close(true)),
            _ => {
                // `c:RRGGBB` and the end of the tag; anything else is a stray sentinel
                let tag = rest.find(TAG_END).map(|e| (&rest[..e], e)).filter(|(t, _)| t.len() == 8 && (t.starts_with("c:") || t.starts_with("h:")) && hex6(&t[2..]).is_some());
                if let Some((t, e)) = tag {
                    out.push(Piece::Open(t.starts_with('h'), t[2..].to_string()));
                    rest = &rest[e + TAG_END.len_utf8()..];
                }
            }
        }
    }
    out.push(Piece::Text(rest));
    out
}

/// The Markdown that pandoc made from a tagged copy, with the sentinels turned into
/// `<span style="color: #RRGGBB;">…</span>` and `<mark style="background: #RRGGBB;">…</mark>`
/// (EDIT-028). Runs side by side with the same colour become one span, a closing that has no
/// opening is dropped and an opening that is never closed is closed at the end.
pub fn colours_to_html(text: &str) -> String {
    let all = pieces(text);
    let mut out = String::with_capacity(text.len());
    // what is open: (highlight, colour)
    let mut stack: Vec<(bool, String)> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        match &all[i] {
            Piece::Text(t) => out.push_str(t),
            Piece::Open(mark, c) => {
                stack.push((*mark, c.clone()));
                if *mark {
                    out.push_str(&format!("<mark style=\"background: #{c};\">"));
                } else {
                    out.push_str(&format!("<span style=\"color: #{c};\">"));
                }
            }
            Piece::Close(mark) => {
                if stack.last().is_some_and(|(m, _)| m == mark) {
                    let (_, c) = stack.pop().expect("checked");
                    // the next piece opens the same thing again: carry on in the same element
                    if let Some(Piece::Open(m2, c2)) = all.get(i + 1) {
                        if m2 == mark && *c2 == c {
                            stack.push((*mark, c));
                            i += 2;
                            continue;
                        }
                    }
                    out.push_str(if *mark { "</mark>" } else { "</span>" });
                }
            }
        }
        i += 1;
    }
    while let Some((mark, _)) = stack.pop() {
        out.push_str(if mark { "</mark>" } else { "</span>" });
    }
    // the end of a tag whose start was not one
    out.retain(|c| c != TAG_END);
    out
}

// ---------------------------------------------------------------- the zip of the tagged copy

/// The files below `dir` as (name with `/`, path), `[Content_Types].xml` first, the rest sorted.
fn files_of(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        for e in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            let e = e.map_err(|e| e.to_string())?;
            let name = format!("{prefix}{}", e.file_name().to_string_lossy());
            if e.file_type().map_err(|e| e.to_string())?.is_dir() {
                walk(&e.path(), &format!("{name}/"), out)?;
            } else {
                out.push((name, e.path()));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out)?;
    out.sort_by(|a, b| (a.0 != "[Content_Types].xml", &a.0).cmp(&(b.0 != "[Content_Types].xml", &b.0)));
    Ok(out)
}

/// Write the files below `dir` as a zip at `to`, stored without compression (the file is read
/// once by pandoc and then removed).
pub fn write_zip(dir: &Path, to: &Path) -> Result<(), String> {
    let files = files_of(dir)?.into_iter().map(|(name, path)| Ok((name, crate::fsutil::read(&path).map_err(|e| e.to_string())?))).collect::<Result<Vec<_>, String>>()?;
    crate::fsutil::write_atomic(to, &zip_bytes(&files, false)?).map_err(|e| e.to_string())
}

/// The zip of `files` (name, content), in this order. `deflate`: each file is compressed when that
/// makes it smaller; else all are stored. The same bytes for the same files.
pub fn zip_bytes(files: &[(String, Vec<u8>)], deflate: bool) -> Result<Vec<u8>, String> {
    if files.len() > u16::MAX as usize {
        return Err("too many files".into());
    }
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    // 1980-01-01 00:00: the same bytes for the same files
    let (time, date) = (0u16, 0x0021u16);
    for (name, data) in files {
        let size = u32::try_from(data.len()).map_err(|_| "a file is too big".to_string())?;
        let at = u32::try_from(out.len()).map_err(|_| "the archive is too big".to_string())?;
        let crc = archive::crc32(data);
        let packed = deflate.then(|| miniz_oxide::deflate::compress_to_vec(data, 6)).filter(|p| p.len() < data.len());
        let (method, body) = match &packed {
            Some(p) => (8u16, p.as_slice()),
            None => (0, data.as_slice()),
        };
        let csize = u32::try_from(body.len()).map_err(|_| "a file is too big".to_string())?;
        let n = name.as_bytes();
        // flags 0x0800: the names are UTF-8
        let head = |sig: u32, central: bool| {
            let mut h = sig.to_le_bytes().to_vec();
            if central {
                h.extend(20u16.to_le_bytes());
            }
            for v in [20u16, 0x0800, method, time, date] {
                h.extend(v.to_le_bytes());
            }
            for v in [crc, csize, size] {
                h.extend(v.to_le_bytes());
            }
            h.extend((n.len() as u16).to_le_bytes());
            h.extend(0u16.to_le_bytes());
            h
        };
        out.extend(head(0x0403_4b50, false));
        out.extend(n);
        out.extend(body);
        central.extend(head(0x0201_4b50, true));
        // comment length, disk, internal and external attributes, offset of the local header
        for v in [0u16, 0, 0] {
            central.extend(v.to_le_bytes());
        }
        central.extend(0u32.to_le_bytes());
        central.extend(at.to_le_bytes());
        central.extend(n);
    }
    let start = u32::try_from(out.len()).map_err(|_| "the archive is too big".to_string())?;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    for v in [0u16, 0, files.len() as u16, files.len() as u16] {
        out.extend(v.to_le_bytes());
    }
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    Ok(out)
}

/// What one Word file gives: its look, and the path of a tagged copy when there was a colour to tag. `error` says why the
/// file is refused: a part over a limit of XML (nested too deeply, too many attributes or namespaces) that cannot be read safely (IMP-047, DEV-038).
pub struct Analysis {
    pub look: Look,
    pub tagged: Option<PathBuf>,
    pub error: Option<String>,
}

/// Read the look of `docx` and, when it has coloured runs or page breaks, write the tagged copy `tagged.docx`
/// in `work` (an existing folder). The original is not touched. Never fails: what cannot be done
/// is left out, except a part that is nested too deeply, which is the `error` of the result.
pub fn analyse(docx: &Path, work: &Path) -> Analysis {
    let none = Analysis { look: Look::default(), tagged: None, error: None };
    let bytes = match crate::limits::read_capped(docx, crate::limits::MAX_DOCX_FILE_BYTES) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Analysis { error: Some("the Word file is too large to look at".to_string()), ..none },
        Err(_) => return none,
    };
    let dir = work.join("unzipped");
    if std::fs::create_dir_all(&dir).is_err() || archive::extract(&bytes, &dir).is_err() {
        return none;
    }
    let part = |p: &str| crate::fsutil::read_to_string(dir.join(p)).ok();
    let Some(document) = part("word/document.xml") else { return none };
    let (styles, theme) = (part("word/styles.xml"), part("word/theme/theme1.xml"));
    let refused = [("word/document.xml", Some(&document)), ("word/styles.xml", styles.as_ref()), ("word/theme/theme1.xml", theme.as_ref())]
        .into_iter()
        .find_map(|(name, text)| crate::xml_limits::check_limits(text?).err().map(|e| format!("{name}: {e}")));
    if refused.is_some() {
        return Analysis { error: refused, ..none };
    }
    let look = read(&document, styles.as_deref(), theme.as_deref());
    let marked = mark_breaks(&document, styles.as_deref());
    let aligned = mark_aligns(marked.as_deref().unwrap_or(&document), styles.as_deref(), look.align == Some("justify"));
    let marked = aligned.or(marked);
    let tagged = tag_runs(marked.as_deref().unwrap_or(&document), styles.as_deref(), theme.as_deref()).or(marked).and_then(|tagged| {
        crate::fsutil::write_atomic(&dir.join("word/document.xml"), tagged.as_bytes()).ok()?;
        let to = work.join("tagged.docx");
        write_zip(&dir, &to).ok()?;
        Some(to)
    });
    Analysis { look, tagged, error: None }
}
