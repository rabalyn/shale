//! XML from outside the program (the parts of a Word file, a CalDAV server's answer) is parsed here, never with
//! `roxmltree::Document::parse` directly (DEV-038): XML is read with limits on the depth, on the attributes of an element and on
//! the namespace declarations. roxmltree reads an element inside an element by calling itself, and has no limit on how deep that
//! goes, so a file of a few thousand `<a>` in a row overflows the stack and aborts the whole program.
//! [`parse`] first checks all of that in one pass over the tags that needs no stack and no allocation, and refuses a document
//! over a limit with an error, before roxmltree sees it. Two more copies of this code, kept equal by a test, are
//! `crates/shale-dav/src/dav_xml.rs` and `crates/shale-addon-xwiki/src/xml.rs`: a helper crate and an add-on may not use the core.

use roxmltree::Document;

/// The deepest nesting accepted. Word's own files stay below 50 (a table in a table in a content control…); roxmltree
/// overflows the 2 MiB stack of a thread at about 2 000 levels, so this leaves the rest of the stack to the code that
/// walks the tree afterwards.
pub const MAX_DEPTH: usize = 256;

/// The most attributes one element may have (namespace declarations are not counted here). As far as known, an element of a Word part has a handful of attributes and one of an SVG file well under 100,
/// and 256 is far above that.
pub const MAX_ATTRIBUTES: usize = 256;

/// The most namespace declarations that may be in scope at once: those of the open elements and of the element being
/// read (a prefix declared again counts each time, so this is an upper bound). As far as known, the root element of a Word part declares about 35 to 45 namespaces, and 256 leaves room for all of that.
pub const MAX_NAMESPACES: usize = 256;

/// The most work for the namespaces of one document: the sum, over the elements that declare any, of the square of the
/// declarations in scope for that element (its own and those it inherits). One element within [`MAX_NAMESPACES`] costs
/// at most 65 536, so this allows more than 16 000 elements at the very limit, and far more at the sizes that occur.
pub const MAX_NAMESPACE_WORK: usize = 1 << 30;

/// Parse `text` as XML like `Document::parse`, but a document that [`check_limits`] refuses is an error.
pub fn parse(text: &str) -> Result<Document<'_>, String> {
    check_limits(text)?;
    Document::parse(text).map_err(|e| e.to_string())
}

/// What is open while the tags are read: the depth, the namespace declarations of each open element, their sum and
/// the namespace work of the document so far.
struct Scope {
    depth: usize,
    declared: [usize; MAX_DEPTH],
    in_scope: usize,
    work: usize,
}

impl Scope {
    /// A start tag (or an empty-element tag) with `declarations` namespace declarations has been read.
    fn open(&mut self, declarations: usize, empty: bool) -> Result<(), String> {
        if declarations > 0 {
            let size = self.in_scope + declarations;
            self.work += size * size;
            if self.work > MAX_NAMESPACE_WORK {
                return Err("the XML declares namespaces on too many elements".to_string());
            }
        }
        if empty {
            return Ok(());
        }
        if self.depth == MAX_DEPTH {
            return Err(format!("the XML is nested too deeply (more than {MAX_DEPTH} levels)"));
        }
        self.declared[self.depth] = declarations;
        self.in_scope += declarations;
        self.depth += 1;
        Ok(())
    }

    /// An end tag has been read: its element and the declarations of it go away (an end tag without a start is nothing).
    fn close(&mut self) {
        if self.depth > 0 {
            self.depth -= 1;
            self.in_scope -= self.declared[self.depth];
        }
    }
}

/// `Err` when `text` is nested deeper than [`MAX_DEPTH`], has an element with more than [`MAX_ATTRIBUTES`] attributes,
/// declares more than [`MAX_NAMESPACES`] namespaces in scope or more than [`MAX_NAMESPACE_WORK`] of namespace work
/// (DEV-038). It looks only at tags (skipping comments, CDATA, processing instructions and declarations, quoted
/// attribute values and `/>`) and counts while it reads each tag, so a tag that never ends is refused too. What is
/// not well-formed ends the scan with `Ok`: roxmltree reports that.
pub fn check_limits(text: &str) -> Result<(), String> {
    let mut scope = Scope { depth: 0, declared: [0; MAX_DEPTH], in_scope: 0, work: 0 };
    let mut at = 0;
    while let Some(found) = text[at..].find('<') {
        let start = at + found;
        let rest = &text[start..];
        let skip = |end: &str, from: usize| rest[from..].find(end).map(|i| start + from + i + end.len());
        let next = if rest.starts_with("<!--") {
            skip("-->", 4)
        } else if rest.starts_with("<![CDATA[") {
            skip("]]>", 9)
        } else if rest.starts_with("<?") {
            skip("?>", 2)
        } else if rest.starts_with("<!") {
            end_of_declaration(rest).map(|i| start + i)
        } else if rest.starts_with("</") {
            rest.find('>').map(|i| {
                scope.close();
                start + i + 1
            })
        } else {
            match walk_tag(rest, scope.in_scope)? {
                Some(tag) => {
                    scope.open(tag.declarations, tag.empty)?;
                    Some(start + tag.end)
                }
                None => None,
            }
        };
        match next {
            Some(n) => at = n,
            None => return Ok(()),
        }
    }
    Ok(())
}

/// A start tag that ends in the text.
struct Walked {
    /// The offset after its `>`.
    end: usize,
    /// It ends in `/>`.
    empty: bool,
    /// How many namespace declarations it has.
    declarations: usize,
}

/// Walks the start tag at the start of `rest` once: its name, then each attribute (a name, `=` and a value in quotes, white
/// space allowed around the `=`), counting as it goes, so that a limit is met at the attribute that crosses it, also in a
/// tag without an end. A declaration is an attribute whose name is `xmlns` or starts with `xmlns:`. `in_scope` is the
/// number of declarations of the open elements. `None` when the tag does not end in the text or is not well-formed.
fn walk_tag(rest: &str, in_scope: usize) -> Result<Option<Walked>, String> {
    let bytes = rest.as_bytes();
    let mut i = skip_name(bytes, 1);
    let (mut attributes, mut declarations) = (0usize, 0usize);
    loop {
        i = skip_spaces(bytes, i);
        match bytes.get(i).copied() {
            None => return Ok(None),
            Some(b'>') => return Ok(Some(Walked { end: i + 1, empty: false, declarations })),
            Some(b'/') => {
                let empty = bytes.get(i + 1) == Some(&b'>');
                return Ok(empty.then_some(Walked { end: i + 2, empty, declarations }));
            }
            Some(_) => {}
        }
        let name_end = skip_name(bytes, i);
        let Some(quote) = quote_after_equals(bytes, name_end).filter(|_| name_end > i) else { return Ok(None) };
        let name = &rest[i..name_end];
        if name == "xmlns" || name.starts_with("xmlns:") {
            declarations += 1;
            if in_scope + declarations > MAX_NAMESPACES {
                return Err(format!("the XML declares too many namespaces (more than {MAX_NAMESPACES})"));
            }
        } else {
            attributes += 1;
            if attributes > MAX_ATTRIBUTES {
                return Err(format!("the XML has an element with too many attributes (more than {MAX_ATTRIBUTES})"));
            }
        }
        let Some(len) = rest[quote + 1..].find(bytes[quote] as char) else { return Ok(None) };
        i = quote + 1 + len + 1;
    }
}

/// The offset of the first byte of `bytes` from `from` on that is not white space of XML.
fn skip_spaces(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    while matches!(bytes.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        i += 1;
    }
    i
}

/// The offset after the name that starts at `from`: it ends at white space, `=`, `>`, `/`, `<` or a quote.
fn skip_name(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    while bytes.get(i).is_some_and(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'=' | b'>' | b'/' | b'<' | b'"' | b'\'')) {
        i += 1;
    }
    i
}

/// The offset of the opening quote of the value that follows `=` after the name that ended at `from`.
fn quote_after_equals(bytes: &[u8], from: usize) -> Option<usize> {
    let at = skip_spaces(bytes, from);
    if bytes.get(at) != Some(&b'=') {
        return None;
    }
    let at = skip_spaces(bytes, at + 1);
    matches!(bytes.get(at), Some(b'"' | b'\'')).then_some(at)
}

/// The end of a `<!DOCTYPE …>`: a `>` inside `[…]` (the internal subset) or in quotes does not count.
fn end_of_declaration(rest: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let (mut i, mut brackets) = (2, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b'>' if brackets == 0 => return Some(i + 1),
            b'[' => brackets += 1,
            b']' => brackets = brackets.saturating_sub(1),
            q @ (b'"' | b'\'') => i += rest[i + 1..].find(q as char)? + 1,
            _ => {}
        }
        i += 1;
    }
    None
}
