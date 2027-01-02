//! The table of the steps between states (EXT-586). Who may take a step is checked by [`super::Sender`].

use super::model::State;

pub(super) fn allowed(from: &State, to: &State) -> bool {
    use State::{Different, Done, NotKnown, Refused, Sending, Waiting};
    matches!(
        (from, to),
        (Waiting, Sending)
            | (Sending, Done | Waiting | Refused { .. } | Different { .. } | NotKnown { seen_there: false })
            | (NotKnown { .. }, Done | Different { .. } | Waiting)
            | (NotKnown { seen_there: false }, NotKnown { seen_there: true })
            | (Refused { .. } | Different { .. }, Waiting)
    )
}
