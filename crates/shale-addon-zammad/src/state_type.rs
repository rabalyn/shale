//! The type of a ticket's state (ZAM-059, #1067): `zammad-state-type` is `open`, `pending` or `closed`, because the note's `state` holds
//! only a name that a Zammad admin can change. A run reads `GET /api/v1/ticket_states` once and maps the ticket's `state_id` through the
//! state's `state_type_id`. What the server sends is hostile input: a list that is no list, an entry without the numbers and a list
//! longer than [`MAX_STATES`] give no key, never a panic.

use crate::client::{Client, Ticket};
use serde_json::Value;
use shale_addon_sdk::host::Host;
use std::collections::HashMap;

/// The most states read from the list (a Zammad has about a dozen).
pub const MAX_STATES: usize = 1_000;

/// The value of `zammad-state-type` for Zammad's `state_type_id`: 1 new and 2 open are `open`, 3 pending reminder and 4 pending action
/// are `pending`, 5 closed and 6 merged are `closed`; another type is no type (ZAM-059).
pub fn type_name(state_type_id: u64) -> Option<&'static str> {
    match state_type_id {
        1 | 2 => Some("open"),
        3 | 4 => Some("pending"),
        5 | 6 => Some("closed"),
        _ => None,
    }
}

/// The states of a server as far as their type is known: the type of each state id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StateTypes {
    by_state: HashMap<u64, &'static str>,
}

impl StateTypes {
    /// The types in the answer of `ticket_states`; none when it is no list or names no state of a known type (an answer that says
    /// nothing is no answer, so the note keeps its value).
    pub fn parse(answer: &Value) -> Option<StateTypes> {
        let list = answer.as_array()?;
        let by_state: HashMap<u64, &'static str> = list.iter().take(MAX_STATES).filter_map(|s| Some((s["id"].as_u64()?, type_name(s["state_type_id"].as_u64()?)?))).collect();
        (!by_state.is_empty()).then_some(StateTypes { by_state })
    }

    /// Reads the list of the server; a list that cannot be read (403, 500, no JSON, no states) is none and the run goes on without the key.
    pub fn read(client: &Client, host: &mut dyn Host) -> Option<StateTypes> {
        client.ticket_states(host).ok().and_then(|answer| StateTypes::parse(&answer))
    }

    /// The type of a ticket's state; none when the ticket has no state id, the state is not in the list or its type is not known.
    pub fn of(&self, ticket: &Ticket) -> Option<&'static str> {
        self.by_state.get(&ticket.raw["state_id"].as_u64()?).copied()
    }
}

#[cfg(test)]
#[path = "state_type_tests.rs"]
mod tests;
