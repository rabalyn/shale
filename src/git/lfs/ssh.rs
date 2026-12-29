//! `git-lfs-authenticate` over ssh, as git-lfs asks an ssh remote for its LFS server (SEC-105): the same ssh command and
//! the same connection broker as git over ssh (SEC-076), and no shell on this computer.

use super::super::confine;
use super::server::SshRemote;
use super::*;
use std::io::Read;

/// The most that is read of what the server says.
const MAX_SAID: u64 = 64 << 10;

/// What the server answered.
pub(super) struct Answer {
    /// the address of its LFS server
    pub href: Option<String>,
    /// header lines for that address (they sign the person in)
    pub headers: Vec<String>,
}

/// The words of an ssh command line, read as git's shell reads them: quotes, backslashes and a leading `~/`. Anything that a
/// shell would do more with (a pipe, a variable, a pattern) is an error in words: Shale starts no shell.
pub(super) fn split_words(command: &str, home: Option<&str>) -> Result<Vec<String>, String> {
    let cannot = || format!("Shale cannot split the ssh command into words without a shell, so the Git LFS files were not moved: {command}");
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => words.extend(word.take()),
            '\'' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next().ok_or_else(cannot)? {
                        '\'' => break,
                        c => w.push(c),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_default();
                loop {
                    match chars.next().ok_or_else(cannot)? {
                        '"' => break,
                        '\\' if matches!(chars.peek(), Some('"' | '\\' | '$' | '`')) => w.extend(chars.next()),
                        '$' | '`' => return Err(cannot()),
                        c => w.push(c),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(chars.next().ok_or_else(cannot)?),
            '~' if word.is_none() && matches!(chars.peek(), Some('/')) => word = Some(home.ok_or_else(cannot)?.to_string()),
            ';' | '&' | '|' | '<' | '>' | '(' | ')' | '$' | '`' | '*' | '?' | '[' | '\n' | '\r' | '\0' => return Err(cannot()),
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    // `NAME=value ssh` sets a variable, which only a shell does
    if words.first().is_none_or(|first| first.contains('=')) {
        return Err(cannot());
    }
    Ok(words)
}

/// The command `git-lfs-authenticate` on the ssh server of `remote`. `None`: the server does not know it.
pub(super) fn authenticate(git: &Git, vault: &Path, remote: &SshRemote, operation: &str) -> Result<Option<Answer>, String> {
    let args: &[&OsStr] = args!["ls-remote", remote.url];
    let plan = confine::plan(git, vault, args);
    if let Some(why) = crate::sandbox::refused_start(git.program.as_os_str(), &plan.policy) {
        return Err(format!("ssh was not started: {why}"));
    }
    let vetted = vet(vault, args).map_err(|denial| match denial {
        Denial::Reason(why) => why,
        Denial::Untrusted => "the repository is not trusted".to_string(),
    })?;
    let pins = git.pins(&vetted);
    let home = git.env_value("HOME").or_else(|| git.env_value("USERPROFILE")).and_then(|h| h.into_string().ok());
    let program = split_words(&git.ssh_base(&pins), home.as_deref())?.swap_remove(0);
    let (command, net) = git.start_as(Path::new(&program), &plan)?;
    let net = net.ok_or("the address of the remote is not one Shale connects to over ssh")?;
    let words = split_words(&git.relay_command(&pins, &net.socket)?, home.as_deref())?;
    let mut command = git.finish_command(command);
    command.args(&words[1..]);
    if let Some(port) = remote.port {
        command.arg("-p").arg(port.to_string());
    }
    command.arg(remote.user.as_ref().map_or_else(|| remote.host.clone(), |user| format!("{user}@{}", remote.host)));
    command.arg(format!("git-lfs-authenticate {} {operation}", remote.path));
    run(&mut command)
}

fn run(command: &mut Command) -> Result<Option<Answer>, String> {
    let mut child = crate::program::spawn(command).map_err(|e| format!("ssh could not be started ({e})"))?;
    let errors = child.stderr.take().map(|mut e| {
        std::thread::spawn(move || {
            let mut said = Vec::new();
            let _ = (&mut e).take(MAX_SAID).read_to_end(&mut said);
            let _ = std::io::copy(&mut e, &mut std::io::sink());
            said
        })
    });
    let mut out = Vec::new();
    let read = child.stdout.take().map(|mut o| (&mut o).take(MAX_SAID + 1).read_to_end(&mut out).and_then(|_| std::io::copy(&mut o, &mut std::io::sink())));
    let status = child.wait().map_err(|e| format!("ssh did not end well ({e})"))?;
    let said = errors.and_then(|t| t.join().ok()).unwrap_or_default();
    let said = String::from_utf8_lossy(&said);
    if !status.success() {
        // 255 is ssh's own failure (the host key, the login): never a reason to try another way
        if status.code() != Some(255) && (status.code() == Some(127) || said.contains("git-lfs-authenticate")) {
            return Ok(None);
        }
        return Err(format!("could not ask the server for its Git LFS address over ssh: {}", super::batch::words(&hide_passwords(&said))));
    }
    if let Some(Err(e)) = read {
        return Err(format!("the answer of the server over ssh could not be read ({e})"));
    }
    if out.len() as u64 > MAX_SAID {
        return Err("the answer of the server over ssh is too long".to_string());
    }
    parse(&out).map(Some)
}

/// The JSON of `git-lfs-authenticate`.
pub(super) fn parse(text: &[u8]) -> Result<Answer, String> {
    let value: serde_json::Value = serde_json::from_slice(text).map_err(|_| "the server's answer over ssh is not one of Git LFS".to_string())?;
    let href = value.get("href").and_then(serde_json::Value::as_str).map(|h| h.trim_end_matches('/').to_string()).filter(|h| !h.is_empty());
    Ok(Answer { href, headers: super::batch::headers(value.get("header"))? })
}
