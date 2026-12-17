use crate::diff::{self, Change, Difference};
use crate::rows::{self, Badge, Kind, Shown};
use crate::snapshot::{DeviceRecord, SUFFIX, Snapshot};
use crate::store::Store;
use crate::worker::{self, Connection, Event, Source};
use device::{Family, Identity, Interface, Live, Setting, Unit};
use egui::{Color32, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2};
use egui_bench::prelude::*;
use std::path::{Path, PathBuf};

pub const NARROW: f32 = 600.0;
const HEADER_NARROW: f32 = 800.0;
const COLUMN: f32 = 98.0;
const COLUMNS: [(&str, f32); 6] = [
    ("id", 64.0),
    ("name", 250.0),
    ("value", 200.0),
    ("min", 96.0),
    ("max", 96.0),
    ("state", 220.0),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Connection,
    Device,
    Settings,
    Compare,
}

impl Tab {
    pub fn name(self) -> &'static str {
        match self {
            Tab::Connection => "connection",
            Tab::Device => "device",
            Tab::Settings => "settings",
            Tab::Compare => "compare",
        }
    }

    pub fn parse(text: &str) -> Option<Tab> {
        match text {
            "connection" => Some(Tab::Connection),
            "device" => Some(Tab::Device),
            "settings" => Some(Tab::Settings),
            "compare" => Some(Tab::Compare),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Connecting,
    Connected { interface: Option<Interface> },
    Failed(String),
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub unit: Unit,
    pub live: Option<Live>,
    pub settings: Vec<Setting>,
    pub trouble: Option<String>,
}

impl Device {
    pub fn address(&self) -> u8 {
        self.unit.address
    }

    pub fn firmware(&self) -> u32 {
        self.unit.firmware
    }

    pub fn state(&self) -> Option<&str> {
        self.live.as_ref().and_then(|l| l.state.as_deref()).or(self.unit.state.as_deref())
    }

    fn of(unit: Unit) -> Device {
        Device { unit, live: None, settings: Vec::new(), trouble: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picking {
    SaveTo,
    Open,
    Compare(Slot),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    First,
    Second,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub label: String,
    pub family: Family,
    pub devices: Vec<Device>,
}

pub fn family_mismatch(first: Family, second: Family) -> String {
    format!(
        "These cannot be compared: the first side is {} and the second is {}. Pick two {} snapshots, or two {} ones.",
        first.name(),
        second.name(),
        first.name(),
        second.name()
    )
}

pub struct App {
    pub tab: Tab,
    pub family: Family,
    pub pick: Source,
    pub ports: Vec<String>,
    pub state: State,
    pub devices: Vec<Device>,
    pub shown_family: Family,
    pub selected: usize,
    pub filter: String,
    pub notice: Option<(bool, String)>,
    pub snapshot_dir: PathBuf,
    store: Option<Store>,
    pub first: Option<Side>,
    pub second: Option<Side>,
    pub unit: usize,
    live_slots: Vec<Slot>,
    #[cfg(feature = "writes")]
    pub edit: crate::edit::EditState,
    pub(crate) connection: Option<Connection>,
    browser: Option<(Picking, Browser)>,
    wants_connect: bool,
}

impl Default for App {
    fn default() -> Self {
        App::new()
    }
}

impl App {
    pub fn new() -> App {
        App {
            tab: Tab::Connection,
            family: Family::VeBus,
            pick: Source::Simulator,
            ports: worker::ports(),
            state: State::Idle,
            devices: Vec::new(),
            shown_family: Family::VeBus,
            selected: 0,
            filter: String::new(),
            notice: None,
            snapshot_dir: dirs::document_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| PathBuf::from(".")),
            store: None,
            first: None,
            second: None,
            unit: 0,
            live_slots: Vec::new(),
            #[cfg(feature = "writes")]
            edit: crate::edit::EditState::new(),
            connection: None,
            browser: None,
            wants_connect: false,
        }
    }

    pub fn with_store(mut self, store: Store) -> App {
        if let Some(tab) = store.get("ui.tab").and_then(Tab::parse) {
            self.tab = tab;
        }
        if let Some(dir) = store.get("snapshot.dir") {
            self.snapshot_dir = PathBuf::from(dir);
        }
        self.store = Some(store);
        self
    }

    pub fn remember_tab(&mut self) {
        if let Some(store) = &mut self.store
            && store.get("ui.tab") != Some(self.tab.name())
            && let Err(e) = store.set("ui.tab", self.tab.name())
        {
            log::warn!("could not remember the tab: {e}");
        }
    }

    fn remember_snapshot_dir(&mut self, dir: &Path) {
        self.snapshot_dir = dir.to_path_buf();
        if let Some(store) = &mut self.store
            && let Err(e) = store.set("snapshot.dir", &dir.to_string_lossy())
        {
            log::warn!("could not remember the snapshot folder: {e}");
        }
    }

    pub fn connect_on_start(&mut self, source: Source) {
        self.choose_family(source.family());
        self.pick = source;
        self.wants_connect = true;
    }

    pub fn choose_family(&mut self, family: Family) {
        if self.family == family {
            return;
        }
        self.family = family;
        self.pick = Source::simulator(family);
    }

    pub fn connected(&self) -> bool {
        self.connection.is_some()
    }

    pub fn edit_offered_for_family(&self) -> bool {
        #[cfg(feature = "writes")]
        return self.edit_offered();
        #[cfg(not(feature = "writes"))]
        false
    }

    pub fn connect(&mut self, ctx: &egui::Context) {
        self.disconnect();
        let ctx = ctx.clone();
        #[cfg(feature = "writes")]
        {
            self.edit.reset();
            self.connection = Some(Connection::open_writable(
                self.pick.clone(),
                self.edit.allow_real,
                move || ctx.request_repaint(),
            ));
        }
        #[cfg(not(feature = "writes"))]
        {
            self.connection =
                Some(Connection::open(self.pick.clone(), move || ctx.request_repaint()));
        }
        self.shown_family = self.pick.family();
        self.state = State::Connecting;
    }

    pub fn disconnect(&mut self) {
        self.connection = None;
        #[cfg(feature = "writes")]
        self.edit.reset();
        self.devices.clear();
        self.selected = 0;
        self.state = State::Idle;
    }

    pub fn reload(&mut self) {
        if let Some(c) = &self.connection {
            c.reload();
        }
    }

    pub fn device(&self) -> Option<&Device> {
        self.devices.get(self.selected).or(self.devices.first())
    }

    pub fn settings(&self) -> &[Setting] {
        self.device().map_or(&[], |d| d.settings.as_slice())
    }

    pub fn identity(&self) -> Identity {
        let interface = match &self.state {
            State::Connected { interface } => interface.clone(),
            _ => None,
        };
        Identity {
            family: self.shown_family,
            interface,
            units: self.devices.iter().map(|d| d.unit.clone()).collect(),
        }
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        let devices: Vec<DeviceRecord> = self
            .devices
            .iter()
            .filter(|d| !d.settings.is_empty())
            .map(|d| DeviceRecord::of(&d.unit, &d.settings))
            .collect();
        if devices.is_empty() {
            return None;
        }
        let source = match &self.state {
            State::File(path) => path.display().to_string(),
            _ => self.pick.label(),
        };
        Some(Snapshot::new(&source, &self.identity(), devices))
    }

    pub fn save_in(&mut self, dir: &Path) -> Result<PathBuf, String> {
        let snapshot = self.snapshot().ok_or("no settings have been read yet")?;
        let path = snapshot.save_in(dir)?;
        self.remember_snapshot_dir(dir);
        Ok(path)
    }

    pub fn open_snapshot(&mut self, path: &Path) -> Result<(), String> {
        let (family, devices) = Self::load_devices(path)?;
        self.disconnect();
        self.devices = devices;
        self.shown_family = family;
        self.state = State::File(path.to_path_buf());
        if let Some(dir) = path.parent() {
            self.remember_snapshot_dir(dir);
        }
        Ok(())
    }

    pub fn live_when_ready(&mut self, slot: Slot) {
        self.live_slots.push(slot);
    }

    fn fill_live_slots(&mut self) {
        if self.live_slots.is_empty() {
            return;
        }
        if let Some(side) = self.live_side() {
            let unit = self.unit;
            for slot in std::mem::take(&mut self.live_slots) {
                self.set_side(slot, Some(side.clone()));
            }
            self.unit = unit;
        }
    }

    pub fn live_side(&self) -> Option<Side> {
        self.devices.iter().any(|d| !d.settings.is_empty()).then(|| Side {
            label: match &self.state {
                State::File(p) => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                _ => format!("live {}", self.pick.label()),
            },
            family: self.shown_family,
            devices: self.devices.clone(),
        })
    }

    pub fn set_side(&mut self, slot: Slot, side: Option<Side>) {
        match slot {
            Slot::First => self.first = side,
            Slot::Second => self.second = side,
        }
        self.unit = 0;
    }

    pub fn load_side(&mut self, slot: Slot, path: &Path) -> Result<(), String> {
        let (family, devices) = Self::load_devices(path)?;
        let label = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.set_side(slot, Some(Side { label, family, devices }));
        if let Some(dir) = path.parent() {
            self.remember_snapshot_dir(dir);
        }
        Ok(())
    }

    pub fn comparison(&self) -> Option<Result<Vec<Difference>, String>> {
        let (a, b) = (self.first.as_ref()?, self.second.as_ref()?);
        if a.family != b.family {
            return Some(Err(family_mismatch(a.family, b.family)));
        }
        let settings =
            |s: &Side| s.devices.get(self.unit).map_or(Vec::new(), |d| d.settings.clone());
        Some(Ok(diff::diff(&settings(a), &settings(b))))
    }

    pub fn differences(&self) -> Option<Vec<Difference>> {
        self.comparison()?.ok()
    }

    pub fn load_devices(path: &Path) -> Result<(Family, Vec<Device>), String> {
        let (family, devices) = if path.extension().is_some_and(|e| e == "rvms") {
            let rvms = vebus::rvms::Rvms::open(path)?;
            let devices = rvms
                .units
                .iter()
                .enumerate()
                .map(|(address, unit)| Device {
                    settings: unit
                        .settings
                        .iter()
                        .map(|(&id, &raw)| {
                            vebus::session::setting(&vebus::SettingReading {
                                id,
                                raw,
                                info: rvms.info[&id],
                            })
                        })
                        .collect(),
                    ..Device::of(Unit {
                        address: address as u8,
                        firmware: unit.firmware,
                        version: unit.firmware.to_string(),
                        ..Unit::default()
                    })
                })
                .collect();
            (Family::VeBus, devices)
        } else {
            let snapshot = crate::snapshot::open(path)?;
            let devices = snapshot
                .devices
                .iter()
                .map(|d| Device { settings: d.settings.clone(), ..Device::of(d.unit()) })
                .collect();
            (snapshot.family, devices)
        };
        Ok((family, devices))
    }

    pub fn poll(&mut self) {
        let Some(c) = &self.connection else {
            return;
        };
        let events = c.events();
        let ended = c.finished();
        for event in events {
            self.apply(event);
        }
        if ended && self.connection.is_some() && !matches!(self.state, State::Failed(_)) {
            self.connection = None;
            self.state = State::Failed("the link closed".into());
        }
    }

    fn apply(&mut self, event: Event) {
        #[cfg(feature = "writes")]
        self.edit_apply(&event);
        match event {
            Event::Connected(identity) => {
                self.state = State::Connected { interface: identity.interface };
                self.shown_family = identity.family;
                self.devices = identity.units.into_iter().map(Device::of).collect();
            }
            Event::Settings { address, settings } => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.address() == address) {
                    d.settings = settings;
                }
            }
            Event::Live { address, live } => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.address() == address) {
                    d.live = Some(live);
                    d.trouble = None;
                }
            }
            Event::Trouble(text) => {
                if let Some(d) = self.devices.first_mut() {
                    d.trouble = Some(text);
                }
            }
            Event::Failed(text) => {
                self.connection = None;
                self.state = State::Failed(text);
            }
            #[cfg(feature = "writes")]
            Event::SettingRead { .. } | Event::WriteDone { .. } | Event::SnapshotRefused(_) => {}
        }
    }

    pub fn status_line(&self) -> (bool, String) {
        let count = |n: usize| if n == 1 { "1 device".to_string() } else { format!("{n} devices") };
        match &self.state {
            State::Idle => (true, "not connected".into()),
            State::Connecting => (true, format!("connecting to {}", self.pick.label())),
            State::Failed(text) => (false, text.clone()),
            State::Connected { interface } => {
                let state = self.device().and_then(Device::state).unwrap_or("no device");
                let mut parts = Vec::new();
                if let Some(i) = interface {
                    parts.push(format!("{} {}", i.name, i.firmware));
                }
                if let Some(d) = self.device() {
                    if !d.unit.product.is_empty() {
                        parts.push(d.unit.product.clone());
                    }
                    parts.push(format!("device {}", d.unit.version));
                }
                parts.push(count(self.devices.len()));
                parts.push(state.to_string());
                (!self.devices.is_empty(), parts.join(", "))
            }
            State::File(path) => (
                true,
                format!(
                    "snapshot {}, {}, no device",
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    count(self.devices.len())
                ),
            ),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if std::mem::take(&mut self.wants_connect) {
            self.connect(&ctx);
        }
        self.poll();
        self.remember_tab();
        self.fill_live_slots();
        egui::Panel::top("header")
            .frame(egui::Frame::NONE.fill(CHASSIS).inner_margin(egui::Margin {
                left: 12,
                right: 12,
                top: 8,
                bottom: 6,
            }))
            .show(ui, |ui| self.header(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().rect_filled(r, 0.0, CHASSIS);
            ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, ETCH));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::NONE.inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    match self.tab {
                        Tab::Connection => self.connection_view(ui),
                        Tab::Device => self.device_view(ui),
                        Tab::Settings => self.settings_view(ui),
                        Tab::Compare => self.compare_view(ui),
                    }
                });
            });
        });
        self.browser_modal(&ctx);
        #[cfg(feature = "writes")]
        {
            self.demo_step();
            self.confirm_modal(&ctx);
        }
        if let Some((ok, text)) = self.notice.clone() {
            let tone = if ok { Tone::Ok } else { Tone::Fault };
            if toast(&ctx, "notice", &text, tone) {
                self.notice = None;
            }
        }
        if self.connection.is_some() {
            ctx.request_repaint_after(worker::POLL);
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let narrow = ui.available_width() < HEADER_NARROW;
        let title = egui::RichText::new("INVERTERBENCH")
            .font(legend_font(16.0))
            .color(VALUE)
            .extra_letter_spacing(2.0);
        let settings_count = self.settings().len();
        let labels = [
            (Tab::Connection, "connection".to_string()),
            (Tab::Device, format!("device {}", self.devices.len())),
            (Tab::Settings, format!("settings {settings_count}")),
            (Tab::Compare, "compare".to_string()),
        ];
        let opts: Vec<(Tab, &str)> = labels.iter().map(|(t, s)| (*t, s.as_str())).collect();
        let (on, fault) = match &self.state {
            State::Connected { .. } | State::File(_) => (true, false),
            State::Failed(_) => (false, true),
            _ => (false, false),
        };
        let link = match &self.state {
            State::File(_) => "snapshot".to_string(),
            State::Idle => "offline".to_string(),
            _ => self.pick.label(),
        };
        if narrow {
            ui.horizontal(|ui| {
                ui.label(title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    lamp(ui, &link, on, fault);
                });
            });
            ui.add_space(4.0);
            let widest = opts
                .iter()
                .map(|(_, l)| Line::new().legend(l).measure(ui).x)
                .fold(0.0f32, f32::max);
            ui.allocate_ui(Vec2::new(widest + 1.0, 0.0), |ui| tabs(ui, &mut self.tab, &opts));
        } else {
            ui.horizontal(|ui| {
                ui.label(title);
                ui.add_space(18.0);
                ui.allocate_ui(Vec2::new(500.0, 24.0), |ui| tabs(ui, &mut self.tab, &opts));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    lamp(ui, &link, on, fault);
                });
            });
        }
    }

    fn connection_view(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        section(ui, "link", "the interface to the device", |ui| {
            let mut family = self.family;
            row(ui, "protocol", |ui| {
                for f in Family::ALL {
                    let key = if f == family {
                        Key::new(f.name()).solid(READOUT)
                    } else {
                        Key::new(f.name()).outline(VALUE)
                    };
                    let free = self.connection.is_none() || f == family;
                    if ui.add(key.enabled(free)).clicked() {
                        family = f;
                    }
                }
            });
            if family != self.family && self.connection.is_none() {
                self.choose_family(family);
            }
            let options = worker::sources(self.family, &self.ports);
            row(ui, "link", |ui| {
                choice(ui, "link", &mut self.pick, options);
            });
            if self.ports.is_empty() {
                hint(
                    ui,
                    &format!("no serial ports found; plug in {} and refresh", self.family.cable()),
                );
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if self.connection.is_some() {
                    if ui.add(Key::new("disconnect").outline(FAULT).min_width(100.0)).clicked() {
                        self.disconnect();
                    }
                } else if ui.add(Key::new("connect").solid(READOUT).min_width(100.0)).clicked() {
                    self.connect(&ctx);
                }
                if ui.add(Key::new("refresh ports").outline(VALUE)).clicked() {
                    self.ports = worker::ports();
                }
            });
            let (ok, text) = self.status_line();
            status(ui, ok, &text);
            #[cfg(not(feature = "writes"))]
            note(ui, "Only read commands are sent. Nothing is written to the device.", LEGEND);
            #[cfg(feature = "writes")]
            note(
                ui,
                "Reading sends only read commands. Writing is possible only for VE.Bus, in edit mode on the settings tab, and only on the simulator unless INVERTERBENCH_ALLOW_REAL_WRITES=1 is set. VE.Direct is read only.",
                LEGEND,
            );
        });
        section(ui, "snapshot", "settings saved to a file", |ui| {
            note(
                ui,
                "Open a snapshot to look at its settings without a device. Save one from the settings tab after connecting.",
                LEGEND,
            );
            ui.horizontal_wrapped(|ui| {
                if ui.add(Key::new("open snapshot").outline(VALUE).min_width(100.0)).clicked() {
                    self.open_browser(Picking::Open);
                }
                let ready = self.devices.iter().any(|d| !d.settings.is_empty());
                if ui
                    .add(Key::new("save settings").outline(READOUT).enabled(ready).min_width(100.0))
                    .clicked()
                {
                    self.open_browser(Picking::SaveTo);
                }
            });
        });
    }

    fn device_view(&mut self, ui: &mut Ui) {
        if self.devices.is_empty() {
            let family = self.shown_family.name();
            section(ui, "no device", "", |ui| {
                let text = match &self.state {
                    State::Connecting => format!("Looking for {family} devices."),
                    State::Connected { .. } => {
                        format!("The interface answered but no {family} device did.")
                    }
                    _ => "Connect on the connection tab to see devices and live values.".into(),
                };
                note(ui, text, LEGEND);
            });
            return;
        }
        let offline = matches!(self.state, State::File(_));
        for d in &self.devices {
            card(
                ui,
                Some(if offline { ETCH } else { TRACE }),
                |ui| {
                    Line::new().legend(&d.unit.title()).show(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        chip(ui, if offline { "file" } else { "live" }, TRACE, !offline);
                    });
                },
                |ui| device_body(ui, d, offline),
            );
        }
    }

    fn settings_view(&mut self, ui: &mut Ui) {
        #[cfg(not(feature = "writes"))]
        note(ui, "Read only: these settings are shown, never written to the device.", WARN);
        #[cfg(feature = "writes")]
        self.edit_panel(ui);
        let wide = ui.available_width() >= NARROW;
        let can_reload = self.connection.is_some() && !self.devices.is_empty();
        let can_save = !self.settings().is_empty();
        let mut reload = false;
        let mut save = false;
        let keys = |ui: &mut Ui, reload: &mut bool, save: &mut bool| {
            *save = ui.add(Key::new("save settings").outline(READOUT).enabled(can_save)).clicked();
            *reload = ui.add(Key::new("reload").outline(VALUE).enabled(can_reload)).clicked();
        };
        if wide {
            ui.horizontal(|ui| {
                field_then(ui, &mut self.filter, "filter settings", 230.0, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        keys(ui, &mut reload, &mut save)
                    });
                });
            });
        } else {
            field(ui, &mut self.filter, "filter settings");
            ui.horizontal_wrapped(|ui| keys(ui, &mut reload, &mut save));
        }
        if reload {
            self.reload();
        }
        if save {
            self.open_browser(Picking::SaveTo);
        }
        if self.devices.len() > 1 {
            let options: Vec<(usize, String)> = self
                .devices
                .iter()
                .enumerate()
                .map(|(i, d)| (i, format!("device {} firmware {}", d.address(), d.unit.version)))
                .collect();
            row(ui, "device", |ui| {
                choice(ui, "device", &mut self.selected, options);
            });
        }
        let settings = self.settings();
        if settings.is_empty() {
            let text = match &self.state {
                State::Connected { .. } | State::Connecting => "Reading settings from the device.",
                _ => "Connect, or open a snapshot, to see the settings.",
            };
            section(ui, "no settings", "", |ui| note(ui, text, LEGEND));
            return;
        }
        let groups = rows::all(settings, &self.filter);
        if groups.is_empty() {
            section(ui, "no match", "", |ui| {
                note(ui, format!("No setting matches {:?}.", self.filter.trim()), LEGEND)
            });
        }
        for (group, shown) in groups {
            let settings = shown.iter().filter(|s| matches!(s.kind, Kind::Setting(_))).count();
            let flags = shown.len() - settings;
            let mut summary = vec![format!("{settings} settings")];
            if !group.reference.is_empty() {
                summary.insert(0, group.reference.clone());
            }
            if flags > 0 {
                summary.push(format!("{flags} flags"));
            }
            section(ui, &group.title, &summary.join(", "), |ui| table(ui, &group.title, &shown));
        }
    }

    fn compare_view(&mut self, ui: &mut Ui) {
        let live = self.live_side();
        section(ui, "sides", "read only: nothing is written to any device", |ui| {
            for slot in [Slot::First, Slot::Second] {
                let (name, side) = match slot {
                    Slot::First => ("first", self.first.clone()),
                    Slot::Second => ("second", self.second.clone()),
                };
                row(ui, name, |ui| match &side {
                    Some(s) => {
                        let units = if s.devices.len() == 1 {
                            "1 unit".to_string()
                        } else {
                            format!("{} units", s.devices.len())
                        };
                        Line::new()
                            .value(s.label.clone())
                            .note(format!("{}, {units}", s.family.name()))
                            .gap(8.0)
                            .elided(ui);
                    }
                    None => {
                        Line::new().note("nothing picked").show(ui);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let label = format!("{name} from file");
                    if ui.add(Key::new(&label).outline(VALUE)).clicked() {
                        self.open_browser(Picking::Compare(slot));
                    }
                    let label = format!("{name} from live");
                    if ui.add(Key::new(&label).outline(TRACE).enabled(live.is_some())).clicked() {
                        self.set_side(slot, live.clone());
                    }
                });
            }
            let units = self.first.iter().chain(self.second.iter()).map(|s| s.devices.len()).max();
            if let Some(n) = units.filter(|n| *n > 1) {
                let options: Vec<(usize, String)> =
                    (0..n).map(|i| (i, format!("unit {i}"))).collect();
                row(ui, "unit", |ui| {
                    choice(ui, "compare unit", &mut self.unit, options);
                });
            }
        });
        let found = match self.comparison() {
            None => {
                section(ui, "no comparison", "", |ui| {
                    note(
                        ui,
                        "Pick two sides: a snapshot, a VE Configure file or the live device.",
                        LEGEND,
                    )
                });
                return;
            }
            Some(Err(why)) => {
                section(ui, "cannot compare", "", |ui| status(ui, false, &why));
                return;
            }
            Some(Ok(found)) => found,
        };
        if found.is_empty() {
            section(ui, "no differences", "", |ui| {
                status(ui, true, "the two sides hold the same settings")
            });
            return;
        }
        let missing = [&self.first, &self.second]
            .into_iter()
            .flatten()
            .find(|s| s.devices.get(self.unit).is_none());
        if let Some(s) = missing {
            note(ui, format!("{} has no unit {}, so its side is empty.", s.label, self.unit), WARN);
        }
        let summary = format!("{} differences", found.len());
        section(ui, "differences", &summary, |ui| diff_table(ui, &found));
    }

    fn open_browser(&mut self, picking: Picking) {
        let browser = match picking {
            Picking::SaveTo => Browser::new("save settings to a folder", &self.snapshot_dir)
                .suffixes(&[SUFFIX])
                .folders(true),
            Picking::Open => Browser::new("open a settings snapshot", &self.snapshot_dir)
                .suffixes(&[SUFFIX, vebus::rvms::SUFFIX])
                .folders(false),
            Picking::Compare(_) => {
                Browser::new("pick a snapshot or VE Configure file", &self.snapshot_dir)
                    .suffixes(&[SUFFIX, vebus::rvms::SUFFIX])
                    .folders(false)
            }
        };
        self.browser = Some((picking, browser));
    }

    pub fn browsing(&self) -> bool {
        self.browser.is_some()
    }

    fn browser_modal(&mut self, ctx: &egui::Context) {
        let Some((picking, b)) = &mut self.browser else {
            return;
        };
        let picking = *picking;
        let path = match b.show(ctx) {
            Picked::Browsing => return,
            Picked::Cancelled => {
                self.browser = None;
                return;
            }
            Picked::File(p) | Picked::Folder(p) => p,
        };
        self.browser = None;
        self.notice = Some(match picking {
            Picking::SaveTo => {
                let dir = if path.is_dir() { path } else { path.parent().unwrap_or(&path).into() };
                match self.save_in(&dir) {
                    Ok(saved) => (true, format!("saved {}", saved.display())),
                    Err(e) => (false, e),
                }
            }
            Picking::Compare(slot) => match self.load_side(slot, &path) {
                Ok(()) => (true, format!("loaded {}", path.display())),
                Err(e) => (false, e),
            },
            Picking::Open => match self.open_snapshot(&path) {
                Ok(()) => {
                    self.tab = Tab::Settings;
                    (true, format!("opened {}", path.display()))
                }
                Err(e) => (false, e),
            },
        });
    }
}

fn device_body(ui: &mut Ui, d: &Device, offline: bool) {
    Line::new().legend("firmware").column(ui, COLUMN).value(d.unit.version.clone()).show(ui);
    if let Some(id) = d.unit.product_id {
        Line::new().legend("product id").column(ui, COLUMN).value(format!("0x{id:04X}")).show(ui);
    }
    if let Some(serial) = &d.unit.serial {
        Line::new().legend("serial").column(ui, COLUMN).value(serial.clone()).show(ui);
    }
    if let Some(state) = d.state() {
        Line::new().legend("state").column(ui, COLUMN).measured(state).show(ui);
    }
    if offline {
        note(ui, "From a snapshot file: there is no device and no live values.", LEGEND);
        return;
    }
    let Some(live) = &d.live else {
        note(ui, "Waiting for the first live reading.", LEGEND);
        return;
    };
    if !live.indicators.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for i in &live.indicators {
                let label = if i.blink { format!("{} blink", i.name) } else { i.name.clone() };
                lamp(ui, &label, i.on, i.on && i.alarm);
            }
        });
        ui.add_space(4.0);
    }
    readouts(ui, &live_readouts(live));
    for (label, value) in &live.lines {
        Line::new().legend(label).column(ui, COLUMN + 30.0).value(value.clone()).wrapped(ui);
    }
    if let Some(t) = &d.trouble {
        status(ui, false, t);
    }
}

pub fn live_readouts(live: &Live) -> Vec<(&str, String, Color32)> {
    live.readings
        .iter()
        .map(|r| (r.label.as_str(), r.text.clone(), if r.primary { READOUT } else { TRACE }))
        .collect()
}

fn badge(p: &egui::Painter, row: Rect, x: f32, w: f32, b: Badge) {
    let tint = match b {
        Badge::NotPromoted => FAULT,
        Badge::Unused => WARN,
    };
    let galley = p.layout_no_wrap(b.text().to_uppercase(), legend_font(10.0), tint);
    let size = galley.size() + Vec2::new(10.0, 2.0);
    let rect = Rect::from_min_size(
        Pos2::new(x, row.center().y - size.y / 2.0),
        Vec2::new(size.x.min(w - 6.0), size.y),
    );
    let clip = p.with_clip_rect(rect.intersect(p.clip_rect()));
    clip.rect_filled(rect, 2.0, tint.gamma_multiply(0.16));
    clip.rect_stroke(rect, 2.0, Stroke::new(1.0, tint), StrokeKind::Inside);
    clip.galley(
        Pos2::new(rect.left() + 5.0, rect.center().y - galley.size().y / 2.0),
        galley,
        tint,
    );
}

const DIFF_COLUMNS: [(&str, f32); 5] =
    [("id", 64.0), ("name", 250.0), ("first", 160.0), ("second", 160.0), ("change", 130.0)];

const DIFF_COLUMNS_NARROW: [(&str, f32); 4] =
    [("id", 56.0), ("name", 140.0), ("first", 90.0), ("second", 90.0)];

fn diff_table(ui: &mut Ui, found: &[Difference]) {
    let narrow = ui.available_width() < NARROW;
    let columns: &[(&str, f32)] = if narrow { &DIFF_COLUMNS_NARROW } else { &DIFF_COLUMNS };
    let need: f32 = columns.iter().map(|c| c.1).sum::<f32>() + 6.0;
    egui::ScrollArea::horizontal().id_salt("diff table").auto_shrink([false, true]).show(
        ui,
        |ui| {
            let w = need.max(ui.available_width());
            ui.allocate_ui_with_layout(
                Vec2::new(w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(w);
                    Table::new(columns, found.len()).show(ui, |i, p, r, at| {
                        let d = &found[i];
                        let flag = matches!(d.kind, Kind::Flag(_));
                        let width = |c: usize| columns[c].1;
                        cell(p, r, at(0), width(0), &d.id, LEGEND);
                        let name = if flag { format!("  {}", d.name) } else { d.name.clone() };
                        cell(p, r, at(1), width(1), &name, VALUE);
                        fn none(s: &str) -> (&str, egui::Color32) {
                            if s.is_empty() { ("none", LEGEND) } else { (s, VALUE) }
                        }
                        let (first, tint) = none(&d.first);
                        cell(p, r, at(2), width(2), first, tint);
                        let (second, tint) = none(&d.second);
                        cell(p, r, at(3), width(3), second, tint);
                        if !narrow {
                            let tint = if d.change == Change::Changed { WARN } else { LEGEND };
                            cell(p, r, at(4), width(4), d.change.text(), tint);
                        }
                    });
                },
            );
        },
    );
}

fn stacked(ui: &mut Ui, shown: &[Shown]) {
    for s in shown {
        let flag = matches!(s.kind, Kind::Flag(_));
        let name = if flag { format!("  {}", s.name) } else { s.name.clone() };
        Line::new().value(&s.id).tint(LEGEND).gap(8.0).value(name).wrapped(ui);
        let value_tint = match s.on {
            Some(false) => LEGEND,
            _ => TRACE,
        };
        let mut line = Line::new().legend("value").gap(4.0).value(&s.value).tint(value_tint);
        if !s.min.is_empty() || !s.max.is_empty() {
            line = line.gap(12.0).legend("min").gap(4.0).value(&s.min);
            line = line.gap(12.0).legend("max").gap(4.0).value(&s.max);
        }
        line.wrapped(ui);
        let state = match s.badge {
            Some(b) => b.text().to_string(),
            None => s.state.clone(),
        };
        if !state.is_empty() {
            Line::new().note(state).wrapped(ui);
        }
        ui.add_space(4.0);
    }
}

fn table(ui: &mut Ui, id: &str, shown: &[Shown]) {
    if ui.available_width() < NARROW {
        return stacked(ui, shown);
    }
    let need: f32 = COLUMNS.iter().map(|c| c.1).sum::<f32>() + 6.0;
    egui::ScrollArea::horizontal().id_salt(("table", id)).auto_shrink([false, true]).show(
        ui,
        |ui| {
            let w = need.max(ui.available_width());
            ui.allocate_ui_with_layout(
                Vec2::new(w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(w);
                    Table::new(&COLUMNS, shown.len()).show(ui, |i, p, r, at| {
                        let s = &shown[i];
                        let flag = matches!(s.kind, Kind::Flag(_));
                        let width = |c: usize| COLUMNS[c].1;
                        cell(p, r, at(0), width(0), &s.id, LEGEND);
                        let name = if flag { format!("  {}", s.name) } else { s.name.clone() };
                        cell(p, r, at(1), width(1), &name, VALUE);
                        let value_tint = match s.on {
                            Some(false) => LEGEND,
                            _ => TRACE,
                        };
                        cell(p, r, at(2), width(2), &s.value, value_tint);
                        cell(p, r, at(3), width(3), &s.min, VALUE);
                        cell(p, r, at(4), width(4), &s.max, VALUE);
                        match s.badge {
                            Some(b) => badge(p, r, at(5), width(5), b),
                            None => cell(p, r, at(5), width(5), &s.state, LEGEND),
                        }
                    });
                },
            );
        },
    );
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

pub fn run(app: App) -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([360.0, 480.0])
            .with_title("inverterbench")
            .with_app_id("inverterbench"),
        ..Default::default()
    };
    eframe::run_native(
        "inverterbench",
        opts,
        Box::new(move |cc| {
            install(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}
