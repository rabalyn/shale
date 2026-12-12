//! The registry of the panels of sources in the right sidebar (EXT-047): the Calendar panel is an
//! entry under a key `<addon-id>/<name>` (`shale/calendar`), and `app::RightPanel::Source` holds a
//! [`PanelSource`], the handle to it. The panels of the note (backlinks, outline, history, ...)
//! stay variants of `app::RightPanel`.
//!
//! An entry holds the icon, the names and the function that draws the panel; drawing stays in the
//! core (ADR-0056). The stored form of a panel icon (`[sidebars]` of the settings file) is
//! `panel:<name>` for a built-in panel (`panel:calendar`, as before the registry) and
//! `panel:<addon-id>/<name>` for any other.

use crate::app::{RightPanel, ShaleApp};
use crate::layout::Icon;
use crate::registry::{live::Live, Error, Key, Registry};
use crate::sidebar_sources::stored_id;
use eframe::egui::Ui;

/// What the sidebar knows about the panel of a source.
#[derive(Clone)]
pub struct PanelDesc {
    /// the key, `<addon-id>/<name>`
    pub key: Key,
    /// the stored id of the icon, `panel:<name>` or `panel:<key>`
    pub stored: String,
    pub icon: Icon,
    /// the name in the context menu of the icon (LAY-013)
    pub name: &'static str,
    /// the tooltip of the icon
    pub tip: &'static str,
    /// draws the body of the panel, given the key of its entry (LAY-003)
    pub body: fn(&mut ShaleApp, &mut Ui, &Key),
}

impl PanelDesc {
    pub fn new(key: Key, icon: Icon, name: &'static str, tip: &'static str, body: fn(&mut ShaleApp, &mut Ui, &Key)) -> PanelDesc {
        PanelDesc { stored: format!("panel:{}", stored_id(&key)), key, icon, name, tip, body }
    }
}

/// Add a panel to a registry; a key that is there already or a name that is empty is refused.
pub fn register(reg: &mut Registry<PanelDesc>, desc: PanelDesc) -> Result<PanelSource, Error> {
    if desc.name.is_empty() {
        return Err(Error::Refused(format!("{} needs a name.", desc.key)));
    }
    let key = desc.key.clone();
    reg.register(key, desc).map(|i| PanelSource(i as u16))
}

/// The registry with the panels built into Shale.
pub fn builtin() -> Registry<PanelDesc> {
    let mut reg = Registry::new();
    let calendar = PanelDesc::new(Key::core("calendar").expect("a built-in key is valid"), Icon::CalendarPanel, "Calendar panel", "Calendar", draw_calendar);
    register(&mut reg, calendar).expect("the built-in panels do not clash");
    reg
}

/// Register the panel of an add-on while the app runs (EXT-090, EXT-091): the same checks against the panels that are registered
/// now. The [`PanelSource`] it returns is the place the panel has for good, even after [`unregister_live`].
pub fn register_live(desc: PanelDesc, same: impl FnOnce(&PanelDesc, &PanelDesc) -> bool) -> Result<PanelSource, Error> {
    if desc.name.is_empty() {
        return Err(Error::Refused(format!("{} needs a name.", desc.key)));
    }
    let key = desc.key.clone();
    sources().register(key, desc, |_| Ok(()), same).map(|i| PanelSource(i as u16))
}

/// Take the panel of `key` out of the lists (its add-on was switched off, EXT-090).
pub fn unregister_live(key: &Key) -> bool {
    sources().unregister(key)
}

/// The registered panels: the built-in ones first, then the ones of add-ons that are registered while the app runs (EXT-090).
pub fn sources() -> &'static Live<PanelDesc> {
    crate::registry::live::live_static!(PanelDesc, builtin)
}

/// The Calendar panel: the month and the agenda in the right sidebar (LAY-003).
fn draw_calendar(app: &mut ShaleApp, ui: &mut Ui, _: &Key) {
    let monday = app.cfg.calendar.week_starts_monday;
    let mut act = None;
    let area = ui.available_rect_before_wrap();
    app.drag.add_calendar_area(area);
    eframe::egui::ScrollArea::vertical().id_salt("side-calendar").auto_shrink([false, false]).show(ui, |ui| {
        let font = app.fonts.area(crate::fonts::Area::Calendar);
        act = crate::fonts::with_area(ui, &font, |ui| app.cal.side.show(ui, &app.calendar, monday, false));
    });
    if let Some(a) = act {
        app.calendar_action(a);
    }
}

/// The panels that are registered now, in the order of the registry.
pub fn registered() -> Vec<PanelSource> {
    sources().active().into_iter().map(|i| PanelSource(i as u16)).collect()
}

/// A registered panel of a source.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PanelSource(u16);

impl std::fmt::Debug for PanelSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PanelSource({})", self.key())
    }
}

impl PanelSource {
    // the built-in panels, in the order `builtin` registers them (checked by a test)
    pub const CALENDAR: PanelSource = PanelSource(0);

    /// The panel of a key.
    pub fn of_key(key: &Key) -> Option<PanelSource> {
        sources().position(key).map(|i| PanelSource(i as u16))
    }

    /// The panel a stored id (`panel:calendar`, `panel:<addon-id>/<name>`) names.
    pub fn from_stored(id: &str) -> Option<PanelSource> {
        sources().active().into_iter().find(|i| sources().at(*i).is_some_and(|(_, d)| d.stored == id)).map(|i| PanelSource(i as u16))
    }

    /// Is the panel registered now (a panel of an add-on that is switched off is not, EXT-090).
    pub fn is_registered(self) -> bool {
        sources().position(self.key()) == Some(self.0 as usize)
    }

    pub fn descriptor(self) -> &'static PanelDesc {
        sources().at(self.0 as usize).map(|(_, d)| d).expect("a PanelSource is made from the registry, which only grows")
    }

    pub fn key(self) -> &'static Key {
        &self.descriptor().key
    }
}

impl RightPanel {
    /// The Calendar panel.
    pub const CALENDAR: RightPanel = RightPanel::Source(PanelSource::CALENDAR);
}
