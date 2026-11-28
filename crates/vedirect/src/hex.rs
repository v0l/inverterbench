pub const CHECK_TOTAL: u8 = 0x55;
pub const FRAME_ERROR: u16 = 0xAAAA;

pub mod command {
    pub const ENTER_BOOT: u8 = 0x0;
    pub const PING: u8 = 0x1;
    pub const APP_VERSION: u8 = 0x3;
    pub const PRODUCT_ID: u8 = 0x4;
    pub const RESTART: u8 = 0x6;
    pub const GET: u8 = 0x7;
    pub const SET: u8 = 0x8;
    pub const ASYNC: u8 = 0xA;
}

pub mod response {
    pub const DONE: u8 = 0x1;
    pub const UNKNOWN: u8 = 0x3;
    pub const ERROR: u8 = 0x4;
    pub const PING: u8 = 0x5;
    pub const GET: u8 = 0x7;
    pub const SET: u8 = 0x8;
    pub const ASYNC: u8 = 0xA;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HexError {
    NoColon,
    Empty,
    NotHex,
    OddLength,
    Checksum { got: u8, want: u8 },
}

impl std::fmt::Display for HexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HexError::NoColon => f.write_str("a HEX frame starts with ':'"),
            HexError::Empty => f.write_str("the HEX frame has no command or check"),
            HexError::NotHex => f.write_str("the HEX frame has a character outside 0-9 and A-F"),
            HexError::OddLength => f.write_str("the HEX frame has half a byte"),
            HexError::Checksum { got, want } => {
                write!(f, "HEX check byte is 0x{got:02X}, the frame needs 0x{want:02X}")
            }
        }
    }
}

impl std::error::Error for HexError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HexFrame {
    pub command: u8,
    pub data: Vec<u8>,
}

fn check_byte(command: u8, data: &[u8]) -> u8 {
    CHECK_TOTAL.wrapping_sub(data.iter().fold(command, |s, b| s.wrapping_add(*b)))
}

fn nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

impl HexFrame {
    pub fn new(command: u8, data: &[u8]) -> HexFrame {
        HexFrame { command: command & 0x0F, data: data.to_vec() }
    }

    pub fn check(&self) -> u8 {
        check_byte(self.command, &self.data)
    }

    pub fn encode(&self) -> String {
        let mut out = format!(":{:X}", self.command);
        for b in self.data.iter().chain([self.check()].iter()) {
            out.push_str(&format!("{b:02X}"));
        }
        out.push('\n');
        out
    }

    pub fn parse(text: &str) -> Result<HexFrame, HexError> {
        let text = text.trim_end_matches(['\r', '\n']);
        let body = text.strip_prefix(':').ok_or(HexError::NoColon)?.as_bytes();
        if body.len() < 3 {
            return Err(HexError::Empty);
        }
        let digits: Vec<u8> =
            body.iter().map(|c| nibble(*c)).collect::<Option<_>>().ok_or(HexError::NotHex)?;
        if !(digits.len() - 1).is_multiple_of(2) {
            return Err(HexError::OddLength);
        }
        let command = digits[0];
        let bytes: Vec<u8> = digits[1..].chunks(2).map(|p| (p[0] << 4) | p[1]).collect();
        let (got, data) = bytes.split_last().ok_or(HexError::Empty)?;
        let want = check_byte(command, data);
        if *got != want {
            return Err(HexError::Checksum { got: *got, want });
        }
        Ok(HexFrame { command, data: data.to_vec() })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegisterFlags(pub u8);

impl RegisterFlags {
    pub const UNKNOWN_ID: u8 = 0x01;
    pub const NOT_SUPPORTED: u8 = 0x02;
    pub const PARAMETER_ERROR: u8 = 0x04;

    pub fn ok(self) -> bool {
        self.0 == 0
    }

    pub fn unknown_id(self) -> bool {
        self.0 & Self::UNKNOWN_ID != 0
    }

    pub fn not_supported(self) -> bool {
        self.0 & Self::NOT_SUPPORTED != 0
    }

    pub fn parameter_error(self) -> bool {
        self.0 & Self::PARAMETER_ERROR != 0
    }

    pub fn describe(self) -> String {
        let mut parts = Vec::new();
        if self.unknown_id() {
            parts.push("unknown id");
        }
        if self.not_supported() {
            parts.push("not supported");
        }
        if self.parameter_error() {
            parts.push("parameter error");
        }
        if parts.is_empty() && !self.ok() {
            return format!("flags 0x{:02X}", self.0);
        }
        parts.join(", ")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisterReply {
    pub id: u16,
    pub flags: RegisterFlags,
    pub value: Vec<u8>,
}

impl RegisterReply {
    fn parse(data: &[u8]) -> Option<RegisterReply> {
        let [lo, hi, flags, value @ ..] = data else {
            return None;
        };
        Some(RegisterReply {
            id: u16::from_le_bytes([*lo, *hi]),
            flags: RegisterFlags(*flags),
            value: value.to_vec(),
        })
    }

    pub fn frame(&self, code: u8) -> HexFrame {
        let mut data = self.id.to_le_bytes().to_vec();
        data.push(self.flags.0);
        data.extend_from_slice(&self.value);
        HexFrame::new(code, &data)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirmwareKind {
    Bootloader,
    Application,
    Tester,
    ReleaseCandidate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Firmware(pub u16);

impl Firmware {
    pub fn kind(self) -> FirmwareKind {
        match self.0 >> 14 {
            0 => FirmwareKind::Bootloader,
            1 => FirmwareKind::Application,
            2 => FirmwareKind::Tester,
            _ => FirmwareKind::ReleaseCandidate,
        }
    }

    pub fn number(self) -> u16 {
        self.0 & 0x0FFF
    }

    pub fn version(self) -> String {
        let n = self.number();
        let text = format!("{:X}.{:02X}", n >> 8, n & 0xFF);
        match self.kind() {
            FirmwareKind::ReleaseCandidate => format!("{text} rc {:X}", self.0 >> 12),
            FirmwareKind::Bootloader => format!("{text} bootloader"),
            FirmwareKind::Tester => format!("{text} tester"),
            FirmwareKind::Application => text,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Done(Vec<u8>),
    Unknown(u8),
    Error(u16),
    Ping(Firmware),
    Get(RegisterReply),
    Set(RegisterReply),
    Async(RegisterReply),
    Other(HexFrame),
}

fn word(data: &[u8]) -> Option<u16> {
    match data {
        [lo, hi, ..] => Some(u16::from_le_bytes([*lo, *hi])),
        _ => None,
    }
}

impl Reply {
    pub fn parse(frame: &HexFrame) -> Reply {
        let data = &frame.data;
        let parsed = match frame.command {
            response::DONE => Some(Reply::Done(data.clone())),
            response::UNKNOWN => data.first().map(|c| Reply::Unknown(*c)),
            response::ERROR => Some(Reply::Error(word(data).unwrap_or(0))),
            response::PING => word(data).map(|v| Reply::Ping(Firmware(v))),
            response::GET => RegisterReply::parse(data).map(Reply::Get),
            response::SET => RegisterReply::parse(data).map(Reply::Set),
            response::ASYNC => RegisterReply::parse(data).map(Reply::Async),
            _ => None,
        };
        parsed.unwrap_or_else(|| Reply::Other(frame.clone()))
    }
}

pub fn product_id(reply: &Reply) -> Option<u16> {
    match reply {
        Reply::Done(data) => word(data),
        _ => None,
    }
}

pub fn firmware(reply: &Reply) -> Option<Firmware> {
    match reply {
        Reply::Done(data) => word(data).map(Firmware),
        Reply::Ping(fw) => Some(*fw),
        _ => None,
    }
}

pub mod request {
    use super::{HexFrame, command};

    pub fn ping() -> HexFrame {
        HexFrame::new(command::PING, &[])
    }

    pub fn app_version() -> HexFrame {
        HexFrame::new(command::APP_VERSION, &[])
    }

    pub fn product_id() -> HexFrame {
        HexFrame::new(command::PRODUCT_ID, &[])
    }

    pub fn restart() -> HexFrame {
        HexFrame::new(command::RESTART, &[])
    }

    pub fn get(id: u16) -> HexFrame {
        let [lo, hi] = id.to_le_bytes();
        HexFrame::new(command::GET, &[lo, hi, 0])
    }

    pub fn set(id: u16, value: &[u8]) -> HexFrame {
        let [lo, hi] = id.to_le_bytes();
        let mut data = vec![lo, hi, 0];
        data.extend_from_slice(value);
        HexFrame::new(command::SET, &data)
    }
}
