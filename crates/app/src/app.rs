use crate::diff::{self, Change, Difference};
use crate::rows::{self, Badge, Kind, Shown};
use crate::snapshot::{DeviceSnapshot, SUFFIX, SettingSnapshot, Snapshot};
use crate::worker::{self, Connection, Event, Live, Source};
use egui::{Color32, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2};
use egui_bench::prelude::*;
use std::path::{Path, PathBuf};
use vebus::SettingReading;
use vebus::command::{DeviceState, LED_NAMES, LedState};

pub const NARROW: f32 = 600.0;
const HEADER_NARROW: f32 = 800.0;
const COLUMN: f32 = 98.0;
const ALARM_LEDS: [&str; 3] = ["Overload", "Low battery", "Temperature"];
const COLUMNS: [(&str, f32); 6] = [
    ("id", 56.0),
    ("name", 250.0),
    ("value", 120.0),
    ("min", 96.0),
    ("max", 96.0),
    ("flag state", 220.0),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Connection,
    Device,
    Settings,
    Compare,
}

impl Tab {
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
    Connected { mk2_firmware: u32 },
    Failed(String),
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub address: u8,
    pub firmware: u32,
    pub state: Option<DeviceState>,
    pub live: Option<Live>,
    pub settings: Vec<SettingReading>,
    pub trouble: Option<String>,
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
    pub devices: Vec<Device>,
}

pub struct App {
    pub tab: Tab,
    pub pick: Source,
    pub ports: Vec<String>,
    pub state: State,
    pub devices: Vec<Device>,
    pub selected: usize,
    pub filter: String,
    pub notice: Option<(bool, String)>,
    pub snapshot_dir: PathBuf,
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
            pick: Source::Simulator,
            ports: worker::ports(),
            state: State::Idle,
            devices: Vec::new(),
            selected: 0,
            filter: String::new(),
            notice: None,
            snapshot_dir: dirs::document_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| PathBuf::from(".")),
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

    pub fn connect_on_start(&mut self) {
        self.pick = Source::Simulator;
        self.wants_connect = true;
    }

    pub fn connected(&self) -> bool {
        self.connection.is_some()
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

    pub fn settings(&self) -> &[SettingReading] {
        self.device().map_or(&[], |d| d.settings.as_slice())
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        let devices: Vec<DeviceSnapshot> = self
            .devices
            .iter()
            .filter(|d| !d.settings.is_empty())
            .map(|d| DeviceSnapshot {
                address: d.address,
                firmware: d.firmware,
                settings: d.settings.iter().map(SettingSnapshot::of).collect(),
            })
            .collect();
        if devices.is_empty() {
            return None;
        }
        let (source, mk2) = match &self.state {
            State::Connected { mk2_firmware } => (self.pick.label(), Some(*mk2_firmware)),
            State::File(path) => (path.display().to_string(), None),
            _ => (self.pick.label(), None),
        };
        Some(Snapshot::new(&source, mk2, devices))
    }

    pub fn save_in(&mut self, dir: &Path) -> Result<PathBuf, String> {
        let snapshot = self.snapshot().ok_or("no settings have been read yet")?;
        let path = snapshot.save_in(dir)?;
        self.snapshot_dir = dir.to_path_buf();
        Ok(path)
    }

    pub fn load_devices(path: &Path) -> Result<Vec<Device>, String> {
        let devices = if path.extension().is_some_and(|e| e == "rvms") {
            let rvms = vebus::rvms::Rvms::open(path)?;
            rvms.units
                .iter()
                .enumerate()
                .map(|(address, unit)| Device {
                    address: address as u8,
                    firmware: unit.firmware,
                    state: None,
                    live: None,
                    settings: unit
                        .settings
                        .iter()
                        .map(|(&id, &raw)| vebus::SettingReading { id, raw, info: rvms.info[&id] })
                        .collect(),
                    trouble: None,
                })
                .collect()
        } else {
            Snapshot::open(path)?
                .devices
                .iter()
                .map(|d| Device {
                    address: d.address,
                    firmware: d.firmware,
                    state: None,
                    live: None,
                    settings: d.settings.iter().map(SettingSnapshot::reading).collect(),
                    trouble: None,
                })
                .collect()
        };
        Ok(devices)
    }

    pub fn live_side(&self) -> Option<Side> {
        self.devices.iter().any(|d| !d.settings.is_empty()).then(|| Side {
            label: match &self.state {
                State::File(p) => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                _ => format!("live {}", self.pick.label()),
            },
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
        let devices = Self::load_devices(path)?;
        let label = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.set_side(slot, Some(Side { label, devices }));
        if let Some(dir) = path.parent() {
            self.snapshot_dir = dir.to_path_buf();
        }
        Ok(())
    }

    pub fn differences(&self) -> Option<Vec<Difference>> {
        let (a, b) = (self.first.as_ref()?, self.second.as_ref()?);
        let settings =
            |s: &Side| s.devices.get(self.unit).map_or(Vec::new(), |d| d.settings.clone());
        Some(diff::diff(&settings(a), &settings(b)))
    }

    pub fn open_snapshot(&mut self, path: &Path) -> Result<(), String> {
        let devices = Self::load_devices(path)?;
        self.disconnect();
        self.devices = devices;
        self.state = State::File(path.to_path_buf());
        if let Some(dir) = path.parent() {
            self.snapshot_dir = dir.to_path_buf();
        }
        Ok(())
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
            Event::Connected { mk2_firmware, devices } => {
                self.state = State::Connected { mk2_firmware };
                self.devices = devices
                    .into_iter()
                    .map(|f| Device {
                        address: f.address,
                        firmware: f.firmware,
                        state: Some(f.state),
                        live: None,
                        settings: Vec::new(),
                        trouble: None,
                    })
                    .collect();
            }
            Event::Settings { address, readings } => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.address == address) {
                    d.settings = readings;
                }
            }
            Event::Live { address, live } => {
                if let Some(d) = self.devices.iter_mut().find(|d| d.address == address) {
                    d.state = Some(live.state);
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
            State::Connected { mk2_firmware } => {
                let state = self
                    .device()
                    .and_then(|d| d.state)
                    .map_or("no device".to_string(), |s| s.describe());
                let device_fw =
                    self.device().map_or(String::new(), |d| format!(", device {}", d.firmware));
                (
                    !self.devices.is_empty(),
                    format!(
                        "mk2 {mk2_firmware}{device_fw}, {}, {state}",
                        count(self.devices.len())
                    ),
                )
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
        let title = egui::RichText::new("INVERTER CONFIG")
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
        section(ui, "link", "the interface to the VE.Bus", |ui| {
            let mut options = vec![(Source::Simulator, "simulator, appendix 2 Multi".to_string())];
            #[cfg(feature = "writes")]
            {
                use vebus::Misbehaviour;
                for how in [
                    Misbehaviour::DropWrite,
                    Misbehaviour::WrongReadBack,
                    Misbehaviour::SilentMidWrite,
                ] {
                    options.push((
                        Source::SimulatorFaulty(how),
                        format!("simulator that {}", worker::faulty_label(how)),
                    ));
                }
            }
            options.extend(self.ports.iter().map(|p| (Source::Port(p.clone()), p.clone())));
            row(ui, "link", |ui| {
                choice(ui, "link", &mut self.pick, options);
            });
            if self.ports.is_empty() {
                hint(ui, "no serial ports found; plug in the MK3-USB and refresh");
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
                "Reading sends only read commands. Writing is possible only in edit mode on the settings tab, and only on the simulator unless INVERTER_CONFIG_ALLOW_REAL_WRITES=1 is set.",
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
            section(ui, "no device", "", |ui| {
                let text = match &self.state {
                    State::Connecting => "Looking for VE.Bus devices.",
                    State::Connected { .. } => "The interface answered but no VE.Bus device did.",
                    _ => "Connect on the connection tab to see devices and live values.",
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
                    Line::new().legend(&format!("device {}", d.address)).show(ui);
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
                .map(|(i, d)| (i, format!("device {} firmware {}", d.address, d.firmware)))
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
            let summary = match flags {
                0 => format!("{}, {settings} settings", group.number()),
                n => format!("{}, {settings} settings, {n} flags", group.number()),
            };
            section(ui, group.title(), &summary, |ui| table(ui, group.title(), &shown));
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
                        Line::new()
                            .value(s.label.clone())
                            .note(if s.devices.len() == 1 {
                                "1 unit".to_string()
                            } else {
                                format!("{} units", s.devices.len())
                            })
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
        let Some(found) = self.differences() else {
            section(ui, "no comparison", "", |ui| {
                note(
                    ui,
                    "Pick two sides: a snapshot, a VE Configure file or the live device.",
                    LEGEND,
                )
            });
            return;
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
    Line::new().legend("firmware").column(ui, COLUMN).value(d.firmware.to_string()).show(ui);
    if let Some(state) = d.state {
        Line::new().legend("state").column(ui, COLUMN).measured(state.describe()).show(ui);
    }
    if offline {
        note(ui, "From a snapshot file: there is no device and no live values.", LEGEND);
        return;
    }
    let Some(live) = &d.live else {
        note(ui, "Waiting for the first live reading.", LEGEND);
        return;
    };
    ui.horizontal_wrapped(|ui| {
        for (bit, name) in LED_NAMES.iter().enumerate() {
            let state = live.leds.led(bit as u8);
            let on = state != LedState::Off;
            let label = match state {
                LedState::Blink | LedState::BlinkAntiPhase => format!("{name} blink"),
                _ => name.to_string(),
            };
            lamp(ui, &label, on, on && ALARM_LEDS.contains(name));
        }
    });
    ui.add_space(4.0);
    readouts(ui, &live_readouts(live));
    if let Some(limit) = live.limit {
        Line::new()
            .legend("input limit range")
            .column(ui, COLUMN + 30.0)
            .value(format!(
                "{:.1} A to {:.1} A",
                vebus::info::MasterMultiLed::amps(limit.minimum_input_current),
                vebus::info::MasterMultiLed::amps(limit.maximum_input_current)
            ))
            .show(ui);
    }
    if let Some(t) = &d.trouble {
        status(ui, false, t);
    }
}

fn dash(v: Option<f64>, decimals: usize, unit: &str) -> String {
    v.map_or("none".to_string(), |v| format!("{v:.decimals$} {unit}"))
}

pub fn live_readouts(live: &Live) -> Vec<(&'static str, String, Color32)> {
    let dc = live.dc.as_ref();
    let ac = live.ac.as_ref();
    let limit = live.limit.map(|l| vebus::info::MasterMultiLed::amps(l.actual_input_current));
    vec![
        ("battery", dash(dc.map(|d| d.voltage), 1, "V"), TRACE),
        ("battery current", dash(dc.map(|d| d.current), 1, "A"), TRACE),
        ("ac in", dash(ac.map(|a| a.mains_voltage), 1, "V"), TRACE),
        ("ac in current", dash(ac.map(|a| a.mains_current), 1, "A"), TRACE),
        ("ac out", dash(ac.map(|a| a.inverter_voltage), 1, "V"), TRACE),
        ("ac out current", dash(ac.map(|a| a.inverter_current), 1, "A"), TRACE),
        ("frequency", dash(dc.and_then(|d| d.inverter_frequency), 1, "Hz"), TRACE),
        ("mains frequency", dash(ac.and_then(|a| a.mains_frequency), 1, "Hz"), TRACE),
        ("input current limit", dash(limit, 1, "A"), TRACE),
    ]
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
    [("id", 56.0), ("name", 250.0), ("first", 130.0), ("second", 130.0), ("change", 130.0)];

const DIFF_COLUMNS_NARROW: [(&str, f32); 4] =
    [("id", 40.0), ("name", 140.0), ("first", 80.0), ("second", 80.0)];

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

fn table(ui: &mut Ui, id: &str, shown: &[Shown]) {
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
            .with_title("inverter config")
            .with_app_id("inverter-config"),
        ..Default::default()
    };
    eframe::run_native(
        "inverter-config",
        opts,
        Box::new(move |cc| {
            install(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}
