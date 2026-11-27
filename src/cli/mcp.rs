//! `shale mcp` (CLI-028, CLI-029, ADR-0050): the tools of Shale for an AI tool, over stdin and stdout. The tools are the
//! commands of the table (`table.rs`), so `tools/list` is read from it; `tools/call` is the command that was typed as a
//! request would carry it (`actions/remote.rs`). Written by hand with `serde_json`, no SDK, and no HTTP.
//!
//! A call goes to the running Shale when there is one, which asks the person in its window before a destructive tool
//! runs (an AI tool can fake a confirmation in the chat, and note text can steer it). Without a window a tool that only
//! reads runs here, and a destructive one or one that only the app can do is refused.

use super::exit::Exit;
use super::table::{self, Arg, Command, Opt, Tool};
use crate::actions::remote::Request;
use crate::actions::{self, Ctx, Env, Failure, Outcome};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;

/// The versions of the protocol that are answered as asked, the newest first: a client of another one is answered with the newest.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What only the app does, even in a tool that is offered (CLI-029): `(action, option)`. It is not in the schema, and asking
/// for it is refused (exit 7).
const APP_ONLY: &[(&str, &str)] = &[("vault.check", "fix")];

/// The tool of this name (the id of the command, `export.site`).
pub fn tool_named(name: &str) -> Option<&'static Command> {
    table::COMMANDS.iter().find(|c| c.id == name && c.tool != Tool::No)
}

/// The tools: every command of the table that is one, as `tools/list` has them.
pub fn tools() -> Vec<Value> {
    table::COMMANDS.iter().filter(|c| c.tool != Tool::No).map(describe).collect()
}

fn type_of(help: &str, many: bool) -> Value {
    if many {
        json!({ "type": "array", "items": { "type": "string" }, "description": help })
    } else {
        json!({ "type": "string", "description": help })
    }
}

fn describe(c: &Command) -> Value {
    let mut properties = serde_json::Map::new();
    let mut required = Vec::new();
    for Arg { name, required: needed, many } in c.args {
        properties.insert((*name).to_string(), type_of(&format!("the {name} of `shale {}`", c.words.join(" ")), *many));
        if *needed {
            required.push(json!(name));
        }
    }
    for Opt { long, value, help, required: needed, .. } in c.options.iter().filter(|o| !is_app_only(c.id, o.long)) {
        // an option that takes a value may be given more than once: a list
        let schema = match value {
            Some(_) => json!({ "anyOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }], "description": help }),
            None => json!({ "type": "boolean", "description": help }),
        };
        properties.insert((*long).to_string(), schema);
        if *needed {
            required.push(json!(long));
        }
    }
    properties.insert("vault".into(), json!({ "type": "string", "description": "the vault folder to act on (default: the vault of the running Shale)" }));
    if c.dry_run {
        properties.insert("dryRun".into(), json!({ "type": "boolean", "description": "say what would be done and change nothing" }));
    }
    let ask = if c.tool == Tool::Confirm { " The Shale window asks the person before it runs, so Shale has to be running." } else { "" };
    json!({
        "name": c.id,
        "title": format!("shale {}", c.words.join(" ")),
        "description": format!("{}{ask}", c.help),
        "inputSchema": { "type": "object", "properties": properties, "required": required },
        "annotations": { "readOnlyHint": c.tool == Tool::Read, "destructiveHint": c.tool == Tool::Confirm, "idempotentHint": false, "openWorldHint": false },
    })
}

fn is_app_only(id: &str, option: &str) -> bool {
    APP_ONLY.contains(&(id, option))
}

/// The command that the arguments of a `tools/call` make, as the window or this process runs it.
pub fn request_of(c: &Command, arguments: Option<&Value>, cwd: PathBuf) -> Result<Request, Failure> {
    let empty = serde_json::Map::new();
    let given = match arguments {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(m)) => m,
        Some(_) => return Err(Failure::usage("the arguments must be an object")),
    };
    let known = |key: &str| c.args.iter().any(|a| a.name == key) || c.options.iter().any(|o| o.long == key) || key == "vault" || (key == "dryRun" && c.dry_run);
    if let Some(key) = given.keys().find(|k| !known(k)) {
        return Err(Failure::usage(format!("{} has no argument {key:?}", c.id)));
    }
    let strings = |key: &str, v: &Value| -> Result<Vec<String>, Failure> {
        match v {
            Value::String(s) => Ok(vec![s.clone()]),
            Value::Array(a) => a.iter().map(|s| s.as_str().map(str::to_string).ok_or_else(|| Failure::usage(format!("{key} must be text or a list of text")))).collect(),
            _ => Err(Failure::usage(format!("{key} must be text or a list of text"))),
        }
    };
    let mut args = Vec::new();
    for a in c.args {
        match given.get(a.name) {
            Some(v) => args.extend(strings(a.name, v)?),
            None if a.required => return Err(Failure::usage(format!("{} needs {}", c.id, a.name))),
            None => {}
        }
    }
    let mut opts = Vec::new();
    for o in c.options {
        let Some(v) = given.get(o.long) else {
            if o.required {
                return Err(Failure::usage(format!("{} needs {}", c.id, o.long)));
            }
            continue;
        };
        if is_app_only(c.id, o.long) && v != &Value::Bool(false) {
            return Err(Failure::new(Exit::Refused, format!("{} --{} is done in the Shale app only (Settings → Vault → Rename all)", c.id, o.long)));
        }
        match (o.value, v) {
            (None, Value::Bool(true)) => opts.push((o.long.to_string(), None)),
            (None, Value::Bool(false)) => {}
            (None, _) => return Err(Failure::usage(format!("{} is a flag: true or false", o.long))),
            (Some(_), v) => opts.extend(strings(o.long, v)?.into_iter().map(|s| (o.long.to_string(), Some(s)))),
        }
    }
    let vault = match given.get("vault") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(PathBuf::from(s)),
        Some(_) => return Err(Failure::usage("vault must be a folder")),
    };
    let dry_run = given.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
    Ok(Request { id: c.id.to_string(), args, opts, vault, dry_run, wait: false, cwd, mcp: true })
}

/// Run the tool: in the running Shale, which asks the person first for a destructive one; without it a tool that only reads
/// runs here, and the others are refused (CLI-029).
pub fn call_tool(env: &Env, c: &Command, request: &Request) -> Result<Outcome, Failure> {
    let running = crate::instance::hello(&env.data_dir).ok().filter(|r| r.protocol == crate::instance::PROTOCOL);
    if running.is_some() && c.placement != table::Placement::Local {
        return match crate::instance::run_action(&env.data_dir, request, &mut |_| {}) {
            Ok(done) => done,
            Err(e) => Err(Failure::new(
                Exit::NoInstance,
                format!(
                    "the running Shale could not run the tool: {}",
                    match e {
                        crate::instance::CallError::NotRunning => "it ended".to_string(),
                        crate::instance::CallError::Failed(why) => why,
                    }
                ),
            )),
        };
    }
    if c.tool == Tool::Confirm {
        return Err(Failure::new(Exit::Refused, format!("{} changes things, so the Shale window has to ask the person first, and no Shale window is running. Start Shale and try again.", c.id)));
    }
    let mut inv = request.invocation().map_err(Failure::usage)?;
    if c.placement == table::Placement::Local {
        // `status` asks the socket itself
        inv.global.instance = super::parse::InstanceMode::Auto;
    }
    let ctx = Ctx { env, global: &inv.global, say: &|_| {}, cancel: Default::default(), window: None };
    actions::run(&inv, &ctx)
}

/// What a tool call gives back (`tools/call`): the text of the command, and its outcome as data; a failure is a result with
/// `isError`, as the protocol has it, so that the AI tool reads the reason.
pub fn tool_result(done: Result<Outcome, Failure>) -> Value {
    match done {
        Ok(o) => {
            let mut text = o.text.clone();
            for w in &o.warnings {
                text.push_str(&format!("\nwarning: {w}"));
            }
            json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": { "exit": o.exit().code(), "outcome": o.data, "warnings": o.warnings, "failed": o.failed },
                "isError": false,
            })
        }
        Err(f) => json!({ "content": [{ "type": "text", "text": f.message }], "structuredContent": { "exit": f.exit.code(), "kind": f.exit.kind() }, "isError": true }),
    }
}

fn answer(id: &Value, result: Result<Value, (i64, String)>) -> Value {
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
    }
}

/// The answer to one line, `None` for a notification. The stateless calls (`tools/list`, `tools/call`) work without a
/// handshake; `initialize` and `notifications/initialized` are answered for the clients that start with them.
pub fn handle(line: &str, env: &Env) -> Option<Value> {
    let Ok(message) = serde_json::from_str::<Value>(line) else { return Some(answer(&Value::Null, Err((-32700, "the line is not JSON".into())))) };
    let id = message.get("id").cloned();
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // an answer of the client to something, or no message at all
        return if message.is_object() { None } else { Some(answer(&Value::Null, Err((-32600, "only single requests are understood".into())))) };
    };
    let params = message.get("params");
    let result = match method {
        "initialize" => {
            let asked = params.and_then(|p| p.get("protocolVersion")).and_then(Value::as_str);
            let version = VERSIONS.iter().find(|v| Some(**v) == asked).unwrap_or(&VERSIONS[0]);
            Ok(json!({ "protocolVersion": version, "capabilities": { "tools": { "listChanged": false } }, "serverInfo": { "name": "shale", "version": crate::update::CURRENT } }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => call(params, env),
        m if m.starts_with("notifications/") => return None,
        _ => Err((-32601, format!("{method} is not a method of this server"))),
    };
    id.map(|id| answer(&id, result))
}

fn call(params: Option<&Value>, env: &Env) -> Result<Value, (i64, String)> {
    let name = params.and_then(|p| p.get("name")).and_then(Value::as_str).ok_or((-32602, "name must be the name of a tool".to_string()))?;
    let c = tool_named(name).ok_or_else(|| (-32602, format!("{name} is not a tool of Shale")))?;
    let done = request_of(c, params.and_then(|p| p.get("arguments")), env.cwd.clone()).and_then(|request| call_tool(env, c, &request));
    Ok(tool_result(done))
}

/// Read lines from `input`, write the answers to `out`, until the input ends.
pub fn serve(input: &mut dyn BufRead, out: &mut dyn Write, env: &Env) {
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle(&line, env) {
            if writeln!(out, "{reply}").and_then(|()| out.flush()).is_err() {
                break;
            }
        }
    }
}

/// `shale mcp`: the server over this process's stdin and stdout. Off until the setting is on (CLI-029).
pub fn run(env: Env, err: &mut dyn Write) -> i32 {
    run_with(&env, &mut std::io::stdin().lock(), &mut std::io::stdout().lock(), err)
}

/// [`run`] with the streams it reads and writes.
fn run_with(env: &Env, input: &mut dyn BufRead, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if !env.config.mcp_enabled {
        let _ = writeln!(err, "shale: MCP is off. Turn on “Let AI tools use Shale (MCP)” in Settings → Vault, then start this again.");
        return Exit::Refused.code();
    }
    // the window shows that an AI tool is connected for as long as this connection lasts
    let _connected = crate::instance::mcp_connect(&env.data_dir);
    serve(input, out, env);
    Exit::Done.code()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::test_support::{env, FakeWindow};

    /// What the server answers to the lines, one answer per request.
    fn talk(world: &Env, lines: &[Value]) -> Vec<Value> {
        let input = lines.iter().map(|l| format!("{l}\n")).collect::<String>();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_with(world, &mut input.as_bytes(), &mut out, &mut err), 0, "{}", String::from_utf8_lossy(&err));
        String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    fn enabled(d: &test_dir::TestDir) -> Env {
        let mut world = env(d);
        world.config.mcp_enabled = true;
        world
    }

    fn call_of(name: &str, arguments: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": arguments } })
    }

    fn vault_in(d: &test_dir::TestDir) -> PathBuf {
        let v = d.join("v");
        std::fs::create_dir_all(v.join(".shale")).unwrap();
        std::fs::write(v.join(format!("{}.md", "x".repeat(201))), "x").unwrap();
        v
    }

    // spec: CLI-029
    #[test]
    fn cli_029_mcp_is_off_by_default_and_the_server_refuses_to_start_and_says_where_to_turn_it_on() {
        let d = test_dir::TestDir::new("cli-mcp-off");
        assert!(!crate::config::Config::default().mcp_enabled);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_with(&env(&d), &mut "".as_bytes(), &mut out, &mut err), 7);
        assert!(out.is_empty(), "nothing on stdout, which is the protocol");
        assert!(String::from_utf8(err).unwrap().contains("Settings → Vault"));
        // the command line reaches it, too
        let (code, out, err) = crate::actions::test_support::cli(&["mcp"], env(&d));
        assert_eq!((code, out.as_str()), (7, ""));
        assert!(err.contains("MCP is off"), "{err}");
    }

    // spec: CLI-028
    #[test]
    fn cli_028_the_handshake_of_the_legacy_protocol_and_the_stateless_calls_are_both_answered() {
        let d = test_dir::TestDir::new("cli-mcp-handshake");
        let got = talk(
            &enabled(&d),
            &[
                json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } } }),
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
                json!({ "jsonrpc": "2.0", "id": 3, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } }),
                json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" }),
                json!({ "jsonrpc": "2.0", "id": 5, "method": "nope" }),
            ],
        );
        assert_eq!(got.len(), 5, "a notification gets no answer: {got:?}");
        assert_eq!((&got[0]["result"]["protocolVersion"], &got[0]["result"]["serverInfo"]["name"]), (&"2025-03-26".into(), &"shale".into()));
        assert_eq!(got[0]["result"]["capabilities"]["tools"]["listChanged"], false);
        assert_eq!(got[1]["result"], json!({}));
        assert_eq!(got[2]["result"]["protocolVersion"], "2025-11-25", "a version it does not know is answered with the newest");
        assert_eq!(got[3]["id"], 4);
        assert_eq!(got[4]["error"]["code"], -32601);
        // without any handshake the calls work as well, and a line that is not JSON gets an error
        let d2 = test_dir::TestDir::new("cli-mcp-stateless");
        let v = vault_in(&d2);
        let got = talk(&enabled(&d2), &[call_of("vault.check", json!({ "vault": v }))]);
        assert_eq!((got[0]["id"].clone(), got[0]["result"]["isError"].clone()), (7.into(), false.into()));
        assert_eq!(handle("{nope", &env(&d2)).unwrap()["error"]["code"], -32700);
        assert_eq!(handle("[1]", &env(&d2)).unwrap()["error"]["code"], -32600);
        assert!(handle(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#, &env(&d2)).is_none(), "an answer of the client is nothing to answer");
    }

    // spec: CLI-028, CLI-029, CLI-030
    #[test]
    fn cli_028_every_command_that_is_a_tool_is_listed_with_its_schema_and_the_destructive_ones_are_marked() {
        let listed = tools();
        let names: Vec<&str> = listed.iter().map(|t| t["name"].as_str().unwrap()).collect();
        let wanted: Vec<&str> = table::COMMANDS.iter().filter(|c| c.tool != Tool::No).map(|c| c.id).collect();
        assert_eq!(names, wanted);
        assert!(!names.contains(&"completions") && !names.contains(&"mcp"), "the completion scripts and the server are no tools");
        let find = |name: &str| listed.iter().find(|t| t["name"] == name).unwrap();
        // a required argument and a required option are in `required`, a flag is a boolean, a list is an array
        let pdf = find("export.pdf");
        assert_eq!(pdf["inputSchema"]["required"], json!(["source", "out"]));
        assert_eq!(pdf["inputSchema"]["properties"]["web-images"]["type"], "boolean");
        assert_eq!(find("import.files")["inputSchema"]["properties"]["files"]["type"], "array");
        assert!(find("export.site")["inputSchema"]["properties"]["dryRun"].is_object() && find("export.pdf")["inputSchema"]["properties"]["dryRun"].is_null());
        // what reads is marked so, and what changes things is destructive and says that the window asks
        let (read, change) = (&find("sync.status")["annotations"], &find("sync.now")["annotations"]);
        assert_eq!((&read["readOnlyHint"], &read["destructiveHint"], &change["readOnlyHint"], &change["destructiveHint"]), (&true.into(), &false.into(), &false.into(), &true.into()));
        assert!(find("sync.now")["description"].as_str().unwrap().contains("asks the person"));
        // `--fix` is only the app's: it is not in the schema
        assert!(find("vault.check")["inputSchema"]["properties"]["fix"].is_null());
        for t in &listed {
            assert_eq!(t["inputSchema"]["type"], "object");
        }
    }

    // spec: CLI-029
    #[test]
    fn cli_029_without_a_window_a_tool_that_reads_runs_here_and_a_destructive_or_app_only_one_is_refused() {
        let d = test_dir::TestDir::new("cli-mcp-nowindow");
        let v = vault_in(&d);
        let world = enabled(&d);
        let out = d.join("site");
        let got = talk(
            &world,
            &[
                call_of("vault.check", json!({ "vault": v })),
                call_of("export.site", json!({ "out": out, "vault": v })),
                call_of("vault.check", json!({ "vault": v, "fix": true })),
                call_of("sync.status", json!({ "vault": v })),
                call_of("status", json!({})),
            ],
        );
        // the findings of the check: exit 3, no error
        assert_eq!((got[0]["result"]["isError"].clone(), got[0]["result"]["structuredContent"]["exit"].clone()), (false.into(), 3.into()));
        assert!(got[0]["result"]["content"][0]["text"].as_str().unwrap().contains(&"x".repeat(201)));
        // a destructive tool needs the window
        assert_eq!((got[1]["result"]["isError"].clone(), got[1]["result"]["structuredContent"]["exit"].clone()), (true.into(), 7.into()));
        assert!(got[1]["result"]["content"][0]["text"].as_str().unwrap().contains("no Shale window is running"));
        assert!(!out.exists(), "nothing was written");
        // `--fix` is the app's even where the check runs
        assert_eq!(got[2]["result"]["structuredContent"]["exit"], 7);
        assert!(v.join(format!("{}.md", "x".repeat(201))).is_file());
        assert_eq!(got[3]["result"]["isError"], false);
        assert_eq!(got[4]["result"]["content"][0]["text"], "No Shale is running.");
    }

    // spec: CLI-028, CLI-029
    #[test]
    fn cli_028_with_a_window_a_tool_is_sent_to_it_marked_as_an_ai_tool_and_its_answer_comes_back() {
        let d = test_dir::TestDir::new("cli-mcp-window");
        let v = vault_in(&d);
        let window = FakeWindow::start(&d.join("data"));
        window.set_vault(Some(&v));
        let out = d.join("site");
        let got = talk(&enabled(&d), &[call_of("export.site", json!({ "out": out, "vault": v, "dryRun": true })), call_of("status", json!({}))]);
        assert_eq!(window.ran(), ["export.site"], "the destructive tool went to the window, `status` answers by itself");
        assert_eq!(got[0]["result"]["isError"], false, "{got:?}");
        assert!(!out.exists(), "a dry run");
        let status = got[1]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(status.contains("is running") && status.contains(&v.display().to_string()), "{status}");
    }

    // spec: CLI-028
    #[test]
    fn cli_028_the_arguments_of_a_call_make_the_command_and_a_wrong_one_is_told_as_a_usage_error() {
        let c = tool_named("import.files").unwrap();
        let r = request_of(c, Some(&json!({ "files": ["a.eml", "b.md"], "folder": "In", "tag": ["x", "y"], "vault": "v", "dryRun": true })), PathBuf::from("/w")).unwrap();
        assert_eq!((r.args.as_slice(), r.vault.as_deref(), r.dry_run, r.mcp), (["a.eml".to_string(), "b.md".to_string()].as_slice(), Some(std::path::Path::new("v")), true, true));
        assert_eq!(r.opts, [("folder".to_string(), Some("In".to_string())), ("tag".to_string(), Some("x".to_string())), ("tag".to_string(), Some("y".to_string()))]);
        assert!(r.invocation().is_ok(), "the window reads it back as the command");
        for (arguments, why) in [
            (json!({ "folder": "In" }), "needs files"),
            (json!({ "files": ["a"] }), "needs folder"),
            (json!({ "files": ["a"], "folder": "In", "zzz": 1 }), "no argument"),
            (json!({ "files": [1], "folder": "In" }), "text"),
            (json!([]), "object"),
        ] {
            let f = request_of(c, Some(&arguments), PathBuf::from("/w")).unwrap_err();
            assert_eq!(f.exit, Exit::Usage);
            assert!(f.message.contains(why), "{}", f.message);
        }
        // a tool that does no dry run has no `dryRun`, and a name that is no tool is an error of the protocol
        assert!(request_of(tool_named("export.pdf").unwrap(), Some(&json!({ "source": "a", "out": "b", "dryRun": true })), PathBuf::from("/w")).is_err());
        let d = test_dir::TestDir::new("cli-mcp-names");
        assert_eq!(handle(&call_of("nonsense", json!({})).to_string(), &env(&d)).unwrap()["error"]["code"], -32602);
        assert_eq!(handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {} }).to_string(), &env(&d)).unwrap()["error"]["code"], -32602);
    }

    // spec: CLI-030
    #[test]
    fn cli_030_every_action_has_a_table_entry_a_spec_row_and_a_line_in_the_user_guide() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let specs: String = std::fs::read_dir(root.join("docs/spec")).unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect();
        let guide = std::fs::read_to_string(root.join("docs/userguide/Command line.md")).unwrap();
        for c in table::COMMANDS {
            let words = c.words.join(" ");
            assert!(specs.contains(&format!("`{words}")) || specs.contains(&format!("`shale {words}")), "{words} has no spec row (docs/spec)");
            assert!(guide.contains(&format!("`shale {words}")), "{words} has no line in the user guide (docs/userguide/Command line.md)");
        }
    }
}
