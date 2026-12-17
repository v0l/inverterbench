use crate::snapshot::Snapshot;
use std::collections::BTreeMap;
use std::path::PathBuf;
use vebus::SettingReading;
use vebus::table::{FLAG_BITS_PER_SETTING, FlagStatus, table};
use vebus::write::{Refusal, SnapshotReceipt, WritePlan};

pub const ALLOW_REAL_WRITES_VAR: &str = "INVERTERBENCH_ALLOW_REAL_WRITES";

pub fn real_writes_allowed_by_env() -> bool {
    std::env::var(ALLOW_REAL_WRITES_VAR).is_ok_and(|v| v == "1")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub address: u8,
    pub id: u16,
    pub name: String,
    pub old: u16,
    pub new: u16,
    pub old_text: String,
    pub new_text: String,
    pub range: String,
    pub changes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Confirm {
    pub title: String,
    pub items: Vec<Pending>,
    pub skipped: Vec<String>,
    pub restore: bool,
}

#[derive(Debug, Default)]
pub struct EditState {
    pub on: bool,
    pub allow_real: bool,
    pub setting: Option<u16>,
    pub text: String,
    pub flags_raw: Option<u16>,
    pub confirm: Option<Confirm>,
    pub snapshot: Option<PathBuf>,
    pub log: Vec<(bool, String)>,
    pub waiting: usize,
    pub sent: usize,
    pub demo: Option<(u8, u8)>,
}

impl EditState {
    pub fn new() -> EditState {
        EditState { allow_real: real_writes_allowed_by_env(), ..EditState::default() }
    }

    pub fn reset(&mut self) {
        *self = EditState { allow_real: self.allow_real, demo: self.demo, ..EditState::default() };
    }

    pub fn select(&mut self, id: Option<u16>) {
        self.setting = id;
        self.text.clear();
        self.flags_raw = None;
    }
}

pub fn shown(reading: &SettingReading, raw: u16) -> String {
    SettingReading { id: reading.id, raw, info: reading.info }.display()
}

pub fn unit_of(reading: &SettingReading) -> String {
    reading.def().map(|d| d.unit().symbol.clone()).unwrap_or_default()
}

pub fn parse_value(reading: &SettingReading, text: &str) -> Option<u16> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    let raw = (value / reading.info.scale() - f64::from(reading.info.offset)).round();
    (0.0..=f64::from(u16::MAX)).contains(&raw).then_some(raw as u16)
}

pub fn plan(reading: &SettingReading, new: u16) -> Result<WritePlan, Refusal> {
    WritePlan::setting(table(), reading.id, new, reading.raw, Some(&reading.info))
}

pub fn range_text(reading: &SettingReading) -> String {
    let def = reading.def();
    if def.is_some_and(|d| d.is_flags()) {
        return format!("flag mask 0x{:04X}", reading.info.supported_flag_mask());
    }
    let lo = shown(reading, reading.info.minimum);
    let hi = shown(reading, reading.info.maximum);
    format!("{lo} to {hi}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlagControl {
    Editable,
    Disabled(&'static str),
}

pub fn flag_control(reading: &SettingReading, bit_in_word: u8) -> FlagControl {
    let Some(base) = reading.def().and_then(|d| d.flags_base) else {
        return FlagControl::Disabled("not a flags setting");
    };
    match table().flag_status(base + bit_in_word) {
        FlagStatus::NotPromoted => {
            FlagControl::Disabled("not promoted option, can damage the device")
        }
        FlagStatus::Unused => FlagControl::Disabled("unused, must not be changed"),
        FlagStatus::Promoted if reading.info.supported_flag_mask() & (1 << bit_in_word) == 0 => {
            FlagControl::Disabled("not reported by the device")
        }
        FlagStatus::Promoted => FlagControl::Editable,
    }
}

pub fn flag_changes(reading: &SettingReading, old: u16, new: u16) -> Vec<String> {
    let Some(base) = reading.def().and_then(|d| d.flags_base) else {
        return Vec::new();
    };
    (0..FLAG_BITS_PER_SETTING)
        .filter(|i| (old ^ new) & (1 << i) != 0)
        .map(|i| {
            let bit = base + i;
            let name = table().flag(bit).map_or("unused", |f| f.name.as_str());
            let to = if new & (1 << i) != 0 { "on" } else { "off" };
            let from = if old & (1 << i) != 0 { "on" } else { "off" };
            format!("bit {bit} {name}: {from} to {to}")
        })
        .collect()
}

pub fn pending(address: u8, reading: &SettingReading, new: u16) -> Pending {
    Pending {
        address,
        id: reading.id,
        name: reading.def().map_or(String::new(), |d| d.name.clone()),
        old: reading.raw,
        new,
        old_text: shown(reading, reading.raw),
        new_text: shown(reading, new),
        range: range_text(reading),
        changes: flag_changes(reading, reading.raw, new),
    }
}

pub struct RestorePlan {
    pub items: Vec<Pending>,
    pub skipped: Vec<String>,
}

pub fn restore_plan(devices: &[(u8, u32, &[SettingReading])], snapshot: &Snapshot) -> RestorePlan {
    let mut items = Vec::new();
    let mut skipped = Vec::new();
    if snapshot.family != device::Family::VeBus {
        skipped.push(format!(
            "the snapshot is {}, only VE.Bus can be written",
            snapshot.family.name()
        ));
        return RestorePlan { items, skipped };
    }
    for saved in &snapshot.devices {
        let Some((address, firmware, current)) =
            devices.iter().find(|(a, _, _)| *a == saved.address)
        else {
            skipped.push(format!("device {} is not connected", saved.address));
            continue;
        };
        if *firmware != saved.firmware {
            skipped.push(format!(
                "device {address}: firmware {firmware} differs from the snapshot's {}",
                saved.firmware
            ));
            continue;
        }
        for setting in &saved.settings {
            let Some(reading) = current.iter().find(|r| r.id == setting.id) else {
                skipped.push(format!("setting {} is not on device {address}", setting.id));
                continue;
            };
            let Ok(raw) = u16::try_from(setting.raw) else {
                skipped.push(format!("setting {} raw {} is not 16 bits", setting.id, setting.raw));
                continue;
            };
            if reading.raw == raw {
                continue;
            }
            match plan(reading, raw) {
                Ok(_) => items.push(pending(*address, reading, raw)),
                Err(e) => skipped.push(format!("setting {} {}: {e}", setting.id, setting.name)),
            }
        }
    }
    RestorePlan { items, skipped }
}

pub fn receipt(path: PathBuf, snapshot: &Snapshot) -> SnapshotReceipt {
    let settings: BTreeMap<(u8, u16), u16> = snapshot
        .devices
        .iter()
        .flat_map(|d| {
            d.settings.iter().filter_map(|s| Some(((d.address, s.id), u16::try_from(s.raw).ok()?)))
        })
        .collect();
    SnapshotReceipt { path, settings }
}
