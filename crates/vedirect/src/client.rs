use crate::hex::{self, Firmware, HexFrame, RegisterReply, Reply, request};
use crate::table::{
    ProductKind, RegisterDef, RegisterFormat, RegisterSet, RegisterValue, Role, parse_pid, table,
};
use crate::text::{Block, Item, TextDecoder};
use device::{
    DeviceRecord, Group, Identity, Indicator, Live, Reading, Setting, Unit, setting::scale_of,
};
use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};

pub const BLOCK_WAIT: Duration = Duration::from_millis(1500);
pub const BLOCK_FRESH: Duration = Duration::from_secs(3);
pub const ASYNC_KEPT: usize = 32;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Timeout(&'static str),
    Refused { id: u16, flags: hex::RegisterFlags },
    Decode(String),
    NoDevice,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "link error: {e}"),
            Error::Timeout(what) => write!(f, "no reply to {what}"),
            Error::Refused { id, flags } => {
                write!(f, "register 0x{id:04X}: {}", flags.describe())
            }
            Error::Decode(text) => f.write_str(text),
            Error::NoDevice => {
                f.write_str("no VE.Direct device answered: no HEX reply and no text frame")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<Error> for device::Error {
    fn from(e: Error) -> Self {
        match e {
            Error::Io(e) => device::Error::Link(e),
            other => device::Error::Device(other.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub product_id: Option<u16>,
    pub firmware: Option<Firmware>,
    pub text_firmware: Option<String>,
    pub serial: Option<String>,
    pub model: Option<String>,
    pub hex: bool,
}

impl Found {
    pub fn kind(&self) -> Option<ProductKind> {
        table().product(self.product_id?).map(|p| p.kind)
    }

    pub fn product_name(&self) -> String {
        match self.product_id {
            Some(id) => table()
                .product(id)
                .map_or(format!("unknown product 0x{id:04X}"), |p| p.name.clone()),
            None => "unknown product".to_string(),
        }
    }

    pub fn version(&self) -> String {
        match (self.firmware, &self.text_firmware) {
            (Some(fw), _) => fw.version(),
            (None, Some(text)) => text_version(text),
            (None, None) => String::new(),
        }
    }
}

pub fn text_version(fw: &str) -> String {
    let t = fw.trim().trim_start_matches('0');
    let (rc, digits) = match t.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => (Some(c), &t[1..]),
        _ => (None, t),
    };
    let text = match digits.len() {
        0 => "0.00".to_string(),
        1 | 2 => format!("0.{digits:0>2}"),
        n => format!("{}.{}", &digits[..n - 2], &digits[n - 2..]),
    };
    match rc {
        Some(c) => format!("{text} rc {c}"),
        None => text,
    }
}

pub struct VeDirect<L: device::Link> {
    link: L,
    decoder: TextDecoder,
    replies: Vec<Reply>,
    asyncs: Vec<RegisterReply>,
    block: Option<(Block, Instant)>,
    bad_blocks: usize,
    found: Option<Found>,
}

impl<L: device::Link> VeDirect<L> {
    pub fn new(link: L) -> Self {
        VeDirect {
            link,
            decoder: TextDecoder::new(),
            replies: Vec::new(),
            asyncs: Vec::new(),
            block: None,
            bad_blocks: 0,
            found: None,
        }
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    pub fn asyncs(&self) -> &[RegisterReply] {
        &self.asyncs
    }

    pub fn bad_blocks(&self) -> usize {
        self.bad_blocks
    }

    pub fn last_block(&self) -> Option<&Block> {
        self.block.as_ref().map(|(b, _)| b)
    }

    fn pump(&mut self) -> Result<usize> {
        let mut buf = [0u8; 256];
        let n = self.link.read(&mut buf)?;
        self.decoder.push(&buf[..n]);
        for item in self.decoder.drain() {
            match item {
                Item::Block(b) => self.block = Some((b, Instant::now())),
                Item::BadChecksum => self.bad_blocks += 1,
                Item::Hex(line) => {
                    let Ok(frame) = HexFrame::parse(&line) else {
                        continue;
                    };
                    match Reply::parse(&frame) {
                        Reply::Async(r) => {
                            if self.asyncs.len() == ASYNC_KEPT {
                                self.asyncs.remove(0);
                            }
                            self.asyncs.push(r);
                        }
                        other => self.replies.push(other),
                    }
                }
            }
        }
        Ok(n)
    }

    fn wait<T>(
        &mut self,
        what: &'static str,
        timeout: Duration,
        mut accept: impl FnMut(&mut Self) -> Option<T>,
    ) -> Result<T> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(v) = accept(self) {
                return Ok(v);
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout(what));
            }
            if self.pump()? == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    fn exchange<T>(
        &mut self,
        frame: &HexFrame,
        what: &'static str,
        mut accept: impl FnMut(&Reply) -> Option<T>,
    ) -> Result<T> {
        self.replies.clear();
        self.link.write(frame.encode().as_bytes())?;
        let timeout = self.link.timeout();
        self.wait(what, timeout, |s| {
            let at = s.replies.iter().position(|r| accept(r).is_some())?;
            let reply = s.replies.remove(at);
            accept(&reply)
        })
    }

    pub fn ping(&mut self) -> Result<Firmware> {
        self.exchange(&request::ping(), "ping", |r| match r {
            Reply::Ping(fw) => Some(*fw),
            _ => None,
        })
    }

    pub fn app_version(&mut self) -> Result<Firmware> {
        self.exchange(&request::app_version(), "app version", |r| match r {
            Reply::Done(_) => hex::firmware(r),
            _ => None,
        })
    }

    pub fn product_id(&mut self) -> Result<u16> {
        self.exchange(&request::product_id(), "product id", hex::product_id)
    }

    pub fn get(&mut self, id: u16) -> Result<RegisterReply> {
        let reply = self.exchange(&request::get(id), "get", |r| match r {
            Reply::Get(g) if g.id == id => Some(g.clone()),
            _ => None,
        })?;
        if reply.flags.ok() { Ok(reply) } else { Err(Error::Refused { id, flags: reply.flags }) }
    }

    pub fn get_value(&mut self, def: &RegisterDef) -> Result<RegisterValue> {
        let reply = self.get(def.id)?;
        def.decode(&reply.value).map_err(|e| Error::Decode(format!("0x{:04X}: {e}", def.id)))
    }

    pub fn next_block(&mut self, timeout: Duration) -> Result<Block> {
        let since = self.block.as_ref().map(|(_, at)| *at);
        self.wait("a text frame", timeout, |s| match &s.block {
            Some((b, at)) if Some(*at) != since => Some(b.clone()),
            _ => None,
        })
    }

    fn fresh_block(&mut self) -> Result<Option<Block>> {
        while self.pump()? > 0 {}
        if let Some((b, at)) = &self.block
            && at.elapsed() < BLOCK_FRESH
        {
            return Ok(Some(b.clone()));
        }
        match self.next_block(BLOCK_WAIT) {
            Ok(b) => Ok(Some(b)),
            Err(Error::Timeout(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn soft<T>(r: Result<T>) -> Result<Option<T>> {
        match r {
            Ok(v) => Ok(Some(v)),
            Err(Error::Io(e)) => Err(Error::Io(e)),
            Err(_) => Ok(None),
        }
    }

    fn get_text(&mut self, kind: Option<ProductKind>, id: u16) -> Result<Option<String>> {
        let Some(def) = kind.and_then(|k| table().registers(k)).and_then(|s| s.register(id)) else {
            return Ok(None);
        };
        Ok(match Self::soft(self.get_value(def))? {
            Some(RegisterValue::Text(t)) if !t.is_empty() => Some(t),
            _ => None,
        })
    }

    pub fn find(&mut self) -> Result<Found> {
        if let Some(found) = &self.found {
            return Ok(found.clone());
        }
        let firmware = Self::soft(self.ping())?;
        let hex_pid = match firmware {
            Some(_) => Self::soft(self.product_id())?,
            None => None,
        };
        let block = self.fresh_block()?;
        if firmware.is_none() && block.is_none() {
            return Err(Error::NoDevice);
        }
        let text_pid = block.as_ref().and_then(|b| b.get("PID")).and_then(parse_pid);
        let product_id = hex_pid.or(text_pid);
        let text_firmware =
            block.as_ref().and_then(|b| b.get("FW").or(b.get("FWE"))).map(str::to_string);
        let mut found = Found {
            product_id,
            firmware,
            text_firmware,
            serial: block.as_ref().and_then(|b| b.get("SER#")).map(str::to_string),
            model: None,
            hex: firmware.is_some(),
        };
        if found.hex {
            let kind = found.kind();
            if let Some(serial) = self.get_text(kind, 0x010A)? {
                found.serial = Some(serial);
            }
            found.model = self.get_text(kind, 0x010B)?;
        }
        self.found = Some(found.clone());
        Ok(found)
    }

    pub fn read_settings(&mut self) -> Result<Vec<Setting>> {
        let found = self.find()?;
        let (Some(set), true) = (found.kind().and_then(|k| table().registers(k)), found.hex) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for def in &set.registers {
            if !matches!(def.role, Role::Setting | Role::Info) {
                continue;
            }
            match self.get_value(def) {
                Ok(RegisterValue::Int(raw)) => out.push(setting(set, def, raw)),
                Ok(RegisterValue::Text(_)) => {}
                Err(Error::Io(e)) => return Err(Error::Io(e)),
                Err(Error::Timeout(what)) => return Err(Error::Timeout(what)),
                Err(_) => {}
            }
        }
        Ok(out)
    }

    pub fn read_live(&mut self) -> Result<Live> {
        let found = self.find()?;
        let kind = found.kind();
        if let Some(block) = self.fresh_block()? {
            return Ok(live_from_block(&block, kind));
        }
        let Some(set) = kind.and_then(|k| table().registers(k)).filter(|_| found.hex) else {
            return Err(Error::Timeout("a text frame"));
        };
        let mut live = Live::default();
        for def in set.registers.iter().filter(|d| d.role == Role::Data) {
            let Some(RegisterValue::Int(raw)) = Self::soft(self.get_value(def))? else {
                continue;
            };
            let text = def.show(raw);
            if def.state {
                live.state = Some(text.clone());
            }
            live.readings.push(Reading::new(&def.name.to_lowercase(), text, def.primary));
        }
        live.readings.sort_by_key(|r| !r.primary);
        Ok(live)
    }
}

pub fn live_from_block(block: &Block, kind: Option<ProductKind>) -> Live {
    let mut live = Live::default();
    for (label, value) in &block.fields {
        let Some(def) = table().field(label) else {
            live.lines.push((label.clone(), value.clone()));
            continue;
        };
        let text = def.show(value);
        match def.kind {
            crate::table::FieldKind::Identity => continue,
            crate::table::FieldKind::OnOff => {
                let on = value.eq_ignore_ascii_case("ON");
                live.indicators.push(Indicator {
                    name: def.name.clone(),
                    on,
                    blink: false,
                    alarm: def.alarm,
                });
                continue;
            }
            _ => {}
        }
        if def.state {
            live.state = Some(text.clone());
        }
        let primary = kind.is_some_and(|k| def.is_primary(k));
        live.readings.push(Reading::new(&def.name, text, primary));
    }
    live.readings.sort_by_key(|r| !r.primary);
    live
}

fn group(set: &RegisterSet, key: &str) -> Group {
    match set.group(key) {
        Some((rank, g)) => {
            Group { rank: rank as u16, title: g.title.clone(), reference: String::new() }
        }
        None => Group { rank: u16::MAX, title: key.to_string(), reference: String::new() },
    }
}

pub fn setting(set: &RegisterSet, def: &RegisterDef, raw: i64) -> Setting {
    let choices: BTreeMap<i64, String> =
        def.choices.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.clone()))).collect();
    let scale = scale_of(def.scale);
    let width = def.kind.width().unwrap_or(2) as u8 * 2;
    Setting {
        id: def.id,
        name: def.name.clone(),
        raw,
        value: device::setting::factor(scale) * raw as f64,
        unit: def.unit.clone(),
        scale,
        offset: 0,
        default: def.default.map(|v| def.raw_of(v)),
        minimum: def.minimum.map(|v| def.raw_of(v)),
        maximum: def.maximum.map(|v| def.raw_of(v)),
        writable: def.writable && def.role == Role::Setting,
        flags: Vec::new(),
        key: format!("0x{:04X}", def.id),
        group: group(set, &def.group),
        choices,
        format: match def.format {
            RegisterFormat::Hex => device::Format::Hex(width),
            RegisterFormat::Number => device::Format::Number,
        },
    }
}

pub struct VeDirectCatalog;

pub static CATALOG: VeDirectCatalog = VeDirectCatalog;

impl device::Catalog for VeDirectCatalog {
    fn restore(
        &self,
        device: &DeviceRecord,
        stored: &Setting,
    ) -> std::result::Result<Setting, String> {
        let pid =
            device.product_id.ok_or("a VE.Direct device in the snapshot has no product_id")?;
        let product = u16::try_from(pid)
            .ok()
            .and_then(|id| table().product(id))
            .ok_or(format!("product 0x{pid:04X} is not in the VE.Direct table"))?;
        let set = table()
            .registers(product.kind)
            .ok_or(format!("{} has no register table", product.name))?;
        let def = set.register(stored.id).ok_or(format!(
            "register 0x{:04X} is not in the VE.Direct table for {}",
            stored.id, product.name
        ))?;
        stored.check_value()?;
        let restored = setting(set, def, stored.raw);
        if restored.scale != stored.scale || stored.offset != 0 {
            return Err(format!(
                "register 0x{:04X}: scale {} offset {} differ from the table's scale {}",
                stored.id, stored.scale, stored.offset, restored.scale
            ));
        }
        Ok(restored)
    }
}

impl<L: device::Link> device::Device for VeDirect<L> {
    fn identify(&mut self) -> device::Result<Identity> {
        let found = self.find()?;
        let state = self.last_block().and_then(|b| {
            let def = table().field("CS")?;
            b.get("CS").map(|v| def.show(v))
        });
        let unit = Unit {
            address: 0,
            firmware: found.firmware.map_or(0, |f| u32::from(f.0)),
            version: found.version(),
            product_id: found.product_id.map(u32::from),
            product: found.product_name(),
            serial: found.serial.clone(),
            state,
        };
        Ok(Identity { family: device::Family::VeDirect, interface: None, units: vec![unit] })
    }

    fn settings(&mut self, address: u8) -> device::Result<Vec<Setting>> {
        if address != 0 {
            return Err(Error::NoDevice.into());
        }
        Ok(self.read_settings()?)
    }

    fn live(&mut self, address: u8) -> device::Result<Live> {
        if address != 0 {
            return Err(Error::NoDevice.into());
        }
        Ok(self.read_live()?)
    }
}
