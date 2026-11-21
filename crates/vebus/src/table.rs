use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

const TABLE_TOML: &str = include_str!("../data/vebus.toml");

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Unit {
    pub symbol: String,
    pub name: String,
    pub section: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RamVarDef {
    pub id: u8,
    pub name: String,
    #[serde(default)]
    pub detail: Option<String>,
    pub unit: String,
    #[serde(default)]
    pub signed: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SettingDef {
    pub id: u16,
    pub name: String,
    #[serde(default)]
    pub detail: Option<String>,
    pub unit: String,
    #[serde(default)]
    pub flags_base: Option<u8>,
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default)]
    pub raw_bias: u16,
    #[serde(default)]
    pub active_after_reset: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FlagStatus {
    Promoted,
    NotPromoted,
    Unused,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FlagDef {
    pub bit: u8,
    pub name: String,
    #[serde(default)]
    pub detail: Option<String>,
    pub status: FlagStatus,
    #[serde(default)]
    pub inverse_of: Option<u8>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct BitSpan {
    pub first: u8,
    pub last: u8,
}

#[derive(Debug, Deserialize)]
pub struct Table {
    pub source: String,
    pub units: BTreeMap<String, Unit>,
    #[serde(rename = "ram_var")]
    pub ram_vars: Vec<RamVarDef>,
    #[serde(rename = "setting")]
    pub settings: Vec<SettingDef>,
    #[serde(rename = "flag")]
    pub flags: Vec<FlagDef>,
    pub unused_flags: BitSpan,
}

pub const FLAG_BITS_PER_SETTING: u8 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingSection {
    Settings,
    Flags,
    VirtualSwitch,
}

impl SettingSection {
    pub const ALL: [SettingSection; 3] =
        [SettingSection::Settings, SettingSection::Flags, SettingSection::VirtualSwitch];

    pub fn title(self) -> &'static str {
        match self {
            SettingSection::Settings => "settings",
            SettingSection::Flags => "flags",
            SettingSection::VirtualSwitch => "virtual switch",
        }
    }

    pub fn number(self) -> &'static str {
        match self {
            SettingSection::Settings => "7.3.13.2",
            SettingSection::Flags => "7.3.13.3",
            SettingSection::VirtualSwitch => "7.3.13.4",
        }
    }
}

pub fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Table::parse(TABLE_TOML).expect("bundled data/vebus.toml is valid"))
}

impl Table {
    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    pub fn setting(&self, id: u16) -> Option<&SettingDef> {
        self.settings.iter().find(|s| s.id == id)
    }

    pub fn ram_var(&self, id: u8) -> Option<&RamVarDef> {
        self.ram_vars.iter().find(|v| v.id == id)
    }

    pub fn ram_var_named(&self, name: &str) -> Option<&RamVarDef> {
        self.ram_vars.iter().find(|v| v.name == name)
    }

    pub fn setting_named(&self, name: &str) -> Option<&SettingDef> {
        self.settings.iter().find(|s| s.name == name)
    }

    pub fn unit(&self, key: &str) -> Option<&Unit> {
        self.units.get(key)
    }

    pub fn flag(&self, bit: u8) -> Option<&FlagDef> {
        self.flags.iter().find(|f| f.bit == bit)
    }

    pub fn flag_status(&self, bit: u8) -> FlagStatus {
        match self.flag(bit) {
            Some(flag) => flag.status,
            None => FlagStatus::Unused,
        }
    }

    pub fn flag_setting(&self, bit: u8) -> Option<&SettingDef> {
        let base = bit - bit % FLAG_BITS_PER_SETTING;
        self.settings.iter().find(|s| s.flags_base == Some(base))
    }
}

impl SettingDef {
    pub fn is_flags(&self) -> bool {
        self.flags_base.is_some()
    }

    pub fn section(&self) -> SettingSection {
        match self.id {
            _ if self.is_flags() => SettingSection::Flags,
            15..=43 | 52..=59 | 62 => SettingSection::VirtualSwitch,
            _ => SettingSection::Settings,
        }
    }

    pub fn flag_bit(&self, bit_in_word: u8) -> Option<u8> {
        self.flags_base
            .filter(|_| bit_in_word < FLAG_BITS_PER_SETTING)
            .map(|base| base + bit_in_word)
    }

    pub fn unit(&self) -> &'static Unit {
        table().unit(&self.unit).expect("setting unit is in the units table")
    }

    pub fn choice(&self, raw: u16) -> Option<&str> {
        self.choices.get(usize::from(raw)).map(String::as_str)
    }
}

impl RamVarDef {
    pub fn unit(&self) -> &'static Unit {
        table().unit(&self.unit).expect("ram var unit is in the units table")
    }
}
