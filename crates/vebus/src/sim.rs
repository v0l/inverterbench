use crate::command::{
    CMD_ADDRESS, CMD_FRAME, CMD_LED, CMD_RESET, CMD_STATE, CMD_VERSION, CMD_WINMON, FRAME_INFO,
    FRAME_MASTER_MULTI_LED, MAX_ADDRESS, NO_ADDRESS, WCommand, wreply,
};
use crate::frame::{Decoder, Frame};
use crate::link::{DEFAULT_TIMEOUT, Link};
use crate::scale::SettingInfo;
use crate::transcript::Exchange;
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimDevice {
    pub firmware: u32,
    pub state: u8,
    pub sub_state: u8,
    pub ram_info: BTreeMap<u8, (u16, u16)>,
    pub ram: BTreeMap<u8, u16>,
    pub setting_info: BTreeMap<u16, SettingInfo>,
    pub settings: BTreeMap<u16, u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimMultiState {
    pub mk2_version: u32,
    pub led_on: u8,
    pub led_blink: u8,
    pub dc_info: Vec<u8>,
    pub ac_info: Vec<Vec<u8>>,
    pub master_multi_led: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misbehaviour {
    DropWrite,
    WrongReadBack,
    SilentMidWrite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Selected {
    Setting(u16),
    RamVar(u8),
}

pub struct SimMulti {
    pub devices: BTreeMap<u8, SimDevice>,
    pub system: SimMultiState,
    address: u8,
    input: Decoder,
    output: VecDeque<u8>,
    chunk: usize,
    timeout: Duration,
    write_attempts: Vec<Frame>,
    requests: Vec<Frame>,
    selected: Option<Selected>,
    misbehaviour: Option<(Misbehaviour, bool)>,
    applied: Vec<(u8, u16, u16)>,
}

fn setting(sc: i16, offset: i16, default: u16, minimum: u16, maximum: u16) -> SettingInfo {
    SettingInfo { sc, offset, default, minimum, maximum, access_level: None }
}

impl SimDevice {
    pub fn appendix2_multi() -> Self {
        let ram_info: BTreeMap<u8, (u16, u16)> = [
            (0, (0x7F9C, 0x0000)),
            (1, (0x7F9C, 0x0000)),
            (2, (0x7F9C, 0x0000)),
            (3, (0x7F9C, 0x0000)),
            (4, (0x7F9C, 0x0000)),
            (5, (0x8064, 0x0000)),
            (6, (0x7F9C, 0x0000)),
            (7, (0x7857, 0x0100)),
            (8, (0x7C2F, 0x0000)),
            (9, (0x8064, 0x0000)),
            (10, (0x0004, 0x8000)),
            (11, (0x0001, 0x8000)),
            (12, (0x0006, 0x8000)),
            (13, (0x7F38, 0x0000)),
            (14, (0xFFFF, 0x0000)),
            (15, (0xFFFF, 0x0000)),
            (16, (0xFFFF, 0x0000)),
        ]
        .into_iter()
        .collect();
        let ram = [
            (0, 21303),
            (1, 73),
            (2, 21303),
            (3, 39),
            (4, 2641),
            (5, 0),
            (6, 2),
            (7, 136),
            (8, 195),
            (9, 39),
            (10, 0b0000_1000),
            (11, 0),
            (12, 0b0010_0000),
            (13, 170),
            (14, 0),
            (15, 0),
            (16, 83),
        ]
        .into_iter()
        .collect();
        let setting_info = [
            (0, setting(1, 0, 0x00A0, 0, 0xFFFF)),
            (1, setting(1, 0, 0x0000, 0, 0x3FFF)),
            (2, setting(-100, 0, 2880, 1900, 3200)),
            (3, setting(-100, 0, 2760, 1900, 3200)),
            (4, setting(1, 0, 70, 0, 70)),
            (5, setting(1, 0, 230, 210, 245)),
            (6, setting(-10, 0, 500, 0, 1000)),
            (7, setting(1, 0, 60, 1, 1440)),
            (8, setting(1, 0, 10080, 1, 43200)),
            (9, setting(1, 0, 480, 1, 1440)),
            (11, setting(-100, 0, 1860, 1600, 2600)),
            (12, setting(-100, 0, 200, 0, 1000)),
            (13, setting(1, 0, 0, 0, 0)),
            (44, setting(1, 0, 180, 180, 230)),
            (46, setting(1, 0, 265, 230, 270)),
            (60, setting(1, 0, 0x0000, 0, 0x0007)),
            (64, setting(1, 0, 200, 0, 60000)),
        ]
        .into_iter()
        .collect();
        let settings = [
            (0, 0x00A0),
            (1, 0x0000),
            (2, 2880),
            (3, 2760),
            (4, 70),
            (5, 230),
            (6, 500),
            (7, 60),
            (8, 10080),
            (9, 480),
            (11, 1860),
            (12, 200),
            (13, 0),
            (44, 180),
            (46, 265),
            (60, 0x0000),
            (64, 200),
        ]
        .into_iter()
        .collect();
        SimDevice {
            firmware: 2_629_459,
            state: 9,
            sub_state: 3,
            ram_info,
            ram,
            setting_info,
            settings,
        }
    }
}

impl SimMultiState {
    pub fn appendix2() -> Self {
        SimMultiState {
            mk2_version: 1_130_131,
            led_on: 0x09,
            led_blink: 0x00,
            dc_info: vec![0x7F, 0x9A, 0x81, 0x79, 0x0C, 0x51, 0x0A, 0, 0, 0, 0, 0, 0, 0x88],
            ac_info: vec![vec![
                0x01, 0x01, 0x81, 0x79, 0x08, 0x37, 0x53, 0x49, 0x00, 0x37, 0x53, 0x27, 0x00, 0xC3,
            ]],
            master_multi_led: vec![
                0x10, 0x09, 0x00, 0x00, 0x00, 0x3E, 0x00, 0xE8, 0x03, 0xF4, 0x01,
            ],
        }
    }
}

impl Default for SimMulti {
    fn default() -> Self {
        Self::appendix2()
    }
}

impl SimMulti {
    pub fn appendix2() -> Self {
        Self::new(
            SimMultiState::appendix2(),
            [(0, SimDevice::appendix2_multi())].into_iter().collect(),
        )
    }

    pub fn new(system: SimMultiState, devices: BTreeMap<u8, SimDevice>) -> Self {
        SimMulti {
            devices,
            system,
            address: NO_ADDRESS,
            input: Decoder::new(),
            output: VecDeque::new(),
            chunk: usize::MAX,
            timeout: DEFAULT_TIMEOUT,
            write_attempts: Vec::new(),
            requests: Vec::new(),
            selected: None,
            misbehaviour: None,
            applied: Vec::new(),
        }
    }

    pub fn misbehaving(mut self, how: Misbehaviour) -> Self {
        self.misbehaviour = Some((how, false));
        self
    }

    pub fn always_misbehaving(mut self, how: Misbehaviour) -> Self {
        self.misbehaviour = Some((how, true));
        self
    }

    pub fn applied_writes(&self) -> &[(u8, u16, u16)] {
        &self.applied
    }

    fn take_misbehaviour(&mut self) -> Option<Misbehaviour> {
        let (how, persistent) = self.misbehaviour?;
        if !persistent {
            self.misbehaviour = None;
        }
        Some(how)
    }

    fn writable(device: &SimDevice, id: u16, value: u16) -> bool {
        let Some(info) = device.setting_info.get(&id) else {
            return false;
        };
        if crate::table::table().setting(id).is_some_and(|d| d.is_flags()) {
            value & !info.maximum == 0
        } else {
            info.contains(value)
        }
    }

    fn handle_write_data(&mut self, value: u16) {
        let Some(selected) = self.selected.take() else {
            return self.send_winmon(&[(wreply::UNKNOWN_COMMAND, 0)]);
        };
        let address = self.address;
        let how = self.take_misbehaviour();
        if how == Some(Misbehaviour::SilentMidWrite) {
            return;
        }
        let Some(device) = self.devices.get_mut(&address) else {
            return;
        };
        match selected {
            Selected::Setting(id) => {
                if !Self::writable(device, id, value) {
                    return self.send_winmon(&[(wreply::UNKNOWN_COMMAND, 0)]);
                }
                let stored = match how {
                    Some(Misbehaviour::DropWrite) => None,
                    Some(Misbehaviour::WrongReadBack) => Some(value ^ 1),
                    _ => Some(value),
                };
                if let Some(stored) = stored {
                    device.settings.insert(id, stored);
                    self.applied.push((address, id, stored));
                }
                self.send_winmon(&[(wreply::SETTING_WRITE_OK, 0)]);
            }
            Selected::RamVar(id) => {
                if !device.ram.contains_key(&id) {
                    return self.send_winmon(&[(wreply::UNKNOWN_COMMAND, 0)]);
                }
                match how {
                    Some(Misbehaviour::DropWrite) => {}
                    Some(Misbehaviour::WrongReadBack) => {
                        device.ram.insert(id, value ^ 1);
                    }
                    _ => {
                        device.ram.insert(id, value);
                    }
                }
                self.send_winmon(&[(wreply::RAM_WRITE_OK, 0)]);
            }
        }
    }

    pub fn with_chunk(mut self, chunk: usize) -> Self {
        self.chunk = chunk.max(1);
        self
    }

    pub fn inject(&mut self, bytes: &[u8]) {
        self.output.extend(bytes);
    }

    pub fn write_attempts(&self) -> &[Frame] {
        &self.write_attempts
    }

    pub fn requests(&self) -> &[Frame] {
        &self.requests
    }

    pub fn address(&self) -> u8 {
        self.address
    }

    fn send(&mut self, frame: Frame) {
        let bytes = frame.encode().expect("simulator frames fit");
        self.output.extend(bytes);
    }

    fn send_winmon(&mut self, frames: &[(u8, u16)]) {
        for group in frames.chunks(3) {
            let data: Vec<u8> = group
                .iter()
                .flat_map(|(code, v)| [*code, v.to_le_bytes()[0], v.to_le_bytes()[1]])
                .collect();
            self.send(Frame::mk2(CMD_WINMON, &data));
        }
    }

    fn handle(&mut self, frame: Frame) {
        self.requests.push(frame.clone());
        if !frame.is_mk2() {
            return;
        }
        let data = frame.data().to_vec();
        match frame.command() {
            Some(CMD_VERSION) => {
                let mode = if self.address <= MAX_ADDRESS { self.address } else { b'B' };
                let mut reply = self.system.mk2_version.to_le_bytes().to_vec();
                reply.push(mode);
                self.send(Frame::mk2(CMD_VERSION, &reply));
            }
            Some(CMD_ADDRESS) => {
                let action = data.first().copied().unwrap_or(0);
                if action & 0x01 != 0 {
                    let requested = data.get(1).copied().unwrap_or(NO_ADDRESS);
                    self.address = if requested <= MAX_ADDRESS { requested } else { NO_ADDRESS };
                }
                self.send(Frame::mk2(CMD_ADDRESS, &[action, self.address]));
            }
            Some(CMD_LED) => {
                self.send(Frame::mk2(CMD_LED, &[self.system.led_on, self.system.led_blink]))
            }
            Some(CMD_FRAME) => self.handle_f(&data),
            Some(CMD_WINMON) => self.handle_w(&frame, &data),
            Some(CMD_STATE) => self.write_attempts.push(frame),
            Some(CMD_RESET) => self.address = NO_ADDRESS,
            _ => {}
        }
    }

    fn handle_f(&mut self, data: &[u8]) {
        match data.first().copied() {
            Some(0) => {
                let info = self.system.dc_info.clone();
                self.send(Frame::vebus(FRAME_INFO, &info));
            }
            Some(phase @ 1..=4) => {
                if let Some(info) = self.system.ac_info.get(usize::from(phase - 1)).cloned() {
                    self.send(Frame::vebus(FRAME_INFO, &info));
                }
            }
            Some(5) => {
                let led = self.system.master_multi_led.clone();
                self.send(Frame::vebus(FRAME_MASTER_MULTI_LED, &led));
            }
            _ => self.write_attempts.push(Frame::mk2(CMD_FRAME, data)),
        }
    }

    fn handle_w(&mut self, frame: &Frame, data: &[u8]) {
        let Some(device) = self.devices.get(&self.address).cloned() else {
            return;
        };
        let [code, info0, info1] = match data {
            [c, a, b, ..] => [*c, *a, *b],
            _ => return,
        };
        let id = u16::from_le_bytes([info0, info1]);
        let unknown = [(wreply::UNKNOWN_COMMAND, 0u16)];
        match code {
            c if c == WCommand::SendSoftwareVersionPart0 as u8 => {
                self.send_winmon(&[(wreply::VERSION_PART0, device.firmware as u16)])
            }
            c if c == WCommand::SendSoftwareVersionPart1 as u8 => {
                self.send_winmon(&[(wreply::VERSION_PART1, (device.firmware >> 16) as u16)])
            }
            c if c == WCommand::GetSetDeviceState as u8 => {
                if info0 == 0 {
                    self.send_winmon(&[(
                        wreply::DEVICE_STATE,
                        u16::from_le_bytes([device.state, device.sub_state]),
                    )])
                } else {
                    self.write_attempts.push(frame.clone());
                    self.send_winmon(&unknown)
                }
            }
            c if c == WCommand::ReadRamVar as u8 => match device.ram.get(&info0) {
                Some(v) => self.send_winmon(&[(wreply::RAM_READ_OK, *v)]),
                None => self.send_winmon(&[(wreply::RAM_NOT_SUPPORTED, 0)]),
            },
            c if c == WCommand::ReadSetting as u8 => match device.settings.get(&id) {
                Some(v) => self.send_winmon(&[(wreply::SETTING_READ_OK, *v)]),
                None => self.send_winmon(&[(wreply::SETTING_NOT_SUPPORTED, 0)]),
            },
            c if c == WCommand::GetRamVarInfo as u8 => match device.ram_info.get(&info0) {
                Some((sc, offset)) => {
                    self.send_winmon(&[(wreply::RAM_SCALE, *sc), (wreply::RAM_OFFSET, *offset)])
                }
                None => self.send_winmon(&[(wreply::RAM_SCALE, 0)]),
            },
            c if c == WCommand::GetSettingInfo as u8 => match device.setting_info.get(&id) {
                Some(info) => self.send_winmon(&[
                    (wreply::SETTING_SCALE, info.sc as u16),
                    (wreply::SETTING_OFFSET, info.offset as u16),
                    (wreply::SETTING_DEFAULT, info.default),
                    (wreply::SETTING_MINIMUM, info.minimum),
                    (wreply::SETTING_MAXIMUM, info.maximum),
                ]),
                None => self.send_winmon(&[(wreply::SETTING_SCALE, 0)]),
            },
            c if c == WCommand::WriteRamVar as u8 => {
                self.write_attempts.push(frame.clone());
                self.selected = Some(Selected::RamVar(info0));
            }
            c if c == WCommand::WriteSetting as u8 => {
                self.write_attempts.push(frame.clone());
                self.selected = Some(Selected::Setting(id));
            }
            c if c == WCommand::WriteData as u8 => {
                self.write_attempts.push(frame.clone());
                self.handle_write_data(id);
            }
            c if c == WCommand::WriteViaId as u8 => {
                self.write_attempts.push(frame.clone());
                self.send_winmon(&unknown)
            }
            _ => self.send_winmon(&unknown),
        }
    }
}

impl Link for SimMulti {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(self.output.len()).min(self.chunk);
        for (slot, byte) in buf.iter_mut().zip(self.output.drain(..n)) {
            *slot = byte;
        }
        Ok(n)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.input.push(bytes);
        while let Some(frame) = self.input.next_frame() {
            self.handle(frame);
        }
        Ok(())
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.timeout = timeout;
        Ok(())
    }
}

pub struct ReplayLink {
    exchanges: VecDeque<Exchange>,
    output: VecDeque<u8>,
    timeout: Duration,
    strict: bool,
}

impl ReplayLink {
    pub fn new(exchanges: Vec<Exchange>) -> Self {
        ReplayLink {
            exchanges: exchanges.into(),
            output: VecDeque::new(),
            timeout: DEFAULT_TIMEOUT,
            strict: true,
        }
    }

    pub fn appendix2() -> Self {
        Self::new(crate::transcript::exchanges(&crate::transcript::appendix2()))
    }

    pub fn lenient(mut self) -> Self {
        self.strict = false;
        self
    }

    pub fn remaining(&self) -> usize {
        self.exchanges.len()
    }
}

impl Link for ReplayLink {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(self.output.len());
        for (slot, byte) in buf.iter_mut().zip(self.output.drain(..n)) {
            *slot = byte;
        }
        Ok(n)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let position = self.exchanges.iter().position(|e| e.request == bytes);
        match position {
            Some(0) => {}
            Some(at) if !self.strict => {
                self.exchanges.drain(..at);
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "replay expected {:02X?}, got {bytes:02X?}",
                        self.exchanges.front().map(|e| &e.request)
                    ),
                ));
            }
        }
        let exchange = self.exchanges.pop_front().expect("position found");
        for reply in exchange.replies {
            self.output.extend(reply);
        }
        Ok(())
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.timeout = timeout;
        Ok(())
    }
}
