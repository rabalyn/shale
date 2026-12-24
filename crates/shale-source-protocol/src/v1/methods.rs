//! The method names of protocol 1 (EXT-003). There is no `secret/get`: an extension never gets a password
//! (ADR-0056, decisions 3 and 5).

/// Both sides, first: protocol versions, features, the extension's identity (EXT-004).
pub const HELLO: &str = "ssp/hello";
/// The host's heartbeat (EXT-002): a request with no params that the extension answers with any result.
pub const PING: &str = "ssp/ping";

// host to extension, requests
pub const SYNC: &str = "sync";
pub const FETCH: &str = "fetch";
pub const INVOKE: &str = "invoke";
pub const SEARCH: &str = "search";
pub const REMOTE_SEARCH: &str = "remote_search";
pub const TASKS_CANCEL: &str = "tasks/cancel";
pub const USAGE: &str = "usage";
pub const USAGE_CLEAR: &str = "usage/clear";
/// Feature `vault-retire` (EXT-102): the host's cleanup asks the add-on to retire what is older than the horizon.
pub const USAGE_PRUNE: &str = "usage/prune";
/// The action of `invoke` (not a method) that the host sends when an account is removed (ZAM-010, EXT-104): the add-on drops what it
/// kept of the account (its state, the retired ids, what it knows of the people of its tickets). The notes are the host's and stay.
pub const ACCOUNT_REMOVED: &str = "account_removed";

/// Feature `importers` (EXT-146): run the importer on the checked input folder; the answer is the first page of proposals.
pub const IMPORTER_RUN: &str = "importer/run";
/// Feature `importers` (EXT-146): the next page of proposals of the run.
pub const IMPORTER_ENTRIES: &str = "importer/entries";

// extension to host, notifications
pub const CHANGES: &str = "changes";
pub const PROGRESS: &str = "progress";
pub const NOTIFY: &str = "notify";

// extension to host, requests for host services
pub const OAUTH_START: &str = "oauth/start";
pub const VAULT_PROPOSE: &str = "vault/propose";
pub const BLOB_PUT: &str = "blob/put";
pub const NET_CONNECT: &str = "net/connect";
pub const HTTP_REQUEST: &str = "http/request";
/// Feature `http-read` (EXT-110): a chunk of the add-on's own big `http/request` answer, kept in the host's spool.
pub const HTTP_READ: &str = "http/read";
/// Feature `vault-retire` (EXT-102): the notes of an account, as identity keys, list keys and dates.
pub const VAULT_LIST: &str = "vault/list";
/// Feature `vault-retire` (EXT-102): trash a note or replace its owned parts and anonymize the rest.
pub const VAULT_RETIRE: &str = "vault/retire";
/// Feature `vault-state` (EXT-103): `get` and `set` of small per-vault values.
pub const VAULT_STATE: &str = "vault/state";
/// Feature `device-state` (EXT-485): documents the host keeps on this computer for the add-on.
pub const DEVICE_STATE: &str = "device/state";

// both ways, notifications: the bytes of a stream opened by `net/connect` (EXT-061)
/// A chunk of the stream's bytes (`NetData`).
pub const NET_DATA: &str = "net/data";
/// The receiver has taken this many bytes of the stream and the sender may send that many more (`NetAck`).
pub const NET_ACK: &str = "net/ack";
/// The stream ends (`NetClose`); either side may say it, and says nothing more on that stream. The host's carries a `reason` when a limit ended it.
pub const NET_CLOSE: &str = "net/close";

/// Every method of the protocol, for the host's check of what an extension sends.
pub const ALL: [&str; 27] = [
    HELLO,
    PING,
    SYNC,
    FETCH,
    INVOKE,
    SEARCH,
    REMOTE_SEARCH,
    TASKS_CANCEL,
    USAGE,
    USAGE_CLEAR,
    USAGE_PRUNE,
    CHANGES,
    PROGRESS,
    NOTIFY,
    OAUTH_START,
    VAULT_PROPOSE,
    BLOB_PUT,
    NET_CONNECT,
    HTTP_REQUEST,
    HTTP_READ,
    VAULT_LIST,
    VAULT_RETIRE,
    VAULT_STATE,
    DEVICE_STATE,
    NET_DATA,
    NET_ACK,
    NET_CLOSE,
];

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-102
    #[test]
    fn ext_003_the_method_names_are_the_agreed_ones() {
        assert_eq!(ALL.len(), 27);
        for (m, name) in ALL.iter().zip([
            "ssp/hello",
            "ssp/ping",
            "sync",
            "fetch",
            "invoke",
            "search",
            "remote_search",
            "tasks/cancel",
            "usage",
            "usage/clear",
            "usage/prune",
            "changes",
            "progress",
            "notify",
            "oauth/start",
            "vault/propose",
            "blob/put",
            "net/connect",
            "http/request",
            "http/read",
            "vault/list",
            "vault/retire",
            "vault/state",
            "device/state",
            "net/data",
            "net/ack",
            "net/close",
        ]) {
            assert_eq!(*m, name);
        }
    }

    #[test]
    fn ext_003_there_is_no_secret_get_method() {
        for m in ALL {
            assert!(!m.starts_with("secret"), "{m}: an extension never gets a password (ADR-0056)");
        }
        assert!(!ALL.contains(&"secret/get"));
    }
}
