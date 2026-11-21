use crate::command::{
    DeviceState, InfoPhase, LedStatus, Mk2Version, Reply, WFrame, device_version, request, wreply,
};
use crate::frame::{Decoder, Frame};
use crate::info::{AcInfo, DcInfo, InfoFrame, MasterMultiLed};
use crate::link::{Link, MASTER_MULTI_LED_TIMEOUT};
use crate::scale::{RamScales, RamValue, RamVarInfo, SettingInfo};
use crate::table::{SettingDef, table};
use std::io;
use std::time::{Duration, Instant};

pub const DISCOVERY_MISSES: usize = 3;
pub const UNSOLICITED_KEPT: usize = 32;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Timeout(&'static str),
    Unexpected { expected: &'static str, got: Box<Frame> },
    NotSupported(&'static str, u16),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "link error: {e}"),
            Error::Timeout(what) => write!(f, "no reply to {what}"),
            Error::Unexpected { expected, got } => {
                write!(f, "expected {expected}, got {:02X?}", got.body)
            }
            Error::NotSupported(what, id) => {
                write!(f, "{what} {id} is not supported by the device")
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

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq)]
pub struct SettingReading {
    pub id: u16,
    pub raw: u16,
    pub info: SettingInfo,
}

impl SettingReading {
    pub fn def(&self) -> Option<&'static SettingDef> {
        table().setting(self.id)
    }

    pub fn value(&self) -> f64 {
        self.info.display(self.raw)
    }

    pub fn display(&self) -> String {
        let def = self.def();
        if let Some(choice) = def.and_then(|d| d.choice(self.raw)) {
            return choice.to_string();
        }
        if def.is_some_and(SettingDef::is_flags) {
            return format!("0x{:04X}", self.raw);
        }
        let symbol = def.map(|d| d.unit().symbol.as_str()).unwrap_or("");
        let text = format!("{:.*}", self.info.decimals(), self.value());
        if symbol.is_empty() { text } else { format!("{text} {symbol}") }
    }
}

pub struct Mk2<L: Link> {
    link: L,
    decoder: Decoder,
    pending: Vec<Frame>,
    unsolicited: Vec<Frame>,
    ram_scales: RamScales,
}

impl<L: Link> Mk2<L> {
    pub fn new(link: L) -> Self {
        Mk2 {
            link,
            decoder: Decoder::new(),
            pending: Vec::new(),
            unsolicited: Vec::new(),
            ram_scales: RamScales::default(),
        }
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub fn into_link(self) -> L {
        self.link
    }

    pub fn ram_scales(&self) -> &RamScales {
        &self.ram_scales
    }

    pub fn unsolicited(&self) -> &[Frame] {
        &self.unsolicited
    }

    fn send(&mut self, frame: &Frame) -> Result<()> {
        let bytes = frame.encode().map_err(io::Error::other)?;
        self.link.write(&bytes)?;
        Ok(())
    }

    fn receive<T>(
        &mut self,
        what: &'static str,
        timeout: Duration,
        mut accept: impl FnMut(&Frame) -> Option<T>,
    ) -> Result<T> {
        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; 64];
        loop {
            while let Some(frame) = self.pending.pop() {
                if let Some(value) = accept(&frame) {
                    return Ok(value);
                }
                if self.unsolicited.len() == UNSOLICITED_KEPT {
                    self.unsolicited.remove(0);
                }
                self.unsolicited.push(frame);
            }
            if let Some(frame) = self.decoder.next_frame() {
                self.pending.push(frame);
                continue;
            }
            if Instant::now() >= deadline {
                return Err(Error::Timeout(what));
            }
            let n = self.link.read(&mut buf)?;
            if n == 0 && self.decoder.pending() > 0 {
                let recovered = self.decoder.resync();
                self.pending.extend(recovered.into_iter().rev());
                continue;
            }
            if n == 0 && Instant::now() >= deadline {
                return Err(Error::Timeout(what));
            }
            self.decoder.push(&buf[..n]);
            if n == 0 {
                std::thread::sleep(Duration::from_millis(1).min(timeout));
            }
        }
    }

    fn exchange<T>(
        &mut self,
        request: &Frame,
        what: &'static str,
        accept: impl FnMut(&Frame) -> Option<T>,
    ) -> Result<T> {
        self.send(request)?;
        let timeout = self.link.timeout();
        self.receive(what, timeout, accept)
    }

    fn winmon(&mut self, request: &Frame, what: &'static str, count: usize) -> Result<Vec<WFrame>> {
        self.send(request)?;
        let timeout = self.link.timeout();
        let mut frames = Vec::new();
        while frames.len() < count {
            let batch = self.receive(what, timeout, |f| match Reply::parse(f) {
                Reply::Winmon { frames, .. } if !frames.is_empty() => Some(frames),
                _ => None,
            })?;
            let stop = batch.iter().any(is_terminal);
            frames.extend(batch);
            if stop {
                break;
            }
        }
        Ok(frames)
    }

    pub fn mk2_version(&mut self) -> Result<Mk2Version> {
        self.exchange(&request::version(), "version", |f| match Reply::parse(f) {
            Reply::Version(v) => Some(v),
            _ => None,
        })
    }

    pub fn select_address(&mut self, address: u8) -> Result<u8> {
        self.exchange(&request::select_address(address), "address", |f| match Reply::parse(f) {
            Reply::Address(a) => Some(a.address),
            _ => None,
        })
    }

    pub fn led_status(&mut self) -> Result<LedStatus> {
        self.exchange(&request::led_status(), "LED status", |f| match Reply::parse(f) {
            Reply::Led(l) => Some(l),
            _ => None,
        })
    }

    pub fn info(&mut self, phase: InfoPhase) -> Result<InfoFrame> {
        self.exchange(&request::info(phase), "info frame", |f| match Reply::parse(f) {
            Reply::Info(i) => Some(i),
            _ => None,
        })
    }

    pub fn dc_info(&mut self) -> Result<DcInfo> {
        match self.info(InfoPhase::Dc)? {
            InfoFrame::Dc(dc) => Ok(dc),
            InfoFrame::Ac(_) => Err(Error::Timeout("DC info frame")),
        }
    }

    pub fn ac_info(&mut self, phase: InfoPhase) -> Result<AcInfo> {
        match self.info(phase)? {
            InfoFrame::Ac(ac) => Ok(ac),
            InfoFrame::Dc(_) => Err(Error::Timeout("AC info frame")),
        }
    }

    pub fn master_multi_led(&mut self) -> Result<MasterMultiLed> {
        self.send(&request::master_multi_led())?;
        let timeout = self.link.timeout().max(MASTER_MULTI_LED_TIMEOUT);
        self.receive("MasterMultiLED frame", timeout, |f| match Reply::parse(f) {
            Reply::MasterMultiLed(m) => Some(m),
            _ => None,
        })
    }

    pub fn device_version(&mut self) -> Result<u32> {
        let low = self.winmon(&request::software_version_part0(), "software version", 1)?;
        let low = find(&low, wreply::VERSION_PART0, "software version part 0")?;
        let high = self.winmon(&request::software_version_part1(), "software version", 1)?;
        let high = find(&high, wreply::VERSION_PART1, "software version part 1")?;
        Ok(device_version(low.value(), high.value()))
    }

    pub fn device_state(&mut self) -> Result<DeviceState> {
        let frames = self.winmon(&request::device_state_inquiry(), "device state", 1)?;
        let w = find(&frames, wreply::DEVICE_STATE, "device state")?;
        Ok(DeviceState { state: w.info[0], sub_state: w.info[1] })
    }

    pub fn ram_var_info(&mut self, id: u8) -> Result<Option<RamVarInfo>> {
        let frames = self.winmon(&request::ram_var_info(id), "RAM var info", 2)?;
        let sc = find(&frames, wreply::RAM_SCALE, "RAM var scale")?.value();
        let Some(_) = RamVarInfo::from_raw(sc, 0) else {
            return Ok(None);
        };
        let offset = find(&frames, wreply::RAM_OFFSET, "RAM var offset")?.value();
        let info = RamVarInfo::from_raw(sc, offset);
        if let Some(info) = info {
            self.ram_scales.insert(id, info);
        }
        Ok(info)
    }

    pub fn read_ram_var_raw(&mut self, id: u8) -> Result<u16> {
        let frames = self.winmon(&request::read_ram_var(id), "RAM var", 1)?;
        match frames.first() {
            Some(w) if w.code == wreply::RAM_READ_OK => Ok(w.value()),
            Some(w) if w.code == wreply::RAM_NOT_SUPPORTED => {
                Err(Error::NotSupported("RAM variable", id.into()))
            }
            Some(w) => Err(unexpected("RamReadOK", w)),
            None => Err(Error::Timeout("RAM var")),
        }
    }

    pub fn read_ram_var(&mut self, id: u8) -> Result<RamValue> {
        let info = match self.ram_scales.get(id) {
            Some(info) => *info,
            None => self.ram_var_info(id)?.ok_or(Error::NotSupported("RAM variable", id.into()))?,
        };
        Ok(info.value(self.read_ram_var_raw(id)?))
    }

    pub fn load_ram_scales(&mut self, ids: impl IntoIterator<Item = u8>) -> Result<()> {
        for id in ids {
            self.ram_var_info(id)?;
        }
        Ok(())
    }

    pub fn setting_info(&mut self, id: u16) -> Result<Option<SettingInfo>> {
        let frames = self.winmon(&request::setting_info(id), "setting info", 5)?;
        let sc = find(&frames, wreply::SETTING_SCALE, "setting scale")?.signed();
        if sc == 0 {
            return Ok(None);
        }
        Ok(Some(SettingInfo {
            sc,
            offset: find(&frames, wreply::SETTING_OFFSET, "setting offset")?.signed(),
            default: find(&frames, wreply::SETTING_DEFAULT, "setting default")?.value(),
            minimum: find(&frames, wreply::SETTING_MINIMUM, "setting minimum")?.value(),
            maximum: find(&frames, wreply::SETTING_MAXIMUM, "setting maximum")?.value(),
            access_level: None,
        }))
    }

    pub fn read_setting_raw(&mut self, id: u16) -> Result<u16> {
        let frames = self.winmon(&request::read_setting(id), "setting", 1)?;
        match frames.first() {
            Some(w) if w.code == wreply::SETTING_READ_OK => Ok(w.value()),
            Some(w) if w.code == wreply::SETTING_NOT_SUPPORTED => {
                Err(Error::NotSupported("setting", id))
            }
            Some(w) => Err(unexpected("SettingReadOK", w)),
            None => Err(Error::Timeout("setting")),
        }
    }

    pub fn read_setting(&mut self, id: u16) -> Result<SettingReading> {
        let info = self.setting_info(id)?.ok_or(Error::NotSupported("setting", id))?;
        let raw = self.read_setting_raw(id)?;
        Ok(SettingReading { id, raw, info })
    }

    pub fn discover(&mut self) -> Result<Vec<u8>> {
        let mut found = Vec::new();
        let mut misses = 0;
        for address in 0..=crate::command::MAX_ADDRESS {
            self.select_address(address)?;
            match self.device_state() {
                Ok(_) => {
                    found.push(address);
                    misses = 0;
                }
                Err(Error::Timeout(_)) => {
                    misses += 1;
                    if misses == DISCOVERY_MISSES {
                        break;
                    }
                }
                Err(e) => return Err(e),
            }
        }
        if let Some(first) = found.first() {
            self.select_address(*first)?;
        }
        Ok(found)
    }
}

fn is_terminal(w: &WFrame) -> bool {
    let unsupported_scale =
        matches!(w.code, wreply::RAM_SCALE | wreply::SETTING_SCALE) && w.value() == 0;
    unsupported_scale
        || matches!(
            w.code,
            wreply::UNKNOWN_COMMAND
                | wreply::RAM_NOT_SUPPORTED
                | wreply::SETTING_NOT_SUPPORTED
                | wreply::ACCESS_LEVEL_REQUIRED
        )
}

fn unexpected(expected: &'static str, w: &WFrame) -> Error {
    Error::Unexpected { expected, got: Box::new(Frame::mk2(b'W', &[w.code, w.info[0], w.info[1]])) }
}

fn find<'a>(frames: &'a [WFrame], code: u8, what: &'static str) -> Result<&'a WFrame> {
    match frames.iter().find(|w| w.code == code) {
        Some(w) => Ok(w),
        None => match frames.first() {
            Some(w) => Err(unexpected(what, w)),
            None => Err(Error::Timeout(what)),
        },
    }
}
