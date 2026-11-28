use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlagStatus {
    #[default]
    Promoted,
    NotPromoted,
    Unused,
}

impl FlagStatus {
    pub fn name(self) -> &'static str {
        match self {
            FlagStatus::Promoted => "promoted",
            FlagStatus::NotPromoted => "not_promoted",
            FlagStatus::Unused => "unused",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    pub bit: u8,
    pub name: String,
    pub on: bool,
    pub status: FlagStatus,
    #[serde(skip)]
    pub reported: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Group {
    pub rank: u16,
    pub title: String,
    pub reference: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Number,
    Hex(u8),
}

fn writable_by_default() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub id: u16,
    pub name: String,
    pub raw: i64,
    pub value: f64,
    pub unit: String,
    pub scale: i16,
    pub offset: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<i64>,
    #[serde(default = "writable_by_default", skip_serializing_if = "is_true")]
    pub writable: bool,
    #[serde(rename = "flag", default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<Flag>,
    #[serde(skip)]
    pub key: String,
    #[serde(skip)]
    pub group: Group,
    #[serde(skip)]
    pub choices: BTreeMap<i64, String>,
    #[serde(skip)]
    pub format: Format,
}

pub fn factor(scale: i16) -> f64 {
    if scale > 0 { f64::from(scale) } else { 1.0 / -f64::from(scale) }
}

pub fn decimals(scale: i16) -> usize {
    let f = factor(scale);
    if f >= 1.0 { 0 } else { (-f.log10()).ceil().max(0.0) as usize }
}

pub fn scale_of(step: f64) -> i16 {
    if step >= 1.0 { step.round() as i16 } else { -((1.0 / step).round() as i16) }
}

impl Setting {
    pub fn scaled(&self, raw: i64) -> f64 {
        factor(self.scale) * (raw as f64 + f64::from(self.offset))
    }

    pub fn decimals(&self) -> usize {
        decimals(self.scale)
    }

    pub fn is_flags(&self) -> bool {
        !self.flags.is_empty()
    }

    pub fn key(&self) -> String {
        if self.key.is_empty() { self.id.to_string() } else { self.key.clone() }
    }

    pub fn text(&self, raw: i64) -> String {
        if let Some(choice) = self.choices.get(&raw) {
            return choice.clone();
        }
        if let Format::Hex(digits) = self.format {
            return format!("0x{:0width$X}", raw, width = usize::from(digits));
        }
        let text = format!("{:.*}", self.decimals(), self.scaled(raw));
        if self.unit.is_empty() { text } else { format!("{text} {}", self.unit) }
    }

    pub fn display(&self) -> String {
        self.text(self.raw)
    }

    pub fn contains(&self, raw: i64) -> bool {
        self.minimum.is_none_or(|m| raw >= m) && self.maximum.is_none_or(|m| raw <= m)
    }

    pub fn check_value(&self) -> Result<(), String> {
        if self.scale == 0 {
            return Err(format!("setting {} has scale 0", self.key()));
        }
        let scaled = self.scaled(self.raw);
        if (scaled - self.value).abs() > 1e-6 * scaled.abs().max(1.0) {
            return Err(format!(
                "setting {}: value {} does not match raw {} (gives {scaled})",
                self.key(),
                self.value,
                self.raw
            ));
        }
        Ok(())
    }
}

pub trait Catalog: Sync {
    fn restore(
        &self,
        device: &crate::snapshot::DeviceRecord,
        stored: &Setting,
    ) -> Result<Setting, String>;
}
