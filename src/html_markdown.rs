//! Text conversions: HTML to Markdown (Mastodon posts, Matrix messages, web clips), and small helpers
//! shared by the networks, the chat and the clipper (entities, safe link addresses, plain text of a
//! Markdown post). Core service, EXT-040: no source module owns it.
//!
//! [`document`] is the converter of a document section's body (EXT-100): the quote levels, the escapes and the
//! pictures of a mail that the layout notes of the host need.

#[cfg(test)]
pub mod document;

/// Decode HTML entities: the common named ones and `&#NN;` / `&#xNN;`. Unknown ones stay as written.
pub fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        // an entity is short: look for the ';' within the next 10 characters
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i);
        let decoded = end.and_then(|e| entity(&rest[1..e]).map(|d| (d, e)));
        match decoded {
            Some((d, e)) => {
                out.push_str(&d);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<String> {
    if let Some(num) = name.strip_prefix('#') {
        let n = match num.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16).ok()?,
            None => num.parse().ok()?,
        };
        return char::from_u32(n).filter(|c| *c != '\0').map(String::from);
    }
    let c = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "hellip" => "…",
        "mdash" => "—",
        "ndash" => "–",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "laquo" => "«",
        "raquo" => "»",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "euro" => "€",
        "bull" => "•",
        "middot" => "·",
        "deg" => "°",
        "times" => "×",
        "shy" => "",
        "zwj" => "\u{200d}",
        _ => return None,
    };
    Some(c.to_string())
}

/// A web address that is safe inside a Markdown link `[text](address)`: only http(s) and mailto
/// are kept; spaces and parentheses are written as %20 / %28 / %29. None for anything else.
pub fn md_url(href: &str) -> Option<String> {
    let h = href.trim();
    let lower = h.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")) || h.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(h.replace(' ', "%20").replace('(', "%28").replace(')', "%29").replace('<', "%3C").replace('>', "%3E"))
}

/// `[text](url)`, with brackets in the text escaped. Without a usable address just the text.
pub fn md_link(text: &str, href: &str) -> String {
    match md_url(href) {
        Some(u) => format!("[{}]({u})", text.replace('[', "\\[").replace(']', "\\]")),
        None => text.to_string(),
    }
}

/// One start or end tag.
pub(crate) struct Tag {
    pub(crate) name: String,
    pub(crate) closing: bool,
    pub(crate) attrs: Vec<(String, String)>,
}

impl Tag {
    pub(crate) fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
}

/// Read a tag from the text after `<` (up to the `>`). Returns it and how many bytes it used.
pub(crate) fn read_tag(s: &str) -> Option<(Tag, usize)> {
    let b = s.as_bytes();
    // find the closing '>' that is not inside a quoted attribute value
    let (mut i, mut quote) = (0, 0u8);
    while i < b.len() {
        match (quote, b[i]) {
            (0, b'>') => break,
            (0, q @ (b'"' | b'\'')) => quote = q,
            (q, c) if q != 0 && c == q => quote = 0,
            _ => {}
        }
        i += 1;
    }
    if i >= b.len() {
        return None;
    }
    let inner = &s[..i];
    let closing = inner.starts_with('/');
    let inner = inner.trim_start_matches('/').trim_end_matches('/');
    let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
    let name = inner[..name_end].to_ascii_lowercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let mut attrs = Vec::new();
    let mut rest = inner[name_end..].trim_start();
    while !rest.is_empty() {
        let key_end = rest.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(rest.len());
        let key = rest[..key_end].to_ascii_lowercase();
        rest = rest[key_end..].trim_start();
        let mut val = String::new();
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            if let Some(q) = r.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let body = &r[1..];
                let e = body.find(q).unwrap_or(body.len());
                val = decode_entities(&body[..e]);
                rest = body.get(e + 1..).unwrap_or("").trim_start();
            } else {
                let e = r.find(char::is_whitespace).unwrap_or(r.len());
                val = decode_entities(&r[..e]);
                rest = r[e..].trim_start();
            }
        }
        if !key.is_empty() {
            attrs.push((key, val));
        }
    }
    Some((Tag { name, closing, attrs }, i + 1))
}

/// Mastodon's HTML (`content` of a status) as Markdown:
/// paragraphs, line breaks, list items, links (mentions and hashtags as `[@user](address)`,
/// shortened web addresses as the full address), entities decoded, other tags dropped.
pub fn html_to_markdown(html: &str) -> String {
    convert(html, false)
}

/// [`html_to_markdown`] for the HTML of a chat message (CHAT-506, the subset of the Matrix spec): the same, and also
/// headings (a bold line), block quotes (lines that start with `> `), numbered and nested lists (indented) and
/// rules. The posts of the feeds and the notes of the chat archive keep the plain version.
pub fn html_to_markdown_blocks(html: &str) -> String {
    convert(html, true)
}

/// A line that has only a list marker so far (`- `, `12. `), indented or not.
fn ends_with_marker(out: &str) -> bool {
    let line = out.rsplit('\n').next().unwrap_or("").trim_start();
    line == "- " || line.strip_suffix(". ").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn convert(html: &str, blocks: bool) -> String {
    let mut out = String::new();
    // `blocks` only: the open lists (None: bulleted, Some(n): the number of the next item) and where each block quote starts
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quotes: Vec<usize> = Vec::new();
    // open links: (where their text starts in `out`, address, class, saw an invisible/ellipsis span)
    let mut links: Vec<(usize, String, String, bool)> = Vec::new();
    // open <span> elements inside a link: whether each hides or shortens text
    let mut spans: Vec<bool> = Vec::new();
    // open emphasis tags: (group, Markdown marker, where their text starts in `out`); inside <pre> they are ignored
    let mut marks: Vec<(&'static str, &'static str, usize)> = Vec::new();
    let mut pre: Option<usize> = None;
    let mut rest = html;
    while let Some(p) = rest.find('<') {
        out.push_str(&decode_entities(&rest[..p]));
        rest = &rest[p..];
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map(|e| &r[e + 3..]).unwrap_or("");
            continue;
        }
        let Some((tag, used)) = read_tag(&rest[1..]) else {
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        rest = &rest[1 + used..];
        match (tag.name.as_str(), tag.closing) {
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", closing) if blocks && pre.is_none() => {
                if !closing {
                    if !out.is_empty() && !out.ends_with("\n\n") {
                        out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
                    }
                    out.push_str("**");
                } else {
                    out.push_str("**\n\n");
                }
            }
            ("blockquote", false) if blocks => {
                if !out.is_empty() && !out.ends_with("\n\n") {
                    out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
                }
                quotes.push(out.len());
            }
            ("blockquote", true) if blocks => {
                if let Some(start) = quotes.pop() {
                    let inner = out.split_off(start);
                    let quoted: Vec<String> = inner.trim().lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect();
                    out.push_str(&quoted.join("\n"));
                    out.push_str("\n\n");
                }
            }
            ("ul", false) if blocks => lists.push(None),
            ("ol", false) if blocks => lists.push(Some(tag.attr("start").and_then(|n| n.trim().parse().ok()).unwrap_or(1))),
            ("ul" | "ol" | "li", true) if blocks => {
                if tag.name != "li" {
                    lists.pop();
                }
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            ("li", false) if blocks => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                match lists.last_mut() {
                    Some(Some(n)) => {
                        out.push_str(&format!("{n}. "));
                        *n += 1;
                    }
                    _ => out.push_str("- "),
                }
            }
            ("p", false) if blocks && ends_with_marker(&out) => {}
            ("hr", _) if blocks => out.push_str("\n\n---\n\n"),
            ("pre", false) if pre.is_none() => pre = Some(out.len()),
            ("pre", true) => {
                if let Some(start) = pre.take() {
                    let code = out.split_off(start);
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str(&format!("```\n{}\n```\n\n", code.trim_matches('\n')));
                }
            }
            (name @ ("b" | "strong" | "i" | "em" | "code" | "del" | "s" | "strike"), closing) if pre.is_none() => {
                let (group, marker) = match name {
                    "b" | "strong" => ("b", "**"),
                    "i" | "em" => ("i", "*"),
                    "code" => ("code", "`"),
                    _ => ("s", "~~"),
                };
                if !closing {
                    marks.push((group, marker, out.len()));
                } else if let Some(at) = marks.iter().rposition(|m| m.0 == group) {
                    let (_, marker, start) = marks.remove(at);
                    let text = out.split_off(start);
                    let inner = text.trim();
                    if inner.is_empty() || (marker == "`" && inner.contains('`')) {
                        out.push_str(&text);
                    } else {
                        let lead = &text[..text.len() - text.trim_start().len()];
                        let trail = &text[text.trim_end().len()..];
                        out.push_str(&format!("{lead}{marker}{inner}{marker}{trail}"));
                    }
                }
            }
            ("br", _) => out.push('\n'),
            ("p", true) => out.push_str("\n\n"),
            ("p", false) if !out.is_empty() && !out.ends_with("\n\n") => out.push_str("\n\n"),
            ("li", false) => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("- ");
            }
            ("li", true) => out.push('\n'),
            ("ul" | "ol", true) => out.push('\n'),
            ("a", false) => links.push((out.len(), tag.attr("href").unwrap_or("").to_string(), tag.attr("class").unwrap_or("").to_string(), false)),
            ("a", true) => {
                if let Some((start, href, class, shortened)) = links.pop() {
                    let text = out.split_off(start);
                    out.push_str(&link_text(&text, &href, &class, shortened));
                }
            }
            ("span", false) => {
                let c = tag.attr("class").unwrap_or("");
                let hides = c.split_whitespace().any(|w| w == "invisible" || w == "ellipsis");
                if hides {
                    if let Some(l) = links.last_mut() {
                        l.3 = true;
                    }
                }
                spans.push(hides);
            }
            ("span", true) => {
                spans.pop();
            }
            _ => {}
        }
    }
    out.push_str(&decode_entities(rest));
    tidy(&out)
}

/// How a run of text of a post is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
}

/// The text of a post cut into runs by its Markdown emphasis: `**bold**`, `*italic*`, `~~struck~~`,
/// `` `code` `` and fenced code blocks. A marker that does not open and close a word or phrase
/// (`2 * 3 * 4`, a lone `*`) is plain text; the markers themselves are not in the runs.
pub fn styled(text: &str) -> Vec<(String, Style)> {
    let mut out = vec![];
    styled_into(text, Style::default(), &mut out);
    out
}

fn styled_into(text: &str, base: Style, out: &mut Vec<(String, Style)>) {
    let chars: Vec<char> = text.chars().collect();
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut Vec<(String, Style)>| {
        if !plain.is_empty() {
            out.push((std::mem::take(plain), base));
        }
    };
    let find = |from: usize, pat: &str| -> Option<usize> {
        let p: Vec<char> = pat.chars().collect();
        (from..chars.len().saturating_sub(p.len() - 1)).find(|&i| chars[i..i + p.len()] == p[..])
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let at_line_start = i == 0 || chars[i - 1] == '\n';
        // a fenced block: the line of the fence (with its language) goes, the lines up to the closing fence are code
        if at_line_start && chars[i..].starts_with(&['`', '`', '`']) {
            if let Some(nl) = find(i + 3, "\n") {
                if let Some(end) = find(nl + 1, "```") {
                    flush(&mut plain, out);
                    out.push((chars[nl + 1..end].iter().collect::<String>().trim_end_matches('\n').to_string(), Style { code: true, ..base }));
                    i = end + 3;
                    continue;
                }
            }
        }
        if c == '`' {
            if let Some(end) = find(i + 1, "`").filter(|&e| e > i + 1 && !chars[i + 1..e].contains(&'\n')) {
                flush(&mut plain, out);
                out.push((chars[i + 1..end].iter().collect(), Style { code: true, ..base }));
                i = end + 1;
                continue;
            }
        }
        if c == '*' || c == '~' {
            let n = if chars.get(i + 1) == Some(&c) { 2 } else { 1 };
            let marker: String = std::iter::repeat_n(c, n).collect();
            // `~` alone is no marker; an opener follows a space, punctuation or the start, and is followed by a letter
            let opens = (c == '*' || n == 2) && chars.get(i + n).is_some_and(|x| !x.is_whitespace()) && (i == 0 || !chars[i - 1].is_alphanumeric());
            if opens {
                let closer = (i + n..chars.len())
                    .find(|&k| chars[k..].starts_with(&marker.chars().collect::<Vec<_>>()) && !chars[k - 1].is_whitespace() && k > i + n && chars.get(k + n).is_none_or(|x| !x.is_alphanumeric()) && chars.get(k + n) != Some(&c));
                if let Some(k) = closer {
                    flush(&mut plain, out);
                    let inner: String = chars[i + n..k].iter().collect();
                    let style = match (c, n) {
                        ('~', _) => Style { strike: true, ..base },
                        ('*', 2) => Style { bold: true, ..base },
                        _ => Style { italic: true, ..base },
                    };
                    styled_into(&inner, style, out);
                    i = k + n;
                    continue;
                }
            }
            for _ in 0..n {
                plain.push(c);
            }
            i += n;
            continue;
        }
        plain.push(c);
        i += 1;
    }
    flush(&mut plain, out);
}

/// What a finished link becomes.
fn link_text(text: &str, href: &str, class: &str, shortened: bool) -> String {
    let text = text.trim();
    let classes: Vec<&str> = class.split_whitespace().collect();
    let people_or_tag = classes.contains(&"mention") || classes.contains(&"hashtag");
    if href.trim().is_empty() {
        return text.to_string();
    }
    if people_or_tag || (!shortened && text != href.trim() && !text.is_empty() && !looks_like_address(text)) {
        return md_link(if text.is_empty() { href } else { text }, href);
    }
    // a plain web address (maybe shortened to "example.com/some…" for display): the full one
    md_url(href).map(|u| if u.starts_with("mailto:") { text.to_string() } else { u }).unwrap_or_else(|| text.to_string())
}

fn looks_like_address(t: &str) -> bool {
    t.starts_with("http://") || t.starts_with("https://") || t.starts_with("www.")
}

/// Trim, at most one empty line between paragraphs, no spaces at line ends.
fn tidy(s: &str) -> String {
    let lines: Vec<&str> = s.lines().map(|l| l.trim_end()).collect();
    let mut out = String::new();
    let mut blank = 0;
    for l in lines {
        if l.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(l);
    }
    out.trim().to_string()
}

/// The words of a Markdown post as plain text (links become their text, bare addresses go),
/// all on one line. For titles and search.
pub fn plain_text(md: &str) -> String {
    let mut out = String::new();
    let mut rest = md;
    while let Some(p) = rest.find('[') {
        out.push_str(&rest[..p]);
        let after = &rest[p + 1..];
        // [text](address)
        if let Some(close) = after.find("](") {
            if !after[..close].contains('\n') {
                if let Some(end) = after[close + 2..].find(')') {
                    out.push_str(&after[..close].replace("\\[", "[").replace("\\]", "]"));
                    rest = &after[close + 2 + end + 1..];
                    continue;
                }
            }
        }
        out.push('[');
        rest = after;
    }
    out.push_str(rest);
    let out: String = styled(&out).into_iter().map(|r| r.0).collect();
    out.split_whitespace().filter(|w| !looks_like_address(w)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-506
    #[test]
    fn chat_506_the_html_of_a_chat_message_keeps_its_headings_quotes_numbers_nesting_and_rules() {
        let md = html_to_markdown_blocks;
        assert_eq!(md("<h1>Title</h1><p>text</p>"), "**Title**\n\ntext");
        assert_eq!(md("<p>before</p><h3>Sub</h3>"), "before\n\n**Sub**");
        assert_eq!(md("<blockquote><p>one<br>two</p></blockquote><p>after</p>"), "> one\n> two\n\nafter");
        assert_eq!(md("<blockquote><p>a</p><blockquote><p>b</p></blockquote></blockquote>"), "> a\n>\n> > b");
        assert_eq!(md("<ol><li>x</li><li>y</li></ol>"), "1. x\n2. y");
        assert_eq!(md("<ol start=\"7\"><li>x</li><li>y</li></ol>"), "7. x\n8. y");
        assert_eq!(md("<ul><li>a<ul><li>b<ol><li>c</li></ol></li></ul></li><li>d</li></ul>"), "- a\n  - b\n    1. c\n- d");
        assert_eq!(md("<ul><li><p>loose</p></li><li><p>items</p></li></ul>"), "- loose\n\n- items");
        assert_eq!(md("<p>a</p><hr><p>b</p>"), "a\n\n---\n\nb");
        assert_eq!(md("<pre><code class=\"language-rust\">fn x() {}\n</code></pre>"), "```\nfn x() {}\n```");
        // the plain version, for posts and the archive, is unchanged
        assert_eq!(html_to_markdown("<h1>Title</h1><blockquote>q</blockquote><ol><li>x</li></ol><hr>"), "Titleq\n- x");
    }

    #[test]
    fn entities() {
        assert_eq!(decode_entities("a &amp; b &lt;c&gt; &quot;d&quot; &#39;e&#39; &#x1F600; &hellip; &unknown; & x &#xZZ;"), "a & b <c> \"d\" 'e' 😀 … &unknown; & x &#xZZ;");
        assert_eq!(decode_entities("&amp;amp;"), "&amp;");
        assert_eq!(decode_entities("Grüße &nbsp;ü"), "Grüße  ü");
    }

    #[test]
    fn paragraphs_and_line_breaks() {
        assert_eq!(html_to_markdown("<p>First line<br>second line</p><p>Second paragraph</p>"), "First line\nsecond line\n\nSecond paragraph");
        assert_eq!(html_to_markdown("<p>one</p>\n\n<p></p><p>two &amp; three</p>"), "one\n\ntwo & three");
        assert_eq!(html_to_markdown("plain text with <u>underlined</u> and <script>x</script>"), "plain text with underlined and x");
        assert_eq!(html_to_markdown("<p>a < b and 3 > 2</p>"), "a < b and 3 > 2");
        assert_eq!(html_to_markdown("<ul><li>one</li><li>two</li></ul>"), "- one\n- two");
        assert_eq!(html_to_markdown("<p>x<!-- hidden --> y</p>"), "x y");
    }

    #[test]
    fn mastodon_links() {
        let html = r#"<p><span class="h-card" translate="no"><a href="https://fosstodon.org/@ada" class="u-url mention">@<span>ada</span></a></span> look at <a href="https://mastodon.social/tags/rust" class="mention hashtag" rel="tag">#<span>rust</span></a> and <a href="https://example.com/a/very/long/path?x=1&amp;y=2" target="_blank" rel="nofollow noopener noreferrer" translate="no"><span class="invisible">https://</span><span class="ellipsis">example.com/a/very/lo</span><span class="invisible">ng/path?x=1&amp;y=2</span></a></p>"#;
        assert_eq!(html_to_markdown(html), "[@ada](https://fosstodon.org/@ada) look at [#rust](https://mastodon.social/tags/rust) and https://example.com/a/very/long/path?x=1&y=2");
        // a link with its own text (from other software) keeps the text
        assert_eq!(html_to_markdown(r#"<p>see <a href="https://example.com/x">the docs [v2]</a></p>"#), "see [the docs \\[v2\\]](https://example.com/x)");
        // the address as text
        assert_eq!(html_to_markdown(r#"<a href="https://example.com">https://example.com</a>"#), "https://example.com");
        // bad schemes are dropped, spaces and brackets in addresses made safe
        assert_eq!(html_to_markdown(r#"<a href="javascript:alert(1)">click</a>"#), "click");
        assert_eq!(html_to_markdown(r#"<a href="https://e.com/a b(1)">x</a>"#), "[x](https://e.com/a%20b%281%29)");
        // a link that is never closed doesn't hang or lose the text
        assert_eq!(html_to_markdown(r#"<a href="https://e.com/">open"#), "open");
    }

    // spec: SOC-080
    // spec: CHAT-106
    #[test]
    fn bold_italic_code_strike_and_code_blocks_are_kept_as_markdown() {
        assert_eq!(html_to_markdown("<p>a <b>bold</b>, <strong>strong</strong>, <i>it</i> and <em>em</em></p>"), "a **bold**, **strong**, *it* and *em*");
        assert_eq!(html_to_markdown("run <code>cargo test</code> or <del>don't</del> <s>x</s>"), "run `cargo test` or ~~don't~~ ~~x~~");
        // spaces inside a tag move outside the markers; empty ones leave nothing
        assert_eq!(html_to_markdown("<b>bold </b>next <i></i>end"), "**bold** next end");
        assert_eq!(html_to_markdown("<b>x <i>y</i></b>"), "**x *y***");
        assert_eq!(html_to_markdown("<code>a`b</code>"), "a`b");
        // a block: verbatim, no markers of tags inside it
        assert_eq!(html_to_markdown("<p>see</p><pre><code>fn a() {\n    <b>1</b>\n}</code></pre><p>done</p>"), "see\n\n```\nfn a() {\n    1\n}\n```\n\ndone");
        // links inside emphasis stay links
        assert_eq!(html_to_markdown(r#"<b><a href="https://e.com/x">the docs</a></b>"#), "**[the docs](https://e.com/x)**");
    }

    // spec: SOC-080
    // spec: CHAT-106
    #[test]
    fn markdown_emphasis_becomes_styled_runs_and_stray_markers_stay_text() {
        let b = Style { bold: true, ..Default::default() };
        let i = Style { italic: true, ..Default::default() };
        let c = Style { code: true, ..Default::default() };
        let p = Style::default();
        assert_eq!(styled("a **b** *c* `d` ~~e~~"), [("a ".into(), p), ("b".into(), b), (" ".into(), p), ("c".into(), i), (" ".into(), p), ("d".into(), c), (" ".into(), p), ("e".into(), Style { strike: true, ..p })]);
        assert_eq!(styled("**x *y***"), [("x ".into(), b), ("y".into(), Style { bold: true, italic: true, ..p })]);
        assert_eq!(styled("1 * 2 * 3, a*b*c, ** open, ~ one, `no end"), [("1 * 2 * 3, a*b*c, ** open, ~ one, `no end".into(), p)]);
        assert_eq!(styled("x\n```rust\nlet a = *1*;\n```\ny"), [("x\n".into(), p), ("let a = *1*;".into(), c), ("\ny".into(), p)]);
        assert_eq!(plain_text("**Hi** [*there*](https://x.org/) `code`"), "Hi there code");
    }

    #[test]
    fn markdown_helpers() {
        assert_eq!(md_link("a]b", "https://x.org/"), "[a\\]b](https://x.org/)");
        assert_eq!(md_link("t", "ftp://x"), "t");
        assert_eq!(plain_text("Hello [@ada](https://x.org/@ada), see https://example.com/a and [docs \\[v2\\]](https://e.com/) [not a link"), "Hello @ada, see and docs [v2] [not a link");
    }
}
