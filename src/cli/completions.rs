//! `shale completions <bash|zsh|fish|powershell>` (CLI-027): the completion script of a shell, made
//! from the one table of commands (CLI-002), so that a command or option added there is completed
//! at once and nothing here names one.

use super::table::{Arg, Command, Opt, COMMANDS, GLOBALS};

/// The shells there is a script for.
pub const SHELLS: [&str; 4] = ["bash", "zsh", "fish", "powershell"];

/// The keys of the capture templates, as the running Shale lists them (TPL-038): a Shale that does not run lists none.
const LIST_KEYS: &str = "shale capture --list --instance require --quiet 2>/dev/null";

/// What `--engine` takes (CLI-037).
const ENGINES: [&str; 3] = ["builtin", "latex", "typst"];
/// What `--instance` takes.
const INSTANCE_MODES: [&str; 4] = ["auto", "require", "never", "start"];

/// The script of `shell`, or `None` for a shell that is not one of [`SHELLS`].
pub fn script(shell: &str) -> Option<String> {
    Some(match shell {
        "bash" => bash(),
        "zsh" => zsh(),
        "fish" => fish(),
        "powershell" => powershell(),
        _ => return None,
    })
}

/// What an option's value is, for the shells that complete it.
enum Value {
    Dir,
    File,
    Fixed(&'static [&'static str]),
    Other,
}

fn value_of(o: &Opt) -> Option<Value> {
    o.value.map(|v| match v {
        "folder" => Value::Dir,
        "file" => Value::File,
        "mode" => Value::Fixed(&INSTANCE_MODES),
        "engine" => Value::Fixed(&ENGINES),
        _ => Value::Other,
    })
}

/// The options of a command: its own, and the global ones (`--dry-run` only where it means something).
fn options_of(c: &Command) -> Vec<&'static Opt> {
    c.options.iter().chain(GLOBALS.iter().filter(|o| o.long != "dry-run" || c.dry_run)).collect()
}

/// The first word of every command, once, in table order, and `help`, which the parser knows by itself.
fn groups() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for c in COMMANDS {
        if !out.contains(&c.words[0]) {
            out.push(c.words[0]);
        }
    }
    out.push("help");
    out
}

/// The options of a group that is one word (`completions`, `help`): its own, and the global ones.
fn single_options(group: &str) -> Vec<&'static Opt> {
    match single(group) {
        Some(c) => options_of(c),
        None => GLOBALS.iter().filter(|o| o.long != "dry-run").collect(),
    }
}

/// The verbs of a group (its second words); none for a single-word command.
fn verbs(group: &str) -> Vec<&'static Command> {
    COMMANDS.iter().filter(|c| c.words[0] == group && c.words.len() == 2).collect()
}

/// A command of one word (`help`, `completions`), if the group is one.
fn single(group: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.words == [group])
}

/// The words of the command a group's help is told for (the first one's help, or the single command's).
fn group_help(group: &str) -> String {
    match COMMANDS.iter().find(|c| c.words[0] == group) {
        Some(c) => c.help.to_string(),
        None => "show the help, or the help of one command".to_string(),
    }
}

/// The words that every option takes a value after, for the shells that must skip such a value to find the command.
fn value_options() -> Vec<&'static Opt> {
    let mut seen: Vec<&'static Opt> = Vec::new();
    for c in COMMANDS {
        for o in c.options.iter().chain(GLOBALS) {
            if o.value.is_some() && !seen.iter().any(|s| s.long == o.long) {
                seen.push(o);
            }
        }
    }
    seen
}

fn flag_names(o: &Opt) -> Vec<String> {
    let mut v = vec![format!("--{}", o.long)];
    if let Some(c) = o.short {
        v.push(format!("-{c}"));
    }
    v
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn is_file_arg(a: &Arg) -> bool {
    matches!(a.name, "files" | "source" | "note" | "out")
}

// ---------------------------------------------------------------- bash

fn bash() -> String {
    let mut s = String::from("# bash completion of shale (made from the table of commands: `shale completions bash`)\n_shale() {\n    local cur prev i w skip=0 key\n    local -a words\n    cur=\"${COMP_WORDS[COMP_CWORD]}\"\n    prev=\"${COMP_WORDS[COMP_CWORD-1]}\"\n    COMPREPLY=()\n    case \"$prev\" in\n");
    for o in value_options() {
        let names = flag_names(o).join("|");
        match value_of(o) {
            Some(Value::Dir) => s.push_str(&format!("        {names}) COMPREPLY=( $(compgen -d -- \"$cur\") ); return ;;\n")),
            Some(Value::File) => s.push_str(&format!("        {names}) COMPREPLY=( $(compgen -f -- \"$cur\") ); return ;;\n")),
            Some(Value::Fixed(v)) => s.push_str(&format!("        {names}) COMPREPLY=( $(compgen -W \"{}\" -- \"$cur\") ); return ;;\n", v.join(" "))),
            _ => s.push_str(&format!("        {names}) return ;;\n")),
        }
    }
    s.push_str("    esac\n    for ((i=1; i<COMP_CWORD; i++)); do\n        w=\"${COMP_WORDS[i]}\"\n        if [ \"$skip\" = 1 ]; then skip=0; continue; fi\n        case \"$w\" in\n");
    s.push_str(&format!("            {}) skip=1 ;;\n", value_options().iter().flat_map(|o| flag_names(o)).collect::<Vec<_>>().join("|")));
    s.push_str("            -*) ;;\n            *) words+=(\"$w\") ;;\n        esac\n    done\n");
    s.push_str(&format!("    local global_opts=\"{}\"\n", GLOBALS.iter().filter(|o| o.long != "dry-run").flat_map(flag_names).collect::<Vec<_>>().join(" ")));
    s.push_str("    key=\"${words[0]} ${words[1]}\"\n    case \"$key\" in\n");
    for c in COMMANDS.iter().filter(|c| c.words.len() == 2) {
        let all = options_of(c).iter().flat_map(|o| flag_names(o)).collect::<Vec<_>>().join(" ");
        let files = if c.args.iter().any(is_file_arg) { "-f" } else { "" };
        s.push_str(&format!(
            "        \"{}\") if [[ \"$cur\" == -* ]]; then COMPREPLY=( $(compgen -W \"{all}\" -- \"$cur\") ); {} fi; return ;;\n",
            c.words.join(" "),
            if files.is_empty() { String::new() } else { "else COMPREPLY=( $(compgen -f -- \"$cur\") );".to_string() }
        ));
    }
    s.push_str("    esac\n    case \"${words[0]}\" in\n");
    for g in groups() {
        let vs = verbs(g);
        if vs.is_empty() {
            let all = single_options(g).iter().flat_map(|o| flag_names(o)).collect::<Vec<_>>().join(" ");
            let values = if g == "completions" {
                SHELLS.join(" ")
            } else if g == "help" {
                groups().join(" ")
            } else if g == "capture" {
                format!("$({LIST_KEYS} | cut -f1)")
            } else {
                String::new()
            };
            s.push_str(&format!("        {g}) if [[ \"$cur\" == -* ]]; then COMPREPLY=( $(compgen -W \"{all}\" -- \"$cur\") ); else COMPREPLY=( $(compgen -W \"{values}\" -- \"$cur\") ); fi; return ;;\n"));
        } else {
            let names: Vec<&str> = vs.iter().map(|c| c.words[1]).collect();
            s.push_str(&format!("        {g}) COMPREPLY=( $(compgen -W \"{}\" -- \"$cur\") ); return ;;\n", names.join(" ")));
        }
    }
    s.push_str(&format!("    esac\n    if [[ \"$cur\" == -* ]]; then\n        COMPREPLY=( $(compgen -W \"$global_opts\" -- \"$cur\") )\n    else\n        COMPREPLY=( $(compgen -W \"{}\" -- \"$cur\") $(compgen -d -- \"$cur\") )\n    fi\n}}\ncomplete -o filenames -F _shale shale\n", groups().join(" ")));
    s
}

// ---------------------------------------------------------------- zsh

/// The help inside the brackets of an `_arguments` option: its own brackets are escaped.
fn zsh_help(s: &str) -> String {
    s.replace('[', "\\[").replace(']', "\\]")
}

fn zsh_option(o: &Opt) -> String {
    let value = match value_of(o) {
        Some(Value::Dir) => format!(":{}:_files -/", o.value.unwrap_or("")),
        Some(Value::File) => format!(":{}:_files", o.value.unwrap_or("")),
        Some(Value::Fixed(v)) => format!(":{}:({})", o.value.unwrap_or(""), v.join(" ")),
        Some(Value::Other) => format!(":{}:", o.value.unwrap_or("")),
        None => String::new(),
    };
    let equals = if o.value.is_some() { "=" } else { "" };
    match o.short {
        Some(c) => sh_quote(&format!("(-{c} --{})", o.long)) + format!("{{-{c},--{}{equals}}}", o.long).as_str() + sh_quote(&format!("[{}]{value}", zsh_help(o.help))).as_str(),
        None => sh_quote(&format!("--{}{equals}[{}]{value}", o.long, zsh_help(o.help))),
    }
}

fn zsh_arguments(c: &Command) -> String {
    let mut parts: Vec<String> = options_of(c).iter().map(|o| zsh_option(o)).collect();
    for a in c.args {
        let action = match a.name {
            "out" => "_files -/",
            _ if is_file_arg(a) => "_files",
            _ => "",
        };
        parts.push(sh_quote(&format!("{}:{}:{action}", if a.many { "*" } else { "" }, a.name)));
    }
    parts.join(" ")
}

fn zsh_describe(items: &[(String, &str)]) -> String {
    items.iter().map(|(n, h)| sh_quote(&format!("{n}:{}", h.replace(':', "\\:")))).collect::<Vec<_>>().join(" ")
}

fn zsh() -> String {
    let mut s = String::from("#compdef shale\n# zsh completion of shale (made from the table of commands: `shale completions zsh`)\n\n");
    for g in groups() {
        let vs = verbs(g);
        if vs.is_empty() {
            continue;
        }
        s.push_str(&format!("_shale_{g}() {{\n    local -a verbs\n    verbs=({})\n    if (( CURRENT == 2 )); then\n        _describe -t commands '{g} command' verbs\n        return\n    fi\n    words=(\"${{(@)words[2,-1]}}\")\n    (( CURRENT -= 1 ))\n    case \"$words[1]\" in\n", zsh_describe(&vs.iter().map(|c| (c.words[1].to_string(), c.help)).collect::<Vec<_>>())));
        for c in &vs {
            s.push_str(&format!("        {}) _arguments {} ;;\n", c.words[1], zsh_arguments(c)));
        }
        s.push_str("    esac\n}\n\n");
    }
    let all: Vec<(String, &str)> = groups().into_iter().map(|g| (g.to_string(), if verbs(g).is_empty() { single(g).map(|c| c.help).unwrap_or("") } else { "" })).collect();
    let described: Vec<(String, String)> = all.iter().map(|(g, h)| (g.clone(), if h.is_empty() { group_help(g) } else { h.to_string() })).collect();
    s.push_str(&format!("_shale_capture_keys() {{\n    local -a keys\n    keys=(${{(f)\"$({LIST_KEYS} | awk -F'\\t' '{{gsub(/:/, \"\\\\:\", $2); print $1 \":\" $2}}')\"}})\n    _describe 'capture key' keys\n}}\n\n"));
    s.push_str("_shale() {\n    local curcontext=\"$curcontext\" state line\n    typeset -A opt_args\n    local -a groups\n    groups=(");
    s.push_str(&described.iter().map(|(g, h)| sh_quote(&format!("{g}:{}", h.replace(':', "\\:")))).collect::<Vec<_>>().join(" "));
    s.push_str(")\n    _arguments -C \\\n");
    for o in GLOBALS.iter().filter(|o| o.long != "dry-run") {
        s.push_str(&format!("        {} \\\n", zsh_option(o)));
    }
    s.push_str("        '1: :->command' \\\n        '*:: :->args'\n    case $state in\n        command)\n            _describe -t commands 'shale command' groups\n            _files -/\n            ;;\n        args)\n            case \"$words[1]\" in\n");
    for g in groups() {
        if verbs(g).is_empty() {
            let tail = match g {
                "completions" => format!(" ':shell:({})'", SHELLS.join(" ")),
                "help" => format!(" ':command:({})'", groups().join(" ")),
                "capture" => " ':key:_shale_capture_keys'".to_string(),
                _ => String::new(),
            };
            s.push_str(&format!("                {g}) _arguments {}{tail} ;;\n", single_options(g).iter().map(|o| zsh_option(o)).collect::<Vec<_>>().join(" ")));
        } else {
            s.push_str(&format!("                {g}) _shale_{g} ;;\n"));
        }
    }
    s.push_str("            esac\n            ;;\n    esac\n}\n\n_shale \"$@\"\n");
    s
}

// ---------------------------------------------------------------- fish

fn fish_quote(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn fish_option(o: &Opt, condition: &str) -> String {
    let mut line = format!("complete -c shale{condition} -l {}", o.long);
    if let Some(c) = o.short {
        line.push_str(&format!(" -s {c}"));
    }
    match value_of(o) {
        Some(Value::Dir) => line.push_str(" -r -a '(__fish_complete_directories)'"),
        Some(Value::File) => line.push_str(" -r -F"),
        Some(Value::Fixed(v)) => line.push_str(&format!(" -x -a {}", fish_quote(&v.join(" ")))),
        Some(Value::Other) => line.push_str(" -x"),
        None => {}
    }
    line.push_str(&format!(" -d {}\n", fish_quote(o.help)));
    line
}

fn fish() -> String {
    let mut s = String::from("# fish completion of shale (made from the table of commands: `shale completions fish`)\ncomplete -c shale -f\n");
    let all_groups = groups();
    // the words that name a command: a group is its own condition, a verb needs its group too
    for g in &all_groups {
        s.push_str(&format!("complete -c shale -n '__fish_use_subcommand' -a {g} -d {}\n", fish_quote(&group_help(g))));
    }
    s.push_str("complete -c shale -n '__fish_use_subcommand' -a '(__fish_complete_directories)'\n");
    for g in &all_groups {
        let vs = verbs(g);
        let in_group = format!("__fish_seen_subcommand_from {g}");
        if vs.is_empty() {
            let cond = format!(" -n {}", fish_quote(&in_group));
            match *g {
                "completions" => s.push_str(&format!("complete -c shale{cond} -a {}\n", fish_quote(&SHELLS.join(" ")))),
                "help" => s.push_str(&format!("complete -c shale{cond} -a {}\n", fish_quote(&all_groups.join(" ")))),
                "capture" => s.push_str(&format!("complete -c shale{cond} -a {}\n", fish_quote(&format!("({LIST_KEYS})")))),
                _ => {}
            }
            for o in single(g).map_or(&[][..], |c| c.options) {
                s.push_str(&fish_option(o, &cond));
            }
            continue;
        }
        let names: Vec<&str> = vs.iter().map(|c| c.words[1]).collect();
        let none_yet = format!("{in_group}; and not __fish_seen_subcommand_from {}", names.join(" "));
        for c in &vs {
            s.push_str(&format!("complete -c shale -n {} -a {} -d {}\n", fish_quote(&none_yet), c.words[1], fish_quote(c.help)));
        }
        for c in &vs {
            let cond = format!(" -n {}", fish_quote(&format!("{in_group}; and __fish_seen_subcommand_from {}", c.words[1])));
            for o in c.options {
                s.push_str(&fish_option(o, &cond));
            }
            if c.dry_run {
                s.push_str(&fish_option(GLOBALS.iter().find(|o| o.long == "dry-run").expect("a global --dry-run"), &cond));
            }
            if c.args.iter().any(is_file_arg) {
                s.push_str(&format!("complete -c shale{cond} -F\n"));
            }
        }
    }
    for o in GLOBALS.iter().filter(|o| o.long != "dry-run") {
        s.push_str(&fish_option(o, ""));
    }
    s
}

// ---------------------------------------------------------------- PowerShell

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn powershell() -> String {
    let mut s = String::from(
        "# PowerShell completion of shale (made from the table of commands: `shale completions powershell`)\nRegister-ArgumentCompleter -Native -CommandName shale -ScriptBlock {\n    param($wordToComplete, $commandAst, $cursorPosition)\n",
    );
    s.push_str(&format!("    $groups = @({})\n", groups().iter().map(|g| ps_quote(g)).collect::<Vec<_>>().join(", ")));
    s.push_str("    $verbs = @{\n");
    for g in groups() {
        let vs = verbs(g);
        if !vs.is_empty() {
            s.push_str(&format!("        {} = @({})\n", ps_quote(g), vs.iter().map(|c| ps_quote(c.words[1])).collect::<Vec<_>>().join(", ")));
        }
    }
    s.push_str("    }\n    $options = @{\n");
    for c in COMMANDS {
        s.push_str(&format!("        {} = @({})\n", ps_quote(&c.words.join(" ")), options_of(c).iter().flat_map(|o| flag_names(o)).map(|n| ps_quote(&n)).collect::<Vec<_>>().join(", ")));
    }
    s.push_str("    }\n    $values = @{\n");
    for o in value_options() {
        if let Some(Value::Fixed(v)) = value_of(o) {
            s.push_str(&format!("        {} = @({})\n", ps_quote(&format!("--{}", o.long)), v.iter().map(|x| ps_quote(x)).collect::<Vec<_>>().join(", ")));
        }
    }
    s.push_str(&format!("        'completions' = @({})\n    }}\n", SHELLS.iter().map(|x| ps_quote(x)).collect::<Vec<_>>().join(", ")));
    s.push_str(&format!("    $withValue = @({})\n", value_options().iter().flat_map(|o| flag_names(o)).map(|n| ps_quote(&n)).collect::<Vec<_>>().join(", ")));
    s.push_str(
        "    $elements = @($commandAst.CommandElements | Select-Object -Skip 1 | ForEach-Object { $_.ToString() })\n    if ($elements.Count -gt 0 -and $wordToComplete -ne '') { $elements = @($elements | Select-Object -SkipLast 1) }\n    $positional = @()\n    $skip = $false\n    $previous = ''\n    foreach ($e in $elements) {\n        if ($skip) { $skip = $false; $previous = $e; continue }\n        if ($withValue -contains $e) { $skip = $true; $previous = $e; continue }\n        if (-not $e.StartsWith('-')) { $positional += $e }\n        $previous = $e\n    }\n    if ($values.ContainsKey($previous) -and $skip) { $values[$previous] | Where-Object { $_ -like \"$wordToComplete*\" } | ForEach-Object { [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_) }; return }\n    $candidates = @()\n    if ($wordToComplete.StartsWith('-')) {\n        $key = ($positional | Select-Object -First 2) -join ' '\n        if (-not $options.ContainsKey($key)) { $key = ($positional | Select-Object -First 1) }\n        if ($options.ContainsKey($key)) { $candidates = $options[$key] } else { $candidates = @('--vault', '--json', '--quiet', '-q', '--instance', '--wait') }\n    } elseif ($positional.Count -eq 0) {\n        $candidates = $groups\n    } elseif ($positional.Count -eq 1 -and $verbs.ContainsKey($positional[0])) {\n        $candidates = $verbs[$positional[0]]\n    } elseif ($positional.Count -eq 1 -and $positional[0] -eq 'capture') {\n        $candidates = @(& shale capture --list --instance require --quiet 2>$null | ForEach-Object { ($_ -split \"`t\")[0] })\n    } elseif ($values.ContainsKey($positional[0])) {\n        $candidates = $values[$positional[0]]\n    }\n    $candidates | Where-Object { $_ -like \"$wordToComplete*\" } | ForEach-Object { [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_) }\n}\n",
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CLI-027
    #[test]
    fn cli_027_every_command_option_and_shell_is_in_every_script_and_an_unknown_shell_has_none() {
        assert!(script("tcsh").is_none());
        for shell in SHELLS {
            let text = script(shell).expect(shell);
            for c in COMMANDS {
                for w in c.words {
                    assert!(text.contains(w), "{shell}: {w}");
                }
                for o in c.options {
                    assert!(text.contains(&format!("--{}", o.long)) || text.contains(&format!("-l {}", o.long)), "{shell}: --{}", o.long);
                }
            }
            for o in GLOBALS {
                assert!(text.contains(o.long), "{shell}: --{}", o.long);
            }
            assert!(text.contains("powershell") || shell == "powershell", "{shell} lists the shells");
        }
    }

    // spec: CLI-027
    #[test]
    fn cli_027_the_command_prints_the_script_on_stdout_and_a_wrong_shell_is_a_usage_error() {
        use crate::actions::test_support::{cli, env};
        let d = test_dir::TestDir::new("cli-completions-command");
        let (code, out, err) = cli(&["completions", "fish"], env(&d));
        assert_eq!((code, err.as_str()), (0, ""));
        assert!(out.starts_with("# fish completion of shale") && out.contains("complete -c shale"), "{out}");
        let (code, out, _) = cli(&["completions", "zsh", "--json"], env(&d));
        assert_eq!(code, 0);
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(doc["result"]["outcome"]["script"].as_str().unwrap().starts_with("#compdef shale"));
        let (code, out, err) = cli(&["completions", "tcsh"], env(&d));
        assert_eq!((code, out.as_str()), (2, ""));
        assert!(err.contains("is not a shell with a script") && err.contains("bash, zsh, fish, powershell"), "{err}");
        assert_eq!(cli(&["completions"], env(&d)).0, 2);
    }

    /// Run `shell` with `args`; None when it is not installed.
    #[cfg(unix)]
    fn run(shell: &str, args: &[&str]) -> Option<std::process::Output> {
        std::process::Command::new(shell).args(args).output().ok()
    }

    // spec: CLI-027
    #[cfg(unix)]
    #[test]
    fn cli_027_the_scripts_are_valid_for_the_shells_that_are_installed() {
        let d = test_dir::TestDir::new("cli-completions-syntax");
        for (shell, flag) in [("bash", "-n"), ("zsh", "-n"), ("fish", "--no-execute")] {
            let file = d.join(format!("shale.{shell}"));
            std::fs::write(&file, script(shell).unwrap()).unwrap();
            let Some(out) = run(shell, &[flag, file.to_str().unwrap()]) else { continue };
            assert!(out.status.success(), "{shell}: {}", String::from_utf8_lossy(&out.stderr));
        }
    }

    // spec: CLI-027, CLI-037
    #[cfg(unix)]
    #[test]
    fn cli_027_bash_completes_groups_verbs_options_and_values_as_the_table_has_them() {
        let d = test_dir::TestDir::new("cli-completions-bash");
        let file = d.join("shale.bash");
        std::fs::write(&file, script("bash").unwrap()).unwrap();
        let complete = |words: &[&str]| -> Option<Vec<String>> {
            let cword = words.len() - 1;
            let code = format!("source '{}'; COMP_WORDS=({}); COMP_CWORD={cword}; _shale; printf '%s\\n' \"${{COMPREPLY[@]}}\"", file.display(), words.iter().map(|w| format!("'{w}'")).collect::<Vec<_>>().join(" "));
            let out = run("bash", &["-c", &code])?;
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            Some(String::from_utf8_lossy(&out.stdout).lines().map(String::from).collect())
        };
        let Some(groups) = complete(&["shale", ""]) else { return };
        for g in ["export", "publish", "import", "sync", "update", "vault", "mail", "completions", "help"] {
            assert!(groups.iter().any(|x| x == g), "{g} in {groups:?}");
        }
        assert!(complete(&["shale", "exp"]).unwrap().iter().any(|x| x == "export"));
        let verbs = complete(&["shale", "export", ""]).unwrap();
        assert!(["site", "pdf", "docx"].iter().all(|v| verbs.iter().any(|x| x == v)), "{verbs:?}");
        let opts = complete(&["shale", "export", "pdf", "--"]).unwrap();
        assert!(opts.iter().any(|o| o == "--out") && opts.iter().any(|o| o == "--json") && !opts.iter().any(|o| o == "--dry-run"), "{opts:?}");
        assert!(complete(&["shale", "export", "site", "--"]).unwrap().iter().any(|o| o == "--dry-run"));
        // the value of an option is skipped when the command is looked for
        let opts = complete(&["shale", "--vault", "x", "vault", "check", "--"]).unwrap();
        assert!(opts.iter().any(|o| o == "--fix"), "{opts:?}");
        assert_eq!(complete(&["shale", "sync", "now", "--instance", "re"]).unwrap(), ["require"]);
        assert_eq!(complete(&["shale", "completions", "p"]).unwrap(), ["powershell"]);
        // the engines of `export pdf` (CLI-037)
        assert_eq!(complete(&["shale", "export", "pdf", "A.md", "-o", "a.pdf", "--engine", ""]).unwrap(), ["builtin", "latex", "typst"]);
        assert_eq!(complete(&["shale", "export", "pdf", "A.md", "--engine", "ty"]).unwrap(), ["typst"]);
        let opts = complete(&["shale", "export", "pdf", "--"]).unwrap();
        assert!(opts.iter().any(|o| o == "--engine") && opts.iter().any(|o| o == "--template"), "{opts:?}");
    }

    // spec: CLI-037, CLI-027
    #[test]
    fn cli_027_the_engines_of_export_pdf_are_in_every_script() {
        for shell in SHELLS {
            let text = script(shell).unwrap();
            assert!(text.contains("builtin") && text.contains("latex") && text.contains("typst"), "{shell} lists the engines");
            assert!(text.contains("--engine") || text.contains("-l engine"), "{shell} knows the option");
        }
    }

    // spec: CLI-027
    #[cfg(unix)]
    #[test]
    fn cli_027_fish_completes_the_verbs_of_a_group_and_the_options_of_a_verb() {
        let d = test_dir::TestDir::new("cli-completions-fish");
        let file = d.join("shale.fish");
        std::fs::write(&file, script("fish").unwrap()).unwrap();
        let complete = |line: &str| -> Option<String> {
            let out = run("fish", &["-c", &format!("source '{}'; complete -C '{line}'", file.display())])?;
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            Some(String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let Some(verbs) = complete("shale export ") else { return };
        assert!(verbs.contains("site") && verbs.contains("pdf") && verbs.contains("docx"), "{verbs}");
        let opts = complete("shale vault check --").unwrap();
        assert!(opts.contains("--fix") && opts.contains("--json"), "{opts}");
        assert!(complete("shale ").unwrap().contains("mail"));
    }
}
