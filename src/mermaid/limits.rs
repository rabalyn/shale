//! The limits of a diagram (MERM-018), counted after the parse and before the layout: the layout time grows with the
//! number of edges and the crate cannot cancel it, so a diagram over a limit is the code block (MERM-003) and never
//! reaches the layout helper. The 2 s kill of the helper (MERM-019) is the second line of defence.

use mermaid_rs_renderer::{DiagramKind, Graph};

/// The longest block text that is parsed at all, in bytes.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Flowchart, state, class and ER: nodes and edges.
pub const MAX_GRAPH_NODES: usize = 200;
pub const MAX_GRAPH_EDGES: usize = 120;
/// Sequence: participants and messages.
pub const MAX_PARTICIPANTS: usize = 60;
pub const MAX_MESSAGES: usize = 1000;
/// Pie: slices.
pub const MAX_SLICES: usize = 200;

/// Whether the text is small enough to be parsed (`Err` says why not).
pub fn check_text(text: &str) -> Result<(), String> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(format!("the diagram text is {} KiB; Shale draws up to {} KiB", text.len().div_ceil(1024), MAX_TEXT_BYTES / 1024));
    }
    Ok(())
}

fn over(what: &str, have: usize, limit: usize) -> Result<(), String> {
    if have > limit {
        return Err(format!("the diagram has {have} {what}; Shale draws up to {limit}"));
    }
    Ok(())
}

/// Whether the parsed diagram is of the scope (MERM-002) and within its limits (`Err` says why not).
pub fn check(graph: &Graph) -> Result<(), String> {
    match graph.kind {
        DiagramKind::Flowchart | DiagramKind::State | DiagramKind::Class | DiagramKind::Er => {
            over("nodes", graph.nodes.len(), MAX_GRAPH_NODES)?;
            over("edges", graph.edges.len(), MAX_GRAPH_EDGES)
        }
        DiagramKind::Sequence => {
            over("participants", graph.sequence_participants.len().max(graph.nodes.len()), MAX_PARTICIPANTS)?;
            over("messages", graph.edges.len(), MAX_MESSAGES)
        }
        DiagramKind::Pie => over("slices", graph.pie_slices.len(), MAX_SLICES),
        _ => Err("Shale does not draw this kind of diagram yet".to_string()),
    }
}

/// Whether the parsed diagram has nothing to draw: no nodes, no edges and no slices is a failure (MERM-019).
pub fn is_empty(graph: &Graph) -> bool {
    graph.nodes.is_empty() && graph.edges.is_empty() && graph.pie_slices.is_empty() && graph.sequence_participants.is_empty()
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
