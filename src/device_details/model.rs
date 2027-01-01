//! The values, fields, limits and refusals of device details. See the module above.

use super::ObjectUrl;

/// Largest device file, and largest file of own fields, that is read or written.
pub const MAX_FILE_BYTES: usize = 64 << 10;
/// Most devices of a vault.
pub const MAX_DEVICES: usize = 20_000;
/// Most characters of a note, a description or a long own field.
pub const MAX_LONG_TEXT: usize = 16_000;
/// Most entries of a list value.
pub const MAX_LIST: usize = 256;
/// Most ports of one device.
pub const MAX_PORTS: usize = 512;
/// Most own fields of a vault, and most own values of a device.
pub const MAX_OWN_FIELDS: usize = 200;
/// Most choices of an own field.
pub const MAX_CHOICES: usize = 1_000;
/// Most conflict copies of one device that are looked at.
pub const MAX_COPIES: usize = 16;

/// The values of `status` in the vault (an inventory has its own).
pub const STATUS: [&str; 4] = ["planned", "active", "offline", "decommissioned"];
/// The values of the VLAN `mode` of a port.
pub const VLAN_MODES: [&str; 3] = ["access", "tagged", "tagged-all"];

/// An id of a port or a slot of a shape.
pub(super) fn is_part_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// An id of an own field, and of a port of an inventory's object (then at most 64).
pub(super) fn is_open_id(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A port of a shape: `hdmi-1`, or `in2/hdmi-1` on a board.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct PortKey {
    pub slot: Option<String>,
    pub port: String,
}

impl PortKey {
    pub fn parse(s: &str) -> Option<Self> {
        let (slot, port) = match s.split_once('/') {
            Some((slot, port)) => (Some(slot), port),
            None => (None, s),
        };
        let key = PortKey { slot: slot.map(str::to_string), port: port.to_string() };
        key.is_valid().then_some(key)
    }

    pub(super) fn is_valid(&self) -> bool {
        is_part_id(&self.port) && self.slot.as_deref().is_none_or(is_part_id)
    }

    pub(super) fn text(&self) -> String {
        match &self.slot {
            Some(slot) => format!("{slot}/{}", self.port),
            None => self.port.clone(),
        }
    }
}

/// Which port a value belongs to: one of the drawn shape, or one that only an inventory's object has (by its id there).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum PortRef {
    Shape(PortKey),
    Object(String),
}

impl PortRef {
    /// A port of an inventory's object: 1 to 64 of `A-Z a-z 0-9 - _`.
    pub fn object(id: &str) -> Option<Self> {
        is_open_id(id, 64).then(|| PortRef::Object(id.to_string()))
    }
}

/// The name of a field: `name`, `primary_address4`, or `custom:<id>` for an own field. An unknown well-formed name is a name; the vault's file
/// refuses what it has no place for.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct FieldId(String);

impl FieldId {
    pub fn parse(s: &str) -> Option<Self> {
        let ok = match s.strip_prefix("custom:") {
            Some(id) => is_open_id(id, 100),
            None => s.starts_with(|c: char| c.is_ascii_lowercase()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
        };
        (ok && s.len() <= 100).then(|| FieldId(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The id of the own field this names.
    pub fn custom(&self) -> Option<&str> {
        self.0.strip_prefix("custom:")
    }
}

/// One value of one device.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct At {
    pub port: Option<PortRef>,
    pub field: FieldId,
}

/// One entry of a list value.
#[derive(Clone, Debug)]
pub enum Item {
    Text(String),
    Ref { kind: String, id: String, label: String },
}

/// A value. Numbers, yes/no and dates are text. It has no `==`: compare with [`same`], which knows the sort.
#[derive(Clone, Debug)]
pub enum Value {
    Text(String),
    Ref { kind: String, id: String, label: String },
    List(Vec<Item>),
}

/// The sort of a field.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Text,
    LongText,
    Integer,
    Decimal,
    YesNo,
    Date,
    DateTime,
    Url,
    Choice,
    Choices,
    Tags,
    Addresses,
    Mac,
    VlanMode,
    Vlan,
    Vlans,
    Reference,
    /// shown, never written
    Other,
}

impl Sort {
    /// Is the order of a list of this sort without meaning?
    fn unordered(self) -> bool {
        matches!(self, Sort::Tags | Sort::Vlans | Sort::Addresses)
    }
}

/// What two entries are compared by: a text by itself, a reference by kind and id, never by its label.
fn item_key(item: &Item) -> (u8, &str, &str) {
    match item {
        Item::Text(t) => (0, t, ""),
        Item::Ref { kind, id, .. } => (1, kind, id),
    }
}

/// Are these the same value of a field of the sort `sort`?
pub fn same(sort: Sort, a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Text(a), Value::Text(b)) => a == b,
        (Value::Ref { kind: k, id: i, .. }, Value::Ref { kind, id, .. }) => k == kind && i == id,
        (Value::List(a), Value::List(b)) => {
            let mut a: Vec<_> = a.iter().map(item_key).collect();
            let mut b: Vec<_> = b.iter().map(item_key).collect();
            if sort.unordered() {
                a.sort_unstable();
                b.sort_unstable();
            }
            a == b
        }
        _ => false,
    }
}

/// [`same`] where `None` is an empty field.
pub fn same_opt(sort: Sort, a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(sort, a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Set a value only if it is still `old`. `None` is an empty field.
#[derive(Clone, Debug)]
pub struct Change {
    pub at: At,
    pub old: Option<Value>,
    pub new: Option<Value>,
}

/// A change that was not made because the value is neither what was read nor what is wanted.
#[derive(Clone, Debug)]
pub struct Conflict {
    pub change: Change,
    pub now: Option<Value>,
}

/// One choice of a field: what is stored and what is shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// What a view needs to know about one field of one home.
#[derive(Clone, Debug)]
pub struct FieldSpec {
    pub id: FieldId,
    /// `None`: the program's own word for the field
    pub label: Option<String>,
    pub sort: Sort,
    pub choices: Vec<Choice>,
    /// the home has more choices than it gave
    pub choices_left_out: bool,
    /// the kind of thing a reference, VLAN, tag or address refers to
    pub refers: Option<String>,
    /// a value that is not among the choices may be typed
    pub may_be_new: bool,
    pub port: bool,
    pub editable: bool,
    pub required: bool,
    pub unique: bool,
}

/// A field the person defined, kept in `.shale/device-fields.toml`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OwnField {
    pub id: String,
    pub label: String,
    pub sort: Sort,
    pub choices: Vec<String>,
    pub unique: bool,
}

/// Why a file cannot be used. It is shown and never written.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Broken {
    TooBig,
    NotText,
    Syntax {
        line: usize,
    },
    Newer {
        format: i64,
    },
    /// a link, a folder
    NotAFile,
    Unreadable(std::io::ErrorKind),
}

/// Why something was not done. The window makes the sentences.
#[derive(Debug)]
pub enum Refusal {
    Broken(Broken),
    /// nothing was written: another value is there
    Changed(Vec<Conflict>),
    Gone,
    Exists,
    Full,
    Busy,
    TooBig,
    NotPlain(At),
    BadField(At),
    Io(std::io::ErrorKind),
}

/// The fields the vault's file has a place for, in the order they are written: of the device and of a port.
pub(super) const DEVICE_FIELDS: [(&str, Sort); 20] = [
    ("name", Sort::Text),
    ("status", Sort::Choice),
    ("role", Sort::Text),
    ("site", Sort::Text),
    ("building", Sort::Text),
    ("floor", Sort::Text),
    ("room", Sort::Text),
    ("rack", Sort::Text),
    ("position", Sort::Text),
    ("serial", Sort::Text),
    ("asset_tag", Sort::Text),
    ("tags", Sort::Tags),
    ("description", Sort::LongText),
    ("note", Sort::LongText),
    ("primary_address4", Sort::Text),
    ("primary_address6", Sort::Text),
    ("shape", Sort::Text),
    ("article", Sort::Text),
    ("origin", Sort::Text),
    ("moved_to", Sort::Url),
];
pub(super) const PORT_FIELDS: [(&str, Sort); 7] =
    [("label", Sort::Text), ("description", Sort::LongText), ("mac", Sort::Mac), ("addresses", Sort::Addresses), ("mode", Sort::VlanMode), ("untagged_vlan", Sort::Vlan), ("tagged_vlans", Sort::Vlans)];

/// The description of the vault's fields: its own ones first, then the person's.
pub fn vault_specs(own: &[OwnField]) -> Vec<FieldSpec> {
    let spec = |id: &str, sort: Sort, port: bool| FieldSpec {
        id: FieldId(id.to_string()),
        label: None,
        sort,
        choices: fixed_choices(id),
        choices_left_out: false,
        refers: None,
        may_be_new: !matches!(sort, Sort::Choice | Sort::VlanMode),
        port,
        editable: id != "moved_to",
        required: false,
        unique: matches!(id, "serial" | "asset_tag"),
    };
    let device = DEVICE_FIELDS.iter().map(|(id, sort)| spec(id, *sort, false));
    let ports = PORT_FIELDS.iter().map(|(id, sort)| spec(id, *sort, true));
    let owned = own.iter().map(|f| FieldSpec {
        label: Some(f.label.clone()),
        choices: f.choices.iter().map(|c| Choice { value: c.clone(), label: c.clone() }).collect(),
        may_be_new: !matches!(f.sort, Sort::Choice | Sort::Choices),
        unique: f.unique,
        ..spec(&format!("custom:{}", f.id), f.sort, false)
    });
    device.chain(ports).chain(owned).collect()
}

fn fixed_choices(id: &str) -> Vec<Choice> {
    let values: &[&str] = match id {
        "status" => &STATUS,
        "mode" => &VLAN_MODES,
        _ => &[],
    };
    values.iter().map(|v| Choice { value: v.to_string(), label: v.to_string() }).collect()
}

/// Does a value look like it cannot be what the field holds? It only marks, it never refuses.
pub fn looks_wrong(sort: Sort, v: &Value) -> bool {
    match v {
        Value::Text(t) => !t.is_empty() && !fits(sort, t),
        Value::List(items) => items.iter().any(|i| matches!(i, Item::Text(t) if !fits(sort, t))),
        Value::Ref { .. } => false,
    }
}

fn fits(sort: Sort, t: &str) -> bool {
    match sort {
        Sort::Integer => t.parse::<i64>().is_ok(),
        Sort::Decimal => t.parse::<f64>().is_ok_and(f64::is_finite),
        Sort::YesNo => matches!(t, "true" | "false"),
        Sort::Addresses => is_address(t),
        Sort::Mac => is_mac(t),
        Sort::VlanMode => VLAN_MODES.contains(&t),
        Sort::Vlan | Sort::Vlans => t.parse::<u16>().is_ok_and(|n| (1..=4094).contains(&n)),
        Sort::Date => is_date(t),
        Sort::DateTime => t.split_once(['T', ' ']).is_some_and(|(d, rest)| is_date(d) && !rest.is_empty()),
        Sort::Url => ObjectUrl::parse(t).is_some(),
        _ => true,
    }
}

/// An IPv4 or IPv6 address, with or without the length of its network.
fn is_address(t: &str) -> bool {
    let (address, length) = t.split_once('/').map_or((t, None), |(a, l)| (a, Some(l)));
    let Ok(address) = address.parse::<std::net::IpAddr>() else { return false };
    let max = if address.is_ipv4() { 32 } else { 128 };
    length.is_none_or(|l| l.parse::<u8>().is_ok_and(|n| n <= max))
}

/// Six pairs of hex digits, with `:` or `-` between them.
fn is_mac(t: &str) -> bool {
    let parts: Vec<&str> = t.split([':', '-']).collect();
    parts.len() == 6 && parts.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `YYYY-MM-DD` with a month and a day that can be.
fn is_date(t: &str) -> bool {
    let parts: Vec<&str> = t.split('-').collect();
    let number = |p: &str, len: usize| (p.len() == len && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse::<u32>().ok()).flatten();
    parts.len() == 3 && number(parts[0], 4).is_some() && number(parts[1], 2).is_some_and(|m| (1..=12).contains(&m)) && number(parts[2], 2).is_some_and(|d| (1..=31).contains(&d))
}
