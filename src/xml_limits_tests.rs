//! Tests of the limits for XML from outside (DEV-038): the depth, the attributes of an element and the namespace
//! declarations. None of them needs a program or a file, and none measures time: the work is counted.

use super::xml_limits::{check_limits, parse, MAX_ATTRIBUTES, MAX_DEPTH, MAX_NAMESPACES, MAX_NAMESPACE_WORK};

fn nested(n: usize) -> String {
    format!("<?xml version=\"1.0\"?>\n{}x{}", "<a>".repeat(n), "</a>".repeat(n))
}

// spec: DEV-038
#[test]
fn a_document_nested_too_deeply_is_an_error_and_the_deepest_allowed_parses_on_a_small_stack() {
    let e = parse(&nested(MAX_DEPTH + 1)).unwrap_err();
    assert_eq!(e, format!("the XML is nested too deeply (more than {MAX_DEPTH} levels)"));
    // documents that would abort the process are refused, not parsed
    assert!(parse(&nested(1_000_000)).is_err());
    assert!(parse(&"<a>".repeat(1_000_000)).is_err(), "not even closed");
    // the deepest that is allowed is read on a quarter of the usual 2 MiB test thread, so that the limit has room
    let text = nested(MAX_DEPTH);
    let read = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || parse(&text).map(|d| d.descendants().count())).unwrap().join().expect("no stack overflow at the deepest level that is allowed");
    assert_eq!(read, Ok(MAX_DEPTH + 2), "the elements, the text and the root");
    assert!(parse("<a/>").is_ok() && parse("").is_err(), "roxmltree's own errors stay");
}

// spec: DEV-038
#[test]
fn only_tags_count_for_the_depth() {
    let many = |inner: &str| format!("<r>{}</r>", inner.repeat(MAX_DEPTH * 2));
    for (what, inner) in [
        ("empty elements", "<e/>"),
        ("empty elements with attributes", "<e a=\"1\" b='2' />"),
        ("comments", "<!-- <a><a><a> -->"),
        ("CDATA", "<![CDATA[<a><a><a>]]>"),
        ("processing instructions", "<?pi <a> ?>"),
        ("closed elements", "<e></e>"),
        ("a > in an attribute", "<e a=\">\"/>"),
    ] {
        assert!(check_limits(&many(inner)).is_ok(), "{what}");
        assert!(parse(&many(inner)).is_ok(), "{what}");
    }
    // not well-formed (a < in an attribute value), but the scan is not fooled by the tags inside it
    assert!(check_limits(&format!("<r>{}</r>", "<e a='<a><a>'/>".repeat(MAX_DEPTH * 2))).is_ok());
    // a declaration with an internal subset does not count either, and what follows it does
    let doctype = "<!DOCTYPE r [<!ENTITY e \"<a><a>\"> <!-- ] --> ]><r/>";
    assert!(check_limits(doctype).is_ok());
    let deep = format!("<!DOCTYPE r [<!ELEMENT r ANY>]>{}", "<a>".repeat(MAX_DEPTH + 1));
    assert!(check_limits(&deep).is_err());
    // each closing tag lifts the depth: many siblings are no depth
    assert!(check_limits(&format!("<r>{}</r>", "<a><b><c></c></b></a>".repeat(10_000))).is_ok());
    // a closing tag without a start does not make the count wrap round
    assert!(check_limits(&format!("{}{}", "</a>".repeat(10), "<a>".repeat(MAX_DEPTH))).is_ok());
    assert!(check_limits(&format!("{}{}", "</a>".repeat(10), "<a>".repeat(MAX_DEPTH + 1))).is_err());
    assert!(check_limits("<a>é<b>ü</b>€</a>").is_ok(), "letters beyond ASCII");
}

// spec: DEV-038
#[test]
fn what_is_not_well_formed_is_left_to_roxmltree_and_never_loops() {
    for text in ["<", "<a", "<a b=\"x", "<a b='x", "<!--", "<!-- x", "<![CDATA[", "<?", "<!", "<!DOCTYPE x [", "<!DOCTYPE x [ \"", "</", "<a></", "x<", "<a><", "<é"] {
        assert!(check_limits(text).is_ok(), "{text:?}");
        assert!(parse(text).is_err(), "{text:?}");
    }
}

/// `n` attributes `a0`, `a1`… in double quotes, each led by a space.
fn attrs(n: usize) -> String {
    (0..n).map(|i| format!(" a{i}=\"1\"")).collect()
}

/// `n` namespace declarations `xmlns:p<from>`… with their own addresses, each led by a space.
fn decls(from: usize, n: usize) -> String {
    (from..from + n).map(|i| format!(" xmlns:p{i}=\"u{i}\"")).collect()
}

fn too_many_attributes() -> String {
    format!("the XML has an element with too many attributes (more than {MAX_ATTRIBUTES})")
}

fn too_many_namespaces() -> String {
    format!("the XML declares too many namespaces (more than {MAX_NAMESPACES})")
}

// spec: DEV-038
#[test]
fn an_element_with_more_than_256_attributes_is_refused_and_a_declaration_is_no_attribute() {
    assert_eq!(MAX_ATTRIBUTES, 256);
    let at_limit = format!("<r{}/>", attrs(MAX_ATTRIBUTES));
    assert!(check_limits(&at_limit).is_ok() && parse(&at_limit).is_ok(), "exactly 256 pass");
    let over = format!("<r{}/>", attrs(MAX_ATTRIBUTES + 1));
    // the break: `if attributes > MAX_ATTRIBUTES` in `walk_tag`
    assert_eq!(check_limits(&over).unwrap_err(), too_many_attributes(), "this pass refuses it, not roxmltree");
    assert_eq!(parse(&over).unwrap_err(), "the XML has an element with too many attributes (more than 256)", "in words");
    // an end tag, a start tag and an empty tag: each element is counted alone
    let each = format!("<r>{}</r>", format!("<e{}></e><f{}/>", attrs(MAX_ATTRIBUTES), attrs(MAX_ATTRIBUTES)).repeat(3));
    // the break: the count of attributes kept across the tags (in `Scope`) instead of in `walk_tag`
    assert!(check_limits(&each).is_ok() && parse(&each).is_ok());
    // declarations are counted on their own
    let mixed = format!("<r{}{}/>", attrs(MAX_ATTRIBUTES), decls(0, 10));
    // the break: the `else` before `attributes += 1` (a declaration counted as an attribute too)
    assert!(check_limits(&mixed).is_ok() && parse(&mixed).is_ok());
    // in a nested element too
    assert_eq!(check_limits(&format!("<r><e{}/></r>", attrs(MAX_ATTRIBUTES + 1))).unwrap_err(), too_many_attributes());
}

// spec: DEV-038
#[test]
fn more_than_256_namespace_declarations_on_one_element_are_refused_the_default_one_counts() {
    assert_eq!(MAX_NAMESPACES, 256);
    let at_limit = format!("<r{}/>", decls(0, MAX_NAMESPACES));
    assert!(check_limits(&at_limit).is_ok() && parse(&at_limit).is_ok(), "exactly 256 pass");
    let over = format!("<r{}/>", decls(0, MAX_NAMESPACES + 1));
    // the break: `if in_scope + declarations > MAX_NAMESPACES` in `walk_tag`
    assert_eq!(check_limits(&over).unwrap_err(), too_many_namespaces(), "this pass refuses it, not roxmltree");
    assert_eq!(parse(&over).unwrap_err(), "the XML declares too many namespaces (more than 256)", "in words");
    // `xmlns="…"` is a declaration too
    assert!(check_limits(&format!("<r{} xmlns=\"d\"/>", decls(0, MAX_NAMESPACES - 1))).is_ok());
    // the break: `name == "xmlns"` in `walk_tag`
    assert_eq!(check_limits(&format!("<r{} xmlns=\"d\"/>", decls(0, MAX_NAMESPACES))).unwrap_err(), too_many_namespaces());
    // a name that only starts with `xmlns` is an attribute
    // the break: `name.starts_with("xmlns:")` made `starts_with("xmlns")`
    assert!(check_limits(&format!("<r{} xmlnsx=\"1\" xmlns-y=\"2\"/>", decls(0, MAX_NAMESPACES))).is_ok());
}

// spec: DEV-038
#[test]
fn declarations_of_the_open_elements_add_up_and_a_closed_or_empty_element_gives_its_own_back() {
    // nested: 128 + 128 pass, 128 + 129 do not
    assert!(check_limits(&format!("<r{}><c{}/></r>", decls(0, 128), decls(128, 128))).is_ok());
    // the break: `self.in_scope += declarations;` in `Scope::open`
    assert_eq!(check_limits(&format!("<r{}><c{}/></r>", decls(0, 128), decls(128, 129))).unwrap_err(), too_many_namespaces());
    // three levels: 100 + 100 + 56 pass, 100 + 100 + 57 do not
    let three = |last: usize| format!("<a{}><b{}><c{}/></b></a>", decls(0, 100), decls(100, 100), decls(200, last));
    assert!(check_limits(&three(56)).is_ok() && parse(&three(56)).is_ok());
    // the break: `walk_tag(rest, scope.in_scope)` given `0` as the declarations in scope
    assert_eq!(check_limits(&three(57)).unwrap_err(), too_many_namespaces());
    assert_eq!(parse(&three(57)).unwrap_err(), "the XML declares too many namespaces (more than 256)");
    // siblings do not add up: a closed element, an empty one and a closed one, each 200 + 56
    let siblings = format!("<r{}><a{}></a><b{}/><c{}></c></r>", decls(0, 200), decls(200, 56), decls(200, 56), decls(200, 56));
    // the break: `self.in_scope -= self.declared[self.depth];` in `Scope::close` (the empty `b` fails)
    // the break: `if empty { return Ok(()); }` in `Scope::open` (`c` fails after the empty `b`)
    assert!(check_limits(&siblings).is_ok() && parse(&siblings).is_ok());
    // a closing tag with nothing open takes nothing away and does not wrap round
    // the break: `if self.depth > 0` in `Scope::close`
    assert!(check_limits(&format!("</x></x><r{}/>", decls(0, MAX_NAMESPACES))).is_ok());
}

// spec: DEV-038
#[test]
fn the_work_for_namespaces_of_a_document_is_limited_and_elements_without_declarations_cost_none() {
    // a root with 255 declarations and N children with one each: every child is 256 in scope, 256 * 256 of work
    let root = 255 * 255;
    let child = 256 * 256;
    let n = (MAX_NAMESPACE_WORK - root) / child;
    assert_eq!(n, 16_383, "the number follows from the constants");
    assert!(root + n * child <= MAX_NAMESPACE_WORK && root + (n + 1) * child > MAX_NAMESPACE_WORK);
    let text = |children: usize| format!("<r{}>{}</r>", decls(0, 255), "<c xmlns:q=\"u\"/>".repeat(children));
    assert!(check_limits(&text(n)).is_ok(), "just under the limit passes");
    // the break: `if self.work > MAX_NAMESPACE_WORK` in `Scope::open`
    assert_eq!(check_limits(&text(n + 1)).unwrap_err(), "the XML declares namespaces on too many elements", "just over is refused");
    // elements that declare nothing cost nothing, whatever is in scope
    // the break: `if declarations > 0` in `Scope::open`
    assert!(check_limits(&format!("<r{}>{}</r>", decls(0, 255), "<c/><d></d>".repeat(100_000))).is_ok());
    // a small document with a few declarations is far below the limit
    assert!(check_limits(&format!("<r{}>{}</r>", decls(0, 40), "<c xmlns:q=\"u\"/>".repeat(2000))).is_ok());
}

// spec: DEV-038
#[test]
fn a_tag_that_never_ends_is_counted_as_it_is_read_and_refused_over_a_limit() {
    // under the limits it is `Ok`: roxmltree reports it
    for open in [format!("<r{}", decls(0, MAX_NAMESPACES)), format!("<r{}", attrs(MAX_ATTRIBUTES)), format!("<r{} ", decls(0, 3)), format!("<r{} xmlns:z=\"", decls(0, 3))] {
        assert!(check_limits(&open).is_ok(), "{open:.30}");
        assert!(parse(&open).is_err(), "{open:.30}");
    }
    // over a limit it is refused, with the words of the limit and not roxmltree's
    // the break: counting in `walk_tag` only once the tag has ended
    let namespaces = format!("<r{}", decls(0, MAX_NAMESPACES + 1));
    assert_eq!(check_limits(&namespaces).unwrap_err(), too_many_namespaces());
    assert_eq!(parse(&namespaces).unwrap_err(), "the XML declares too many namespaces (more than 256)");
    assert_eq!(check_limits(&format!("<r{} ", attrs(MAX_ATTRIBUTES + 1))).unwrap_err(), too_many_attributes());
    // the 257th declaration is counted when its value starts, whether or not the value ends
    assert_eq!(check_limits(&format!("<r{} xmlns:z=\"", decls(0, MAX_NAMESPACES))).unwrap_err(), too_many_namespaces());
    // inside an element that is open
    assert_eq!(check_limits(&format!("<r{}><c{}", decls(0, 100), decls(100, 157))).unwrap_err(), too_many_namespaces());
}

// spec: DEV-038
#[test]
fn only_the_attributes_and_declarations_of_a_tag_count_not_what_stands_in_a_value() {
    // 255 plain attributes and one whose value holds text that looks like attributes: 256 and not more
    let with_value = |value: &str| format!("<r v=\"{value}\"{}/>", attrs(MAX_ATTRIBUTES - 1));
    // the break: stepping over the value (`find` of the closing quote in `walk_tag`) replaced by walking through it
    assert!(check_limits(&with_value("x b='1' c='2' d=3")).is_ok());
    assert!(check_limits(&with_value(">")).is_ok(), "a > in a value");
    assert!(check_limits(&format!("<r v=\"xmlns:a='1' xmlns:b='2'\"{}/>", decls(0, MAX_NAMESPACES))).is_ok(), "xmlns inside a value");
    assert!(check_limits(&format!("<r v='xmlns:a=\"1\" a=\"2\"'{}/>", decls(0, MAX_NAMESPACES))).is_ok(), "the other kind of quote around it");
    // the 257th is still found when the one before it has a value like that
    assert_eq!(check_limits(&format!("<r v=\"x b='1'\"{}/>", attrs(MAX_ATTRIBUTES))).unwrap_err(), too_many_attributes());
    // white space around `=` (a space, a line end, a tab) and single quotes
    let spaced = |n: usize| (0..n).map(|i| format!(" s{i} = \"1\" t{i}\n=\t'2'")).collect::<String>();
    // the break: `skip_spaces` in `quote_after_equals` (the scan would stop at the first of them with `Ok`)
    assert!(check_limits(&format!("<r{}/>", spaced(MAX_ATTRIBUTES / 2))).is_ok());
    assert_eq!(check_limits(&format!("<r{}/>", spaced(MAX_ATTRIBUTES / 2 + 1))).unwrap_err(), too_many_attributes());
    let spaced_decls = |n: usize| (0..n).map(|i| format!(" xmlns:s{i} = 'u{i}'")).collect::<String>();
    assert!(check_limits(&format!("<r{}/>", spaced_decls(MAX_NAMESPACES))).is_ok());
    assert_eq!(check_limits(&format!("<r{}/>", spaced_decls(MAX_NAMESPACES + 1))).unwrap_err(), too_many_namespaces());
    let single = (0..=MAX_ATTRIBUTES).map(|i| format!(" a{i}='1'")).collect::<String>();
    assert_eq!(check_limits(&format!("<r{single}/>")).unwrap_err(), too_many_attributes());
    // an attribute without `=` is not well-formed: the scan ends there with `Ok` and roxmltree reports it
    let broken = format!("<r a b=\"1\"{}/>", attrs(MAX_ATTRIBUTES + 1));
    assert!(check_limits(&broken).is_ok() && parse(&broken).is_err());
}

// spec: DEV-038
#[test]
fn a_word_part_and_a_dav_answer_with_many_declarations_and_redeclared_prefixes_are_read() {
    let word_root = format!("<w:document xmlns:w=\"W\" xmlns:a=\"A\" xmlns:pic=\"P\"{} w:x=\"1\">", decls(0, 42));
    let paragraph = "<w:p xmlns:a=\"A\" xmlns:pic=\"P\"><w:r w:val=\"1\"><a:t/></w:r></w:p>";
    let word = format!("{word_root}{}</w:document>", paragraph.repeat(2000));
    assert!(check_limits(&word).is_ok());
    let doc = parse(&word).expect("a realistic Word part is read");
    assert_eq!(doc.descendants().filter(|n| n.is_element()).count(), 1 + 2000 * 3);
    let dav = format!("<d:multistatus xmlns:d=\"DAV:\" xmlns:c=\"urn:c\" xmlns:cs=\"urn:cs\">{}</d:multistatus>", "<d:response xmlns:d=\"DAV:\" xmlns:c=\"urn:c\"><d:href a=\"1\">/x</d:href></d:response>".repeat(500));
    let doc = parse(&dav).expect("a DAV answer that declares its prefixes again is read");
    assert_eq!(doc.descendants().filter(|n| n.is_element()).count(), 1 + 500 * 2);
}

/// What the three copies of the code have in common: from the first constant on, without comment lines and visibility words.
fn shared(source: &str) -> String {
    let source = source.replace("\r\n", "\n");
    let code: Vec<String> = source.lines().skip_while(|l| !l.contains("const MAX_DEPTH: usize")).filter(|l| !l.trim_start().starts_with("//")).map(|l| l.replace("pub(crate) ", "").replace("pub ", "")).collect();
    code.join("\n").trim_end().to_string()
}

// spec: DEV-038
#[test]
fn the_three_copies_of_the_xml_limits_are_the_same_code() {
    let host = shared(include_str!("xml_limits.rs"));
    let dav = shared(include_str!("../crates/shale-dav/src/dav_xml.rs"));
    let xwiki = shared(include_str!("../crates/shale-addon-xwiki/src/xml.rs"));
    assert!(host.starts_with("const MAX_DEPTH: usize = 256;") && host.contains("fn walk_tag") && host.contains("fn end_of_declaration"), "something was read");
    // the break: any change in one copy that the others do not have
    assert_eq!(dav, host, "crates/shale-dav/src/dav_xml.rs differs from src/xml_limits.rs");
    assert_eq!(xwiki, host, "crates/shale-addon-xwiki/src/xml.rs differs from src/xml_limits.rs");
}
