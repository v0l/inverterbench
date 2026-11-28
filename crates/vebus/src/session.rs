use crate::client::{Error, Mk2, SettingReading};
use crate::command::{DeviceState, InfoPhase, LED_NAMES, LedState};
use crate::info::MasterMultiLed;
use crate::link::Link;
use crate::scale::SettingInfo;
use crate::table::{FLAG_BITS_PER_SETTING, FlagStatus, SettingDef, SettingSection, table};
use device::{DeviceRecord, Group, Identity, Indicator, Interface, Live, Reading, Setting, Unit};
use std::collections::BTreeMap;

pub const RAM_SCALE_IDS: std::ops::RangeInclusive<u8> = 0..=13;
const ALARM_LEDS: [&str; 3] = ["Overload", "Low battery", "Temperature"];

impl From<Error> for device::Error {
    fn from(e: Error) -> Self {
        match e {
            Error::Io(e) => device::Error::Link(e),
            other => device::Error::Device(other.to_string()),
        }
    }
}

fn group(section: SettingSection) -> Group {
    let rank = SettingSection::ALL.iter().position(|s| *s == section).unwrap_or(0) as u16;
    Group { rank, title: section.title().into(), reference: section.number().into() }
}

fn status(status: FlagStatus) -> device::FlagStatus {
    match status {
        FlagStatus::Promoted => device::FlagStatus::Promoted,
        FlagStatus::NotPromoted => device::FlagStatus::NotPromoted,
        FlagStatus::Unused => device::FlagStatus::Unused,
    }
}

fn flags(def: &SettingDef, reading: &SettingReading) -> Vec<device::Flag> {
    let Some(base) = def.flags_base else {
        return Vec::new();
    };
    let mask = reading.info.supported_flag_mask();
    (0..FLAG_BITS_PER_SETTING)
        .map(|i| {
            let bit = base + i;
            device::Flag {
                bit,
                name: table().flag(bit).map_or("unused".to_string(), |f| f.name.clone()),
                on: reading.raw & (1 << i) != 0,
                status: status(table().flag_status(bit)),
                reported: mask & (1 << i) != 0,
            }
        })
        .collect()
}

pub fn setting(reading: &SettingReading) -> Setting {
    let def = reading.def();
    let choices: BTreeMap<i64, String> = def
        .map(|d| d.choices.iter().enumerate().map(|(i, c)| (i as i64, c.clone())).collect())
        .unwrap_or_default();
    let is_flags = def.is_some_and(SettingDef::is_flags);
    Setting {
        id: reading.id,
        name: def.map_or(String::new(), |d| d.name.clone()),
        raw: i64::from(reading.raw),
        value: reading.value(),
        unit: def.map_or(String::new(), |d| d.unit().symbol.clone()),
        scale: reading.info.sc,
        offset: reading.info.offset,
        default: Some(i64::from(reading.info.default)),
        minimum: Some(i64::from(reading.info.minimum)),
        maximum: Some(i64::from(reading.info.maximum)),
        writable: true,
        flags: def.map(|d| flags(d, reading)).unwrap_or_default(),
        key: reading.id.to_string(),
        group: group(def.map_or(SettingSection::Settings, SettingDef::section)),
        choices,
        format: if is_flags { device::Format::Hex(4) } else { device::Format::Number },
    }
}

fn word(v: Option<i64>, what: &str, id: u16) -> Result<u16, String> {
    let v = v.ok_or(format!("setting {id} has no {what}"))?;
    u16::try_from(v).map_err(|_| format!("setting {id}: {what} {v} is not a 16-bit value"))
}

pub fn reading(setting: &Setting) -> Result<SettingReading, String> {
    let id = setting.id;
    Ok(SettingReading {
        id,
        raw: word(Some(setting.raw), "raw", id)?,
        info: SettingInfo {
            sc: setting.scale,
            offset: setting.offset,
            default: word(setting.default, "default", id)?,
            minimum: word(setting.minimum, "minimum", id)?,
            maximum: word(setting.maximum, "maximum", id)?,
            access_level: None,
        },
    })
}

pub struct VeBusCatalog;

pub static CATALOG: VeBusCatalog = VeBusCatalog;

impl device::Catalog for VeBusCatalog {
    fn restore(&self, _device: &DeviceRecord, stored: &Setting) -> Result<Setting, String> {
        let Some(def) = table().setting(stored.id) else {
            return Err(format!("setting {} is not in the VE.Bus table", stored.id));
        };
        stored.check_value()?;
        let restored = setting(&reading(stored)?);
        for flag in &stored.flags {
            let Some(i) = def.flags_base.and_then(|b| flag.bit.checked_sub(b)) else {
                return Err(format!("setting {} has no flag {}", stored.id, flag.bit));
            };
            if i >= FLAG_BITS_PER_SETTING || (restored.raw & (1 << i) != 0) != flag.on {
                return Err(format!("setting {} flag {} does not match raw", stored.id, flag.bit));
            }
        }
        Ok(restored)
    }
}

pub struct VeBus<L: Link> {
    mk2: Mk2<L>,
    identity: Option<Identity>,
}

pub fn read_settings<L: Link>(mk2: &mut Mk2<L>) -> crate::client::Result<Vec<SettingReading>> {
    let mut readings = Vec::new();
    for def in &table().settings {
        match mk2.read_setting(def.id) {
            Ok(reading) => readings.push(reading),
            Err(Error::NotSupported(..)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(readings)
}

fn soft<T>(r: crate::client::Result<T>) -> crate::client::Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(Error::Io(e)) => Err(Error::Io(e)),
        Err(_) => Ok(None),
    }
}

fn amount(v: Option<f64>, decimals: usize, unit: &str) -> String {
    v.map_or("none".to_string(), |v| format!("{v:.decimals$} {unit}"))
}

impl<L: Link> VeBus<L> {
    pub fn new(link: L) -> Self {
        VeBus { mk2: Mk2::new(link), identity: None }
    }

    pub fn mk2(&mut self) -> &mut Mk2<L> {
        &mut self.mk2
    }

    pub fn state(&mut self, address: u8) -> crate::client::Result<DeviceState> {
        self.mk2.select_address(address)?;
        self.mk2.device_state()
    }

    fn read_live(&mut self, address: u8) -> crate::client::Result<Live> {
        let mk2 = &mut self.mk2;
        mk2.select_address(address)?;
        let state = mk2.device_state()?;
        let leds = mk2.led_status()?;
        let dc = soft(mk2.dc_info())?.and_then(|d| d.reading(mk2.ram_scales()));
        let ac = soft(mk2.ac_info(InfoPhase::L1))?.and_then(|a| a.reading(mk2.ram_scales()));
        let limit = soft(mk2.master_multi_led())?;
        let indicators = LED_NAMES
            .iter()
            .enumerate()
            .map(|(bit, name)| {
                let led = leds.led(bit as u8);
                let on = led != LedState::Off;
                Indicator {
                    name: name.to_string(),
                    on,
                    blink: matches!(led, LedState::Blink | LedState::BlinkAntiPhase),
                    alarm: ALARM_LEDS.contains(name),
                }
            })
            .collect();
        let dc = dc.as_ref();
        let ac = ac.as_ref();
        let actual = limit.map(|l| MasterMultiLed::amps(l.actual_input_current));
        let readings = vec![
            Reading::new("battery", amount(dc.map(|d| d.voltage), 1, "V"), false),
            Reading::new("battery current", amount(dc.map(|d| d.current), 1, "A"), false),
            Reading::new("ac in", amount(ac.map(|a| a.mains_voltage), 1, "V"), false),
            Reading::new("ac in current", amount(ac.map(|a| a.mains_current), 1, "A"), false),
            Reading::new("ac out", amount(ac.map(|a| a.inverter_voltage), 1, "V"), false),
            Reading::new("ac out current", amount(ac.map(|a| a.inverter_current), 1, "A"), false),
            Reading::new(
                "frequency",
                amount(dc.and_then(|d| d.inverter_frequency), 1, "Hz"),
                false,
            ),
            Reading::new(
                "mains frequency",
                amount(ac.and_then(|a| a.mains_frequency), 1, "Hz"),
                false,
            ),
            Reading::new("input current limit", amount(actual, 1, "A"), true),
        ];
        let lines = limit
            .map(|l| {
                vec![(
                    "input limit range".to_string(),
                    format!(
                        "{:.1} A to {:.1} A",
                        MasterMultiLed::amps(l.minimum_input_current),
                        MasterMultiLed::amps(l.maximum_input_current)
                    ),
                )]
            })
            .unwrap_or_default();
        Ok(Live { state: Some(state.describe()), indicators, readings, lines })
    }
}

impl<L: Link> device::Device for VeBus<L> {
    fn identify(&mut self) -> device::Result<Identity> {
        if let Some(identity) = &self.identity {
            return Ok(identity.clone());
        }
        let version = self.mk2.mk2_version()?;
        let addresses = self.mk2.discover()?;
        let mut units = Vec::new();
        for &address in &addresses {
            self.mk2.select_address(address)?;
            let firmware = self.mk2.device_version()?;
            let state = self.mk2.device_state()?;
            units.push(Unit {
                address,
                firmware,
                version: firmware.to_string(),
                product_id: None,
                product: String::new(),
                serial: None,
                state: Some(state.describe()),
            });
        }
        if let Some(&first) = addresses.first() {
            self.mk2.select_address(first)?;
            self.mk2.load_ram_scales(RAM_SCALE_IDS)?;
        }
        let identity = Identity {
            family: device::Family::VeBus,
            interface: Some(Interface { name: device::MK2.into(), firmware: version.version }),
            units,
        };
        self.identity = Some(identity.clone());
        Ok(identity)
    }

    fn settings(&mut self, address: u8) -> device::Result<Vec<Setting>> {
        self.mk2.select_address(address)?;
        Ok(read_settings(&mut self.mk2)?.iter().map(setting).collect())
    }

    fn live(&mut self, address: u8) -> device::Result<Live> {
        Ok(self.read_live(address)?)
    }
}
