use crate::command::{
    DeviceState, InfoPhase, LedStatus, LongWinmon, MAX_RAM_IDS_PER_READ, Mk2Version, Reply, Tag,
    WFrame, WinmonMode, WinmonRead, device_version, request, wreply,
};
use crate::frame::{Decoder, Frame};
use crate::info::{AcInfo, DcInfo, InfoFrame, MasterMultiLed};
use crate::link::{Link, MASTER_MULTI_LED_TIMEOUT};
use crate::scale::{RamScales, RamValue, RamVarInfo, SettingInfo};
use crate::special::{BolLimits, PanelState, RamSnapshot, bol_supported};
use crate::table::{SettingDef, table};
use crate::write::{
    FailureCause, Grant, Refusal, Restore, SnapshotReceipt, Target, ViaIdPlan, WriteError,
    WriteFailure, WritePlan, Written, firmware_known, state_allows_write,
};
mod token;
use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};
pub use token::{SessionProof, Unlocked};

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
    mode: WinmonMode,
    next_tag: Tag,
    mk2_firmware: Option<u32>,
    ram_snapshot_ids: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    Pair,
    ViaId { ram_only: bool },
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
            mode: WinmonMode::Short,
            next_tag: Tag::X,
            mk2_firmware: None,
            ram_snapshot_ids: Vec::new(),
        }
    }

    pub fn winmon_mode(&self) -> WinmonMode {
        self.mode
    }

    pub fn assume_winmon_mode(&mut self, mode: WinmonMode) {
        self.mode = mode;
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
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

    pub fn panel_frames(&self) -> Vec<crate::special::PanelFrame> {
        self.unsolicited
            .iter()
            .filter_map(|f| match Reply::parse(f) {
                Reply::Panel(p) => Some(p),
                _ => None,
            })
            .collect()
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
                Reply::Winmon { tag: b'W', frames } if !frames.is_empty() => Some(frames),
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

    fn take_tag(&mut self) -> Tag {
        let tag = self.next_tag;
        self.next_tag = tag.next();
        tag
    }

    fn long_batch(&mut self, reads: &[WinmonRead], what: &'static str) -> Result<Vec<LongWinmon>> {
        let tags: Vec<Tag> = reads.iter().map(|_| self.take_tag()).collect();
        let mut bytes = Vec::new();
        for (tag, read) in tags.iter().zip(reads) {
            bytes.extend(request::long(*tag, read).encode().map_err(io::Error::other)?);
        }
        self.link.write(&bytes)?;
        let timeout = self.link.timeout();
        let mut replies: Vec<Option<LongWinmon>> = vec![None; reads.len()];
        while replies.iter().any(Option::is_none) {
            let waiting: Vec<Tag> =
                tags.iter().zip(&replies).filter(|(_, r)| r.is_none()).map(|(t, _)| *t).collect();
            let reply = match self.receive(what, timeout, |f| {
                LongWinmon::parse(f).filter(|r| waiting.contains(&r.tag))
            }) {
                Ok(reply) => reply,
                Err(Error::Timeout(_)) if reads.len() > 1 => {
                    return self.long_batch_one_by_one(reads, replies, what);
                }
                Err(e) => return Err(e),
            };
            let slot = tags.iter().zip(&replies).position(|(t, r)| *t == reply.tag && r.is_none());
            if let Some(slot) = slot {
                replies[slot] = Some(reply);
            }
        }
        Ok(replies.into_iter().flatten().collect())
    }

    fn long_batch_one_by_one(
        &mut self,
        reads: &[WinmonRead],
        mut replies: Vec<Option<LongWinmon>>,
        what: &'static str,
    ) -> Result<Vec<LongWinmon>> {
        for (read, slot) in reads.iter().zip(replies.iter_mut()) {
            if slot.is_none() {
                *slot = Some(self.long_one(read.clone(), what)?);
            }
        }
        Ok(replies.into_iter().flatten().collect())
    }

    fn long_one(&mut self, read: WinmonRead, what: &'static str) -> Result<LongWinmon> {
        let mut replies = self.long_batch(std::slice::from_ref(&read), what)?;
        replies.pop().ok_or(Error::Timeout(what))
    }

    pub fn detect_winmon_mode(&mut self) -> Result<WinmonMode> {
        let reply = match self.long_one(WinmonRead::SoftwareVersion, "software version") {
            Ok(reply) => reply,
            Err(Error::Timeout(_)) => {
                self.mode = WinmonMode::Short;
                return Ok(self.mode);
            }
            Err(e) => return Err(e),
        };
        self.mode = if reply.code == wreply::VERSION_PART0 && reply.data.len() >= 4 {
            WinmonMode::Long
        } else {
            WinmonMode::Short
        };
        Ok(self.mode)
    }

    pub fn mk2_version(&mut self) -> Result<Mk2Version> {
        let version = self.exchange(&request::version(), "version", |f| match Reply::parse(f) {
            Reply::Version(v) => Some(v),
            _ => None,
        })?;
        self.mk2_firmware = Some(version.version);
        Ok(version)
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
        let version = if self.mode == WinmonMode::Long {
            let reply = self.long_one(WinmonRead::SoftwareVersion, "software version")?;
            match (reply.code, reply.u16_at(0), reply.u16_at(1)) {
                (wreply::VERSION_PART0, Some(low), Some(high)) => device_version(low, high),
                _ => return Err(long_unexpected("software version", &reply)),
            }
        } else {
            let low = self.winmon(&request::software_version_part0(), "software version", 1)?;
            let low = find(&low, wreply::VERSION_PART0, "software version part 0")?;
            let high = self.winmon(&request::software_version_part1(), "software version", 1)?;
            let high = find(&high, wreply::VERSION_PART1, "software version part 1")?;
            device_version(low.value(), high.value())
        };
        if let Some(address) = self.address {
            self.firmware.insert(address, version);
        }
        Ok(version)
    }

    pub fn device_state(&mut self) -> Result<DeviceState> {
        if self.mode == WinmonMode::Long {
            let reply = self.long_one(WinmonRead::DeviceState, "device state")?;
            return match (reply.code, reply.data.as_slice()) {
                (wreply::DEVICE_STATE, [state, sub_state, ..]) => {
                    Ok(DeviceState { state: *state, sub_state: *sub_state })
                }
                _ => Err(long_unexpected("device state", &reply)),
            };
        }
        let frames = self.winmon(&request::device_state_inquiry(), "device state", 1)?;
        let w = find(&frames, wreply::DEVICE_STATE, "device state")?;
        Ok(DeviceState { state: w.info[0], sub_state: w.info[1] })
    }

    pub fn ram_var_info(&mut self, id: u8) -> Result<Option<RamVarInfo>> {
        if self.mode == WinmonMode::Long {
            let reply = self.long_one(WinmonRead::RamVarInfo(id), "RAM var info")?;
            let info = long_ram_var_info(&reply)?;
            if let Some(info) = info {
                self.ram_scales.insert(id, info);
            }
            return Ok(info);
        }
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
        if self.mode == WinmonMode::Long {
            return Ok(self.read_ram_vars(&[id])?[0].1);
        }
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
        let ids: Vec<u8> = ids.into_iter().collect();
        if self.mode == WinmonMode::Long {
            let replies =
                self.long_reads(ids.iter().map(|id| WinmonRead::RamVarInfo(*id)), "RAM var info")?;
            for (id, reply) in ids.iter().zip(replies) {
                if let Some(info) = long_ram_var_info(&reply)? {
                    self.ram_scales.insert(*id, info);
                }
            }
            return Ok(());
        }
        for id in ids {
            self.ram_var_info(id)?;
        }
        Ok(())
    }

    pub fn read_ram_vars(&mut self, ids: &[u8]) -> Result<Vec<(u8, u16)>> {
        if self.mode == WinmonMode::Short {
            return ids.iter().map(|id| Ok((*id, self.read_ram_var_raw(*id)?))).collect();
        }
        let mut out = Vec::new();
        for chunk in ids.chunks(MAX_RAM_IDS_PER_READ) {
            let reply = self.long_one(WinmonRead::RamVars(chunk.to_vec()), "RAM vars")?;
            let values = reply.values();
            match reply.code {
                wreply::RAM_READ_OK if values.len() >= chunk.len() => {
                    out.extend(chunk.iter().copied().zip(values));
                }
                wreply::RAM_NOT_SUPPORTED => {
                    return Err(Error::NotSupported("RAM variable", chunk[0].into()));
                }
                _ => return Err(long_unexpected("RamReadOK", &reply)),
            }
        }
        Ok(out)
    }

    pub fn setting_info(&mut self, id: u16) -> Result<Option<SettingInfo>> {
        if self.mode == WinmonMode::Long {
            let reply = self.long_one(WinmonRead::SettingInfo(id), "setting info")?;
            return long_setting_info(&reply);
        }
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
        if self.mode == WinmonMode::Long {
            let reply = self.long_one(WinmonRead::Setting(id), "setting")?;
            return match (reply.code, reply.u16_at(0)) {
                (wreply::SETTING_READ_OK, Some(v)) => Ok(v),
                (wreply::SETTING_NOT_SUPPORTED, _) => Err(Error::NotSupported("setting", id)),
                _ => Err(long_unexpected("SettingReadOK", &reply)),
            };
        }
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

    pub fn read_settings(&mut self, ids: &[u16]) -> Result<Vec<SettingReading>> {
        if self.mode == WinmonMode::Long {
            return self.read_settings_long(ids);
        }
        let mut readings = Vec::new();
        for &id in ids {
            match self.read_setting(id) {
                Ok(reading) => readings.push(reading),
                Err(Error::NotSupported(..)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(readings)
    }

    fn read_settings_long(&mut self, ids: &[u16]) -> Result<Vec<SettingReading>> {
        let infos =
            self.long_reads(ids.iter().map(|id| WinmonRead::SettingInfo(*id)), "setting info")?;
        let mut supported = Vec::new();
        for (id, reply) in ids.iter().zip(&infos) {
            if let Some(info) = long_setting_info(reply)? {
                supported.push((*id, info));
            }
        }
        let values =
            self.long_reads(supported.iter().map(|(id, _)| WinmonRead::Setting(*id)), "setting")?;
        let mut readings = Vec::new();
        for ((id, info), value) in supported.into_iter().zip(&values) {
            match value.code {
                wreply::SETTING_READ_OK => {
                    let raw = value.u16_at(0).ok_or_else(|| long_unexpected("setting", value))?;
                    readings.push(SettingReading { id, raw, info });
                }
                wreply::SETTING_NOT_SUPPORTED => {}
                _ => return Err(long_unexpected("SettingReadOK", value)),
            }
        }
        Ok(readings)
    }

    fn long_reads(
        &mut self,
        reads: impl IntoIterator<Item = WinmonRead>,
        what: &'static str,
    ) -> Result<Vec<LongWinmon>> {
        let reads: Vec<WinmonRead> = reads.into_iter().collect();
        let mut replies = Vec::with_capacity(reads.len());
        for chunk in reads.chunks(Tag::ALL.len()) {
            replies.extend(self.long_batch(chunk, what)?);
        }
        Ok(replies)
    }

    pub fn take_ram_snapshot(&mut self, ids: &[u8]) -> Result<()> {
        let frame = request::take_snapshot(ids)
            .ok_or(Error::NotSupported("snapshot of RAM variable count", ids.len() as u16))?;
        self.send(&frame)?;
        self.ram_snapshot_ids = ids.to_vec();
        Ok(())
    }

    pub fn read_ram_snapshot(&mut self) -> Result<RamSnapshot> {
        let reply = if self.mode == WinmonMode::Long {
            self.long_one(WinmonRead::Snapshot, "snapshot")?
        } else {
            self.send(&request::read_snapshot())?;
            let timeout = self.link.timeout();
            self.receive("snapshot", timeout, |f| {
                let (code, data) = f.data().split_first()?;
                (f.is_mk2() && f.command() == Some(b'W')).then(|| LongWinmon {
                    tag: Tag::X,
                    code: *code,
                    data: data.to_vec(),
                })
            })?
        };
        if reply.code != wreply::SNAPSHOT {
            return Err(long_unexpected("snapshot", &reply));
        }
        let ids = std::mem::take(&mut self.ram_snapshot_ids);
        Ok(RamSnapshot { values: ids.into_iter().zip(reply.values()).collect() })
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

    fn gate(&self) -> std::result::Result<u8, WriteError> {
        let address = self.session_address()?;
        if self.snapshot.is_none() {
            return Err(WriteError::NoSnapshot);
        }
        Ok(address)
    }

    pub fn write_setting(
        &mut self,
        id: u16,
        value: u16,
    ) -> std::result::Result<Written, WriteError> {
        self.write_setting_with(id, value, Method::Pair)
    }

    pub fn write_setting_via_id(
        &mut self,
        id: u16,
        value: u16,
        ram_only: bool,
    ) -> std::result::Result<Written, WriteError> {
        self.write_setting_with(id, value, Method::ViaId { ram_only })
    }

    pub fn write_ram_var_via_id(
        &mut self,
        id: u8,
        value: u16,
    ) -> std::result::Result<Written, WriteError> {
        self.write_ram_var_with(id, value, Method::ViaId { ram_only: false })
    }

    fn check_method(
        &self,
        address: u8,
        plan: &WritePlan,
        method: Method,
    ) -> std::result::Result<(), WriteError> {
        if let Method::ViaId { ram_only } = method {
            let firmware = self.firmware.get(&address).copied().unwrap_or(0);
            ViaIdPlan::new(plan.clone(), self.mode, firmware, ram_only)?;
        }
        Ok(())
    }

    fn write_setting_with(
        &mut self,
        id: u16,
        value: u16,
        method: Method,
    ) -> std::result::Result<Written, WriteError> {
        let address = self.session_address()?;
        let current = self.read_setting(id)?;
        let plan = WritePlan::setting(table(), id, value, current.raw, Some(&current.info))?;
        self.check_method(address, &plan, method)?;
        let target = plan.target();
        let in_snapshot = self
            .snapshot
            .as_ref()
            .ok_or(WriteError::NoSnapshot)?
            .settings
            .contains_key(&(address, id));
        if !in_snapshot {
            return Err(WriteError::NotRead(target));
        }
        self.check_state()?;
        self.apply(address, plan.with_previous(current.raw), method)
    }

    pub fn write_ram_var(
        &mut self,
        id: u8,
        value: u16,
    ) -> std::result::Result<Written, WriteError> {
        self.write_ram_var_with(id, value, Method::Pair)
    }

    fn write_ram_var_with(
        &mut self,
        id: u8,
        value: u16,
        method: Method,
    ) -> std::result::Result<Written, WriteError> {
        let address = self.session_address()?;
        let info = match self.ram_scales.get(id) {
            Some(info) => Some(*info),
            None => self.ram_var_info(id)?,
        };
        let previous = self.read_ram_var_raw(id)?;
        let plan = WritePlan::ram_var(table(), id, value, info.as_ref())?;
        self.check_method(address, &plan, method)?;
        if self.snapshot.is_none() {
            return Err(WriteError::NoSnapshot);
        }
        self.check_state()?;
        self.apply(address, plan.with_previous(previous), method)
    }

    pub fn reset_devices(&mut self, long_address: u32) -> std::result::Result<(), WriteError> {
        let address = self.gate()?;
        let unlocked = unlock(address, Grant::Reset(long_address));
        let frame =
            crate::write::reset_devices(&unlocked, long_address).ok_or(WriteError::WrongTarget)?;
        self.send(&frame)?;
        Ok(())
    }

    pub fn send_bol(&mut self, limits: &BolLimits) -> std::result::Result<BolLimits, WriteError> {
        let address = self.gate()?;
        let mk2 = self.mk2_firmware.ok_or(WriteError::NotIdentified)?;
        let firmware = self.firmware.get(&address).copied().unwrap_or(0);
        if !bol_supported(mk2, firmware) {
            return Err(Refusal::BolNotSupported { mk2, firmware }.into());
        }
        if !limits.fits() || limits.timed_out {
            return Err(Refusal::BolValueTooWide.into());
        }
        let unlocked = unlock(address, Grant::Bol);
        let frame = crate::write::send_bol(&unlocked, limits).ok_or(WriteError::WrongTarget)?;
        let timeout = self.link.timeout();
        self.send(&frame)?;
        Ok(self.receive("BOL response", timeout, |f| match Reply::parse(f) {
            Reply::Bol(b) => Some(b),
            _ => None,
        })?)
    }

    pub fn send_panel_state(&mut self, state: &PanelState) -> std::result::Result<(), WriteError> {
        let address = self.gate()?;
        if state.data().is_none() {
            return Err(Refusal::ReservedPanelFlag.into());
        }
        let unlocked = unlock(address, Grant::PanelState);
        let frame =
            crate::write::send_panel_state(&unlocked, state).ok_or(WriteError::WrongTarget)?;
        self.exchange(&frame, "panel state", |f| match Reply::parse(f) {
            Reply::State => Some(()),
            _ => None,
        })?;
        if let crate::special::CurrentLimit::DeciAmps { ext: Some(ext), .. } = state.limit {
            self.mode = if ext.flags_ext0 & crate::special::panel_ext_flags::SHORT_WINMON == 0 {
                WinmonMode::Long
            } else {
                WinmonMode::Short
            };
        }
        Ok(())
    }

    fn apply(
        &mut self,
        address: u8,
        plan: WritePlan,
        method: Method,
    ) -> std::result::Result<Written, WriteError> {
        let target = plan.target();
        let previous = plan.previous().unwrap_or(0);
        let outcome = self.send_plan(address, &plan, method);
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
            self.restore(address, &plan, previous, method)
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

    fn restore(&mut self, address: u8, plan: &WritePlan, previous: u16, method: Method) -> Restore {
        let undo = plan.restoring(previous);
        if let Err(c) = self.send_plan(address, &undo, method) {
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
        method: Method,
    ) -> std::result::Result<(), FailureCause> {
        let unlocked = unlock(address, Grant::Write(plan.target()));
        let ok = match plan.target() {
            Target::Setting(_) => wreply::SETTING_WRITE_OK,
            Target::RamVar(_) => wreply::RAM_WRITE_OK,
        };
        let mismatch = || FailureCause::NoAcknowledge("plan and command do not match".into());
        let acknowledged =
            |code: u8| [ok, wreply::UNKNOWN_COMMAND, wreply::ACCESS_LEVEL_REQUIRED].contains(&code);
        let timeout = self.link.timeout();
        if let Method::ViaId { ram_only } = method {
            let firmware = self.firmware.get(&address).copied().unwrap_or(0);
            let via = ViaIdPlan::new(plan.clone(), self.mode, firmware, ram_only)
                .map_err(|r| FailureCause::NoAcknowledge(r.to_string()))?;
            let tag = self.take_tag();
            let frame = crate::write::write_via_id(&unlocked, &via, tag).ok_or_else(mismatch)?;
            self.send(&frame).map_err(|e| FailureCause::NoAcknowledge(e.to_string()))?;
            let code = self
                .receive("write acknowledge", timeout, |f| {
                    LongWinmon::parse(f).filter(|r| r.tag == tag).map(|r| r.code)
                })
                .map_err(|e| FailureCause::NoAcknowledge(e.to_string()))?;
            return if code == ok { Ok(()) } else { Err(FailureCause::Rejected(code)) };
        }
        let frames = match plan.target() {
            Target::Setting(_) => crate::write::write_setting(&unlocked, plan),
            Target::RamVar(_) => crate::write::write_ram_var(&unlocked, plan),
        }
        .ok_or_else(mismatch)?;
        let [select, data] = frames;
        self.send(&select).map_err(|e| FailureCause::NoAcknowledge(e.to_string()))?;
        self.send(&data).map_err(|e| FailureCause::NoAcknowledge(e.to_string()))?;
        let code = self
            .receive("write acknowledge", timeout, |f| match Reply::parse(f) {
                Reply::Winmon { tag: b'W', frames } => {
                    frames.iter().find(|w| acknowledged(w.code)).map(|w| w.code)
                }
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

fn unlock(address: u8, grant: Grant) -> Unlocked {
    let proof = SessionProof::issue(address, grant);
    Unlocked::for_session(&proof)
}

fn long_unexpected(expected: &'static str, reply: &LongWinmon) -> Error {
    let mut data = vec![reply.code];
    data.extend(&reply.data);
    Error::Unexpected { expected, got: Box::new(Frame::mk2(reply.tag.upper(), &data)) }
}

fn long_ram_var_info(reply: &LongWinmon) -> Result<Option<RamVarInfo>> {
    if reply.code != wreply::RAM_SCALE {
        return Err(long_unexpected("RAM var scale", reply));
    }
    let sc = reply.u16_at(0).unwrap_or(0);
    if sc == 0 {
        return Ok(None);
    }
    let offset = reply.u16_at(1).ok_or_else(|| long_unexpected("RAM var offset", reply))?;
    Ok(RamVarInfo::from_raw(sc, offset))
}

fn long_setting_info(reply: &LongWinmon) -> Result<Option<SettingInfo>> {
    match reply.code {
        wreply::SETTING_READ_OK | wreply::SETTING_NOT_SUPPORTED => return Ok(None),
        wreply::SETTING_SCALE => {}
        _ => return Err(long_unexpected("setting info", reply)),
    }
    let sc = reply.u16_at(0).unwrap_or(0) as i16;
    if sc == 0 {
        return Ok(None);
    }
    let field = |i: usize| reply.u16_at(i).ok_or_else(|| long_unexpected("setting info", reply));
    Ok(Some(SettingInfo {
        sc,
        offset: field(1)? as i16,
        default: field(2)?,
        minimum: field(3)?,
        maximum: field(4)?,
        access_level: reply.data.get(10).copied(),
    }))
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
