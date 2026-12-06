//! The check of an SVG picture before it is copied to a site or pushed to a wiki (SITE-096, SEC-039): the file is
//! parsed as XML (`xml_limits::parse`) and its elements and attributes are matched by their local names, so a
//! namespace prefix, a different case of the attribute or an entity cannot hide what the browser would run. An SVG
//! that is opened on its own (an `<object>`, or a link) is a document of its own and the page's content security
//! policy does not cover it.

use roxmltree::{Node, NodeType};

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XHTML_NS: &str = "http://www.w3.org/1999/xhtml";

/// Elements that run script or load a page, whatever their namespace or prefix (lower case).
const REFUSED_ELEMENTS: [&str; 11] = ["script", "foreignobject", "iframe", "embed", "object", "handler", "listener", "meta", "link", "base", "form"];

/// Elements that can set an attribute over time (lower case): refused when they target `href`.
const ANIMATIONS: [&str; 4] = ["animate", "set", "animatemotion", "animatetransform"];

/// Why the SVG in `bytes` is not copied, or `None` when it holds nothing that runs or loads a page.
pub fn refusal(bytes: &[u8]) -> Option<&'static str> {
    // a UTF-16 file (or one with NULs) would hide its markers from a byte-wise reader and is read differently by a browser
    if bytes.contains(&0) || bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return Some("the picture is not UTF-8");
    }
    let Ok(text) = std::str::from_utf8(bytes) else { return Some("the picture is not UTF-8") };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Ok(doc) = crate::xml_limits::parse(text) else { return Some("the picture is not plain XML that can be checked") };
    let root = doc.root_element();
    if root.tag_name().name() != "svg" || root.tag_name().namespace() != Some(SVG_NS) {
        return Some("the picture is not an SVG");
    }
    for node in doc.descendants() {
        match node.node_type() {
            // a stylesheet or transformation that the file names is loaded by the browser
            NodeType::PI => return Some("the picture holds a processing instruction"),
            NodeType::Element => {
                if let Some(why) = element_refusal(node) {
                    return Some(why);
                }
            }
            _ => {}
        }
    }
    None
}

fn element_refusal(node: Node) -> Option<&'static str> {
    let name = node.tag_name().name().to_ascii_lowercase();
    if node.tag_name().namespace() == Some(XHTML_NS) || REFUSED_ELEMENTS.contains(&name.as_str()) {
        return Some("the picture holds script or embedded pages");
    }
    if ANIMATIONS.contains(&name.as_str()) && node.attributes().any(|a| a.name() == "attributeName" && local(a.value()).eq_ignore_ascii_case("href")) {
        return Some("the picture changes a link by animation");
    }
    for a in node.attributes() {
        let attr = a.name().to_ascii_lowercase();
        if attr.starts_with("on") {
            return Some("the picture holds script or embedded pages");
        }
        if attr == "href" && !address_allowed(a.value()) {
            return Some("the picture links to an address that is not the picture, the web or a picture");
        }
        if attr == "style" && !style_allowed(a.value()) {
            return Some("the picture loads a style or file from an address");
        }
    }
    if name == "style" {
        let css: String = node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
        if !style_allowed(&css) {
            return Some("the picture loads a style or file from an address");
        }
    }
    None
}

/// The part of a name after its prefix (`xlink:href` is `href`).
fn local(name: &str) -> &str {
    name.trim().rsplit(':').next().unwrap_or("")
}

/// Whether an address in a picture is a part of it (`#…`), a web address, or a picture in a `data:` address.
fn address_allowed(value: &str) -> bool {
    // a browser ignores tabs, newlines and other control characters in a scheme, and spaces in front of it
    let v: String = value.trim_start_matches(|c: char| c.is_ascii_whitespace() || c.is_ascii_control()).chars().filter(|c| !c.is_ascii_control()).collect();
    let lower = v.to_ascii_lowercase();
    lower.starts_with('#') || lower.starts_with("http://") || lower.starts_with("https://") || data_image(&lower)
}

/// Whether a lower-cased address is `data:image/` of a bitmap type, which cannot hold script (not `svg+xml`).
fn data_image(lower: &str) -> bool {
    ["png", "jpeg", "gif", "webp"].iter().any(|t| lower.strip_prefix("data:image/").and_then(|r| r.strip_prefix(t)).is_some_and(|r| r.starts_with(';') || r.starts_with(',')))
}

/// Whether the CSS of a `<style>` or a `style` attribute loads nothing from outside: no `@import`, no escape (which
/// could spell either), and every `url(` names a part of the picture or a `data:` picture.
fn style_allowed(css: &str) -> bool {
    let lower = css.to_ascii_lowercase();
    if lower.contains("@import") || lower.contains('\\') {
        return false;
    }
    lower.match_indices("url(").all(|(i, _)| {
        let arg = lower[i + 4..].trim_start().trim_start_matches(['"', '\'']).trim_start();
        arg.starts_with('#') || data_image(arg)
    })
}
