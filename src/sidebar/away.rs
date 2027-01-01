//! The places of the panel icons of add-ons that are not registered (EXT-620): before the add-on is wired at a start, and while it is stopped. The layout has no
//! such icon, so nothing draws it; its place is kept here by the icons that shared its list, written back into the settings as it was, and given back when the
//! panel registers. A place is relative: the view that has most of those icons, after the one before it, else before the one behind it.

use super::{share, Item, Layout, View};
use crate::config::{RightViewCfg, SidebarCfg};
use crate::registry::Key;

/// How many places are kept. An add-on that was removed for good leaves its id in the settings file; more than these are dropped.
const MAX_AWAY: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum List {
    Ribbon,
    View,
    Hidden,
}

/// The place of one icon.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Away {
    id: String,
    list: List,
    /// the number of its view, for a view that is made again
    view: usize,
    /// the icons of its list as it was, itself included
    mates: Vec<String>,
    weight: u32,
    /// it was the shown icon of its view
    active: bool,
    /// the icon the view shows in its place; the person choosing another one keeps that
    stand_in: Option<String>,
}

impl Away {
    /// Is it still the icon the view shows, when the view shows `shown`.
    fn takes_over(&self, shown: &str) -> bool {
        self.active && self.stand_in.as_deref().is_none_or(|s| s == shown)
    }

    fn order(&self) -> (List, usize, usize) {
        (self.list, self.view, self.mates.iter().position(|m| *m == self.id).unwrap_or(0))
    }
}

/// Is the stored id the panel icon of an add-on (`panel:<addon>/<name>`).
pub(super) fn addon_panel(id: &str) -> bool {
    id.strip_prefix("panel:").is_some_and(|k| Key::parse(k).is_ok_and(|k| !k.is_core()))
}

/// The place of `id` in the stored layout, if it is in it.
fn record(cfg: &SidebarCfg, id: &str) -> Option<Away> {
    let has = |list: &[String]| list.iter().any(|i| i == id);
    let place = |list, view, mates: &[String], weight, active| Away { id: id.to_string(), list, view, mates: mates.to_vec(), weight, active, stand_in: None };
    if has(&cfg.ribbon) {
        return Some(place(List::Ribbon, 0, &cfg.ribbon, 0, false));
    }
    if let Some((n, v)) = cfg.right.iter().enumerate().find(|(_, v)| has(&v.icons)) {
        return Some(place(List::View, n, &v.icons, v.weight, v.active == id));
    }
    has(&cfg.hidden).then(|| place(List::Hidden, 0, &cfg.hidden, 0, false))
}

/// Where in `list` the icon goes.
fn index_in(list: &[&str], a: &Away) -> usize {
    let me = a.mates.iter().position(|m| *m == a.id).unwrap_or(a.mates.len());
    let find = |m: &String| list.iter().position(|i| *i == m.as_str());
    let before = a.mates[..me].iter().rev().find_map(find).map(|p| p + 1);
    before.or_else(|| a.mates.iter().skip(me + 1).find_map(find)).unwrap_or(list.len())
}

/// The view the icon goes into; none: it gets a view of its own, as it had. When the icons it shared a view with are all elsewhere, the last view.
fn view_for(views: &[Vec<&str>], a: &Away) -> Option<usize> {
    let count = |v: &[&str]| a.mates.iter().filter(|m| v.contains(&m.as_str())).count();
    let best = views.iter().enumerate().map(|(i, v)| (count(v), i)).filter(|(n, _)| *n > 0).max_by_key(|(n, i)| (*n, usize::MAX - *i)).map(|(_, i)| i);
    best.or_else(|| {
        let had_company = a.mates.iter().any(|m| *m != a.id && Item::from_id(m).is_some());
        views.len().checked_sub(1).filter(|_| had_company)
    })
}

/// Put the icon of `a` back into the stored layout.
fn write(cfg: &mut SidebarCfg, a: &Away) {
    let list = match a.list {
        List::Ribbon => &mut cfg.ribbon,
        List::Hidden => &mut cfg.hidden,
        List::View => return write_view(&mut cfg.right, a),
    };
    let at = index_in(&list.iter().map(String::as_str).collect::<Vec<_>>(), a);
    list.insert(at, a.id.clone());
}

fn write_view(right: &mut Vec<RightViewCfg>, a: &Away) {
    let views: Vec<Vec<&str>> = right.iter().map(|v| v.icons.iter().map(String::as_str).collect()).collect();
    match view_for(&views, a).map(|v| (v, index_in(&views[v], a))) {
        Some((v, at)) => {
            let view = &mut right[v];
            view.icons.insert(at, a.id.clone());
            if a.takes_over(&view.active) {
                view.active = a.id.clone();
            }
        }
        None => right.insert(a.view.min(right.len()), RightViewCfg { icons: vec![a.id.clone()], active: a.id.clone(), weight: a.weight }),
    }
}

impl Layout {
    fn view_ids(&self) -> Vec<Vec<&'static str>> {
        self.views.iter().map(|v| v.icons.iter().map(|i| i.id()).collect()).collect()
    }

    /// The layout as the settings hold it: what is drawn, with the places that are kept.
    pub(super) fn full(&self) -> SidebarCfg {
        let ids = |v: &[Item]| v.iter().map(|i| i.id().to_string()).collect();
        let mut cfg = SidebarCfg { ribbon: ids(&self.ribbon), right: self.views.iter().map(|v| RightViewCfg { icons: ids(&v.icons), active: v.active.id().to_string(), weight: v.weight }).collect(), hidden: ids(&self.hidden) };
        for a in &self.away {
            write(&mut cfg, a);
        }
        cfg
    }

    /// Keep the places of the panel icons of add-ons that the settings name and nothing has registered.
    pub(super) fn keep_unknown(&mut self, cfg: &SidebarCfg) {
        let all = cfg.ribbon.iter().chain(cfg.right.iter().flat_map(|v| &v.icons)).chain(&cfg.hidden);
        let unknown = all.filter(|id| addon_panel(id) && Item::from_id(id).is_none());
        let places = unknown.filter_map(|id| record(cfg, id)).collect();
        self.keep(places);
    }

    /// Take the icons `gone` (their panels are not registered any more) out of the lists and keep their places.
    pub(super) fn put_away(&mut self, gone: &[Item]) {
        let full = self.full();
        let places = gone.iter().filter_map(|i| record(&full, i.id())).collect();
        self.ribbon.retain(|i| !gone.contains(i));
        for v in &mut self.views {
            v.icons.retain(|i| !gone.contains(i));
            if let Some(first) = v.icons.first().filter(|_| !v.icons.contains(&v.active)) {
                v.active = *first;
            }
        }
        self.views.retain(|v| !v.icons.is_empty());
        self.keep(places);
    }

    fn keep(&mut self, places: Vec<Away>) {
        for place in places {
            if self.away.len() < MAX_AWAY && !self.away.iter().any(|a| a.id == place.id) {
                self.away.push(place);
            }
        }
        self.away.sort_by_key(Away::order);
        let views = self.view_ids();
        for a in self.away.iter_mut().filter(|a| a.active && a.stand_in.is_none()) {
            a.stand_in = view_for(&views, a).map(|v| self.views[v].active.id().to_string());
        }
    }

    /// The panel of `item` is registered: put its icon where it was. False: no place is kept for it.
    pub(super) fn bring_back(&mut self, item: Item) -> bool {
        let Some(p) = self.away.iter().position(|a| a.id == item.id()) else { return false };
        let a = self.away.remove(p);
        let ids = |v: &[Item]| v.iter().map(|i| i.id()).collect::<Vec<_>>();
        match a.list {
            List::Ribbon => self.ribbon.insert(index_in(&ids(&self.ribbon), &a), item),
            List::Hidden => self.hidden.insert(index_in(&ids(&self.hidden), &a), item),
            List::View => {
                let views = self.view_ids();
                match view_for(&views, &a) {
                    Some(v) => {
                        let at = index_in(&views[v], &a);
                        let view = &mut self.views[v];
                        view.icons.insert(at, item);
                        if a.takes_over(view.active.id()) {
                            view.active = item;
                        }
                    }
                    None => self.views.insert(a.view.min(self.views.len()), View { icons: vec![item], active: item, weight: share(a.weight) }),
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::RightPanel;
    use crate::config::Config;
    use crate::layout::Icon;
    use crate::panel_sources::{self, PanelDesc};

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// A stored layout with these views (icons, shown icon, weight).
    fn stored(views: &[(&[&str], &str, u32)], hidden: &[&str]) -> Config {
        let right = views.iter().map(|(i, a, w)| RightViewCfg { icons: ids(i), active: a.to_string(), weight: *w }).collect();
        let mut cfg = Config { sidebars: SidebarCfg { right, hidden: ids(hidden), ..SidebarCfg::default() }, ..Config::default() };
        // the ribbon and every built-in icon, as a settings file that Shale wrote has them
        Layout::from_config(&cfg).store(&mut cfg);
        cfg
    }

    /// The panel of an add-on, registered as the app does it.
    struct Panel(Key, RightPanel);

    impl Panel {
        fn new(addon: &str) -> Panel {
            let key = Key::parse(&format!("{addon}/panel")).unwrap();
            let desc = PanelDesc::new(key.clone(), Icon::Addon, "Away panel", "Away", |_, _, _| {});
            Panel(key, RightPanel::Source(panel_sources::register_live(desc, |_, _| true).unwrap()))
        }

        fn item(&self) -> Item {
            Item::Panel(self.1)
        }
    }

    impl Drop for Panel {
        fn drop(&mut self) {
            panel_sources::unregister_live(&self.0);
        }
    }

    // spec: EXT-620
    #[test]
    fn ext_620_an_unregistered_panel_is_written_back_where_it_was_through_the_settings_file() {
        let views: &[(&[&str], &str, u32)] = &[(&["panel:outline", "panel:awaya/panel", "panel:history"], "panel:awaya/panel", 700), (&["panel:awayb/panel"], "panel:awayb/panel", 300)];
        let mut cfg = stored(views, &["panel:awayc/panel"]);
        // the break: leave out the call of `keep_unknown` in `from_config`
        assert_eq!(cfg.sidebars.right[0].icons[1], "panel:awaya/panel");
        assert_eq!((cfg.sidebars.right[1].icons.clone(), cfg.sidebars.right[1].weight), (ids(&["panel:awayb/panel"]), 300));
        assert!(cfg.sidebars.hidden.contains(&"panel:awayc/panel".to_string()));
        assert_eq!(cfg.sidebars.right[0].active, "panel:awaya/panel");
        let text = cfg.file_text();
        let read = Config::parse_text(&text).unwrap().0;
        let layout = Layout::from_config(&read);
        assert!(layout.view_ids().iter().all(|v| !v.is_empty() && !v.iter().any(|i| addon_panel(i))), "nothing unregistered is drawn: {:?}", layout.view_ids());
        layout.store(&mut cfg);
        assert_eq!(cfg.sidebars, read.sidebars);
    }

    // spec: EXT-620
    #[test]
    fn ext_620_a_panel_that_registers_gets_its_place_shown_icon_and_own_view_back() {
        let cfg = stored(&[(&["panel:outline", "panel:awayd/panel", "panel:history"], "panel:awayd/panel", 700), (&["panel:awaye/panel"], "panel:awaye/panel", 300)], &[]);
        let mut l = Layout::from_config(&cfg);
        let before = l.view_ids().len();
        let (d, e) = (Panel::new("awayd"), Panel::new("awaye"));
        // the break: take the call of `bring_back` out of `sync_live_panels` (both join the last view)
        assert!(l.sync_live_panels(&[d.1, e.1]));
        assert_eq!(l.view_ids()[0][..3], ["panel:outline", "panel:awayd/panel", "panel:history"]);
        assert_eq!(l.views[0].active, d.item());
        assert_eq!(l.view_ids().len(), before + 1);
        assert_eq!((l.view_ids()[1].clone(), l.views[1].weight), (vec!["panel:awaye/panel"], 300));
        assert!(!l.sync_live_panels(&[d.1, e.1]), "nothing more to do");
    }

    // spec: EXT-620
    #[test]
    fn ext_620_two_icons_of_one_view_keep_their_order_when_the_add_on_stops_and_starts() {
        let (f, g) = (Panel::new("awayf"), Panel::new("awayg"));
        let cfg = stored(&[(&["panel:outline", "panel:awayf/panel", "panel:awayg/panel", "panel:history"], "panel:outline", 1000)], &[]);
        let mut l = Layout::from_config(&cfg);
        let whole = l.clone();
        panel_sources::unregister_live(&f.0);
        panel_sources::unregister_live(&g.0);
        assert!(l.sync_live_panels(&[]));
        assert!(!l.views[0].icons.contains(&f.item()));
        let mut kept = Config::default();
        l.store(&mut kept);
        assert_eq!(kept.sidebars, cfg.sidebars, "written as before while stopped");
        let (f, g) = (Panel::new("awayf"), Panel::new("awayg"));
        // the break: in `index_in` always answer `list.len()`
        assert!(l.sync_live_panels(&[g.1, f.1]));
        assert_eq!(l, whole);
    }

    // spec: EXT-620
    #[test]
    fn ext_620_the_place_follows_the_icons_beside_it_and_keeps_the_persons_choice() {
        let cfg = stored(&[(&["panel:history"], "panel:history", 1000), (&["panel:outline", "panel:awayh/panel"], "panel:awayh/panel", 1000), (&["panel:backlinks"], "panel:backlinks", 1000)], &[]);
        let mut l = Layout::from_config(&cfg);
        // the person moves the icon before it, the only one it shared its view with, to the first view (the icons that the
        // stored layout does not name are in the last one)
        let outline = Item::Panel(RightPanel::Outline);
        assert_eq!(l.views[1].icons, [outline]);
        l.views.remove(1);
        l.views[0].icons.insert(0, outline);
        let h = Panel::new("awayh");
        l.sync_live_panels(&[h.1]);
        // the break: in `view_for` always answer the last view
        assert_eq!(l.view_ids()[0][..2], ["panel:outline", "panel:awayh/panel"]);

        let cfg = stored(&[(&["panel:outline", "panel:history", "panel:awayi/panel"], "panel:awayi/panel", 1000)], &[]);
        let mut l = Layout::from_config(&cfg);
        l.views[0].active = Item::Panel(RightPanel::History);
        let i = Panel::new("awayi");
        l.sync_live_panels(&[i.1]);
        // the break: in `takes_over` answer `self.active`
        assert_eq!(l.views[0].active, Item::Panel(RightPanel::History));
    }

    // spec: EXT-620
    #[test]
    fn ext_620_a_hidden_panel_stays_hidden_and_removed_add_ons_leave_a_bounded_number_of_places() {
        let cfg = stored(&[], &["panel:awayj/panel"]);
        let mut l = Layout::from_config(&cfg);
        let j = Panel::new("awayj");
        assert!(l.sync_live_panels(&[j.1]));
        // the break: in `record` leave out the hidden list
        assert!(l.hidden.contains(&j.item()) && !l.on_right(j.item()));

        let many: Vec<String> = (0..MAX_AWAY + 8).map(|n| format!("panel:gone{n}/panel")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let cfg = stored(&[], &refs);
        // the break: take `self.away.len() < MAX_AWAY` out of `keep`
        assert_eq!(cfg.sidebars.hidden.iter().filter(|i| addon_panel(i)).count(), MAX_AWAY);
    }
}
