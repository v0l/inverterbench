use crate::setting::{Catalog, Setting};
use crate::{Family, Identity, Unit};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FORMAT: &str = "inverterbench settings snapshot";
pub const READABLE_FORMATS: [&str; 2] = [FORMAT, "inverter-config settings snapshot"];
pub const VERSION: u32 = 2;
pub const READABLE_VERSIONS: [u32; 2] = [1, 2];
pub const SUFFIX: &str = ".toml";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub format: String,
    pub version: u32,
    pub saved_unix: u64,
    pub source: String,
    #[serde(default)]
    pub family: Family,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface_firmware: Option<u32>,
    #[serde(default, skip_serializing)]
    pub mk2_firmware: Option<u32>,
    #[serde(rename = "device", default)]
    pub devices: Vec<DeviceRecord>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub address: u8,
    pub firmware: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_id: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub product: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(rename = "setting", default)]
    pub settings: Vec<Setting>,
}

impl DeviceRecord {
    pub fn of(unit: &Unit, settings: &[Setting]) -> DeviceRecord {
        DeviceRecord {
            address: unit.address,
            firmware: unit.firmware,
            version: unit.version.clone(),
            product_id: unit.product_id,
            product: unit.product.clone(),
            serial: unit.serial.clone(),
            settings: settings.to_vec(),
        }
    }

    pub fn unit(&self) -> Unit {
        Unit {
            address: self.address,
            firmware: self.firmware,
            version: if self.version.is_empty() {
                self.firmware.to_string()
            } else {
                self.version.clone()
            },
            product_id: self.product_id,
            product: self.product.clone(),
            serial: self.serial.clone(),
            state: None,
        }
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Snapshot {
    pub fn new(source: &str, identity: &Identity, devices: Vec<DeviceRecord>) -> Snapshot {
        Snapshot {
            format: FORMAT.into(),
            version: VERSION,
            saved_unix: now_unix(),
            source: source.into(),
            family: identity.family,
            interface: identity.interface.as_ref().map(|i| i.name.clone()),
            interface_firmware: identity.interface.as_ref().map(|i| i.firmware),
            mk2_firmware: None,
            devices,
        }
    }

    pub fn identity(&self) -> Identity {
        Identity {
            family: self.family,
            interface: self
                .interface
                .clone()
                .zip(self.interface_firmware)
                .map(|(name, firmware)| crate::Interface { name, firmware }),
            units: self.devices.iter().map(DeviceRecord::unit).collect(),
        }
    }

    pub fn to_toml(&self) -> Result<String, String> {
        toml::to_string(self).map_err(|e| e.to_string())
    }

    pub fn parse(
        text: &str,
        catalog: impl Fn(Family) -> &'static dyn Catalog,
    ) -> Result<Snapshot, String> {
        let mut snapshot: Snapshot = toml::from_str(text).map_err(|e| e.to_string())?;
        if !READABLE_FORMATS.contains(&snapshot.format.as_str()) {
            return Err(format!("not a settings snapshot: format is {:?}", snapshot.format));
        }
        if !READABLE_VERSIONS.contains(&snapshot.version) {
            return Err(format!(
                "snapshot version {} is not known, this app reads versions 1 to {VERSION}",
                snapshot.version
            ));
        }
        if snapshot.version == 1 {
            snapshot.family = Family::VeBus;
            if let Some(firmware) = snapshot.mk2_firmware.take() {
                snapshot.interface = Some(crate::MK2.into());
                snapshot.interface_firmware = Some(firmware);
            }
            snapshot.version = VERSION;
        }
        let catalog = catalog(snapshot.family);
        for device in &mut snapshot.devices {
            let record = DeviceRecord { settings: Vec::new(), ..device.clone() };
            for setting in &mut device.settings {
                *setting = catalog.restore(&record, setting)?;
            }
        }
        Ok(snapshot)
    }

    pub fn file_name(&self) -> String {
        let firmware = self.devices.first().map_or(0, |d| d.firmware);
        format!("{}-{firmware}-{}{SUFFIX}", self.family.key(), self.saved_unix)
    }

    pub fn save_in(&self, dir: &Path) -> Result<PathBuf, String> {
        let path = dir.join(self.file_name());
        let text = self.to_toml()?;
        std::fs::write(&path, text)
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        Ok(path)
    }

    pub fn open(
        path: &Path,
        catalog: impl Fn(Family) -> &'static dyn Catalog,
    ) -> Result<Snapshot, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read {}: {e}", path.display()))?;
        Self::parse(&text, catalog).map_err(|e| format!("{}: {e}", path.display()))
    }
}
