//! The lines of "Check the account" about custom fields (NBX-020): per field, the types it is searched in or why not, and with
//! the permission the names that could be set. It learns with facts of its own, and asks at most [`MAX_REQUESTS`] requests.

use crate::account::AccountConfig;
use crate::clean;
use crate::custom::MAX_FIELDS;
use crate::facts::{definitions, fetch, Definition, Facts, Form, Known, Learned, Want, Why};
use crate::kinds::KINDS;
use crate::net::{Failure, Net};
use std::collections::HashSet;

/// The most requests the check makes about custom fields.
const MAX_REQUESTS: usize = 60;
/// The longest line.
const MAX_LINE: usize = 400;

/// What the check learns with.
struct Looking<'a> {
    net: &'a dyn Net,
    account: &'a AccountConfig,
    facts: Facts,
    requests: usize,
    /// Types without an object, and types that may not be viewed: nothing can be told of them.
    silent: HashSet<usize>,
    stopped: bool,
}

/// What became of one field in the chosen types.
#[derive(Default)]
struct Outcome {
    searched: Vec<String>,
    /// Why not, with the types, but for those that do not have the field.
    not: Vec<(String, Vec<&'static str>)>,
    stored_only: bool,
}

fn reason(why: &Why) -> Option<String> {
    Some(match why {
        Why::NoField | Why::NotOfType => return None,
        Why::SwitchedOff => "its filter is switched off".into(),
        Why::Kind => "its kind cannot be searched".into(),
        Why::Related(model) => format!("it points to {}, which cannot be looked up", clean::line(model, 60)),
        Why::NoForm => "its filter is switched off, or it needs the permission extras.view_customfield".into(),
    })
}

impl Looking<'_> {
    /// The form of a field in a type, asking what is needed; None when nothing can be told.
    fn form(&mut self, place: usize, name: &str) -> Result<Option<Result<Form, Why>>, String> {
        loop {
            if self.silent.contains(&place) {
                return Ok(None);
            }
            let want = match self.facts.known(place, name) {
                Known::Is(form) => return Ok(Some(Ok(form))),
                Known::Never(why) => return Ok(Some(Err(why))),
                Known::Ask(want) => want,
            };
            if self.requests >= MAX_REQUESTS {
                self.stopped = true;
                return Ok(None);
            }
            self.requests += 1;
            match fetch(self.net, self.account, &want) {
                Ok(Learned::Keys(None)) => drop(self.silent.insert(place)),
                Ok(learned) => self.facts.learn(&want, learned),
                Err(Failure::Refused) => return Err(Failure::Refused.words("")),
                Err(failure) => {
                    // (a type that may not be viewed is named above)
                    if failure != Failure::Forbidden || matches!(want, Want::Choices(_)) {
                        self.stopped = true;
                    }
                    self.silent.insert(place);
                }
            }
        }
    }

    fn field(&mut self, name: &str) -> Result<Outcome, String> {
        let mut all = Outcome::default();
        for kind in &self.account.kinds {
            let Some(place) = KINDS.iter().position(|k| k.path == kind.path) else { continue };
            match self.form(place, name)? {
                Some(Ok(form)) => {
                    all.stored_only |= form == Form::Contains && self.facts.is_choice(name);
                    let numbers = if form == Form::Number { " (whole numbers)" } else { "" };
                    all.searched.push(format!("{}{numbers}", kind.plural));
                }
                Some(Err(why)) => {
                    let Some(why) = reason(&why) else { continue };
                    match all.not.iter_mut().find(|(known, _)| *known == why) {
                        Some((_, types)) => types.push(kind.plural),
                        None => all.not.push((why, vec![kind.plural])),
                    }
                }
                None => {}
            }
        }
        Ok(all)
    }
}

/// `Field <name>: searched in …. Not in …: ….`
fn line(name: &str, outcome: &Outcome, defined: Option<bool>) -> String {
    let mut said = Vec::new();
    if !outcome.searched.is_empty() {
        said.push(format!("searched in {}.", outcome.searched.join(", ")));
    }
    said.extend(outcome.not.iter().map(|(why, types)| format!("Not in {}: {why}.", types.join(", "))));
    if said.is_empty() {
        said.push(match defined {
            Some(false) => "not searched: NetBox has no field of this name.".into(),
            Some(true) => "not searched: no chosen type has it.".into(),
            None => "not searched: no chosen type was found to have it.".into(),
        });
    }
    clean::line(&format!("Field {name}: {}", said.join(" ")), MAX_LINE)
}

/// The fields that could be set besides those that are: those of a kind and filter that a word can be asked of.
fn could(all: &[Definition], set: &[String]) -> Option<String> {
    let names: Vec<&str> = all.iter().filter(|d| d.searchable() && !set.contains(&d.name)).map(|d| d.name.as_str()).collect();
    (!names.is_empty()).then(|| clean::line(&format!("Fields that could be set: {}.", names.join(", ")), MAX_LINE))
}

pub fn lines(net: &dyn Net, account: &AccountConfig) -> Result<Vec<String>, String> {
    let custom = &account.custom;
    let mut lines = Vec::new();
    if !custom.wrong.is_empty() {
        lines.push(clean::line(&format!("Not a custom field name: {}.", custom.wrong.join(", ")), MAX_LINE));
    }
    if !custom.left_out.is_empty() {
        lines.push(clean::line(&format!("Only {MAX_FIELDS} custom fields are searched, not: {}.", custom.left_out.join(", ")), MAX_LINE));
    }
    if custom.names.is_empty() {
        return Ok(lines);
    }
    let all = match definitions(net, account, &[]) {
        Ok(all) => all,
        Err(Failure::Refused) => return Err(Failure::Refused.words("")),
        Err(failure) => {
            lines.push(format!("Custom fields not checked: {}", failure.words("custom fields")));
            return Ok(lines);
        }
    };
    let mut looking = Looking { net, account, facts: Facts::default(), requests: 1, silent: HashSet::new(), stopped: false };
    looking.facts.learn(&Want::Definitions, Learned::Definitions(all.clone()));
    let mut stored_only = false;
    for name in &custom.names {
        let outcome = looking.field(name)?;
        stored_only |= outcome.stored_only;
        let defined = all.as_ref().map(|all| all.iter().any(|d| d.name == *name));
        lines.push(line(name, &outcome, defined));
    }
    match &all {
        Some(all) => lines.extend(could(all, &custom.names)),
        None => lines.push("Without the permission extras.view_customfield, object fields and whole numbers are not searched.".into()),
    }
    if stored_only {
        lines.push("Choice fields are searched by their stored value; to search the labels, the key needs extras.view_customfieldchoiceset.".into());
    }
    if looking.stopped {
        lines.push(format!("Not all of the custom fields could be checked (at most {MAX_REQUESTS} requests)."));
    }
    Ok(lines)
}
