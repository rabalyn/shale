//! Whether a package fits this Shale: built from the same tag (EXT-030), a protocol the host speaks (EXT-030), and
//! whether an update asks the person again because it wants more than the installed version (EXT-028).

use shale_source_protocol::{Capabilities, ProtocolRange, ProtocolVersion};

/// Whether an add-on whose manifest says `range` can talk to a host that speaks `host`: some version `h` of the
/// host's list with `min(h, range.max)` of the same major as `h` and not below `range.min` (the highest common major
/// wins and its minor is the lower of the two, as in `negotiate`, EXT-004).
pub fn speaks(range: &ProtocolRange, host: &[ProtocolVersion]) -> bool {
    host.iter().any(|&h| {
        let common = h.min(range.max);
        common.major == h.major && common >= range.min
    })
}

/// `Err` with the reason when `version` is not the version of the running Shale (add-ons are built from the same tag).
pub fn same_tag(version: &str, shale_version: &str) -> Result<(), String> {
    if version == shale_version {
        Ok(())
    } else {
        Err(format!("it is built for Shale {version}, and this is Shale {shale_version}: add-ons are built from the same tag as the app"))
    }
}

/// The capabilities that `new` has on and `old` has off, by the names the manifest uses, in a fixed order.
pub fn widened(old: &Capabilities, new: &Capabilities) -> Vec<&'static str> {
    [("network", old.network, new.network), ("oauth", old.oauth, new.oauth), ("programs", old.programs, new.programs), ("notify", old.notify, new.notify), ("archive", old.archive, new.archive), ("compose", old.compose, new.compose)]
        .into_iter()
        .filter(|&(_, was, now)| now && !was)
        .map(|(name, _, _)| name)
        .collect()
}
