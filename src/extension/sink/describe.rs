//! The description lines of a sink (EXT-150): the helper's `sink/describe`, answered from the settings alone, drawn by the host under the sink's
//! fields. The helper is started as for the check of the connection (same sandbox, no folder to write, EXT-136), but it gets **no network**: the
//! host refuses `http/request` (the connection service is not given, EXT-062), and no plan, so a helper that wants more than the settings gets the
//! "does not offer this service" answer. The lines are cut and made plain by [`SinkDescribed::cleaned`]; the host never interprets them.

use super::run::{host_for, started, vault_name, TICK};
use crate::busy::Cancel;
use crate::extension::host::Host;
use crate::extension::launch::Launcher;
use crate::extension::net::NetService;
use crate::extension::services::Dispatch;
use serde_json::{json, Map, Value};
use shale_source_protocol::{DescribeSample, SinkDecl, SinkDescribe, SinkDescribed, SINK_DESCRIBE};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the helper has to answer before the lines are dropped; a generous guard against a hang, not a rule (DEV-130).
const HANG_GUARD: Duration = Duration::from_secs(120);

/// The helper's `sink/describe` for the settings `values` and the `sample` note: at most 3 plain lines, or why there are none.
pub fn describe(launcher: Box<dyn Launcher>, addon: &str, decl: &SinkDecl, values: &Map<String, Value>, vault: &Path, sample: Option<DescribeSample>, cancel: &Cancel) -> Result<Vec<String>, String> {
    let mut config = host_for(addon, Arc::new(Dispatch::new()), Arc::new(NetService::new()));
    // no network while describing: without the connection service `http/request` is refused (EXT-062)
    config.net = None;
    let host = Host::new(config, launcher).map_err(|e| format!("the add-on could not be started ({e})"))?;
    started(&host, cancel)?;
    let params = SinkDescribe { sink: decl.id.clone(), vault_name: vault_name(vault), settings: super::net::settings_for_helper(addon, decl, values), sample };
    let pending = host.request(SINK_DESCRIBE, json!(params));
    let begun = Instant::now();
    loop {
        match pending.wait(TICK) {
            Some(Ok(v)) => return serde_json::from_value::<SinkDescribed>(v).map(SinkDescribed::cleaned).map_err(|e| format!("the add-on's answer is not one: {e}")),
            Some(Err(e)) => return Err(e.message),
            None if cancel.is_cancelled() => return Err("cancelled".into()),
            None if begun.elapsed() > HANG_GUARD => return Err("the add-on did not answer in time".into()),
            None => {}
        }
    }
}
