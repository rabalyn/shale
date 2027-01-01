//! The one table of commands (CLI-002): their words, arguments, options, help texts and `--dry-run`
//! support and where it runs (CLI-010). The parser, `shale help` and `--help`, the completions and the list of actions
//! over IPC (`actions/list`) are read from it; nothing else names a command.

/// An option of a command (or a global one).
#[derive(Debug, PartialEq, Eq)]
pub struct Opt {
    /// the name after `--`, which is also its key in an invocation
    pub long: &'static str,
    pub short: Option<char>,
    /// the name of its value, `None` for a flag
    pub value: Option<&'static str>,
    pub help: &'static str,
    /// the command cannot do without it
    pub required: bool,
}

/// A positional argument of a command.
#[derive(Debug, PartialEq, Eq)]
pub struct Arg {
    pub name: &'static str,
    pub required: bool,
    /// takes all the rest (only the last argument)
    pub many: bool,
}

/// A command.
#[derive(Debug, PartialEq, Eq)]
pub struct Command {
    /// the action's id everywhere (`export.site`)
    pub id: &'static str,
    /// what is typed (`export site`)
    pub words: &'static [&'static str],
    pub help: &'static str,
    pub args: &'static [Arg],
    pub options: &'static [Opt],
    /// whether `--dry-run` means something here (CLI-003)
    pub dry_run: bool,
    /// where it runs when a Shale window runs too (CLI-010)
    pub placement: Placement,
    /// whether an AI tool may call it through `shale mcp` (CLI-028, CLI-029)
    pub tool: Tool,
}

/// What `shale mcp` makes of a command (CLI-029).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// not a tool: it is of no use to an AI tool (the completion scripts, the server itself)
    No,
    /// a tool that only reads, or fetches what Shale fetches on its own (mail): it runs at once
    Read,
    /// a tool that writes files, the vault, the remote or the program (marked destructive in the catalogue): the Shale
    /// window asks the person first, and without a window it is refused
    Confirm,
}

/// Where a command runs when a Shale window runs (CLI-010, CLI-035). `--instance require` and `start` send every
/// command to the window; `never` none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// only in the command's own process: it asks nothing of the window and needs nothing from it (`status`, `completions`)
    Local,
    /// in the command's own process: it reads files, and the window is not in its way (`--instance require` sends it)
    Cli,
    /// in the window when it has the vault of the command open, else in the command's process under the vault lock
    Vault,
    /// in the window whenever one runs, else in the command's process under `instance.lock`
    App,
}

/// The options every command takes (CLI-003). `--dry-run` is among them in the parser but only
/// valid for a command whose `dry_run` is set.
pub const GLOBALS: &[Opt] = &[
    Opt { long: "vault", short: None, value: Some("folder"), help: "the vault to act on (default: the vault of the source path, of the current folder, or of the running Shale)", required: false },
    Opt { long: "json", short: None, value: None, help: "print one JSON document instead of text", required: false },
    Opt { long: "quiet", short: Some('q'), value: None, help: "no progress and no warnings on stderr (errors stay)", required: false },
    Opt { long: "dry-run", short: None, value: None, help: "say what would be done and change nothing (only commands that say so)", required: false },
    Opt { long: "instance", short: None, value: Some("mode"), help: "auto (default), require, never or start: whether to use a running Shale", required: false },
    Opt { long: "wait", short: None, value: None, help: "wait for a busy task or lock instead of ending with exit 6", required: false },
];

const OUT: Opt = Opt { long: "out", short: Some('o'), value: Some("file"), help: "the file to write", required: true };

/// `--web-images` (EDIT-186, CLI-036): the exports' box "Include images from the web", off by default.
const WEB_IMAGES: Opt = Opt { long: "web-images", short: None, value: None, help: "download the images that notes link from the web and include them (off: they stay links)", required: false };

/// `--no-notices` (SHAPE-113): the exports' switch "Notices of manufacturers", on unless this says otherwise.
const NO_NOTICES: Opt = Opt { long: "no-notices", short: None, value: None, help: "without the line below a drawing that names the manufacturers of its shapes", required: false };

/// `--replace` (DATA-016, #1387): an export does not replace a file that is there, unless this says it may.
const REPLACE: Opt = Opt { long: "replace", short: None, value: None, help: "replace the file if it is there (without it the command ends with exit 1 and writes nothing)", required: false };

/// `--engine` and `--template` of `export pdf` (CLI-037): the engine choice of the PDF dialog and its template.
const ENGINE: Opt = Opt { long: "engine", short: None, value: Some("engine"), help: "builtin (default), latex or typst: what makes the PDF", required: false };
const TEMPLATE: Opt = Opt { long: "template", short: None, value: Some("template"), help: "latex: set/kind of the vault's template sets; typst: thesis, pub or beamer (Thesis, Article, Slides; a folder takes no slides)", required: false };

pub const COMMANDS: &[Command] = &[
    Command {
        id: "export.site",
        words: &["export", "site"],
        help: "write the site of the vault (Hugo) to a folder, without pushing it",
        args: &[Arg { name: "out", required: true, many: false }],
        options: &[WEB_IMAGES, NO_NOTICES],
        dry_run: true,
        placement: Placement::Cli,
        tool: Tool::Confirm,
    },
    Command {
        id: "export.addon",
        words: &["export", "addon"],
        help: "write what a sink of an add-on would send, as files in a folder, without sending it and with no network; the sink is named by its own word (`shale export <word> <out>`)",
        args: &[Arg { name: "sink", required: true, many: false }, Arg { name: "out", required: true, many: false }],
        options: &[],
        dry_run: true,
        placement: Placement::Cli,
        tool: Tool::Confirm,
    },
    Command {
        id: "publish.addon",
        words: &["publish", "addon"],
        help: "push the notes a sink of an add-on chooses to where it sends them, as `push` does; the sink is named by its own word (`shale publish <word>`); exit 0 done, 3 partly, 1 failed, 4 no login",
        args: &[Arg { name: "sink", required: true, many: false }],
        options: &[
            Opt { long: "password-stdin", short: None, value: None, help: "read the password from the standard input and put it into the keyring", required: false },
            Opt { long: "cookie-stdin", short: None, value: None, help: "read the browser session cookies from the standard input and put them into the keyring (a login by session cookie)", required: false },
            Opt { long: "only", short: None, value: Some("note"), help: "push only this note, a path in the vault (repeat it for more notes)", required: false },
        ],
        dry_run: true,
        placement: Placement::Cli,
        tool: Tool::Confirm,
    },
    Command {
        id: "push",
        words: &["push"],
        help: "push the notes the sink's rules choose to where an add-on sends them (<add-on>/<sink>); exit 0 done, 3 partly, 1 failed, 4 no login",
        args: &[Arg { name: "sink", required: true, many: false }],
        options: &[
            Opt { long: "password-stdin", short: None, value: None, help: "read the password from the standard input and put it into the keyring", required: false },
            Opt { long: "cookie-stdin", short: None, value: None, help: "read the browser session cookies from the standard input and put them into the keyring", required: false },
            Opt { long: "only", short: None, value: Some("note"), help: "push only this note, a path in the vault (repeat it for more notes)", required: false },
        ],
        dry_run: true,
        placement: Placement::Cli,
        tool: Tool::Confirm,
    },
    Command {
        id: "export.pdf",
        words: &["export", "pdf"],
        help: "write a note, or a folder as one book, as a PDF",
        args: &[Arg { name: "source", required: true, many: false }],
        options: &[OUT, WEB_IMAGES, ENGINE, TEMPLATE, REPLACE, NO_NOTICES],
        dry_run: false,
        placement: Placement::Cli,
        tool: Tool::Confirm,
    },
    Command {
        id: "export.docx",
        words: &["export", "docx"],
        help: "write a note as a Word file (needs pandoc)",
        args: &[Arg { name: "note", required: true, many: false }],
        options: &[OUT, WEB_IMAGES, REPLACE],
        dry_run: false,
        placement: Placement::Cli,
        tool: Tool::Confirm,
    },
    Command {
        id: "publish.site",
        words: &["publish", "site"],
        help: "publish the site of the vault to its publish remote",
        args: &[],
        options: &[
            Opt { long: "take-over", short: None, value: None, help: "take over a target that another vault published to", required: false },
            Opt { long: "without-notes", short: None, value: None, help: "publish although the site has no note and an earlier site is there", required: false },
            Opt { long: "confirm-target", short: None, value: None, help: "confirm on this computer that the vault publishes to the address of its settings", required: false },
            Opt { long: "personal-data-checked", short: None, value: None, help: "publish although the notes hold what looks like personal data; you have checked it", required: false },
            NO_NOTICES,
        ],
        dry_run: true,
        placement: Placement::App,
        tool: Tool::Confirm,
    },
    Command {
        id: "import.files",
        words: &["import", "files"],
        help: "import mails, events, notes, pictures, PDFs, sounds, videos and other files as the Import dialog does",
        args: &[Arg { name: "files", required: true, many: true }],
        options: &[
            Opt { long: "folder", short: None, value: Some("folder"), help: "the vault folder for the new notes (/ is the vault itself)", required: true },
            Opt { long: "tag", short: None, value: Some("tag"), help: "a tag for the new notes (repeat it, or separate tags with commas)", required: false },
        ],
        dry_run: true,
        placement: Placement::Vault,
        tool: Tool::Confirm,
    },
    Command {
        id: "import.addon",
        words: &["import", "addon"],
        help:
            "import a source (a folder or an archive) with an importer of an add-on as a new folder of notes; the importer is named by its key, <add-on>/<importer>, or by its own word (`shale import <word> <source> --folder <new folder>`)",
        args: &[Arg { name: "importer", required: true, many: false }, Arg { name: "source", required: true, many: false }],
        options: &[Opt { long: "folder", short: None, value: Some("folder"), help: "a new vault folder for the notes (it must not exist yet)", required: true }],
        dry_run: true,
        placement: Placement::Vault,
        tool: Tool::Confirm,
    },
    Command {
        id: "vault.check",
        words: &["vault", "check"],
        help: "list the files and folders whose names break on another system; --fix renames them and updates the links",
        args: &[],
        options: &[Opt { long: "fix", short: None, value: None, help: "rename what the check found to portable names, with the links to it (needs the vault lock)", required: false }],
        dry_run: false,
        placement: Placement::Cli,
        tool: Tool::Read,
    },
    Command {
        id: "mail.fetch",
        words: &["mail", "fetch"],
        help: "fetch new IMAP mail into the local mail store (all accounts, or the one named)",
        args: &[Arg { name: "account", required: false, many: false }],
        options: &[],
        dry_run: false,
        placement: Placement::App,
        tool: Tool::Read,
    },
    Command {
        id: "typst-template.install",
        words: &["typst-template", "install"],
        help: "install a template of the Typst Universe catalogue as the PDF dialog's Install button does (pinned, checked, no plugins)",
        args: &[Arg { name: "entry", required: true, many: false }],
        options: &[],
        dry_run: true,
        placement: Placement::App,
        tool: Tool::Confirm,
    },
    Command {
        id: "completions",
        words: &["completions"],
        help: "print the completion script of a shell (bash, zsh, fish or powershell)",
        args: &[Arg { name: "shell", required: true, many: false }],
        options: &[],
        dry_run: false,
        placement: Placement::Local,
        tool: Tool::No,
    },
    Command { id: "update.check", words: &["update", "check"], help: "ask whether a newer Shale was released", args: &[], options: &[], dry_run: false, placement: Placement::Cli, tool: Tool::Read },
    Command { id: "update.install", words: &["update", "install"], help: "download, verify and install the newest Shale over this one", args: &[], options: &[], dry_run: true, placement: Placement::App, tool: Tool::Confirm },
    Command { id: "sync.now", words: &["sync", "now"], help: "sync the vault with git now: commit, fetch, merge and push", args: &[], options: &[], dry_run: false, placement: Placement::Vault, tool: Tool::Confirm },
    Command {
        id: "sync.drop-folder",
        words: &["sync", "drop-folder"],
        help: "say that a drive or share inside the vault that is away or empty is meant to go: the next sync takes the files that are not in it for deleted",
        args: &[Arg { name: "folder", required: true, many: false }],
        options: &[],
        dry_run: false,
        placement: Placement::Cli,
        tool: Tool::Confirm,
    },
    Command { id: "sync.status", words: &["sync", "status"], help: "say whether the vault is a git repository, its remote and what a sync would do", args: &[], options: &[], dry_run: false, placement: Placement::Cli, tool: Tool::Read },
    Command {
        id: "mcp",
        words: &["mcp"],
        help: "serve the tools of Shale to an AI tool over stdin and stdout (MCP; off until Settings → Data → AI tools is on)",
        args: &[],
        options: &[],
        dry_run: false,
        placement: Placement::Local,
        tool: Tool::No,
    },
    Command {
        id: "capture",
        words: &["capture"],
        help: "open the capture window of the template with that key in the running Shale (the text is its selection); --list prints the keys",
        args: &[Arg { name: "key", required: false, many: false }, Arg { name: "text", required: false, many: true }],
        options: &[Opt { long: "list", short: None, value: None, help: "print the keys and names of the capture templates of the running Shale, one per line", required: false }],
        dry_run: false,
        placement: Placement::App,
        tool: Tool::No,
    },
    Command { id: "status", words: &["status"], help: "say what the running Shale is doing: its version, its vault and its busy tasks", args: &[], options: &[], dry_run: false, placement: Placement::Local, tool: Tool::Read },
];

/// The commands named by `words` (one or two words).
pub fn find(words: &[&str]) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.words == words)
}

/// The words that start a command: a first argument that is one of them is a command and not a vault folder.
pub fn is_group(word: &str) -> bool {
    word == "help" || COMMANDS.iter().any(|c| c.words[0] == word)
}

/// The subcommands of a group, in table order.
pub fn of_group(group: &str) -> Vec<&'static Command> {
    COMMANDS.iter().filter(|c| c.words[0] == group).collect()
}

impl Command {
    /// The entry of this command in the catalogue over the socket (`actions/list`, CLI-016) and for MCP (CLI-028).
    pub fn catalogue(&self) -> serde_json::Value {
        let option = |o: &Opt| serde_json::json!({ "name": o.long, "short": o.short.map(String::from), "value": o.value, "help": o.help, "required": o.required });
        serde_json::json!({
            "id": self.id,
            "words": self.words,
            "help": self.help,
            "args": self.args.iter().map(|a| serde_json::json!({ "name": a.name, "required": a.required, "many": a.many })).collect::<Vec<_>>(),
            "options": self.options.iter().map(option).collect::<Vec<_>>(),
            "dryRun": self.dry_run,
            "placement": format!("{:?}", self.placement).to_lowercase(),
            "tool": format!("{:?}", self.tool).to_lowercase(),
        })
    }

    /// `export site <out>`: the words and the arguments as the usage line shows them.
    pub fn usage(&self) -> String {
        let mut s = format!("shale {}", self.words.join(" "));
        for a in self.args {
            let name = if a.many { format!("{}…", a.name) } else { a.name.to_string() };
            s.push_str(&if a.required { format!(" <{name}>") } else { format!(" [<{name}>]") });
        }
        for o in self.options {
            let flag = match (o.short, o.value) {
                (Some(c), Some(v)) => format!("-{c} <{v}>"),
                (None, Some(v)) => format!("--{} <{v}>", o.long),
                (Some(c), None) => format!("-{c}"),
                (None, None) => format!("--{}", o.long),
            };
            s.push_str(&if o.required { format!(" {flag}") } else { format!(" [{flag}]") });
        }
        if self.dry_run {
            s.push_str(" [--dry-run]");
        }
        s
    }

    /// The help of one command: its usage line, what it does, its options and the global ones.
    pub fn long_help(&self) -> String {
        let mut s = format!("{}\n\n{}\n", self.usage(), self.help);
        let globals = GLOBALS.iter().filter(|o| o.long != "dry-run" || self.dry_run);
        let rows: Vec<&Opt> = self.options.iter().chain(globals).collect();
        s.push_str("\noptions:\n");
        for o in rows {
            let names = match o.short {
                Some(c) => format!("-{c}, --{}", o.long),
                None => format!("    --{}", o.long),
            };
            let names = match o.value {
                Some(v) => format!("{names} <{v}>"),
                None => names,
            };
            s.push_str(&format!("  {names:<28} {}\n", o.help));
        }
        s
    }
}

/// The help of `shale help` and `shale --help`: every command once.
pub fn overview() -> String {
    let mut s = String::from("usage: shale [<folder>]                    open a vault\n       shale <command> [<arguments>] [<options>]\n\ncommands:\n");
    for c in COMMANDS {
        s.push_str(&format!("  {:<14} {}\n", c.words.join(" "), c.help));
    }
    s.push_str("  help [<command>]   show this, or the help of one command\n\noptions of every command: --vault <folder>, --json, -q, --dry-run (where it makes sense),\n--instance auto|require|never|start, --wait\n\nexit codes:\n");
    for e in crate::cli::exit::Exit::ALL {
        s.push_str(&format!("  {:<4} {}\n", e.code(), e.meaning()));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CLI-002
    #[test]
    fn cli_002_every_command_has_a_unique_id_that_is_its_words_with_dots() {
        for c in COMMANDS {
            assert_eq!(c.id, c.words.join("."), "{}", c.id);
            assert_eq!(COMMANDS.iter().filter(|o| o.id == c.id).count(), 1, "{} is listed once", c.id);
            assert!(!c.help.is_empty());
            // a many-argument is the last one
            assert!(c.args.iter().rev().skip(1).all(|a| !a.many), "{}", c.id);
            for o in c.options {
                assert!(GLOBALS.iter().all(|g| g.long != o.long && (o.short.is_none() || g.short != o.short)), "{} --{} shadows a global option", c.id, o.long);
            }
        }
    }

    // spec: CLI-002
    #[test]
    fn cli_002_usage_and_help_are_made_from_the_table() {
        let c = find(&["export", "pdf"]).unwrap();
        assert_eq!(c.usage(), "shale export pdf <source> -o <file> [--web-images] [--engine <engine>] [--template <template>] [--replace] [--no-notices]");
        assert_eq!(find(&["export", "site"]).unwrap().usage(), "shale export site <out> [--web-images] [--no-notices] [--dry-run]");
        let help = c.long_help();
        assert!(help.contains("a PDF") && help.contains("-o, --out <file>") && help.contains("--json"), "{help}");
        assert!(!help.contains("--dry-run"), "a command without a dry run does not offer one: {help}");
        assert!(overview().contains("export site") && overview().contains("exit codes"));
    }

    // spec: CLI-010
    #[test]
    fn cli_010_the_placement_of_every_command_is_the_one_of_the_spec() {
        let of = |id: &str| COMMANDS.iter().find(|c| c.id == id).unwrap().placement;
        for id in ["export.site", "export.pdf", "export.docx", "export.addon", "publish.addon", "push", "vault.check", "update.check", "sync.status", "sync.drop-folder"] {
            assert_eq!(of(id), Placement::Cli, "{id} runs in the CLI process");
        }
        for id in ["sync.now", "import.files", "import.addon"] {
            assert_eq!(of(id), Placement::Vault, "{id} goes to the window that has the vault open");
        }
        for id in ["publish.site", "update.install", "mail.fetch", "typst-template.install", "capture"] {
            assert_eq!(of(id), Placement::App, "{id} goes to the window whenever one runs");
        }
        for id in ["status", "completions", "mcp"] {
            assert_eq!(of(id), Placement::Local, "{id} is never sent");
        }
        assert_eq!(COMMANDS.len(), 21, "a new command names its placement here");
        // the catalogue over the socket says it too
        assert_eq!(find(&["sync", "now"]).unwrap().catalogue()["placement"], "vault");
    }

    // spec: CLI-019
    #[test]
    fn cli_019_no_command_is_a_sign_in_a_wizard_or_the_creation_of_a_key() {
        for c in COMMANDS {
            for word in c.words {
                assert!(!["login", "signin", "sign-in", "auth", "oauth", "wizard", "keygen", "connect", "token"].contains(word), "{} would start a sign-in: that is the app's (exit 7)", c.id);
            }
            for o in c.options {
                assert!(!["password", "token", "key", "secret"].contains(&o.long), "{} --{} would put a secret on the command line (CLI-017)", c.id, o.long);
            }
        }
    }

    // spec: CLI-001
    #[test]
    fn cli_001_the_groups_are_words_and_not_vault_folders() {
        for g in ["export", "publish", "vault", "update", "sync", "help"] {
            assert!(is_group(g), "{g}");
        }
        assert!(!is_group("notes") && !is_group("--vault"));
        assert_eq!(of_group("export").len(), 4);
    }
}
