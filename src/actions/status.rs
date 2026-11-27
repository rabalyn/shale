//! `status` (CLI-026): what the running Shale says of itself over the socket (CLI-016): its version, the vault it
//! has open and what it is busy with; or that none runs.

use super::{Ctx, Failure, Outcome};
use crate::cli::parse::InstanceMode;
use crate::instance;
use serde_json::json;

pub fn status(ctx: &Ctx) -> Result<Outcome, Failure> {
    let none = || Outcome::new("No Shale is running.", json!({ "running": false }));
    // `never` does not ask the window; `require` found one before the command ran (CLI-011)
    if ctx.global.instance == InstanceMode::Never {
        return Ok(none());
    }
    let Ok(running) = instance::hello(&ctx.env.data_dir) else { return Ok(none()) };
    let tasks = instance::tasks(&ctx.env.data_dir).unwrap_or_default();
    let mut text = format!("Shale {} is running (protocol {}).\n", running.version, running.protocol);
    match &running.vault {
        Some(v) => text.push_str(&format!("Vault: {}\n", v.display())),
        None => text.push_str("No vault is open.\n"),
    }
    if tasks.is_empty() {
        text.push_str("Nothing is busy.");
    } else {
        text.push_str(&format!("Busy with {}:", if tasks.len() == 1 { "1 task".to_string() } else { format!("{} tasks", tasks.len()) }));
        for t in &tasks {
            text.push_str(&format!("\n  {} (for {} s{})", t.label, t.seconds, if t.cancellable { ", can be cancelled" } else { "" }));
        }
    }
    let rows: Vec<_> = tasks.iter().map(|t| json!({ "id": t.id, "label": t.label, "seconds": t.seconds, "cancellable": t.cancellable })).collect();
    Ok(Outcome::new(text, json!({ "running": true, "version": running.version, "protocol": running.protocol, "vault": running.vault, "tasks": rows })))
}
