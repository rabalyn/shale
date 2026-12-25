use crate::error::Error;
use crate::limits::Limits;
use crate::xml::{parse_counted, parse_with, root_element, Tally};

fn name_of(doc: &roxmltree::Document<'_>, _: &str) -> Result<String, Error> {
    Ok(doc.root_element().tag_name().name().to_string())
}

type Root = Result<(String, Vec<(String, String)>), Error>;

fn root(text: &str, limits: &Limits) -> Root {
    root_element(text, limits, &Tally::default())
}

fn limits(depth: usize) -> Limits {
    Limits { xml_depth: depth, ..Limits::STANDARD }
}

/// The name of the root element of `text`, or the error.
fn root_name(text: &str, limits: &Limits) -> Result<String, Error> {
    parse_with(text, limits, |doc, _| Ok(doc.root_element().tag_name().name().to_string()))
}

// spec: DIO-015
#[test]
fn dio_015_a_doctype_with_an_internal_subset_is_refused_before_parsing() {
    let lolz = "<?xml version=\"1.0\"?><!DOCTYPE lolz [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]><lolz>&b;</lolz>";
    assert_eq!(root_name(lolz, &Limits::STANDARD), Err(Error::Doctype));
    assert_eq!(root_name("<!DOCTYPE svg [ ]><svg/>", &Limits::STANDARD), Err(Error::Doctype));
    let external = "<!DOCTYPE r SYSTEM \"file:///etc/passwd\" [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><r>&x;</r>";
    assert_eq!(root_name(external, &Limits::STANDARD), Err(Error::Doctype));
}

// spec: DIO-015
#[test]
fn dio_015_the_standard_svg_doctype_has_no_subset_and_is_skipped() {
    let svg = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">\n<svg xmlns=\"http://www.w3.org/2000/svg\" a=\"1\"/>";
    let seen = parse_with(svg, &Limits::STANDARD, |doc, src| Ok((doc.root_element().tag_name().name().to_string(), src.contains("DOCTYPE")))).unwrap();
    assert_eq!(seen, ("svg".to_string(), false), "the declaration is cut out of the text that is parsed");
    // a `[` inside a quoted identifier is no subset
    assert_eq!(root_name("<!DOCTYPE svg PUBLIC \"a[b\" \"c\"><svg/>", &Limits::STANDARD), Ok("svg".to_string()));
}

// spec: DIO-015
#[test]
fn dio_015_a_doctype_that_does_not_end_comes_twice_or_comes_late_is_refused() {
    assert_eq!(root_name("<!DOCTYPE svg PUBLIC \"x\" \"y\"", &Limits::STANDARD), Err(Error::Doctype));
    assert_eq!(root_name("<!DOCTYPE a><!DOCTYPE b><a/>", &Limits::STANDARD), Err(Error::Doctype));
    assert_eq!(root_name("<a><!DOCTYPE b></a>", &Limits::STANDARD), Err(Error::Doctype));
}

// spec: DIO-015
#[test]
fn dio_015_an_entity_that_is_not_declared_is_an_error_that_does_not_quote_the_file() {
    let err = root_name("<r>\n&secretname;</r>", &Limits::STANDARD).unwrap_err();
    assert!(matches!(err, Error::BadXml { .. }), "{err:?}");
    assert!(!err.to_string().contains("secretname"), "{err}");
    // the five predefined entities and character references work
    assert_eq!(parse_with("<r a=\"&lt;&amp;&#65;\"/>", &Limits::STANDARD, |doc, _| Ok(doc.root_element().attribute("a").unwrap().to_string())), Ok("<&A".to_string()));
}

// spec: DIO-016
#[test]
fn dio_016_nesting_over_the_limit_is_refused_and_the_deepest_allowed_is_read() {
    let nested = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
    assert_eq!(root_name(&nested(10), &limits(10)), Ok("a".to_string()));
    assert_eq!(root_name(&nested(11), &limits(10)), Err(Error::TooDeep { limit: 10 }));
}

// spec: DIO-016
#[test]
fn dio_016_a_hostile_nesting_is_refused_by_the_scan_and_not_by_a_stack_overflow() {
    let text = "<a>".repeat(200_000);
    assert_eq!(root_name(&text, &Limits::STANDARD), Err(Error::TooDeep { limit: 64 }));
}

// spec: DIO-016
#[test]
fn dio_016_only_tags_count_for_the_depth() {
    let text = "<r a=\"x>y\"><!-- <a><a><a> --><![CDATA[<a><a>]]><?pi <a><a>?><b/><b/><b/></r>";
    assert_eq!(root_name(text, &limits(1)), Ok("r".to_string()));
    assert_eq!(root_name("<r><a><b></b></a></r>", &limits(2)), Err(Error::TooDeep { limit: 2 }));
}

// spec: DIO-016
#[test]
fn dio_016_the_number_of_nodes_is_bounded() {
    let text = format!("<r>{}</r>", "<a/>".repeat(50));
    let few = Limits { xml_nodes: 10, ..Limits::STANDARD };
    assert_eq!(root_name(&text, &few), Err(Error::TooManyNodes));
    assert_eq!(root_name(&text, &Limits::STANDARD), Ok("r".to_string()));
}

// spec: DIO-006, DIO-015
#[test]
fn dio_006_the_root_element_is_read_from_its_start_tag_alone() {
    let text = "<?xml version=\"1.0\"?><!-- c --><!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x.dtd\"><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"5\" content=\"&lt;mxfile a=&quot;1&quot;/&gt;\"><<<< not xml at all";
    let (name, attributes) = root(text, &Limits::STANDARD).unwrap();
    assert_eq!(name, "svg");
    assert_eq!(attributes, [("width".to_string(), "5".to_string()), ("content".to_string(), "<mxfile a=\"1\"/>".to_string())]);
    assert_eq!(root("<svg content=\"a\"/>", &Limits::STANDARD).unwrap().1, [("content".to_string(), "a".to_string())]);
    assert_eq!(root("<!DOCTYPE svg [<!ENTITY a \"b\">]><svg/>", &Limits::STANDARD), Err(Error::Doctype));
    assert_eq!(root("</a>", &Limits::STANDARD), Err(Error::NotDrawio));
    assert_eq!(root("just text", &Limits::STANDARD), Err(Error::NotDrawio));
    assert_eq!(root("<svg a=\"unfinished", &Limits::STANDARD), Err(Error::NotDrawio));
}

/// A start tag with `n` attributes.
fn tag_with(n: usize) -> String {
    let attributes: Vec<String> = (0..n).map(|i| format!("a{i}=\"\"")).collect();
    format!("<a {}/>", attributes.join(" "))
}

// spec: DIO-021
#[test]
fn dio_021_a_tag_with_too_many_attributes_is_refused_before_roxmltree_compares_them() {
    let three = Limits { attributes_per_element: 3, ..Limits::STANDARD };
    assert_eq!(root_name("<a b=\"1\" c=\"2\" d=\"3\"/>", &three), Ok("a".to_string()));
    assert_eq!(root_name("<a b=\"1\" c=\"2\" d=\"3\" e='4'/>", &three), Err(Error::TooManyAttributes { limit: 3 }));
    assert_eq!(root_name(&tag_with(1000), &Limits::STANDARD), Ok("a".to_string()));
    assert_eq!(root_name(&tag_with(1001), &Limits::STANDARD), Err(Error::TooManyAttributes { limit: 1000 }));
    // an end tag, a comment and a CDATA section hold none
    assert_eq!(root_name("<a><!-- <b x=\"1\" y=\"2\"/> --><![CDATA[ <b x=\"1\" y=\"2\"/> ]]></a>", &Limits { attributes_per_element: 1, ..Limits::STANDARD }), Ok("a".to_string()));
    // the root element is checked too
    let one = Limits { attributes_per_element: 1, ..Limits::STANDARD };
    assert_eq!(root("<svg a=\"1\" b=\"2\"/>", &one), Err(Error::TooManyAttributes { limit: 1 }));
    assert!(root("<svg a=\"1\"/>", &one).is_ok());
}

// spec: DIO-021
#[test]
fn dio_021_the_attributes_of_a_file_are_counted_in_one_tally_over_all_its_documents() {
    let limits = Limits { attributes_per_file: 5, ..Limits::STANDARD };
    let mut tally = Tally::default();
    assert!(parse_counted("<a b=\"1\" c=\"2\" d=\"3\"/>", &limits, &mut tally, name_of).is_ok());
    assert_eq!(tally.attributes, 3);
    assert_eq!(parse_counted("<a b=\"1\" c=\"2\" d=\"3\"/>", &limits, &mut tally, name_of), Err(Error::TooManyAttributesInFile { limit: 5 }));
    assert_eq!(root_name("<a><b x=\"1\"/><b x=\"1\"/><b x=\"1\"/><b x=\"1\"/><b x=\"1\"/><b x=\"1\"/></a>", &limits), Err(Error::TooManyAttributesInFile { limit: 5 }));
}

// spec: DIO-021
#[test]
fn dio_021_namespace_declarations_are_counted_outside_of_quotes_only() {
    let one = Limits { namespaces_per_document: 1, ..Limits::STANDARD };
    assert_eq!(root_name("<a x=\"xmlns=1 xmlns:b=2\" y='xmlns:c=3'/>", &one), Ok("a".to_string()), "a value that says xmlns is no declaration");
    assert_eq!(root_name("<a xmlns=\"u\"/>", &one), Ok("a".to_string()));
    assert_eq!(root_name("<a xmlns=\"u\" xmlns:b=\"v\"/>", &one), Err(Error::TooManyNamespaces { limit: 1 }));
    assert_eq!(root_name("<a xmlns=\"u\"><b xmlns=\"v\"/></a>", &one), Err(Error::TooManyNamespaces { limit: 1 }));
    assert_eq!(root_name("<a xmlns=\"u\"><b xmlns=\"v\"/></a>", &Limits { namespaces_per_document: 2, ..Limits::STANDARD }), Ok("a".to_string()));
    let declarations = |n: usize| format!("<a {}/>", (0..n).map(|i| format!("xmlns:n{i}=\"u{i}\"")).collect::<Vec<_>>().join(" "));
    assert_eq!(root_name(&declarations(100), &Limits::STANDARD), Ok("a".to_string()));
    assert_eq!(root_name(&declarations(101), &Limits::STANDARD), Err(Error::TooManyNamespaces { limit: 100 }));
    assert_eq!(root("<svg xmlns=\"u\" xmlns:b=\"v\"/>", &one), Err(Error::TooManyNamespaces { limit: 1 }));
}

// spec: DIO-021
#[test]
fn dio_021_a_start_tag_that_does_not_end_is_counted_too() {
    let declarations = (0..101).map(|i| format!("xmlns:n{i}=\"u{i}\"")).collect::<Vec<_>>().join(" ");
    assert_eq!(root_name(&format!("<a {declarations}"), &Limits::STANDARD), Err(Error::TooManyNamespaces { limit: 100 }));
    let unfinished = tag_with(1001).trim_end_matches("/>").to_string();
    assert_eq!(root_name(&unfinished, &Limits::STANDARD), Err(Error::TooManyAttributes { limit: 1000 }));
    // inside a document, and cut inside a quoted value: what is there counts
    let three = Limits { attributes_per_element: 3, ..Limits::STANDARD };
    assert_eq!(root_name("<a><b c=\"1\" d=\"2\" e=\"3\" f=\"4\" g=\"unfinished", &three), Err(Error::TooManyAttributes { limit: 3 }));
    // the tally of the file counts it as well
    let few = Limits { attributes_per_file: 2, ..Limits::STANDARD };
    assert_eq!(root_name("<a b=\"1\" c=\"2\" d=\"3\"", &few), Err(Error::TooManyAttributesInFile { limit: 2 }));
}

// spec: DIO-021
#[test]
fn dio_021_a_short_unfinished_tag_is_still_the_xml_error() {
    for text in ["<a b=\"1\"", "<a b=\"unfinished", "<a><b", "<a></a", "<a><!-- x=\"1\"", "<a><?p x=\"1\""] {
        assert!(matches!(root_name(text, &Limits::STANDARD), Err(Error::BadXml { .. })), "{text}: {:?}", root_name(text, &Limits::STANDARD));
    }
}
