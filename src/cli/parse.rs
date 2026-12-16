//! The parser of the command line (CLI-002, CLI-003): pure, with no output and no exit, so it is
//! tested. It reads the table of `table.rs` and nothing else. A first argument that is no command
//! is not its concern (`NotACommand`: the window's own options, DEV-013).

use super::table::{self, Command, Opt, GLOBALS};
use std::path::PathBuf;

/// Whether to use a running Shale (CLI-011).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InstanceMode {
    #[default]
    Auto,
    Require,
    Never,
    Start,
}

/// The options of every command (CLI-003).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Global {
    pub vault: Option<PathBuf>,
    pub json: bool,
    pub quiet: bool,
    pub dry_run: bool,
    pub instance: InstanceMode,
    /// wait for a lock instead of ending with exit 6 (CLI-003, CLI-013)
    pub wait: bool,
}

/// A command with what was typed after it.
#[derive(Debug, PartialEq, Eq)]
pub struct Invocation {
    pub command: &'static Command,
    pub global: Global,
    /// the positional arguments in order
    pub args: Vec<String>,
    /// the options of the command, by their long name; `None` for a flag
    pub opts: Vec<(&'static str, Option<String>)>,
}

impl Invocation {
    pub fn arg(&self, index: usize) -> Option<&str> {
        self.args.get(index).map(String::as_str)
    }

    /// Whether the flag `long` was given.
    pub fn flag(&self, long: &str) -> bool {
        self.opts.iter().any(|(k, _)| *k == long)
    }

    /// The value of the option `long`, the last one when it was given twice.
    pub fn value(&self, long: &str) -> Option<&str> {
        self.opts.iter().rev().find(|(k, _)| *k == long).and_then(|(_, v)| v.as_deref())
    }
}

/// What cannot be used, with the command whose usage goes with it.
#[derive(Debug, PartialEq, Eq)]
pub struct Usage {
    pub message: String,
    pub command: Option<&'static Command>,
}

/// What the command line is.
#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    Command(Invocation),
    /// the text of `help`: ends with success
    Help(String),
    Usage(Usage),
    /// not a command: the window's options and a vault folder
    NotACommand,
}

fn usage(message: impl Into<String>, command: Option<&'static Command>) -> Parsed {
    Parsed::Usage(Usage { message: message.into(), command })
}

fn instance_mode(value: &str) -> Option<InstanceMode> {
    Some(match value {
        "auto" => InstanceMode::Auto,
        "require" => InstanceMode::Require,
        "never" => InstanceMode::Never,
        "start" => InstanceMode::Start,
        _ => return None,
    })
}

/// An option as typed: `--name`, `--name=value` or `-n`; what it names and an inline value.
fn split_option(token: &str) -> (String, Option<String>) {
    match token.split_once('=') {
        Some((name, value)) if token.starts_with("--") => (name.to_string(), Some(value.to_string())),
        _ => (token.to_string(), None),
    }
}

fn lookup(name: &str, specs: &'static [Opt]) -> Option<&'static Opt> {
    specs.iter().find(|o| match name.strip_prefix("--") {
        Some(long) => o.long == long,
        None => name.strip_prefix('-').is_some_and(|s| s.chars().count() == 1 && o.short == s.chars().next()),
    })
}

/// `import <word> <source>`, `publish <word>` and `export <word> <out>`: a word after `import`, `publish` or `export` that is no command names an importer
/// or a sink of an add-on (EXT-144, CLI-039, EXT-133). The command is the generic `<group> addon`, and the word is its first argument.
fn addon_word(words: &[&str], positional: &mut Vec<String>) -> Option<&'static Command> {
    ["import", "publish", "export"].contains(&words[0]).then(|| positional.insert(0, words[1].to_string()))?;
    table::find(&[words[0], "addon"])
}

/// Read the arguments after the program name.
pub fn parse(args: &[String]) -> Parsed {
    let mut global = Global::default();
    let mut words: Vec<String> = Vec::new();
    let mut command: Option<&'static Command> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut opts: Vec<(&'static str, Option<String>)> = Vec::new();
    let mut want_help = false;
    let mut only_positional = false;
    let mut i = 0;
    while i < args.len() {
        let token = args[i].as_str();
        i += 1;
        if only_positional || !token.starts_with('-') || token == "-" {
            if command.is_some() || words.len() >= 2 {
                positional.push(token.to_string());
                continue;
            }
            if words.is_empty() && !table::is_group(token) {
                return Parsed::NotACommand;
            }
            words.push(token.to_string());
            if words[0] == "help" {
                // everything after `help` names what to explain
                continue;
            }
            if words.len() == 2 || table::of_group(&words[0]).iter().all(|c| c.words.len() == 1) {
                let refs: Vec<&str> = words.iter().map(String::as_str).collect();
                match table::find(&refs).or_else(|| addon_word(&refs, &mut positional)) {
                    Some(c) => command = Some(c),
                    None => return usage(format!("unknown command {}", words.join(" ")), None),
                }
            }
            continue;
        }
        if token == "--" {
            only_positional = true;
            continue;
        }
        if token == "-h" || token == "--help" {
            want_help = true;
            continue;
        }
        let (name, inline) = split_option(token);
        // a command's own option first, then the options of every command
        let spec = command.and_then(|c| lookup(&name, c.options)).or_else(|| lookup(&name, GLOBALS));
        let Some(spec) = spec else {
            if command.is_none() && words.is_empty() {
                return Parsed::NotACommand;
            }
            return usage(format!("unknown option {name}"), command);
        };
        let value = match spec.value {
            None => {
                if inline.is_some() {
                    return usage(format!("--{} takes no value", spec.long), command);
                }
                None
            }
            Some(_) => match inline.or_else(|| {
                let v = args.get(i).cloned();
                i += usize::from(v.is_some());
                v
            }) {
                Some(v) => Some(v),
                None => return usage(format!("--{} needs a value", spec.long), command),
            },
        };
        let is_global = command.is_none_or(|c| !c.options.iter().any(|o| std::ptr::eq(o, spec)));
        if !is_global {
            opts.push((spec.long, value));
            continue;
        }
        match (spec.long, value) {
            ("vault", Some(v)) => {
                if let Some(first) = &global.vault {
                    return usage(format!("one vault folder only, got {} and {v}", first.display()), command);
                }
                global.vault = Some(PathBuf::from(v));
            }
            ("json", _) => global.json = true,
            ("quiet", _) => global.quiet = true,
            ("dry-run", _) => global.dry_run = true,
            ("wait", _) => global.wait = true,
            ("instance", Some(v)) => match instance_mode(&v) {
                Some(m) => global.instance = m,
                None => return usage(format!("--instance takes auto, require, never or start, not {v}"), command),
            },
            _ => unreachable!("a global option the table lists is handled here"),
        }
    }
    if words.first().map(String::as_str) == Some("help") {
        return help(&words[1..], &positional);
    }
    if words.is_empty() {
        return Parsed::NotACommand;
    }
    let Some(command) = command else {
        // a group without its verb
        let verbs: Vec<String> = table::of_group(&words[0]).iter().map(|c| c.words[1..].join(" ")).collect();
        if want_help {
            return Parsed::Help(group_help(&words[0]));
        }
        return usage(format!("{} needs one of: {}", words[0], verbs.join(", ")), None);
    };
    if want_help {
        return Parsed::Help(command.long_help());
    }
    if global.dry_run && !command.dry_run {
        return usage(format!("{} has no --dry-run", command.words.join(" ")), Some(command));
    }
    if let Some(missing) = command.args.iter().filter(|a| a.required).nth(positional.len()) {
        return usage(format!("{} needs <{}>", command.words.join(" "), missing.name), Some(command));
    }
    if let Some(o) = command.options.iter().find(|o| o.required && !opts.iter().any(|(k, _)| *k == o.long)) {
        return usage(format!("{} needs --{} <{}>", command.words.join(" "), o.long, o.value.unwrap_or("value")), Some(command));
    }
    let most = if command.args.last().is_some_and(|a| a.many) { usize::MAX } else { command.args.len() };
    if let Some(extra) = positional.get(most) {
        return usage(format!("{} takes {} argument{}, not {extra} as well", command.words.join(" "), command.args.len(), if command.args.len() == 1 { "" } else { "s" }), Some(command));
    }
    Parsed::Command(Invocation { command, global, args: positional, opts })
}

fn group_help(group: &str) -> String {
    let mut s = String::new();
    for c in table::of_group(group) {
        s.push_str(&format!("{}\n    {}\n", c.usage(), c.help));
    }
    s
}

/// `shale help [<group> [<verb>]]`.
fn help(words: &[String], more: &[String]) -> Parsed {
    let words: Vec<&str> = words.iter().chain(more).map(String::as_str).collect();
    match words.as_slice() {
        [] => Parsed::Help(table::overview()),
        [group] if table::is_group(group) && *group != "help" => Parsed::Help(group_help(group)),
        _ => match table::find(&words) {
            Some(c) => Parsed::Help(c.long_help()),
            None => usage(format!("no help for {}: it is no command", words.join(" ")), None),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Parsed {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    fn inv(args: &[&str]) -> Invocation {
        match p(args) {
            Parsed::Command(i) => i,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    fn bad(args: &[&str]) -> String {
        match p(args) {
            Parsed::Usage(u) => u.message,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    // spec: XWIKI-183, XWIKI-185
    #[test]
    fn xwiki_185_the_command_line_has_no_option_that_overwrites_forces_or_marks() {
        for flag in ["--overwrite", "--force", "--mark", "--yes", "--confirm"] {
            for command in [&["publish", "xwiki"][..], &["push", "xwiki/push"][..]] {
                let mut args = command.to_vec();
                args.push(flag);
                assert_eq!(bad(&args), format!("unknown option {flag}"), "{args:?}");
            }
        }
    }

    // spec: CLI-001
    #[test]
    fn cli_001_a_command_is_a_group_and_a_verb_and_the_rest_is_the_window() {
        let i = inv(&["export", "site", "out"]);
        assert_eq!((i.command.id, i.args), ("export.site", vec!["out".to_string()]));
        assert_eq!(p(&["/notes"]), Parsed::NotACommand);
        assert_eq!(p(&[]), Parsed::NotACommand);
        assert_eq!(p(&["--vault", "/v"]), Parsed::NotACommand, "the window's own options");
        assert_eq!(p(&["--screenshot", "a.png"]), Parsed::NotACommand);
        assert_eq!(p(&["--json", "--screenshot", "a.png"]), Parsed::NotACommand);
        assert_eq!(p(&["./export"]), Parsed::NotACommand, "a folder named like a group is opened with a path");
        // a word after export names the sink of an add-on (EXT-133); the run refuses a word no sink has, with exit 2
        assert_eq!(inv(&["export", "nonsense", "out"]).command.id, "export.addon");
        assert_eq!(bad(&["export"]), "export needs one of: site, addon, pdf, docx");
    }

    // spec: CLI-039, EXT-144
    #[test]
    fn cli_039_a_word_after_import_that_is_no_command_names_an_importer_and_is_the_first_argument() {
        let i = inv(&["import", "wiki", "wiki.tar", "--folder", "Old"]);
        assert_eq!((i.command.id, i.args.as_slice(), i.value("folder")), ("import.addon", ["wiki".to_string(), "wiki.tar".to_string()].as_slice(), Some("Old")));
        // the key of an importer, and the generic form
        assert_eq!(inv(&["import", "wiki/import", "x", "--folder", "F"]).args, ["wiki/import", "x"]);
        assert_eq!(inv(&["import", "addon", "wiki", "x", "--folder", "F"]).args, ["wiki", "x"]);
        // the files import is what it was; another group's unknown verb is still unknown
        assert_eq!(inv(&["import", "files", "a.eml", "--folder", "F"]).command.id, "import.files");
        assert_eq!(bad(&["vault", "nonsense"]), "unknown command vault nonsense");
        // the source and the folder are needed
        assert_eq!(bad(&["import", "wiki", "--folder", "Old"]), "import addon needs <source>");
        assert_eq!(bad(&["import", "wiki", "wiki.tar"]), "import addon needs --folder <folder>");
        assert!(table::find(&["import", "addon"]).unwrap().usage().starts_with("shale import addon <importer> <source> --folder <folder>"));
    }

    // spec: CLI-003
    #[test]
    fn cli_003_the_global_options_stand_before_or_after_the_command() {
        let i = inv(&["--json", "-q", "export", "site", "o", "--vault", "/v", "--dry-run", "--instance=never", "--wait"]);
        assert_eq!(i.global, Global { vault: Some("/v".into()), json: true, quiet: true, dry_run: true, instance: InstanceMode::Never, wait: true });
        assert_eq!(inv(&["vault", "check"]).global, Global::default());
        for (word, mode) in [("auto", InstanceMode::Auto), ("require", InstanceMode::Require), ("start", InstanceMode::Start)] {
            assert_eq!(inv(&["vault", "check", "--instance", word]).global.instance, mode);
        }
    }

    // spec: CLI-003
    #[test]
    fn cli_003_an_option_a_command_does_not_have_is_a_usage_error() {
        assert_eq!(bad(&["export", "pdf", "n", "--dry-run"]), "export pdf has no --dry-run");
        assert_eq!(bad(&["vault", "check", "--dry-run"]), "vault check has no --dry-run");
        assert_eq!(bad(&["vault", "check", "--nonsense"]), "unknown option --nonsense");
        assert_eq!(bad(&["vault", "check", "-x"]), "unknown option -x");
        assert_eq!(bad(&["vault", "check", "--take-over"]), "unknown option --take-over", "another command's option");
        assert_eq!(bad(&["vault", "check", "--vault"]), "--vault needs a value");
        assert_eq!(bad(&["vault", "check", "--json=1"]), "--json takes no value");
        assert_eq!(bad(&["vault", "check", "--instance", "maybe"]), "--instance takes auto, require, never or start, not maybe");
        assert_eq!(bad(&["vault", "check", "--vault", "a", "--vault", "b"]), "one vault folder only, got a and b");
    }

    // spec: CLI-003
    #[test]
    fn cli_003_arguments_are_counted_and_the_usage_of_the_command_goes_with_the_error() {
        assert_eq!(bad(&["export", "site"]), "export site needs <out>");
        assert_eq!(bad(&["export", "site", "a", "b"]), "export site takes 1 argument, not b as well");
        assert_eq!(bad(&["vault", "check", "x"]), "vault check takes 0 arguments, not x as well");
        match p(&["export", "site"]) {
            Parsed::Usage(u) => assert_eq!(u.command.unwrap().id, "export.site"),
            other => panic!("{other:?}"),
        }
        assert_eq!(inv(&["export", "site", "--", "--odd-name"]).args, vec!["--odd-name"], "after -- everything is an argument");
    }

    // spec: CLI-003
    #[test]
    fn cli_003_a_command_option_has_a_long_and_a_short_form_and_a_value() {
        for args in [&["export", "pdf", "n", "-o", "a.pdf"][..], &["export", "pdf", "n", "--out", "a.pdf"], &["export", "pdf", "n", "--out=a.pdf"], &["-o", "a.pdf", "export", "pdf", "n"][..]] {
            // an option before the command is only taken when it is global
            if args[0] == "-o" {
                assert_eq!(p(args), Parsed::NotACommand);
                continue;
            }
            let i = inv(args);
            assert_eq!((i.value("out"), i.arg(0)), (Some("a.pdf"), Some("n")), "{args:?}");
        }
        let i = inv(&["publish", "site", "--take-over"]);
        assert!(i.flag("take-over") && !i.flag("out") && i.value("take-over").is_none());
    }

    // spec: CLI-002
    #[test]
    fn cli_002_help_is_read_from_the_table() {
        assert_eq!(p(&["help"]), Parsed::Help(table::overview()));
        assert_eq!(p(&["help", "export", "site"]), Parsed::Help(table::find(&["export", "site"]).unwrap().long_help()));
        assert_eq!(p(&["export", "site", "--help"]), Parsed::Help(table::find(&["export", "site"]).unwrap().long_help()));
        assert_eq!(p(&["export", "-h"]), Parsed::Help(group_help("export")));
        assert_eq!(p(&["help", "export"]), Parsed::Help(group_help("export")));
        assert_eq!(bad(&["help", "nonsense"]), "no help for nonsense: it is no command");
        assert!(group_help("export").contains("shale export pdf <source> -o <file>"));
    }
}
