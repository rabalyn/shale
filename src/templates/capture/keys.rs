//! The keys of the capture menu (TPL-030, TPL-031): which template a key picks, which keys are prefixes that open a level of
//! their own, and which templates are refused because their key clashes with an earlier one. Pure: templates in, keys out.

use crate::templates::model::Kind;
use crate::templates::Template;

/// A capture template with a key that is in the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// the key, in lower case
    pub key: String,
    /// the id of the template (its path below `templates/notes/`)
    pub id: String,
    pub name: String,
    /// `group:` of its `capture:` block: the name of the prefix it sits under
    pub group: Option<String>,
    /// it goes into the open note, not to a target of its own (TPL-103)
    pub drop_in: bool,
}

/// One row of a level of the menu: the next key to press, what it is, and whether it opens a level of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub key: char,
    pub label: String,
    pub group: bool,
    /// every template of this key, or below it, is a drop-in
    pub drop_in: bool,
}

/// What a pressed key did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    /// the key of this template (its id) was completed
    Pick(String),
    /// a prefix: the menu shows its level now
    Enter(String),
    /// no key starts like that
    Nothing,
}

/// The keys of a vault's capture templates.
#[derive(Clone, Debug, Default)]
pub struct Keys {
    /// the accepted ones, in the order the templates came
    items: Vec<Item>,
    /// the templates that are refused: `(id, why)`, for the list of template problems (TPL-031)
    pub problems: Vec<(String, String)>,
}

impl Keys {
    /// The keys of `templates` (in the order they are listed in): a capture or a drop-in (TPL-103) with a `key` of letters and
    /// digits. A key that is the same as one of an earlier template, a prefix of one, or has one as its prefix is refused for the
    /// later template.
    pub fn build(templates: &[Template]) -> Keys {
        let mut keys = Keys::default();
        for t in templates.iter().filter(|t| t.kinds.contains(&Kind::Capture) || t.is_drop_in()) {
            let Some(raw) = t.key.as_deref().filter(|k| !k.is_empty() && k.chars().all(char::is_alphanumeric)) else { continue };
            let key = raw.to_lowercase();
            let clash = keys.items.iter().find_map(|o| {
                if o.key == key {
                    Some(format!("the key “{raw}” is the key of “{}” already", o.name))
                } else if key.starts_with(&o.key) {
                    Some(format!("the key “{raw}” is under the key “{}”, which is the template “{}” and so cannot also be a prefix", o.key, o.name))
                } else if o.key.starts_with(&key) {
                    Some(format!("the key “{raw}” is the prefix of the key “{}” of “{}”, so it cannot be a template of its own", o.key, o.name))
                } else {
                    None
                }
            });
            match clash {
                Some(why) => keys.problems.push((t.id.clone(), why)),
                None => keys.items.push(Item { key, id: t.id.clone(), name: t.name.clone(), group: t.capture.get("group").map(|g| g.trim().to_string()).filter(|g| !g.is_empty()), drop_in: t.is_drop_in() }),
            }
        }
        keys
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The template of the key `key` (all of it, in any case).
    pub fn item(&self, key: &str) -> Option<&Item> {
        let key = key.to_lowercase();
        self.items.iter().find(|i| i.key == key)
    }

    /// `(key, name)` of every template, in the order of the keys (`shale capture --list`).
    pub fn listing(&self) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = self.items.iter().map(|i| (i.key.clone(), i.name.clone())).collect();
        all.sort();
        all
    }

    /// The name of the level under `prefix`: the `group` of the first template under the prefix that names one, else the prefix itself.
    pub fn group_name(&self, prefix: &str) -> String {
        self.items.iter().filter(|i| i.key.len() > prefix.len() && i.key.starts_with(prefix)).find_map(|i| i.group.clone()).unwrap_or_else(|| prefix.to_string())
    }

    /// The rows of the level under `prefix` (empty: the first level), by their key.
    pub fn rows(&self, prefix: &str) -> Vec<Row> {
        let mut rows: Vec<Row> = Vec::new();
        for i in &self.items {
            let Some(rest) = i.key.strip_prefix(prefix) else { continue };
            let mut chars = rest.chars();
            let Some(c) = chars.next() else { continue };
            if chars.as_str().is_empty() {
                rows.push(Row { key: c, label: i.name.clone(), group: false, drop_in: i.drop_in });
            } else if let Some(row) = rows.iter_mut().find(|r| r.key == c) {
                row.drop_in &= i.drop_in;
            } else {
                rows.push(Row { key: c, label: self.group_name(&format!("{prefix}{c}")), group: true, drop_in: i.drop_in });
            }
        }
        rows.sort_by_key(|r| r.key);
        rows
    }

    /// The character `c` pressed on the level `prefix`.
    pub fn press(&self, prefix: &str, c: char) -> Press {
        let next = format!("{prefix}{}", c.to_lowercase());
        if let Some(i) = self.items.iter().find(|i| i.key == next) {
            Press::Pick(i.id.clone())
        } else if self.items.iter().any(|i| i.key.starts_with(&next)) {
            Press::Enter(next)
        } else {
            Press::Nothing
        }
    }
}

/// The level above `prefix`.
pub fn up(prefix: &str) -> String {
    let mut p = prefix.to_string();
    p.pop();
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str, key: &str, group: &str) -> Template {
        let g = if group.is_empty() { String::new() } else { format!(", group: {group}") };
        Template::parse(id, &format!("---\ntemplate:\n  name: Name of {id}\n  kind: capture\n  key: {key}\n  capture: {{target: new-note{g}}}\n---\nx\n")).unwrap()
    }

    fn keys(list: &[(&str, &str, &str)]) -> Keys {
        Keys::build(&list.iter().map(|(id, key, group)| t(id, key, group)).collect::<Vec<_>>())
    }

    // spec: TPL-030
    #[test]
    fn tpl_030_only_templates_of_kind_capture_with_a_key_are_in_the_menu() {
        let no_key = Template::parse("a", "---\ntemplate:\n  kind: capture\n---\nx\n").unwrap();
        let other = Template::parse("b", "---\ntemplate:\n  kind: new-note\n  key: b\n---\nx\n").unwrap();
        let k = Keys::build(&[no_key, other, t("c", "c", "")]);
        assert_eq!(k.listing(), [("c".to_string(), "Name of c".to_string())]);
        assert!(k.problems.is_empty() && !k.is_empty());
        assert!(Keys::build(&[]).is_empty());
    }

    // spec: TPL-031
    #[test]
    fn tpl_031_one_key_picks_a_template_at_once_and_the_case_does_not_matter() {
        let k = keys(&[("meeting", "m", ""), ("todo", "t", "")]);
        assert_eq!(k.press("", 'm'), Press::Pick("meeting".into()));
        assert_eq!(k.press("", 'T'), Press::Pick("todo".into()));
        assert_eq!(k.press("", 'x'), Press::Nothing);
        assert_eq!(k.item("M").map(|i| i.id.as_str()), Some("meeting"));
        assert_eq!(k.item("q"), None);
        let rows = k.rows("");
        assert_eq!(rows.iter().map(|r| (r.key, r.label.as_str(), r.group)).collect::<Vec<_>>(), [('m', "Name of meeting", false), ('t', "Name of todo", false)]);
    }

    // spec: TPL-031
    #[test]
    fn tpl_031_a_key_of_several_characters_sits_under_the_prefix_named_by_the_first_group() {
        let k = keys(&[("wm", "wm", "Work"), ("wt", "wt", "Other name"), ("j", "j", "")]);
        let top = k.rows("");
        assert_eq!(top.iter().map(|r| (r.key, r.label.as_str(), r.group)).collect::<Vec<_>>(), [('j', "Name of j", false), ('w', "Work", true)]);
        assert_eq!(k.press("", 'w'), Press::Enter("w".into()));
        let below = k.rows("w");
        assert_eq!(below.iter().map(|r| (r.key, r.label.as_str())).collect::<Vec<_>>(), [('m', "Name of wm"), ('t', "Name of wt")]);
        assert_eq!(k.press("w", 'm'), Press::Pick("wm".into()));
        assert_eq!(k.press("w", 'x'), Press::Nothing);
        assert_eq!(up("w"), "");
        assert_eq!(up(""), "");
        // no group: the letter
        assert_eq!(keys(&[("a", "xa", ""), ("b", "xb", "")]).rows("")[0].label, "x");
        // three characters: a level in a level
        let deep = keys(&[("a", "pqr", "Deep")]);
        assert_eq!(deep.press("", 'p'), Press::Enter("p".into()));
        assert_eq!(deep.press("p", 'q'), Press::Enter("pq".into()));
        assert_eq!(deep.press("pq", 'r'), Press::Pick("a".into()));
        assert_eq!(deep.group_name("pq"), "Deep");
    }

    // spec: TPL-031
    #[test]
    fn tpl_031_a_clashing_key_is_refused_for_the_later_template_and_the_problem_says_so() {
        // the same key
        let k = keys(&[("first", "m", ""), ("second", "M", "")]);
        assert_eq!(k.listing().len(), 1);
        assert_eq!(k.item("m").unwrap().id, "first");
        assert_eq!(k.problems.len(), 1);
        assert_eq!(k.problems[0].0, "second");
        assert!(k.problems[0].1.contains("already") && k.problems[0].1.contains("Name of first"), "{}", k.problems[0].1);
        // a key that is a template of its own, and a prefix of a later one
        let k = keys(&[("w", "w", ""), ("wm", "wm", "")]);
        assert_eq!((k.listing().len(), k.problems[0].0.as_str()), (1, "wm"));
        assert!(k.problems[0].1.contains("prefix"), "{}", k.problems[0].1);
        // a prefix of an earlier one
        let k = keys(&[("wm", "wm", ""), ("w", "w", "")]);
        assert_eq!((k.listing().len(), k.problems[0].0.as_str()), (1, "w"));
        assert_eq!(k.press("", 'w'), Press::Enter("w".into()));
        // a key with a character that is no letter or digit is not in the menu (the template says so itself)
        assert!(keys(&[("x", "a-b", "")]).is_empty());
    }
}
