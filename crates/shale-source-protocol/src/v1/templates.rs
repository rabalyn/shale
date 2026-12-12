//! The template contribution point (EXT-127, EXT-153, #1148): what the manifest's `[[templates]]` declares. A template is a Markdown note
//! that the add-on ships; the text is untrusted like any text an add-on gives (EXT-116), and the host fills in its placeholders with its own
//! engine. Nothing here reads a file: the host checks the file named by [`TemplateDecl::file`] at install or enable.

use crate::validate::{check_key, check_registry_name, fail, Validate, ValidationError};
use serde::{Deserialize, Serialize};

/// How many templates a package may ship (EXT-127).
pub const MAX_TEMPLATES: usize = 64;
/// The largest text of one template, in bytes (EXT-127, TPL-063).
pub const MAX_TEMPLATE_BYTES: usize = 256 * 1024;
/// The most template text of a package, in bytes (EXT-127).
pub const MAX_TEMPLATE_TOTAL: usize = 4 * 1024 * 1024;
/// The longest `name` and `group`, in characters (EXT-127).
pub const MAX_TEMPLATE_LABEL: usize = 80;
/// How many `front_keys` a template may name.
pub const MAX_FRONT_KEYS: usize = 32;

/// One `[[templates]]` entry of a manifest (EXT-127).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateDecl {
    /// 1 to 48 characters of `a-z`, `0-9`, `-` and `_`; the key everywhere is `<addon-id>/<id>`.
    pub id: String,
    /// The menu text, plain, at most 80 characters.
    pub name: String,
    /// The group of the menu ("XWiki"), plain, at most 80 characters.
    pub group: String,
    /// `templates/<id>.md` in the package, exactly this name.
    pub file: String,
    /// The id of one of the add-on's sinks (EXT-132): the template is offered only while that sink is switched on in the vault (EXT-153).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_sink: Option<String>,
    /// Front matter keys of the template that are dropped from the new note while the sink of `needs_sink` is off, and only then (EXT-153).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub front_keys: Vec<String>,
    /// The text of the template itself: written into the manifest of a helper that ships with the app by the add-on's build, which has no
    /// package folder to read `file` from. A downloaded package leaves it out (EXT-127).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl TemplateDecl {
    /// The key `<addon-id>/<id>`.
    pub fn key(&self, addon: &str) -> String {
        format!("{addon}/{}", self.id)
    }
}

fn plain_label(field: &str, text: &str) -> Result<(), ValidationError> {
    if text.trim().is_empty() || text.chars().count() > MAX_TEMPLATE_LABEL || text.chars().any(char::is_control) {
        return Err(fail(field, format!("is not plain text of 1 to {MAX_TEMPLATE_LABEL} characters")));
    }
    Ok(())
}

impl Validate for TemplateDecl {
    fn validate(&self) -> Result<(), ValidationError> {
        let ok = !self.id.is_empty() && self.id.len() <= 48 && self.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') && !self.id.starts_with(['-', '_']);
        if !ok {
            return Err(fail("templates.id", format!("{:?} is not 1 to 48 characters of a-z, 0-9, - and _ that start with a letter or digit", self.id)));
        }
        plain_label("templates.name", &self.name)?;
        plain_label("templates.group", &self.group)?;
        // exactly `templates/<id>.md`: this is also what keeps the name inside the package (no `..`, no drive, no absolute path, ADDON-003)
        if self.file != format!("templates/{}.md", self.id) {
            return Err(fail("templates.file", format!("must be exactly templates/{}.md", self.id)));
        }
        if let Some(sink) = &self.needs_sink {
            check_registry_name("templates.needs_sink", sink)?;
        }
        if self.front_keys.len() > MAX_FRONT_KEYS {
            return Err(fail("templates.front_keys", format!("has more than {MAX_FRONT_KEYS} entries")));
        }
        self.front_keys.iter().try_for_each(|k| check_key("templates.front_keys", k))
    }
}

/// The templates of a manifest that can be used, and the reason of each bad entry: an entry that is not valid, one that repeats an id (the
/// first stays) and every entry after the 64th are refused; the others stay (EXT-127).
pub fn usable_templates(list: &[TemplateDecl]) -> (Vec<&TemplateDecl>, Vec<String>) {
    let (mut good, mut problems): (Vec<&TemplateDecl>, Vec<String>) = (Vec::new(), Vec::new());
    for (i, t) in list.iter().enumerate() {
        if i >= MAX_TEMPLATES {
            problems.push(format!("template {:?}: a package has at most {MAX_TEMPLATES} templates", t.id));
        } else if good.iter().any(|o| o.id == t.id) {
            problems.push(format!("template {:?}: the id is declared twice", t.id));
        } else if let Err(e) = t.validate() {
            problems.push(format!("template {:?}: {e}", t.id));
        } else {
            good.push(t);
        }
    }
    (good, problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Manifest;

    const TOML: &str = r#"
id = "wiki"
version = "0.1.0"

[protocol]
min = "1.0"
max = "1.1"

[[templates]]
id = "simple"
name = "Simple page"
group = "Wiki"
file = "templates/simple.md"
needs_sink = "push"
front_keys = ["wiki-layout", "toc"]
future_field = 3

[[templates]]
id = "plain"
name = "Plain"
group = "Wiki"
file = "templates/plain.md"
"#;

    fn decl(id: &str) -> TemplateDecl {
        TemplateDecl { id: id.into(), name: "N".into(), group: "G".into(), file: format!("templates/{id}.md"), needs_sink: None, front_keys: vec![], text: None }
    }

    // spec: EXT-127, EXT-153
    #[test]
    fn ext_127_a_manifest_with_templates_reads_and_an_old_reader_ignores_the_table() {
        let m: Manifest = toml::from_str(TOML).unwrap();
        assert_eq!(m.templates.len(), 2);
        let d = &m.templates[0];
        assert_eq!((d.id.as_str(), d.group.as_str(), d.needs_sink.as_deref()), ("simple", "Wiki", Some("push")));
        assert_eq!(d.front_keys, ["wiki-layout", "toc"]);
        assert_eq!(d.key("wiki"), "wiki/simple");
        assert!(m.templates[1].needs_sink.is_none() && m.templates[1].front_keys.is_empty(), "both are optional");
        m.validate().unwrap();
        let none: Manifest = toml::from_str("id = \"x\"\nversion = \"1\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n").unwrap();
        assert!(none.templates.is_empty());
        let table: toml::Table = toml::from_str(TOML).unwrap();
        assert!(table.contains_key("templates"), "plain data under a key an old reader does not know");
        let again: Manifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(again.templates, m.templates);
    }

    // spec: EXT-127
    #[test]
    fn ext_127_a_bad_id_file_label_sink_or_key_is_refused_and_the_others_stay() {
        let bad = |f: &dyn Fn(&mut TemplateDecl)| {
            let mut d = decl("a");
            f(&mut d);
            d.validate().is_err()
        };
        assert!(!bad(&|_| {}));
        assert!(bad(&|d| d.id = "A".into()) && bad(&|d| d.id = String::new()) && bad(&|d| d.id = "-a".into()) && bad(&|d| d.id = "a".repeat(49)));
        for file in ["templates/../a.md", "/templates/a.md", "templates\\a.md", "C:/templates/a.md", "\\\\?\\C:\\a.md", "templates/b.md", "a.md", ""] {
            assert!(bad(&|d| d.file = file.into()), "{file:?}");
        }
        assert!(bad(&|d| d.name = "x".repeat(81)) && bad(&|d| d.group = "x".repeat(81)) && bad(&|d| d.name = " ".into()) && bad(&|d| d.group = "a\nb".into()));
        assert!(bad(&|d| d.needs_sink = Some("Push".into())) && bad(&|d| d.front_keys = vec!["a: b".into()]) && bad(&|d| d.front_keys = vec!["k".into(); 33]));
        let list = vec![decl("a"), decl("a"), TemplateDecl { name: String::new(), ..decl("b") }, decl("c")];
        let (good, problems) = usable_templates(&list);
        assert_eq!(good.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert_eq!(problems.len(), 2);
        assert!(problems[0].contains("\"a\"") && problems[1].contains("\"b\""), "{problems:?}");
        let many: Vec<TemplateDecl> = (0..65).map(|i| decl(&format!("t{i}"))).collect();
        let (good, problems) = usable_templates(&many);
        assert_eq!((good.len(), problems.len()), (64, 1));
    }
}
