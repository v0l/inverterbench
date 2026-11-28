use crate::frame::Frame;

pub const CMD_VERSION: u8 = b'V';
pub const CMD_ADDRESS: u8 = b'A';
pub const CMD_LED: u8 = b'L';
pub const CMD_FRAME: u8 = b'F';
pub const CMD_WINMON: u8 = b'W';
pub const CMD_STATE: u8 = b'S';
pub const CMD_RESET: u8 = b'R';

pub const MODE_VE9BIT: u8 = b'W';
pub const MODE_NO_ADDRESS: u8 = b'B';
pub const NO_ADDRESS: u8 = 0xFF;
pub const MAX_ADDRESS: u8 = 0x1F;

pub const FRAME_INFO: u8 = 0x20;
pub const FRAME_BOL: u8 = 0x3C;
pub const FRAME_PANEL: u8 = 0x40;
pub const FRAME_MASTER_MULTI_LED: u8 = 0x41;

pub const FRAME_TYPE_SNAPSHOT: u8 = 6;
pub const FRAME_TYPE_RESET: u8 = 8;
pub const FRAME_TYPE_BOL: u8 = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WCommand {
    SendSoftwareVersionPart0 = 0x05,
    SendSoftwareVersionPart1 = 0x06,
    GetSetDeviceState = 0x0E,
    ReadRamVar = 0x30,
    ReadSetting = 0x31,
    WriteRamVar = 0x32,
    WriteSetting = 0x33,
    WriteData = 0x34,
    GetSettingInfo = 0x35,
    GetRamVarInfo = 0x36,
    WriteViaId = 0x37,
    ReadSnapShot = 0x38,
}

pub mod wreply {
    pub const UNKNOWN_COMMAND: u8 = 0x80;
    pub const VERSION_PART0: u8 = 0x82;
    pub const VERSION_PART1: u8 = 0x83;
    pub const RAM_READ_OK: u8 = 0x85;
    pub const SETTING_READ_OK: u8 = 0x86;
    pub const RAM_WRITE_OK: u8 = 0x87;
    pub const SETTING_WRITE_OK: u8 = 0x88;
    pub const SETTING_SCALE: u8 = 0x89;
    pub const SETTING_OFFSET: u8 = 0x8A;
    pub const SETTING_DEFAULT: u8 = 0x8B;
    pub const SETTING_MINIMUM: u8 = 0x8C;
    pub const SETTING_MAXIMUM: u8 = 0x8D;
    pub const RAM_SCALE: u8 = 0x8E;
    pub const RAM_OFFSET: u8 = 0x8F;
    pub const RAM_NOT_SUPPORTED: u8 = 0x90;
    pub const SETTING_NOT_SUPPORTED: u8 = 0x91;
    pub const DEVICE_STATE: u8 = 0x94;
    pub const SNAPSHOT: u8 = 0x99;
    pub const ACCESS_LEVEL_REQUIRED: u8 = 0x9B;
}

pub const MAX_RAM_IDS_PER_READ: usize = 6;
pub const MAX_SNAPSHOT_IDS: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WinmonMode {
    #[default]
    Short,
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    X,
    Y,
    Z,
}

impl Tag {
    pub const ALL: [Tag; 3] = [Tag::X, Tag::Y, Tag::Z];

    pub fn upper(self) -> u8 {
        match self {
            Tag::X => b'X',
            Tag::Y => b'Y',
            Tag::Z => b'Z',
        }
    }

    pub fn lower(self) -> u8 {
        self.upper().to_ascii_lowercase()
    }

    pub fn next(self) -> Tag {
        match self {
            Tag::X => Tag::Y,
            Tag::Y => Tag::Z,
            Tag::Z => Tag::X,
        }
    }

    pub fn from_byte(byte: u8) -> Option<Tag> {
        match byte.to_ascii_uppercase() {
            b'X' => Some(Tag::X),
            b'Y' => Some(Tag::Y),
            b'Z' => Some(Tag::Z),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WinmonRead {
    SoftwareVersion,
    DeviceState,
    RamVars(Vec<u8>),
    Setting(u16),
    SettingInfo(u16),
    RamVarInfo(u8),
    Snapshot,
}

impl WinmonRead {
    pub fn payload(&self) -> Vec<u8> {
        match self {
            WinmonRead::SoftwareVersion => vec![WCommand::SendSoftwareVersionPart0 as u8, 0, 0],
            WinmonRead::DeviceState => vec![WCommand::GetSetDeviceState as u8, 0, 0],
            WinmonRead::RamVars(ids) => {
                let mut out = vec![WCommand::ReadRamVar as u8];
                out.extend(ids.iter().take(MAX_RAM_IDS_PER_READ));
                out
            }
            WinmonRead::Setting(id) => {
                let [lo, hi] = id.to_le_bytes();
                vec![WCommand::ReadSetting as u8, lo, hi]
            }
            WinmonRead::SettingInfo(id) => {
                let [lo, hi] = id.to_le_bytes();
                vec![WCommand::GetSettingInfo as u8, lo, hi]
            }
            WinmonRead::RamVarInfo(id) => vec![WCommand::GetRamVarInfo as u8, *id, 0],
            WinmonRead::Snapshot => vec![WCommand::ReadSnapShot as u8],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LongWinmon {
    pub tag: Tag,
    pub code: u8,
    pub data: Vec<u8>,
}

impl LongWinmon {
    pub fn parse(frame: &Frame) -> Option<LongWinmon> {
        if !frame.is_mk2() {
            return None;
        }
        let tag = frame.command().filter(u8::is_ascii_uppercase).and_then(Tag::from_byte)?;
        let (code, data) = frame.data().split_first()?;
        Some(LongWinmon { tag, code: *code, data: data.to_vec() })
    }

    pub fn u16_at(&self, index: usize) -> Option<u16> {
        let at = index * 2;
        Some(u16::from_le_bytes([*self.data.get(at)?, *self.data.get(at + 1)?]))
    }

    pub fn values(&self) -> Vec<u16> {
        self.data.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect()
    }

    pub fn is_long(&self) -> bool {
        self.data.len() > 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfoPhase {
    Dc = 0,
    L1 = 1,
    L2 = 2,
    L3 = 3,
    L4 = 4,
}

pub mod request {
    use super::*;

    pub fn version() -> Frame {
        Frame::mk2(CMD_VERSION, &[])
    }

    pub fn read_address() -> Frame {
        Frame::mk2(CMD_ADDRESS, &[0x00, 0x00])
    }

    pub fn select_address(address: u8) -> Frame {
        Frame::mk2(CMD_ADDRESS, &[0x01, address])
    }

    pub fn led_status() -> Frame {
        Frame::mk2(CMD_LED, &[])
    }

    pub fn info(phase: InfoPhase) -> Frame {
        Frame::mk2(CMD_FRAME, &[phase as u8])
    }

    pub fn master_multi_led() -> Frame {
        Frame::mk2(CMD_FRAME, &[0x05])
    }

    pub fn reset_mk2() -> Frame {
        Frame::mk2(CMD_RESET, &[])
    }

    pub(crate) fn winmon(command: WCommand, info0: u8, info1: u8) -> Frame {
        Frame::mk2(CMD_WINMON, &[command as u8, info0, info1])
    }

    pub fn long(tag: Tag, read: &WinmonRead) -> Frame {
        Frame::mk2(tag.upper(), &read.payload())
    }

    pub fn long_to(tag: Tag, read: &WinmonRead, address: u8) -> Frame {
        let mut data = read.payload();
        data.push(address);
        Frame::mk2(tag.lower(), &data)
    }

    pub fn read_snapshot() -> Frame {
        winmon(WCommand::ReadSnapShot, 0, 0)
    }

    pub fn take_snapshot(ids: &[u8]) -> Option<Frame> {
        if ids.is_empty() || ids.len() > MAX_SNAPSHOT_IDS {
            return None;
        }
        let mut data = vec![FRAME_TYPE_SNAPSHOT];
        data.extend_from_slice(ids);
        Some(Frame::mk2(CMD_FRAME, &data))
    }

    pub fn software_version_part0() -> Frame {
        winmon(WCommand::SendSoftwareVersionPart0, 0, 0)
    }

    pub fn software_version_part1() -> Frame {
        winmon(WCommand::SendSoftwareVersionPart1, 0, 0)
    }

    pub fn device_state_inquiry() -> Frame {
        winmon(WCommand::GetSetDeviceState, 0, 0)
    }

    pub fn read_ram_var(id: u8) -> Frame {
        winmon(WCommand::ReadRamVar, id, 0)
    }

    pub fn read_setting(id: u16) -> Frame {
        let [lo, hi] = id.to_le_bytes();
        winmon(WCommand::ReadSetting, lo, hi)
    }

    pub fn setting_info(id: u16) -> Frame {
        let [lo, hi] = id.to_le_bytes();
        winmon(WCommand::GetSettingInfo, lo, hi)
    }

    pub fn ram_var_info(id: u8) -> Frame {
        winmon(WCommand::GetRamVarInfo, id, 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WFrame {
    pub code: u8,
    pub info: [u8; 2],
}

impl WFrame {
    pub fn value(&self) -> u16 {
        u16::from_le_bytes(self.info)
    }

    pub fn signed(&self) -> i16 {
        self.value() as i16
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mk2Version {
    pub version: u32,
    pub mode: u8,
}

impl Mk2Version {
    pub fn is_vebus(&self) -> bool {
        self.mode != MODE_VE9BIT
    }

    pub fn address(&self) -> Option<u8> {
        (self.mode <= MAX_ADDRESS).then_some(self.mode)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LedStatus {
    pub on: u8,
    pub blink: u8,
}

pub const LED_NAMES: [&str; 8] =
    ["Mains", "Absorption", "Bulk", "Float", "Inverter", "Overload", "Low battery", "Temperature"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedState {
    Off,
    On,
    Blink,
    BlinkAntiPhase,
}

impl LedStatus {
    pub const UNKNOWN: u8 = 0x1F;

    pub fn is_unknown(&self) -> bool {
        self.on == Self::UNKNOWN && self.blink == Self::UNKNOWN
    }

    pub fn led(&self, bit: u8) -> LedState {
        let on = self.on & (1 << bit) != 0;
        let blink = self.blink & (1 << bit) != 0;
        match (on, blink) {
            (false, false) => LedState::Off,
            (true, false) => LedState::On,
            (true, true) => LedState::Blink,
            (false, true) => LedState::BlinkAntiPhase,
        }
    }

    pub fn lit(&self) -> Vec<(&'static str, LedState)> {
        (0..8u8)
            .map(|bit| (LED_NAMES[usize::from(bit)], self.led(bit)))
            .filter(|(_, s)| *s != LedState::Off)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddressReply {
    pub action: u8,
    pub address: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Version(Mk2Version),
    Address(AddressReply),
    Led(LedStatus),
    Winmon { tag: u8, frames: Vec<WFrame> },
    State,
    Info(crate::info::InfoFrame),
    MasterMultiLed(crate::info::MasterMultiLed),
    Bol(crate::special::BolLimits),
    Panel(crate::special::PanelFrame),
    Other(Frame),
}

pub fn parse_winmon(data: &[u8]) -> Vec<WFrame> {
    data.as_chunks::<3>()
        .0
        .iter()
        .map(|[code, a, b]| WFrame { code: *code, info: [*a, *b] })
        .collect()
}

impl Reply {
    pub fn parse(frame: &Frame) -> Reply {
        let data = frame.data();
        let parsed = if frame.is_mk2() {
            match frame.command() {
                Some(CMD_VERSION) if data.len() >= 5 => Some(Reply::Version(Mk2Version {
                    version: u32::from_le_bytes([data[0], data[1], data[2], data[3]]),
                    mode: data[4],
                })),
                Some(CMD_ADDRESS) if data.len() >= 2 => {
                    Some(Reply::Address(AddressReply { action: data[0], address: data[1] }))
                }
                Some(CMD_LED) if data.len() >= 2 => {
                    Some(Reply::Led(LedStatus { on: data[0], blink: data[1] }))
                }
                Some(tag @ (b'W' | b'X' | b'Y' | b'Z')) => {
                    Some(Reply::Winmon { tag, frames: parse_winmon(data) })
                }
                Some(CMD_STATE) => Some(Reply::State),
                _ => None,
            }
        } else {
            match frame.command() {
                Some(FRAME_INFO) => crate::info::InfoFrame::parse(data).map(Reply::Info),
                Some(FRAME_MASTER_MULTI_LED) => {
                    crate::info::MasterMultiLed::parse(data).map(Reply::MasterMultiLed)
                }
                Some(FRAME_BOL) => crate::special::BolLimits::parse(data).map(Reply::Bol),
                Some(FRAME_PANEL) => crate::special::PanelFrame::parse(data).map(Reply::Panel),
                _ => None,
            }
        };
        parsed.unwrap_or_else(|| Reply::Other(frame.clone()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceState {
    pub state: u8,
    pub sub_state: u8,
}

pub const DEVICE_STATE_NAMES: [&str; 10] = [
    "Down",
    "Startup",
    "Off",
    "Device in slave mode",
    "Invert Full",
    "Invert Half",
    "Invert AES",
    "Power Assist",
    "Bypass",
    "Charge",
];

pub const CHARGE_SUB_STATE_NAMES: [&str; 9] = [
    "Charge Initializing",
    "Charge Bulk",
    "Charge Absorption",
    "Charge Float",
    "Charge Storage",
    "Charge Repeated Absorption",
    "Charge Forced Absorption",
    "Charge Equalise",
    "Charge Bulk stopped",
];

pub const STATE_CHARGE: u8 = 9;

impl DeviceState {
    pub fn name(&self) -> &'static str {
        DEVICE_STATE_NAMES.get(usize::from(self.state)).copied().unwrap_or("Unknown")
    }

    pub fn sub_state_name(&self) -> Option<&'static str> {
        (self.state == STATE_CHARGE)
            .then(|| CHARGE_SUB_STATE_NAMES.get(usize::from(self.sub_state)).copied())?
    }

    pub fn describe(&self) -> String {
        match self.sub_state_name() {
            Some(sub) => sub.to_string(),
            None => self.name().to_string(),
        }
    }
}

pub fn device_version(part0: u16, part1: u16) -> u32 {
    u32::from(part0) | (u32::from(part1) << 16)
}
