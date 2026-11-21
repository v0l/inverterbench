use crate::command::{CMD_WINMON, WCommand};
use crate::frame::Frame;
use crate::scale::{RamVarInfo, SettingInfo};
use crate::table::{FLAG_BITS_PER_SETTING, FlagStatus, Table};

#[derive(Debug)]
pub struct Unlocked {
    _sealed: (),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    UnknownSetting(u16),
    UnknownRamVar(u8),
    SettingInfoMissing(u16),
    RamVarInfoMissing(u8),
    NotSupportedByDevice(u16),
    OutOfRange { id: u16, value: u16, minimum: u16, maximum: u16 },
    UnusedFlag(u8),
    NotPromotedFlag(u8),
    UnsupportedFlag(u8),
    InconsistentInverseFlags { flag: u8, inverse: u8 },
    UnchangedValue(u16),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::UnknownSetting(id) => write!(f, "setting {id} is not in the protocol table"),
            Refusal::UnknownRamVar(id) => {
                write!(f, "RAM variable {id} is not in the protocol table")
            }
            Refusal::SettingInfoMissing(id) => {
                write!(f, "setting {id} has no info read from the device")
            }
            Refusal::RamVarInfoMissing(id) => {
                write!(f, "RAM variable {id} has no info read from the device")
            }
            Refusal::NotSupportedByDevice(id) => {
                write!(f, "setting {id} is not supported by the device")
            }
            Refusal::OutOfRange { id, value, minimum, maximum } => {
                write!(f, "setting {id} value {value} is outside {minimum}..={maximum}")
            }
            Refusal::UnusedFlag(bit) => write!(f, "flag {bit} is unused and must not be changed"),
            Refusal::NotPromotedFlag(bit) => {
                write!(f, "flag {bit} is a not promoted option and can damage the device")
            }
            Refusal::UnsupportedFlag(bit) => write!(f, "flag {bit} is not supported by the device"),
            Refusal::InconsistentInverseFlags { flag, inverse } => {
                write!(f, "flag {flag} must hold the inverted value of flag {inverse}")
            }
            Refusal::UnchangedValue(id) => write!(f, "setting {id} already has this value"),
        }
    }
}

impl std::error::Error for Refusal {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Setting(u16),
    RamVar(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WritePlan {
    target: Target,
    value: u16,
    previous: Option<u16>,
}

fn winmon(command: WCommand, info: [u8; 2]) -> Frame {
    Frame::mk2(CMD_WINMON, &[command as u8, info[0], info[1]])
}

fn write_setting_frames(id: u16, value: u16) -> [Frame; 2] {
    [
        winmon(WCommand::WriteSetting, id.to_le_bytes()),
        winmon(WCommand::WriteData, value.to_le_bytes()),
    ]
}

fn write_ram_var_frames(id: u8, value: u16) -> [Frame; 2] {
    [winmon(WCommand::WriteRamVar, [id, 0]), winmon(WCommand::WriteData, value.to_le_bytes())]
}

impl WritePlan {
    pub fn target(&self) -> Target {
        self.target
    }

    pub fn value(&self) -> u16 {
        self.value
    }

    pub fn previous(&self) -> Option<u16> {
        self.previous
    }

    pub fn setting(
        table: &Table,
        id: u16,
        value: u16,
        current: u16,
        info: Option<&SettingInfo>,
    ) -> Result<WritePlan, Refusal> {
        let def = table.setting(id).ok_or(Refusal::UnknownSetting(id))?;
        let info = info.ok_or(Refusal::SettingInfoMissing(id))?;
        if info.sc == 0 {
            return Err(Refusal::NotSupportedByDevice(id));
        }
        if value == current {
            return Err(Refusal::UnchangedValue(id));
        }
        match def.flags_base {
            Some(base) => check_flags(table, base, current, value, info.supported_flag_mask())?,
            None => {
                if !info.contains(value) {
                    return Err(Refusal::OutOfRange {
                        id,
                        value,
                        minimum: info.minimum,
                        maximum: info.maximum,
                    });
                }
            }
        }
        Ok(WritePlan { target: Target::Setting(id), value, previous: Some(current) })
    }

    pub fn ram_var(
        table: &Table,
        id: u8,
        value: u16,
        info: Option<&RamVarInfo>,
    ) -> Result<WritePlan, Refusal> {
        table.ram_var(id).ok_or(Refusal::UnknownRamVar(id))?;
        info.ok_or(Refusal::RamVarInfoMissing(id))?;
        Ok(WritePlan { target: Target::RamVar(id), value, previous: None })
    }

    fn frames(&self) -> [Frame; 2] {
        match self.target {
            Target::Setting(id) => write_setting_frames(id, self.value),
            Target::RamVar(id) => write_ram_var_frames(id, self.value),
        }
    }
}

fn check_flags(
    table: &Table,
    base: u8,
    current: u16,
    value: u16,
    supported: u16,
) -> Result<(), Refusal> {
    let changed = current ^ value;
    for bit_in_word in 0..FLAG_BITS_PER_SETTING {
        if changed & (1 << bit_in_word) == 0 {
            continue;
        }
        let bit = base + bit_in_word;
        match table.flag_status(bit) {
            FlagStatus::Unused => return Err(Refusal::UnusedFlag(bit)),
            FlagStatus::NotPromoted => return Err(Refusal::NotPromotedFlag(bit)),
            FlagStatus::Promoted => {}
        }
        if supported & (1 << bit_in_word) == 0 {
            return Err(Refusal::UnsupportedFlag(bit));
        }
    }
    for bit_in_word in 0..FLAG_BITS_PER_SETTING {
        let bit = base + bit_in_word;
        let Some(inverse) = table.flag(bit).and_then(|f| f.inverse_of) else {
            continue;
        };
        if inverse < base || inverse >= base + FLAG_BITS_PER_SETTING {
            continue;
        }
        let touched = changed & ((1 << bit_in_word) | (1 << (inverse - base))) != 0;
        let this = value & (1 << bit_in_word) != 0;
        let other = value & (1 << (inverse - base)) != 0;
        if touched && this == other {
            return Err(Refusal::InconsistentInverseFlags { flag: bit, inverse });
        }
    }
    Ok(())
}

pub fn write_setting(_unlocked: &Unlocked, plan: &WritePlan) -> Option<[Frame; 2]> {
    matches!(plan.target, Target::Setting(_)).then(|| plan.frames())
}

pub fn write_ram_var(_unlocked: &Unlocked, plan: &WritePlan) -> Option<[Frame; 2]> {
    matches!(plan.target, Target::RamVar(_)).then(|| plan.frames())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::table;

    fn encoded(frames: [Frame; 2]) -> [Vec<u8>; 2] {
        frames.map(|f| f.encode().unwrap())
    }

    #[test]
    fn write_setting_bytes_follow_7_3_6_and_7_3_7() {
        let [select, data] = encoded(write_setting_frames(2, 2880));
        assert_eq!(select, vec![0x05, 0xFF, b'W', 0x33, 0x02, 0x00, 0x70]);
        assert_eq!(data, vec![0x05, 0xFF, b'W', 0x34, 0x40, 0x0B, 0x26]);
    }

    #[test]
    fn write_ram_var_bytes_follow_7_3_5_and_7_3_7() {
        let [select, data] = encoded(write_ram_var_frames(13, 0x00C8));
        assert_eq!(select, vec![0x05, 0xFF, b'W', 0x32, 0x0D, 0x00, 0x66]);
        assert_eq!(data, vec![0x05, 0xFF, b'W', 0x34, 0xC8, 0x00, 0xA9]);
    }

    #[test]
    fn write_frames_sum_to_zero() {
        for frame in write_setting_frames(0xFFFF, 0xFFFF)
            .into_iter()
            .chain(write_ram_var_frames(0xFF, 0xFFFF))
        {
            let bytes = frame.encode().unwrap();
            assert_eq!(bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b)), 0);
        }
    }

    #[test]
    fn plan_frames_match_the_raw_encoder() {
        let info = SettingInfo {
            sc: -100,
            offset: 0,
            default: 2880,
            minimum: 1900,
            maximum: 3200,
            access_level: None,
        };
        let plan = WritePlan::setting(table(), 2, 2880, 2840, Some(&info)).unwrap();
        assert_eq!(plan.frames(), write_setting_frames(2, 2880));
    }
}
