//! The value of a property when its type changes (EDIT-182, #809): converted where that loses nothing, else left
//! as written. Pure text, no UI.

use super::types::{is_date, is_datetime, is_number, PropType};
use super::write::Value;

/// What a change of type does to the value of the property.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// the value is as the new type has it, or there is none: nothing is written
    Keep,
    /// the value, written as the new type has it
    To(Value),
    /// the value does not read as the new type: it stays as written, and this is why (a short note for the row)
    Left(&'static str),
}

/// The value `values` (`plain`: written as one plain string, not as a list) of a property made a property of type `to`:
/// * a list of one item or a single value is the same value in another form;
/// * text that reads as a number becomes a number, `yes` and `true` (`no` and `false`) a checkbox, an ISO date a date, an
///   ISO date with a time a date and time (the forms of EDIT-178, case of the words ignored for the checkbox);
/// * a single value becomes a list of one item, and a list of one item becomes text;
/// * anything else (a list of several items as text or a number, a word as a date, a date as a date and time) is left.
pub fn convert(values: &[String], plain: bool, to: PropType) -> Conversion {
    if values.is_empty() {
        return Conversion::Keep;
    }
    if to == PropType::List {
        return match values {
            _ if !plain => Conversion::Keep,
            [one] if !one.trim().is_empty() => Conversion::To(Value::List(vec![one.trim().to_string()])),
            _ => Conversion::Keep,
        };
    }
    let [one] = values else { return Conversion::Left("a list of several items stays a list") };
    let one = one.trim();
    match to {
        PropType::Text if plain => Conversion::Keep,
        PropType::Text => Conversion::To(Value::Text(one.to_string())),
        PropType::Number if is_number(one) => Conversion::To(Value::Number(one.to_string())),
        PropType::Number => Conversion::Left("kept as written: it is not a number"),
        PropType::Checkbox => match one.to_lowercase().as_str() {
            "true" | "yes" => Conversion::To(Value::Checkbox(true)),
            "false" | "no" => Conversion::To(Value::Checkbox(false)),
            _ => Conversion::Left("kept as written: it is not yes, no, true or false"),
        },
        PropType::Date if is_date(one) => Conversion::To(Value::Date(one.to_string())),
        PropType::Date => Conversion::Left("kept as written: it is not a date like 2026-11-12"),
        PropType::DateTime if is_datetime(one) => Conversion::To(Value::DateTime(one.to_string())),
        PropType::DateTime => Conversion::Left("kept as written: it is not a date and time like 2026-11-12T14:30"),
        PropType::List => Conversion::Keep,
    }
}
