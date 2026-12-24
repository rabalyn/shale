//! What is known of the custom fields of an account (NBX-020): in memory only, learned by the requests of searches and of "Check the
//! account". With `extras.view_customfield` the definitions tell it; without, each field and type is probed with a random word,
//! because NetBox ignores a filter it does not know and then answers with everything. A form that is not proven is never used.

use crate::account::AccountConfig;
use crate::kinds::{Kind, KINDS};
use crate::net::{get, Failure, Net};
use serde_json::Value;
use shale_source_protocol::words::matches;
use std::collections::hash_map::RandomState;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::BuildHasher;

/// The most definitions read at once.
const DEFINITIONS: usize = 100;
const DEFINITION_FIELDS: &str = "name,label,type,filter_logic,object_types,related_object_type,choice_set";

/// The lists of NetBox, besides those of [`KINDS`], that an object field may point to and that are looked up. No path is ever
/// taken from an answer.
const RELATED: [(&str, &str); 9] = [
    ("dcim.manufacturer", "dcim/manufacturers"),
    ("dcim.devicetype", "dcim/device-types"),
    ("dcim.devicerole", "dcim/device-roles"),
    ("dcim.platform", "dcim/platforms"),
    ("dcim.region", "dcim/regions"),
    ("dcim.sitegroup", "dcim/site-groups"),
    ("ipam.vrf", "ipam/vrfs"),
    ("circuits.provider", "circuits/providers"),
    ("tenancy.contact", "tenancy/contacts"),
];

/// The list of an object type.
fn list_of(model: &str) -> Option<&'static str> {
    KINDS.iter().map(|k| (k.model, k.path)).chain(RELATED).find(|(m, _)| *m == model).map(|(_, path)| path)
}

/// One definition of a custom field.
#[derive(Debug, Clone, Default)]
pub struct Definition {
    pub name: String,
    pub label: String,
    kind: String,
    logic: String,
    types: Vec<String>,
    related: String,
    set: u64,
}

impl Definition {
    /// Whether a word can be asked of the field's filter.
    pub fn searchable(&self) -> bool {
        let kind = match self.kind.as_str() {
            "text" | "longtext" | "url" | "select" | "multiselect" | "integer" => true,
            "object" | "multiobject" => list_of(&self.related).is_some(),
            _ => false,
        };
        kind && self.logic != "disabled"
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn definition(row: &Value) -> Definition {
    let types = row["object_types"].as_array().into_iter().flatten().map(text).collect();
    let set = row["choice_set"]["id"].as_u64().unwrap_or(0);
    Definition { name: text(&row["name"]), label: text(&row["label"]), kind: text(&row["type"]["value"]), logic: text(&row["filter_logic"]["value"]), types, related: text(&row["related_object_type"]), set }
}

/// How a field of a type is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Form {
    /// `cf_<name>__ic=<word>`: the stored value holds the word.
    Contains,
    /// `cf_<name>=<word>`: NetBox compares loosely.
    Plain,
    /// `cf_<name>=<number>`, for a word that is a whole number.
    Number,
    /// `cf_<name>=<value>` for each value of this choice set whose value or label holds the word.
    Choices(u64),
    /// `cf_<name>=<id>` for each object of this list that the word finds.
    Related(&'static str),
}

/// Why a field is not searched in a type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// NetBox has no field of this name.
    NoField,
    /// The type does not have it.
    NotOfType,
    SwitchedOff,
    /// A kind of field whose filter no word can be asked of.
    Kind,
    /// An object field that points to a list that is not looked up, or may not be viewed.
    Related(String),
    /// No form of the filter was proven by the probes.
    NoForm,
}

/// A request that teaches something.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Want {
    Definitions,
    /// Which custom fields a type has, by one of its objects.
    Keys(usize),
    Probe {
        place: usize,
        name: String,
        contains: bool,
    },
    Choices(u64),
}

/// What a [`Want`] brought.
#[derive(Debug)]
pub enum Learned {
    /// None: the token may not view the definitions.
    Definitions(Option<Vec<Definition>>),
    /// None: the type has no object, so there is nothing to find and nothing to learn.
    Keys(Option<BTreeSet<String>>),
    /// Whether the probe found nothing with a random word, so the filter is not ignored.
    Proven(bool),
    /// None: the token may not view the choice sets, or the set is not complete.
    Choices(Option<Vec<(String, String)>>),
}

/// What is known of one field in one type.
#[derive(Debug, PartialEq, Eq)]
pub enum Known {
    Ask(Want),
    Is(Form),
    Never(Why),
}

/// The probes of a field and type so far.
#[derive(Debug, Clone, Copy)]
enum Probed {
    /// The `__ic` form is not taken; the plain one is not tried yet.
    TryPlain,
    Contains,
    Plain,
    Nothing,
}

#[derive(Debug, Default)]
pub struct Facts {
    /// None: not asked. `Some(None)`: may not be viewed.
    definitions: Option<Option<Vec<Definition>>>,
    keys: HashMap<usize, BTreeSet<String>>,
    probes: HashMap<(usize, String), Probed>,
    choices: HashMap<u64, Option<Vec<(String, String)>>>,
    /// Related lists the token may not view.
    closed: HashSet<&'static str>,
}

/// A word no value holds, another one for each probe.
fn random_word() -> String {
    format!("zq{:016x}", RandomState::new().hash_one(0u8))
}

fn results(net: &dyn Net, account: &AccountConfig, tail: &str) -> Result<Vec<Value>, Failure> {
    let mut answer = get(net, &account.id, account.base.api(tail))?;
    match answer["results"].take() {
        Value::Array(rows) => Ok(rows),
        _ => Err(Failure::NotNetbox),
    }
}

/// All definitions of the NetBox, or with `names` only those; None when the token may not view them.
pub fn definitions(net: &dyn Net, account: &AccountConfig, names: &[String]) -> Result<Option<Vec<Definition>>, Failure> {
    let named: String = names.iter().map(|n| format!("name={n}&")).collect();
    let tail = format!("extras/custom-fields/?{named}limit={DEFINITIONS}&fields={DEFINITION_FIELDS}");
    match results(net, account, &tail) {
        Ok(rows) => Ok(Some(rows.iter().map(definition).collect())),
        Err(Failure::Forbidden) => Ok(None),
        Err(failure) => Err(failure),
    }
}

/// The values and labels of a choice set.
fn choices(net: &dyn Net, account: &AccountConfig, set: u64) -> Result<Option<Vec<(String, String)>>, Failure> {
    let tail = format!("extras/custom-field-choice-sets/?id={set}&limit=1&fields=id,extra_choices,base_choices");
    let rows = match results(net, account, &tail) {
        Ok(rows) => rows,
        Err(Failure::Forbidden) => return Ok(None),
        Err(failure) => return Err(failure),
    };
    // (a set built on one of NetBox's own lists names only what was added to it, so its labels are not all known)
    let Some(row) = rows.iter().find(|r| r["id"].as_u64() == Some(set) && r["base_choices"].is_null()) else { return Ok(None) };
    let pair = |p: &Value| Some((p[0].as_str()?.to_string(), text(&p[1])));
    Ok(row["extra_choices"].as_array().map(|all| all.iter().filter_map(pair).collect()))
}

/// Whether the filter `cf_<name>` (with `__ic` when `contains`) is taken: a random word then finds nothing.
fn proven(net: &dyn Net, account: &AccountConfig, place: usize, name: &str, contains: bool) -> Result<bool, Failure> {
    let lookup = if contains { "__ic" } else { "" };
    let tail = format!("{}/?cf_{name}{lookup}={}&limit=1&fields=id", KINDS[place].path, random_word());
    match results(net, account, &tail) {
        Ok(rows) => Ok(rows.is_empty()),
        Err(Failure::Rejected) => Ok(false),
        Err(failure) => Err(failure),
    }
}

/// One request that teaches: see [`Want`].
pub fn fetch(net: &dyn Net, account: &AccountConfig, want: &Want) -> Result<Learned, Failure> {
    Ok(match want {
        Want::Definitions => Learned::Definitions(definitions(net, account, &account.custom.names)?),
        Want::Keys(place) => {
            let rows = results(net, account, &format!("{}/?limit=1&fields=id,custom_fields", KINDS[*place].path))?;
            Learned::Keys(rows.first().map(|row| row["custom_fields"].as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect()))
        }
        Want::Probe { place, name, contains } => Learned::Proven(proven(net, account, *place, name, *contains)?),
        Want::Choices(set) => Learned::Choices(choices(net, account, *set)?),
    })
}

impl Facts {
    /// What is known of the field `name` in the type at `place`, or what to ask next.
    pub fn known(&self, place: usize, name: &str) -> Known {
        match &self.definitions {
            None => Known::Ask(Want::Definitions),
            Some(Some(all)) => match all.iter().find(|d| d.name == name) {
                Some(found) => self.defined(&KINDS[place], found),
                None => Known::Never(Why::NoField),
            },
            Some(None) => self.probed(place, name),
        }
    }

    fn defined(&self, kind: &Kind, field: &Definition) -> Known {
        if !field.types.iter().any(|t| t == kind.model) {
            return Known::Never(Why::NotOfType);
        }
        if field.logic == "disabled" {
            return Known::Never(Why::SwitchedOff);
        }
        Known::Is(match field.kind.as_str() {
            // (measured on 4.7: loose is asked as it stands and exact with `__ic`, and each then finds parts)
            "text" | "longtext" | "url" if field.logic == "loose" => Form::Plain,
            "text" | "longtext" | "url" => Form::Contains,
            "select" | "multiselect" => match self.choices.get(&field.set) {
                None if field.set > 0 => return Known::Ask(Want::Choices(field.set)),
                Some(Some(_)) => Form::Choices(field.set),
                _ => Form::Contains,
            },
            "object" | "multiobject" => match list_of(&field.related).filter(|list| !self.closed.contains(list)) {
                Some(list) => Form::Related(list),
                None => return Known::Never(Why::Related(field.related.clone())),
            },
            "integer" => Form::Number,
            _ => return Known::Never(Why::Kind),
        })
    }

    fn probed(&self, place: usize, name: &str) -> Known {
        match self.keys.get(&place) {
            None => return Known::Ask(Want::Keys(place)),
            Some(keys) if !keys.contains(name) => return Known::Never(Why::NotOfType),
            Some(_) => {}
        }
        let probe = |contains| Known::Ask(Want::Probe { place, name: name.to_string(), contains });
        match self.probes.get(&(place, name.to_string())) {
            None => probe(true),
            Some(Probed::TryPlain) => probe(false),
            Some(Probed::Contains) => Known::Is(Form::Contains),
            Some(Probed::Plain) => Known::Is(Form::Plain),
            Some(Probed::Nothing) => Known::Never(Why::NoForm),
        }
    }

    pub fn learn(&mut self, want: &Want, learned: Learned) {
        match (want, learned) {
            (Want::Definitions, Learned::Definitions(all)) => self.definitions = Some(all),
            (Want::Keys(place), Learned::Keys(Some(keys))) => drop(self.keys.insert(*place, keys)),
            (Want::Probe { place, name, contains }, Learned::Proven(proven)) => {
                let now = match (contains, proven) {
                    (true, true) => Probed::Contains,
                    (true, false) => Probed::TryPlain,
                    (false, true) => Probed::Plain,
                    (false, false) => Probed::Nothing,
                };
                self.probes.insert((*place, name.clone()), now);
            }
            (Want::Choices(set), Learned::Choices(all)) => drop(self.choices.insert(*set, all)),
            _ => {}
        }
    }

    /// The values of a choice set whose value or label holds the word.
    pub fn values_holding(&self, set: u64, word: &str) -> Vec<String> {
        let all = self.choices.get(&set).and_then(Option::as_ref).map(Vec::as_slice).unwrap_or_default();
        all.iter().filter(|(value, label)| matches(word, value) || matches(word, label)).map(|(value, _)| value.clone()).collect()
    }

    /// The label the definition of a field gives it, when the definitions are known.
    pub fn label(&self, name: &str) -> Option<&str> {
        self.definitions.as_ref()?.as_ref()?.iter().find(|d| d.name == name).map(|d| d.label.as_str())
    }

    /// Whether the definitions say that the field is a choice field.
    pub fn is_choice(&self, name: &str) -> bool {
        self.definitions.iter().flatten().flatten().any(|d| d.name == name && matches!(d.kind.as_str(), "select" | "multiselect"))
    }

    /// Whether the definitions say that the field holds JSON, which no card shows.
    pub fn is_json(&self, name: &str) -> bool {
        self.definitions.iter().flatten().flatten().any(|d| d.name == name && d.kind == "json")
    }

    /// The token may not look into this list.
    pub fn close_list(&mut self, list: &'static str) {
        self.closed.insert(list);
    }

    /// An answer did not hold the word: what was taken to be known of this field and type is learned anew.
    pub fn forget(&mut self, place: usize, name: &str) {
        self.definitions = None;
        self.keys.remove(&place);
        self.probes.remove(&(place, name.to_string()));
    }

    pub fn forget_all(&mut self) {
        *self = Facts::default();
    }
}
