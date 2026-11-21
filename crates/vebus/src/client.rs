use crate::command::{
    DeviceState, InfoPhase, LedStatus, Mk2Version, Reply, WFrame, device_version, request, wreply,
};
use crate::frame::{Decoder, Frame};
use crate::info::{AcInfo, DcInfo, InfoFrame, MasterMultiLed};
use crate::link::{Link, MASTER_MULTI_LED_TIMEOUT};
use crate::scale::{RamScales, RamValue, RamVarInfo, SettingInfo};
use crate::table::{SettingDef, table};
use crate::write::{
    FailureCause, Restore, SessionProof, SnapshotReceipt, Target, Unlocked, WriteError,
    WriteFailure, WritePlan, Written, firmware_known, state_allows_write,
};
use std::collections::BTreeMap;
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
    address: Option<u8>,
    firmware: BTreeMap<u8, u32>,
    snapshot: Option<SnapshotReceipt>,
}

impl<L: Link> Mk2<L> {
    pub fn new(link: L) -> Self {
        Mk2 {
            link,
            decoder: Decoder::new(),
            pending: Vec::new(),
            unsolicited: Vec::new(),
            ram_scales: RamScales::default(),
            address: None,
            firmware: BTreeMap::new(),
            snapshot: None,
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
        let selected = self.exchange(&request::select_address(address), "address", |f| {
            match Reply::parse(f) {
                Reply::Address(a) => Some(a.address),
                _ => None,
            }
        })?;
        self.address = (selected <= crate::command::MAX_ADDRESS).then_some(selected);
        Ok(selected)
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
        let version = device_version(low.value(), high.value());
        if let Some(address) = self.address {
            self.firmware.insert(address, version);
        }
        Ok(version)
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

    pub fn provide_snapshot(
        &mut self,
        receipt: SnapshotReceipt,
    ) -> std::result::Result<(), WriteError> {
        let size = std::fs::metadata(&receipt.path)
            .map_err(|e| WriteError::SnapshotUnusable(format!("{}: {e}", receipt.path.display())))?
            .len();
        if size == 0 || receipt.settings.is_empty() {
            return Err(WriteError::SnapshotUnusable("it is empty".into()));
        }
        self.snapshot = Some(receipt);
        Ok(())
    }

    pub fn has_snapshot(&self) -> bool {
        self.snapshot.is_some()
    }

    fn session_address(&self) -> std::result::Result<u8, WriteError> {
        let address = self.address.ok_or(WriteError::NotIdentified)?;
        let firmware = self.firmware.get(&address).ok_or(WriteError::NotIdentified)?;
        if !firmware_known(*firmware) {
            return Err(WriteError::UnknownFirmware(*firmware));
        }
        Ok(address)
    }

    fn check_state(&mut self) -> std::result::Result<(), WriteError> {
        let state = self.device_state()?;
        if state_allows_write(state) { Ok(()) } else { Err(WriteError::DeviceNotReady(state)) }
    }

    pub fn write_setting(
        &mut self,
        id: u16,
        value: u16,
    ) -> std::result::Result<Written, WriteError> {
        let address = self.session_address()?;
        let current = self.read_setting(id)?;
        let plan = WritePlan::setting(table(), id, value, current.raw, Some(&current.info))?;
        let target = plan.target();
        let saved = self
            .snapshot
            .as_ref()
            .ok_or(WriteError::NoSnapshot)?
            .settings
            .get(&(address, id))
            .copied()
            .ok_or(WriteError::NotRead(target))?;
        if saved != current.raw {
            return Err(WriteError::StaleValue { target, expected: saved, found: current.raw });
        }
        self.check_state()?;
        self.apply(address, plan.with_previous(current.raw))
    }

    pub fn write_ram_var(
        &mut self,
        id: u8,
        value: u16,
    ) -> std::result::Result<Written, WriteError> {
        let address = self.session_address()?;
        let info = match self.ram_scales.get(id) {
            Some(info) => Some(*info),
            None => self.ram_var_info(id)?,
        };
        let previous = self.read_ram_var_raw(id)?;
        let plan = WritePlan::ram_var(table(), id, value, info.as_ref())?;
        if self.snapshot.is_none() {
            return Err(WriteError::NoSnapshot);
        }
        self.check_state()?;
        self.apply(address, plan.with_previous(previous))
    }

    fn apply(&mut self, address: u8, plan: WritePlan) -> std::result::Result<Written, WriteError> {
        let target = plan.target();
        let previous = plan.previous().unwrap_or(0);
        let outcome = self.send_plan(address, &plan);
        let read_back = self.read_target(target);
        let cause = match (&outcome, &read_back) {
            (Ok(()), Ok(v)) if *v == plan.value() => {
                return Ok(Written { target, previous, read_back: *v });
            }
            (Err(c), _) => c.clone(),
            (Ok(()), Ok(_)) => FailureCause::Mismatch,
            (Ok(()), Err(e)) => FailureCause::ReadBackFailed(e.to_string()),
        };
        let found = read_back.as_ref().ok().copied();
        let restore = if found == Some(previous) {
            Restore::NotNeeded
        } else {
            self.restore(address, &plan, previous)
        };
        Err(WriteError::Failed(Box::new(WriteFailure {
            target,
            wanted: plan.value(),
            previous,
            found,
            cause,
            restore,
        })))
    }

    fn restore(&mut self, address: u8, plan: &WritePlan, previous: u16) -> Restore {
        let undo = plan.restoring(previous);
        if let Err(c) = self.send_plan(address, &undo) {
            return Restore::Failed(c.to_string());
        }
        match self.read_target(plan.target()) {
            Ok(v) if v == previous => Restore::Restored,
            Ok(v) => Restore::Failed(format!("read back {v}")),
            Err(e) => Restore::Failed(e.to_string()),
        }
    }

    fn read_target(&mut self, target: Target) -> Result<u16> {
        match target {
            Target::Setting(id) => self.read_setting_raw(id),
            Target::RamVar(id) => self.read_ram_var_raw(id),
        }
    }

    fn send_plan(
        &mut self,
        address: u8,
        plan: &WritePlan,
    ) -> std::result::Result<(), FailureCause> {
        let proof = SessionProof::issue(address, plan.target());
        let unlocked = Unlocked::for_session(&proof);
        let frames = match plan.target() {
            Target::Setting(_) => crate::write::write_setting(&unlocked, plan),
            Target::RamVar(_) => crate::write::write_ram_var(&unlocked, plan),
        }
        .ok_or_else(|| FailureCause::NoAcknowledge("plan and command do not match".into()))?;
        let ok = match plan.target() {
            Target::Setting(_) => wreply::SETTING_WRITE_OK,
            Target::RamVar(_) => wreply::RAM_WRITE_OK,
        };
        let [select, data] = frames;
        self.send(&select).map_err(|e| FailureCause::NoAcknowledge(e.to_string()))?;
        self.send(&data).map_err(|e| FailureCause::NoAcknowledge(e.to_string()))?;
        let timeout = self.link.timeout();
        let code = self
            .receive("write acknowledge", timeout, |f| match Reply::parse(f) {
                Reply::Winmon { frames, .. } => frames
                    .iter()
                    .find(|w| {
                        w.code == ok
                            || w.code == wreply::UNKNOWN_COMMAND
                            || w.code == wreply::ACCESS_LEVEL_REQUIRED
                    })
                    .map(|w| w.code),
                _ => None,
            })
            .map_err(|e| FailureCause::NoAcknowledge(e.to_string()))?;
        if code == ok { Ok(()) } else { Err(FailureCause::Rejected(code)) }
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
