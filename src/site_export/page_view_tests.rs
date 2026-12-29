//! A built page as a browser reads it, as far as the tests of SITE-103 and SITE-104 need: which words a visitor sees (#1462).
//! It is written apart from `html_raw.rs`, which it checks: the parts of a page that a browser takes for something other than
//! text (a comment, a tag with its attributes, the content of `<script>`, `<style>`, `<textarea>`...) swallow what follows until
//! their end, or the end of the page when they have none. Not the whole HTML standard: no tree is built, and an `<svg>` or
//! `<select>` that is not closed hides the rest of the page here (a browser may let some of it out again).
#![cfg(test)]

/// Elements whose content is text, not page: it ends at its end tag.
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title", "xmp", "iframe", "noembed", "noframes", "noscript", "plaintext"];

/// Elements whose content is not shown (a visitor sees what comes after their end tag).
const NOT_SHOWN: &[&str] = &["template", "select", "datalist", "object", "video", "audio", "canvas", "progress", "meter", "dialog", "details", "svg", "math"];

/// The end of the tag that starts at `at` (after its `>`), and its name, whether it is an end tag, whether it ends with `/>`; `None` when it
/// has no end (the rest of the page is inside it).
fn tag(html: &str, at: usize) -> Option<(usize, String, bool, bool)> {
    let b = html.as_bytes();
    let mut i = at + 1;
    let closing = b.get(i) == Some(&b'/');
    i += usize::from(closing);
    if !b.get(i)?.is_ascii_alphabetic() {
        return Some((at + 1, String::new(), false, false));
    }
    let start = i;
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
        i += 1;
    }
    let name = html[start..i].to_ascii_lowercase();
    let mut quote = None;
    let mut slash = false;
    while i < b.len() {
        let c = b[i];
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') if b[i - 1] == b'=' => quote = Some(c),
            (None, b'>') => return Some((i + 1, name, closing, slash)),
            (None, b'/') => slash = true,
            (None, c) if !c.is_ascii_whitespace() => slash = false,
            _ => {}
        }
        i += 1;
    }
    None
}

/// The text a visitor reads in `html`, with entities decoded and tags gone.
pub(super) fn visible_text(html: &str) -> String {
    let mut out = String::new();
    let mut hidden: Vec<String> = Vec::new();
    let mut i = 0;
    while i < html.len() {
        let Some(rel) = html[i..].find('<') else {
            if hidden.is_empty() {
                out.push_str(&html[i..]);
            }
            break;
        };
        if hidden.is_empty() {
            out.push_str(&html[i..i + rel]);
        }
        let at = i + rel;
        let rest = &html[at..];
        if rest.starts_with("<!--") {
            match rest[2..].find("-->") {
                Some(p) => i = at + 2 + p + 3,
                None => break,
            }
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            i = rest.find('>').map_or(html.len(), |p| at + p + 1);
            continue;
        }
        let Some((end, name, closing, self_closing)) = tag(html, at) else { break };
        if name.is_empty() {
            if hidden.is_empty() {
                out.push('<');
            }
            i = end;
            continue;
        }
        i = end;
        if closing {
            if let Some(pos) = hidden.iter().rposition(|n| *n == name) {
                hidden.truncate(pos);
            }
        } else if RAW_TEXT.contains(&name.as_str()) {
            let lower = html[end..].to_ascii_lowercase();
            let close = format!("</{name}");
            match lower.find(&close) {
                Some(p) if name != "plaintext" => i = end + p,
                _ => break,
            }
        } else if NOT_SHOWN.contains(&name.as_str()) && !(self_closing && (name == "svg" || name == "math")) {
            hidden.push(name);
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#34;", "\"").replace("&#39;", "'").replace("&#45;", "-").replace("&ldquo;", "“").replace("&rdquo;", "”").replace("&ndash;", "–").replace("&amp;", "&")
}

/// The part of a page from the start of its text (`<div class="content">`) to its end: what an unclosed tag in the text can swallow.
pub(super) fn from_content(page: &str) -> &str {
    page.find("<div class=\"content\">").map_or(page, |at| &page[at..])
}

/// Whether the word `word` is in the visible text of the page from its content on.
pub(super) fn shows(page: &str, word: &str) -> bool {
    visible_text(from_content(page)).contains(word)
}

#[test]
fn the_page_model_reads_what_a_browser_reads() {
    let words = |html: &str| visible_text(html);
    assert_eq!(words("a <b>b</b> c"), "a b c");
    assert!(!words("a <!-- b --> c").contains('b') && words("a <!-- b --> c").contains('c'));
    assert!(!words("a <!-- b c").contains('c'), "an unclosed comment swallows the rest");
    assert!(!words("a <script>b</script> c").contains('b') && words("a <script>b</script> c").contains('c'));
    assert!(!words("a <script>b c").contains('c'), "an unclosed script swallows the rest");
    assert!(!words("a <style>b").contains('b') && !words("a <textarea>b").contains('b') && !words("a <plaintext>b</plaintext> c").contains('c'));
    assert!(words("a <div title=\">\">b</div>").contains('b'), "a quoted > does not end a tag");
    assert!(!words("a <div title=\"b").contains('b'), "a quote that is never closed swallows the rest");
    assert!(!words("a <svg>b</svg> c").contains('b') && words("a <svg>b</svg> c").contains('c') && words("a <svg/> c").contains('c') && !words("a <svg> c").contains('c'));
    assert_eq!(words("a &lt;script&gt; b"), "a <script> b");
    assert!(words("1 < 2").contains("< 2"));
}
