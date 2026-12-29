//! The name of a command of the accounts of the chat (#1464, CRASH-012): one value that the add-on that runs the commands and the host that shows their answers both use,
//! so that neither side spells it. Where a name crosses the line between the two as text (the `Failed` event of the add-on, shown as "sign in: …"), it is the same names; a
//! name this version does not know (an older or a newer add-on) is [`AccountCommand::Other`] and is only passed on, never refused.

use serde::{Deserialize, Serialize};
use std::fmt;

/// A command of the accounts of the chat.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum AccountCommand {
    /// look up which Matrix versions a server speaks
    ServerVersions,
    SignIn,
    CancelSignIn,
    /// bring the accounts of earlier runs back
    Restore,
    ListAccounts,
    WhoAmI,
    SignOut,
    /// remove an account on this computer only
    ForgetLocally,
    /// empty the media cache of an account
    ClearMedia,
    StartChat,
    StopChat,
    /// a command of an open account's chat
    Chat,
    /// the sending settings
    SendingSettings,
    /// keep a renewed sign-in
    KeepSignIn,
    /// a name this version does not know: from an older or a newer add-on
    Other(String),
}

impl AccountCommand {
    /// The known commands, each with its name (the names are the ones the messages have always shown).
    const NAMES: [(AccountCommand, &'static str); 14] = [
        (AccountCommand::ServerVersions, "server versions"),
        (AccountCommand::SignIn, "sign in"),
        (AccountCommand::CancelSignIn, "cancel sign-in"),
        (AccountCommand::Restore, "restore"),
        (AccountCommand::ListAccounts, "list accounts"),
        (AccountCommand::WhoAmI, "who am I"),
        (AccountCommand::SignOut, "sign out"),
        (AccountCommand::ForgetLocally, "forget locally"),
        (AccountCommand::ClearMedia, "clear media cache"),
        (AccountCommand::StartChat, "start chat"),
        (AccountCommand::StopChat, "stop chat"),
        (AccountCommand::Chat, "chat"),
        (AccountCommand::SendingSettings, "sending settings"),
        (AccountCommand::KeepSignIn, "keep the sign-in"),
    ];

    /// The name of the command, as it is written in messages and on the wire.
    pub fn name(&self) -> &str {
        match self {
            AccountCommand::Other(name) => name,
            known => Self::NAMES.iter().find(|(c, _)| c == known).map_or("", |(_, name)| *name),
        }
    }

    /// The command of `name`; a name that is not known is [`AccountCommand::Other`] (a newer or an older add-on is no error).
    pub fn from_name(name: &str) -> AccountCommand {
        Self::NAMES.iter().find(|(_, n)| *n == name).map_or_else(|| AccountCommand::Other(name.to_string()), |(c, _)| c.clone())
    }

    /// Every command that this version knows.
    pub fn known() -> impl Iterator<Item = AccountCommand> {
        Self::NAMES.into_iter().map(|(c, _)| c)
    }
}

impl fmt::Display for AccountCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl From<String> for AccountCommand {
    fn from(name: String) -> AccountCommand {
        AccountCommand::from_name(&name)
    }
}

impl From<AccountCommand> for String {
    fn from(command: AccountCommand) -> String {
        command.name().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-151
    #[test]
    fn every_known_command_has_its_own_name_that_reads_back_and_an_unknown_name_is_passed_on() {
        let mut names = std::collections::BTreeSet::new();
        for command in AccountCommand::known() {
            assert!(!command.name().is_empty() && names.insert(command.name().to_string()), "{command:?}");
            assert_eq!(AccountCommand::from_name(command.name()), command);
            assert_eq!(serde_json::from_str::<AccountCommand>(&serde_json::to_string(&command).unwrap()).unwrap(), command, "on the wire it is its name");
            assert_eq!(command.to_string(), command.name());
        }
        assert_eq!(names.len(), 14);
        let newer: AccountCommand = serde_json::from_str("\"rotate keys\"").expect("a name of a newer add-on is no error");
        assert_eq!(newer, AccountCommand::Other("rotate keys".into()));
        assert_eq!((newer.name(), newer.to_string()), ("rotate keys", "rotate keys".to_string()));
        assert_eq!(serde_json::to_string(&newer).unwrap(), "\"rotate keys\"", "and it goes back out as it came in");
    }
}
