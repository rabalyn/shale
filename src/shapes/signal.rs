//! Where a device that can be either stands in the signal way (SHAPE-109), from the cables of a board as plain data. A cable leaves a
//! device at an output and comes in at an input; at a port that is both, the other end says which; with neither it has no direction.

use super::board::{End, Page};
use super::model::Way;
use super::Dir;

fn dir(page: &Page, end: &End) -> Dir {
    let End::Port { device, port } = *end else { return Dir::Both };
    page.devices[device].ports[port].dir
}

/// For each device of the page, in their order: a source when every cable with a direction leaves it, a sink when every one comes in,
/// else between. None for a device without such a cable: it is shown neutral. Only for a device whose shape says `both`.
pub fn by_cables(page: &Page) -> Vec<Option<Way>> {
    // per device: whether a cable leaves it, whether one comes in
    let mut seen = vec![(false, false); page.devices.len()];
    for cable in &page.cables {
        for (here, there) in [(&cable.from, &cable.to), (&cable.to, &cable.from)] {
            let End::Port { device, .. } = *here else { continue };
            match (dir(page, here), dir(page, there)) {
                (Dir::Out, _) | (Dir::Both, Dir::In) => seen[device].0 = true,
                (Dir::In, _) | (Dir::Both, Dir::Out) => seen[device].1 = true,
                (Dir::Both, Dir::Both) => {}
            }
        }
    }
    let way = |seen| match seen {
        (true, false) => Some(Way::Source),
        (false, true) => Some(Way::Sink),
        (true, true) => Some(Way::Between),
        (false, false) => None,
    };
    seen.into_iter().map(way).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::board::{Area, Builder, Handle, NewPort, Owner};
    use crate::shapes::label::{DeviceLabel, PortLabel};
    use crate::shapes::Cables;

    /// A page whose device `n` has the ports `in`, `out` and `both`, with the cables `(from, to)` named as `n:port`.
    fn page(devices: usize, cables: &[(&str, &str)]) -> Vec<Option<Way>> {
        let h = |raw: String| Handle::new(raw);
        let area = Area { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
        let mut b = Builder::default();
        let at = b.page(h("page".into()), None);
        for n in 0..devices {
            let label = DeviceLabel { device: "s/f/a".into(), article: None, set: "1".into(), origin: None, maker: None, maker_url: None, details: None, object: None };
            let Some(device) = b.device(at, h(n.to_string()), area, &label) else { panic!("device {n}") };
            for (port, dir) in [("in", Dir::In), ("out", Dir::Out), ("both", Dir::Both)] {
                let label = PortLabel { port: port.into(), label: None, kinds: vec!["other".into()], dir, cables: Cables::Several, protocol: None, slot: None, object: None };
                b.port(at, Owner::One(device), NewPort { handle: h(format!("{n}:{port}")), area, label: &label });
            }
        }
        for (i, (from, to)) in cables.iter().enumerate() {
            b.cable(at, h(format!("cable {i}")), Some(h(from.to_string())), Some(h(to.to_string())));
        }
        by_cables(&b.finish().0.pages[0])
    }

    // spec: SHAPE-109
    #[test]
    fn shape_109_a_device_that_can_be_either_is_placed_by_the_cables_with_a_direction() {
        use Way::{Between, Sink, Source};
        assert_eq!(page(2, &[]), [None, None], "without cables it is neutral");
        assert_eq!(page(2, &[("0:out", "1:in")]), [Some(Source), Some(Sink)]);
        assert_eq!(page(2, &[("1:in", "0:out")]), [Some(Source), Some(Sink)], "the way it was drawn says nothing");
        assert_eq!(page(3, &[("0:out", "1:in"), ("1:out", "2:in")]), [Some(Source), Some(Between), Some(Sink)]);
        assert_eq!(page(2, &[("0:both", "1:in")]), [Some(Source), Some(Sink)], "the other end says it");
        assert_eq!(page(2, &[("0:both", "1:out")]), [Some(Sink), Some(Source)]);
        assert_eq!(page(2, &[("0:both", "1:both")]), [None, None], "a network cable has no direction");
        assert_eq!(page(2, &[("0:both", "1:both"), ("0:out", "1:in")]), [Some(Source), Some(Sink)]);
        assert_eq!(page(1, &[("0:out", "0:in")]), [Some(Between)]);
        assert_eq!(page(1, &[("0:in", "elsewhere")]), [Some(Sink)], "a loose end");
    }
}
