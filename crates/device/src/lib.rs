pub mod link;
#[cfg(feature = "serial")]
pub mod serial;
pub mod setting;
pub mod snapshot;

pub use link::Link;
pub use setting::{Catalog, Flag, FlagStatus, Format, Group, Setting};
pub use snapshot::{DeviceRecord, Snapshot};

use serde::{Deserialize, Serialize};
use std::io;

pub const MK2: &str = "mk2";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Family {
    #[default]
    #[serde(rename = "vebus")]
    VeBus,
    #[serde(rename = "vedirect")]
    VeDirect,
}

impl Family {
    pub const ALL: [Family; 2] = [Family::VeBus, Family::VeDirect];

    pub fn key(self) -> &'static str {
        match self {
            Family::VeBus => "vebus",
            Family::VeDirect => "vedirect",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Family::VeBus => "VE.Bus",
            Family::VeDirect => "VE.Direct",
        }
    }

    pub fn cable(self) -> &'static str {
        match self {
            Family::VeBus => "the MK3-USB",
            Family::VeDirect => "the VE.Direct to USB cable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub firmware: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unit {
    pub address: u8,
    pub firmware: u32,
    pub version: String,
    pub product_id: Option<u32>,
    pub product: String,
    pub serial: Option<String>,
    pub state: Option<String>,
}

impl Unit {
    pub fn title(&self) -> String {
        if self.product.is_empty() {
            format!("device {}", self.address)
        } else {
            self.product.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub family: Family,
    pub interface: Option<Interface>,
    pub units: Vec<Unit>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Indicator {
    pub name: String,
    pub on: bool,
    pub blink: bool,
    pub alarm: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub label: String,
    pub text: String,
    pub primary: bool,
}

impl Reading {
    pub fn new(label: &str, text: String, primary: bool) -> Reading {
        Reading { label: label.into(), text, primary }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Live {
    pub state: Option<String>,
    pub indicators: Vec<Indicator>,
    pub readings: Vec<Reading>,
    pub lines: Vec<(String, String)>,
}

impl Live {
    pub fn reading(&self, label: &str) -> Option<&str> {
        self.readings.iter().find(|r| r.label == label).map(|r| r.text.as_str())
    }
}

#[derive(Debug)]
pub enum Error {
    Link(io::Error),
    Device(String),
}

impl Error {
    pub fn is_link(&self) -> bool {
        matches!(self, Error::Link(_))
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Link(e) => write!(f, "link error: {e}"),
            Error::Device(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Link(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub trait Device {
    fn identify(&mut self) -> Result<Identity>;
    fn settings(&mut self, address: u8) -> Result<Vec<Setting>>;
    fn live(&mut self, address: u8) -> Result<Live>;

    fn snapshot(&mut self, source: &str) -> Result<Snapshot> {
        let identity = self.identify()?;
        let mut devices = Vec::new();
        for unit in &identity.units {
            let settings = self.settings(unit.address)?;
            devices.push(DeviceRecord::of(unit, &settings));
        }
        Ok(Snapshot::new(source, &identity, devices))
    }
}

impl<D: Device + ?Sized> Device for Box<D> {
    fn identify(&mut self) -> Result<Identity> {
        (**self).identify()
    }

    fn settings(&mut self, address: u8) -> Result<Vec<Setting>> {
        (**self).settings(address)
    }

    fn live(&mut self, address: u8) -> Result<Live> {
        (**self).live(address)
    }
}
