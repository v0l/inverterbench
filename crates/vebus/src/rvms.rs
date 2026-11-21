use crate::scale::SettingInfo;
use crate::sim::{SimDevice, SimMulti, SimMultiState};
use crate::table::table;
use std::collections::BTreeMap;
use std::fmt;

pub const SUFFIX: &str = ".rvms";

const FILE_HEADER: &[u8] = b"VEConfig setting section file";
const MK2_SECTION: &str = "Mk2vscInfo";
const INFO_SECTION: &str = "BareSettingInfo";
const DATA_SECTION: &str = "BareSettingData";

const INFO_PREFIX: usize = 11;
const INFO_ENTRY: usize = 10;
const SECTION_TRAILER: usize = 4;
const DATA_FIRMWARE_AT: usize = 8;
const DATA_SERIAL_AT: usize = 0x24;
const DATA_SETTINGS_AT: usize = 0x46;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RvmsError {
    NotRvms,
    Truncated(&'static str),
    MissingSection(&'static str),
    NoDevices,
}

impl fmt::Display for RvmsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RvmsError::NotRvms => write!(f, "not a VE Configure setting file"),
            RvmsError::Truncated(what) => write!(f, "the file ends inside {what}"),
            RvmsError::MissingSection(name) => write!(f, "the file has no {name} section"),
            RvmsError::NoDevices => write!(f, "the file holds no device settings"),
        }
    }
}

impl std::error::Error for RvmsError {}

#[derive(Clone, Debug, PartialEq)]
pub struct RvmsUnit {
    pub firmware: u32,
    pub serial: String,
    pub settings: BTreeMap<u16, u16>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rvms {
    pub ve_configure_version: String,
    pub firmware: u32,
    pub info: BTreeMap<u16, SettingInfo>,
    pub units: Vec<RvmsUnit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deviation {
    pub unit: usize,
    pub id: u16,
    pub raw: u16,
    pub reason: String,
}

struct Section<'a> {
    name: String,
    payload: &'a [u8],
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn sections(bytes: &[u8]) -> Result<Vec<Section<'_>>, RvmsError> {
    let header_len = usize::from(u16_at(bytes, 0).ok_or(RvmsError::NotRvms)?);
    if bytes.get(2..2 + header_len) != Some(FILE_HEADER) {
        return Err(RvmsError::NotRvms);
    }
    let mut at = 2 + header_len;
    let mut found = Vec::new();
    while at < bytes.len() {
        let name_len =
            usize::from(u16_at(bytes, at).ok_or(RvmsError::Truncated("a section name"))?);
        let name_bytes =
            bytes.get(at + 2..at + 2 + name_len).ok_or(RvmsError::Truncated("a section name"))?;
        let end_at = at + 2 + name_len;
        let end = u32_at(bytes, end_at).ok_or(RvmsError::Truncated("a section header"))? as usize;
        let start = end_at + 4;
        let payload = bytes.get(start..end).ok_or(RvmsError::Truncated("a section"))?;
        found.push(Section { name: String::from_utf8_lossy(name_bytes).into_owned(), payload });
        at = end;
    }
    Ok(found)
}

fn find<'a>(all: &'a [Section<'a>], name: &'static str) -> Result<&'a [u8], RvmsError> {
    all.iter().find(|s| s.name == name).map(|s| s.payload).ok_or(RvmsError::MissingSection(name))
}

fn version_text(payload: &[u8]) -> String {
    let len = u16_at(payload, 4).map_or(0, usize::from);
    payload.get(6..6 + len).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
}

fn parse_info(payload: &[u8]) -> Result<(u32, BTreeMap<u16, SettingInfo>), RvmsError> {
    let firmware = u32_at(payload, 4).ok_or(RvmsError::Truncated("the setting info"))?;
    let body = payload
        .len()
        .checked_sub(INFO_PREFIX + SECTION_TRAILER)
        .ok_or(RvmsError::Truncated("the setting info"))?;
    let known = table().settings.len();
    let mut info = BTreeMap::new();
    for id in 0..(body / INFO_ENTRY).min(known) {
        let at = INFO_PREFIX + id * INFO_ENTRY;
        let word = |i: usize| u16_at(payload, at + 2 * i).unwrap_or(0);
        let sc = word(0) as i16;
        if sc == 0 {
            continue;
        }
        info.insert(
            id as u16,
            SettingInfo {
                sc,
                offset: word(1) as i16,
                default: word(2),
                minimum: word(3),
                maximum: word(4),
                access_level: None,
            },
        );
    }
    Ok((firmware, info))
}

fn parse_unit(payload: &[u8], info: &BTreeMap<u16, SettingInfo>) -> Result<RvmsUnit, RvmsError> {
    let firmware =
        u32_at(payload, DATA_FIRMWARE_AT).ok_or(RvmsError::Truncated("the device settings"))?;
    let serial_len = u16_at(payload, DATA_SERIAL_AT).map_or(0, usize::from);
    let serial = payload
        .get(DATA_SERIAL_AT + 2..DATA_SERIAL_AT + 2 + serial_len)
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();
    let mut settings = BTreeMap::new();
    for &id in info.keys() {
        let at = DATA_SETTINGS_AT + usize::from(id) * 2;
        let raw = u16_at(payload, at).ok_or(RvmsError::Truncated("the device settings"))?;
        settings.insert(id, raw);
    }
    Ok(RvmsUnit { firmware, serial, settings })
}

impl Rvms {
    pub fn parse(bytes: &[u8]) -> Result<Rvms, RvmsError> {
        let all = sections(bytes)?;
        let ve_configure_version = version_text(find(&all, MK2_SECTION)?);
        let (firmware, info) = parse_info(find(&all, INFO_SECTION)?)?;
        let units = all
            .iter()
            .filter(|s| s.name == DATA_SECTION)
            .map(|s| parse_unit(s.payload, &info))
            .collect::<Result<Vec<_>, _>>()?;
        if units.is_empty() {
            return Err(RvmsError::NoDevices);
        }
        Ok(Rvms { ve_configure_version, firmware, info, units })
    }

    pub fn open(path: &std::path::Path) -> Result<Rvms, String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        Rvms::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn deviations(&self) -> Vec<Deviation> {
        let mut found = Vec::new();
        for (unit_index, unit) in self.units.iter().enumerate() {
            for (&id, &raw) in &unit.settings {
                let info = &self.info[&id];
                let def = table().setting(id);
                let reason = if def.is_some_and(|d| d.is_flags()) {
                    let outside = raw & !info.maximum;
                    (outside != 0).then(|| {
                        format!(
                            "flags 0x{outside:04X} are not in the supported mask 0x{:04X}",
                            info.maximum
                        )
                    })
                } else if !info.contains(raw) {
                    Some(format!("outside {} to {}", info.minimum, info.maximum))
                } else {
                    None
                };
                if let Some(reason) = reason {
                    found.push(Deviation { unit: unit_index, id, raw, reason });
                }
                if let Some(def) = def {
                    let expected = -i32::from(def.raw_bias);
                    if i32::from(info.offset) != expected && def.raw_bias != 0 {
                        found.push(Deviation {
                            unit: unit_index,
                            id,
                            raw,
                            reason: format!("offset {} but the table says {expected}", info.offset),
                        });
                    }
                }
            }
        }
        found
    }

    pub fn sim_devices(&self) -> BTreeMap<u8, SimDevice> {
        self.units
            .iter()
            .enumerate()
            .map(|(address, unit)| {
                (
                    address as u8,
                    SimDevice {
                        firmware: unit.firmware,
                        state: 0,
                        sub_state: 0,
                        ram_info: BTreeMap::new(),
                        ram: BTreeMap::new(),
                        setting_info: self.info.clone(),
                        settings: unit.settings.clone(),
                    },
                )
            })
            .collect()
    }

    pub fn sim(&self) -> SimMulti {
        SimMulti::new(SimMultiState::appendix2(), self.sim_devices())
    }
}
