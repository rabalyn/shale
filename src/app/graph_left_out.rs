//! The window's side of the notes the graphs leave out (LINK-030) and of the layout they use (LINK-031): both are in the vault's
//! settings (`graph_left_out`, `graph_layout`).

use super::{graph_click, Action};
use crate::graph::{left_out, GraphClick};
use crate::vault_state::VaultData;

/// What the graph asked for: a note to open or create becomes an action, a change of the list of the notes left out is made in the
/// vault's settings, which are saved when `persist` is on. Returns whether the list changed.
pub(crate) fn graph_event(vdata: &mut VaultData, persist: bool, actions: &mut Vec<Action>, click: GraphClick) -> bool {
    let list = &mut vdata.settings.graph_left_out;
    let changed = match &click {
        GraphClick::LeaveOut(key) => left_out::leave_out(list, key),
        GraphClick::BringBack(key) => left_out::bring_back(list, key),
        GraphClick::BringAllBack => !std::mem::take(list).is_empty(),
        // the layout of the graphs is the vault's too (LINK-031)
        GraphClick::Layout(layout) => std::mem::replace(&mut vdata.settings.graph_layout, layout.name().to_string()) != layout.name(),
        GraphClick::Filter(filter) => std::mem::replace(&mut vdata.settings.graph_filter, filter.clone().clamped()) != filter.clone().clamped(),
        GraphClick::Open(_) | GraphClick::Create(_) => {
            graph_click(actions, click);
            return false;
        }
    };
    if changed && persist {
        if let Err(e) = vdata.save() {
            tracing::warn!("the notes left out of the graph could not be saved: {e}");
        }
    }
    changed
}
