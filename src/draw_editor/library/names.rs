//! The words a person reads for the kinds of ports and the roles of shapes: in the lines and in the filters (SHAPE-019).

use crate::i18n::tr;
use crate::shapes::board_file::Refused;
use crate::shapes::kind_name;

/// The name of a kind of port: LAN for ethernet, an unknown kind its id, empty for `other`.
pub fn shown_kind(kind: &str) -> &str {
    if kind == "ethernet" {
        "LAN"
    } else {
        kind_name(kind)
    }
}

/// The name of a kind in the filter, which also offers `other`.
pub fn kind_choice(kind: &str) -> String {
    let name = shown_kind(kind);
    if name.is_empty() {
        tr("shapes-kind-other")
    } else {
        name.to_string()
    }
}

/// The name of a role (SHAPE-007).
pub fn role_name(role: &str) -> String {
    match role {
        "encoder" => tr("shapes-role-encoder"),
        "decoder" => tr("shapes-role-decoder"),
        "transmitter" => tr("shapes-role-transmitter"),
        "receiver" => tr("shapes-role-receiver"),
        "matrix" => tr("shapes-role-matrix"),
        "switcher" => tr("shapes-role-switcher"),
        "scaler" => tr("shapes-role-scaler"),
        "player" => tr("shapes-role-player"),
        "recorder" => tr("shapes-role-recorder"),
        "amplifier" => tr("shapes-role-amplifier"),
        "audio-processor" => tr("shapes-role-audio-processor"),
        "control-processor" => tr("shapes-role-control-processor"),
        "control-panel" => tr("shapes-role-control-panel"),
        "display" => tr("shapes-role-display"),
        "projector" => tr("shapes-role-projector"),
        "camera" => tr("shapes-role-camera"),
        "microphone" => tr("shapes-role-microphone"),
        "loudspeaker" => tr("shapes-role-loudspeaker"),
        "plate" => tr("shapes-role-plate"),
        "board" => tr("shapes-role-board"),
        "manager" => tr("shapes-role-manager"),
        "switch" => tr("shapes-role-switch"),
        "router" => tr("shapes-role-router"),
        "firewall" => tr("shapes-role-firewall"),
        "access-point" => tr("shapes-role-access-point"),
        "server" => tr("shapes-role-server"),
        "storage" => tr("shapes-role-storage"),
        "rack" => tr("shapes-role-rack"),
        "patch-panel" => tr("shapes-role-patch-panel"),
        "virtual-machine" => tr("shapes-role-virtual-machine"),
        "cloud" => tr("shapes-role-cloud"),
        "symbol" => tr("shapes-role-symbol"),
        "other" => tr("shapes-role-other"),
        unknown => unknown.to_string(),
    }
}

/// The sentence for a file that takes no shape, or did not take this one.
pub fn refusal(why: Refused) -> String {
    match why {
        Refused::ReadOnly => tr("shapes-refused-canvas"),
        Refused::Unreadable => tr("shapes-refused-unreadable"),
        Refused::Full => tr("shapes-refused-full"),
        Refused::Gone => tr("shapes-refused-gone"),
        Refused::Changed => tr("shapes-refused-changed"),
        // no panel sends such a request yet; it brings its own sentence
        #[cfg(test)]
        Refused::NotStored(_) => tr("shapes-refused-canvas"),
    }
}
