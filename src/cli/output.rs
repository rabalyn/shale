//! The JSON documents of `--json` (CLI-007): what a command printed as text, as one document.

use crate::actions::{Failure, Outcome};
use serde_json::{json, Value};

/// `{"result":{"action","dryRun","outcome","warnings","failed"}}`
pub fn result_doc(action: &str, dry_run: bool, outcome: &Outcome) -> Value {
    json!({ "result": { "action": action, "dryRun": dry_run, "outcome": outcome.data, "warnings": outcome.warnings, "failed": outcome.failed } })
}

/// `{"error":{"code","message","data":{"kind","exit"}}}`; the code is in the range JSON-RPC keeps for
/// the server's own errors, so the same document is a valid reply over the socket (CLI-016).
pub fn error_doc(failure: &Failure) -> Value {
    let exit = failure.exit.code();
    json!({ "error": { "code": -32000 - i64::from(exit), "message": failure.message, "data": { "kind": failure.exit.kind(), "exit": exit } } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::exit::Exit;

    // spec: CLI-007
    #[test]
    fn cli_007_a_result_is_one_document_with_the_action_the_outcome_and_the_warnings() {
        let o = Outcome { warnings: vec!["w".into()], failed: vec!["f".into()], ..Outcome::new("text", json!({ "n": 1 })) };
        assert_eq!(result_doc("export.site", true, &o), json!({ "result": { "action": "export.site", "dryRun": true, "outcome": { "n": 1 }, "warnings": ["w"], "failed": ["f"] } }));
    }

    // spec: CLI-007
    #[test]
    fn cli_007_an_error_names_its_kind_and_exit_code() {
        let doc = error_doc(&Failure::new(Exit::Refused, "no"));
        assert_eq!(doc, json!({ "error": { "code": -32007, "message": "no", "data": { "kind": "refused", "exit": 7 } } }));
        assert_eq!(error_doc(&Failure::failed("x"))["error"]["data"], json!({ "kind": "failed", "exit": 1 }));
    }
}
