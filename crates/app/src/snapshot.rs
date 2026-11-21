use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use vebus::SettingReading;
use vebus::scale::SettingInfo;
use vebus::table::{FLAG_BITS_PER_SETTING, FlagStatus, table};

pub const FORMAT: &str = "inverter-config settings snapshot";
pub const VERSION: u32 = 1;
pub const SUFFIX: &str = ".toml";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub format: String,
    pub version: u32,
    pub saved_unix: u64,
    pub source: String,
    pub mk2_firmware: Option<u32>,
    #[serde(rename = "device", default)]
    pub devices: Vec<DeviceSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceSnapshot {
    pub address: u8,
    pub firmware: u32,
    #[serde(rename = "setting", default)]
    pub settings: Vec<SettingSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingSnapshot {
    pub id: u16,
    pub name: String,
    pub raw: u16,
    pub value: f64,
    pub unit: String,
    pub scale: i16,
    pub offset: i16,
    pub default: u16,
    pub minimum: u16,
    pub maximum: u16,
    #[serde(rename = "flag", default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<FlagSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlagSnapshot {
    pub bit: u8,
    pub name: String,
    pub on: bool,
    pub status: String,
}

pub fn status_name(status: FlagStatus) -> &'static str {
    match status {
        FlagStatus::Promoted => "promoted",
        FlagStatus::NotPromoted => "not_promoted",
        FlagStatus::Unused => "unused",
    }
}

impl SettingSnapshot {
    pub fn of(reading: &SettingReading) -> SettingSnapshot {
        let def = reading.def();
        let flags = def
            .and_then(|d| d.flags_base)
            .map(|base| {
                (0..FLAG_BITS_PER_SETTING)
                    .map(|i| {
                        let bit = base + i;
                        FlagSnapshot {
                            bit,
                            name: table().flag(bit).map_or("unused".into(), |f| f.name.clone()),
                            on: reading.raw & (1 << i) != 0,
                            status: status_name(table().flag_status(bit)).into(),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        SettingSnapshot {
            id: reading.id,
            name: def.map_or(String::new(), |d| d.name.clone()),
            raw: reading.raw,
            value: reading.value(),
            unit: def.map_or(String::new(), |d| d.unit().symbol.clone()),
            scale: reading.info.sc,
            offset: reading.info.offset,
            default: reading.info.default,
            minimum: reading.info.minimum,
            maximum: reading.info.maximum,
            flags,
        }
    }

    pub fn reading(&self) -> SettingReading {
        SettingReading {
            id: self.id,
            raw: self.raw,
            info: SettingInfo {
                sc: self.scale,
                offset: self.offset,
                default: self.default,
                minimum: self.minimum,
                maximum: self.maximum,
                access_level: None,
            },
        }
    }

    fn check(&self) -> Result<(), String> {
        if table().setting(self.id).is_none() {
            return Err(format!("setting {} is not in the VE.Bus table", self.id));
        }
        if self.scale == 0 {
            return Err(format!("setting {} has scale 0", self.id));
        }
        let scaled = self.reading().value();
        if (scaled - self.value).abs() > 1e-6 * scaled.abs().max(1.0) {
            return Err(format!(
                "setting {}: value {} does not match raw {} (gives {scaled})",
                self.id, self.value, self.raw
            ));
        }
        for flag in &self.flags {
            let base = table().setting(self.id).and_then(|d| d.flags_base);
            let Some(i) = base.and_then(|b| flag.bit.checked_sub(b)) else {
                return Err(format!("setting {} has no flag {}", self.id, flag.bit));
            };
            if i >= FLAG_BITS_PER_SETTING || (self.raw & (1 << i) != 0) != flag.on {
                return Err(format!("setting {} flag {} does not match raw", self.id, flag.bit));
            }
        }
        Ok(())
    }
}

impl Snapshot {
    pub fn new(source: &str, mk2_firmware: Option<u32>, devices: Vec<DeviceSnapshot>) -> Self {
        let saved_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Snapshot {
            format: FORMAT.into(),
            version: VERSION,
            saved_unix,
            source: source.into(),
            mk2_firmware,
            devices,
        }
    }

    pub fn to_toml(&self) -> Result<String, String> {
        toml::to_string(self).map_err(|e| e.to_string())
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let snapshot: Snapshot = toml::from_str(text).map_err(|e| e.to_string())?;
        if snapshot.format != FORMAT {
            return Err(format!("not a settings snapshot: format is {:?}", snapshot.format));
        }
        if snapshot.version != VERSION {
            return Err(format!(
                "snapshot version {} is not known, this app reads version {VERSION}",
                snapshot.version
            ));
        }
        for setting in snapshot.devices.iter().flat_map(|d| &d.settings) {
            setting.check()?;
        }
        Ok(snapshot)
    }

    pub fn file_name(&self) -> String {
        let firmware = self.devices.first().map_or(0, |d| d.firmware);
        format!("vebus-{firmware}-{}{SUFFIX}", self.saved_unix)
    }

    pub fn save_in(&self, dir: &Path) -> Result<PathBuf, String> {
        let path = dir.join(self.file_name());
        let text = self.to_toml()?;
        std::fs::write(&path, text)
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        Ok(path)
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read {}: {e}", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }
}
