use crate::command::{CMD_FRAME, CMD_STATE, FRAME_TYPE_BOL, FRAME_TYPE_RESET};
use crate::frame::Frame;

pub mod bol_flags {
    pub const CHARGE_VOLTAGE: u8 = 1 << 0;
    pub const CHARGE_CURRENT: u8 = 1 << 1;
    pub const DISCHARGE_VOLTAGE: u8 = 1 << 2;
    pub const DISCHARGE_CURRENT: u8 = 1 << 3;
    pub const TIMED_OUT: u8 = 1 << 7;
}

pub const BOL_MIN_DEVICE_FIRMWARE: u32 = 415;
pub const BOL_MIN_MK3_FIRMWARE: u32 = 203;
pub const MK2_FAMILY: u32 = 113;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BolLimits {
    pub charge_voltage: Option<u16>,
    pub charge_current: Option<u32>,
    pub discharge_voltage: Option<u16>,
    pub discharge_current: Option<u32>,
    pub timed_out: bool,
}

fn u24(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
}

impl BolLimits {
    pub fn flags(&self) -> u8 {
        let mut flags = 0;
        if self.charge_voltage.is_some() {
            flags |= bol_flags::CHARGE_VOLTAGE;
        }
        if self.charge_current.is_some() {
            flags |= bol_flags::CHARGE_CURRENT;
        }
        if self.discharge_voltage.is_some() {
            flags |= bol_flags::DISCHARGE_VOLTAGE;
        }
        if self.discharge_current.is_some() {
            flags |= bol_flags::DISCHARGE_CURRENT;
        }
        if self.timed_out {
            flags |= bol_flags::TIMED_OUT;
        }
        flags
    }

    pub fn fits(&self) -> bool {
        let wide = |v: Option<u32>| v.is_some_and(|v| v > 0x00FF_FFFF);
        !wide(self.charge_current) && !wide(self.discharge_current)
    }

    pub fn stops_discharge(&self) -> bool {
        self.discharge_current == Some(0)
    }

    pub fn data(&self) -> Vec<u8> {
        let mut out = vec![self.flags()];
        if let Some(v) = self.charge_voltage {
            out.extend(v.to_le_bytes());
        }
        if let Some(i) = self.charge_current {
            out.extend(&i.to_le_bytes()[..3]);
        }
        if let Some(v) = self.discharge_voltage {
            out.extend(v.to_le_bytes());
        }
        if let Some(i) = self.discharge_current {
            out.extend(&i.to_le_bytes()[..3]);
        }
        out
    }

    pub fn parse(data: &[u8]) -> Option<BolLimits> {
        let (&flags, mut rest) = data.split_first()?;
        let mut take = |n: usize| -> Option<&[u8]> {
            let (head, tail) = rest.split_at_checked(n)?;
            rest = tail;
            Some(head)
        };
        let mut limits =
            BolLimits { timed_out: flags & bol_flags::TIMED_OUT != 0, ..Default::default() };
        if flags & bol_flags::CHARGE_VOLTAGE != 0 {
            let b = take(2)?;
            limits.charge_voltage = Some(u16::from_le_bytes([b[0], b[1]]));
        }
        if flags & bol_flags::CHARGE_CURRENT != 0 {
            limits.charge_current = Some(u24(take(3)?));
        }
        if flags & bol_flags::DISCHARGE_VOLTAGE != 0 {
            let b = take(2)?;
            limits.discharge_voltage = Some(u16::from_le_bytes([b[0], b[1]]));
        }
        if flags & bol_flags::DISCHARGE_CURRENT != 0 {
            limits.discharge_current = Some(u24(take(3)?));
        }
        Some(limits)
    }
}

pub(crate) fn bol_request(limits: &BolLimits) -> Option<Frame> {
    if !limits.fits() || limits.timed_out {
        return None;
    }
    let mut data = vec![FRAME_TYPE_BOL];
    data.extend(limits.data());
    Some(Frame::mk2(CMD_FRAME, &data))
}

pub fn bol_supported(mk2_version: u32, device_firmware: u32) -> bool {
    mk2_version / 10_000 != MK2_FAMILY
        && mk2_version % 1000 >= BOL_MIN_MK3_FIRMWARE
        && device_firmware % 1000 >= BOL_MIN_DEVICE_FIRMWARE
}

pub const RESET_ALL: u32 = 0;

pub(crate) fn reset_request(long_address: u32) -> Frame {
    let [id0, id1, id2, id3] = long_address.to_le_bytes();
    Frame::mk2(CMD_FRAME, &[FRAME_TYPE_RESET, id2, id3, id0, id1])
}

pub fn reset_long_address(data: &[u8]) -> Option<u32> {
    match data {
        [FRAME_TYPE_RESET, id2, id3, id0, id1, ..] => {
            Some(u32::from_le_bytes([*id0, *id1, *id2, *id3]))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SwitchState {
    ChargerOnly = 1,
    InverterOnly = 2,
    On = 3,
    Off = 4,
}

impl SwitchState {
    pub fn from_byte(byte: u8) -> Option<SwitchState> {
        match byte {
            1 => Some(SwitchState::ChargerOnly),
            2 => Some(SwitchState::InverterOnly),
            3 => Some(SwitchState::On),
            4 => Some(SwitchState::Off),
            _ => None,
        }
    }
}

pub mod panel_flags {
    pub const AUTO_SEND: u8 = 1 << 0;
    pub const APPEND_LED: u8 = 1 << 1;
    pub const NO_PANEL_STATE: u8 = 1 << 4;
    pub const FORWARD_PANEL_FRAMES: u8 = 1 << 6;
    pub const ABSOLUTE_LIMIT: u8 = 1 << 7;
    pub const RESERVED: u8 = (1 << 2) | (1 << 3) | (1 << 5);
}

pub mod panel_ext_flags {
    pub const SHORT_WINMON: u8 = 1 << 0;
    pub const FORWARD_ALL_CONFIG: u8 = 1 << 2;
    pub const IGNORE_BLOCK_MODE: u8 = 1 << 3;
    pub const RESERVED: u8 = 1 << 1;
}

pub mod eeprom_flags {
    pub const FORCE_VEBUS: u8 = 1 << 0;
    pub const LISTEN_ONLY: u8 = 1 << 1;
}

pub const PANEL_STATE_MARKER: u8 = 0x01;
pub const LIMIT_IGNORED: u16 = 0x8000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelExt {
    pub flags_ext0: u8,
    pub eeprom_flags: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrentLimit {
    Pot { value: u8, scale: u8 },
    DeciAmps { limit: u16, ext: Option<PanelExt> },
}

impl CurrentLimit {
    pub fn amps(&self) -> Option<f64> {
        match *self {
            CurrentLimit::Pot { scale: 0 | 1 | 255, .. } => None,
            CurrentLimit::Pot { value, scale } => Some(f64::from(value) * f64::from(scale) / 256.0),
            CurrentLimit::DeciAmps { limit, .. } if limit >= LIMIT_IGNORED => None,
            CurrentLimit::DeciAmps { limit, .. } => Some(f64::from(limit) / 10.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelState {
    pub switch: SwitchState,
    pub limit: CurrentLimit,
    pub flags: u8,
}

impl PanelState {
    pub fn data(&self) -> Option<Vec<u8>> {
        if self.flags & panel_flags::RESERVED != 0 {
            return None;
        }
        let flags = self.flags & !panel_flags::ABSOLUTE_LIMIT;
        let mut out = vec![self.switch as u8];
        match self.limit {
            CurrentLimit::Pot { value, scale } => {
                out.extend([value, scale, PANEL_STATE_MARKER, flags]);
            }
            CurrentLimit::DeciAmps { limit, ext } => {
                out.extend(limit.to_le_bytes());
                out.extend([PANEL_STATE_MARKER, flags | panel_flags::ABSOLUTE_LIMIT]);
                if let Some(ext) = ext {
                    if ext.flags_ext0 & panel_ext_flags::RESERVED != 0 {
                        return None;
                    }
                    out.extend([0x00, ext.flags_ext0, ext.eeprom_flags]);
                }
            }
        }
        Some(out)
    }

    pub fn parse(data: &[u8]) -> Option<PanelState> {
        let [switch, a, b, PANEL_STATE_MARKER, flags, rest @ ..] = data else {
            return None;
        };
        let switch = SwitchState::from_byte(*switch)?;
        let limit = if flags & panel_flags::ABSOLUTE_LIMIT == 0 {
            CurrentLimit::Pot { value: *a, scale: *b }
        } else {
            let ext = match rest {
                [_, flags_ext0, eeprom_flags, ..] => {
                    Some(PanelExt { flags_ext0: *flags_ext0, eeprom_flags: *eeprom_flags })
                }
                _ => None,
            };
            CurrentLimit::DeciAmps { limit: u16::from_le_bytes([*a, *b]), ext }
        };
        Some(PanelState { switch, limit, flags: flags & !panel_flags::ABSOLUTE_LIMIT })
    }
}

pub(crate) fn panel_state_request(state: &PanelState) -> Option<Frame> {
    Some(Frame::mk2(CMD_STATE, &state.data()?))
}

pub const PANEL_EXTENDED: u8 = 1 << 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelLimit {
    Pot { value: u8, scale: u8 },
    DeciAmps(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelFrame {
    pub panel_id: u8,
    pub generator_selected: bool,
    pub switch_position: u8,
    pub limit: PanelLimit,
}

impl PanelFrame {
    pub fn parse(data: &[u8]) -> Option<PanelFrame> {
        let [info, a, b, ..] = data else {
            return None;
        };
        let panel_id = info >> 4;
        if info & PANEL_EXTENDED != 0 {
            Some(PanelFrame {
                panel_id,
                generator_selected: info & 0b100 != 0,
                switch_position: (info & 0b011) + 1,
                limit: PanelLimit::DeciAmps(u16::from_le_bytes([*a, *b])),
            })
        } else {
            Some(PanelFrame {
                panel_id,
                generator_selected: false,
                switch_position: info & 0b111,
                limit: PanelLimit::Pot { value: *a, scale: *b },
            })
        }
    }

    pub fn is_extended(&self) -> bool {
        matches!(self.limit, PanelLimit::DeciAmps(_))
    }

    pub fn switch(&self) -> Option<SwitchState> {
        SwitchState::from_byte(self.switch_position)
    }

    pub fn amps(&self) -> Option<f64> {
        match self.limit {
            PanelLimit::Pot { value, scale } => CurrentLimit::Pot { value, scale }.amps(),
            PanelLimit::DeciAmps(limit) => CurrentLimit::DeciAmps { limit, ext: None }.amps(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RamSnapshot {
    pub values: Vec<(u8, u16)>,
}

impl RamSnapshot {
    pub fn get(&self, id: u8) -> Option<u16> {
        self.values.iter().find(|(i, _)| *i == id).map(|(_, v)| *v)
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}
