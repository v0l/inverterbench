use crate::command::{CMD_WINMON, Tag, WCommand, WinmonMode};
use crate::frame::Frame;
use crate::scale::{RamVarInfo, SettingInfo};
use crate::special::{BolLimits, PanelState, bol_request, panel_state_request, reset_request};
use crate::table::{FLAG_BITS_PER_SETTING, FlagStatus, Table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grant {
    Write(Target),
    Reset(u32),
    Bol,
    PanelState,
}

#[derive(Debug)]
pub struct Unlocked {
    _sealed: (),
    grant: Grant,
}

#[derive(Debug)]
pub struct SessionProof {
    address: u8,
    grant: Grant,
}

impl SessionProof {
    pub(crate) fn issue(address: u8, grant: Grant) -> SessionProof {
        SessionProof { address, grant }
    }

    pub fn address(&self) -> u8 {
        self.address
    }

    pub fn grant(&self) -> Grant {
        self.grant
    }

    pub fn target(&self) -> Option<Target> {
        match self.grant {
            Grant::Write(target) => Some(target),
            _ => None,
        }
    }
}

impl Unlocked {
    pub fn for_session(proof: &SessionProof) -> Unlocked {
        Unlocked { _sealed: (), grant: proof.grant }
    }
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
    NeedsLongWinmon,
    IdNotAddressable(u16),
    RamOnlyNeedsFirmware(u32),
    BolNotSupported { mk2: u32, firmware: u32 },
    BolValueTooWide,
    ReservedPanelFlag,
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
            Refusal::NeedsLongWinmon => {
                write!(f, "CommandWriteViaID needs the MK2 in Winmon mode 2 (long frames)")
            }
            Refusal::IdNotAddressable(id) => {
                write!(f, "ID {id} does not fit the one byte ID of CommandWriteViaID")
            }
            Refusal::RamOnlyNeedsFirmware(v) => {
                write!(f, "a RAM only write needs device firmware 412 or later, this is {v}")
            }
            Refusal::BolNotSupported { mk2, firmware } => write!(
                f,
                "battery operational limits need an MK3 at 203 or later and a Multi at 415 or \
                 later, this is interface {mk2} and device {firmware}"
            ),
            Refusal::BolValueTooWide => write!(f, "a BOL current does not fit in 24 bits"),
            Refusal::ReservedPanelFlag => write!(f, "a reserved panel state flag is set"),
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

    pub(crate) fn restoring(&self, previous: u16) -> WritePlan {
        WritePlan { target: self.target, value: previous, previous: Some(self.value) }
    }

    pub(crate) fn with_previous(mut self, previous: u16) -> WritePlan {
        self.previous = Some(previous);
        self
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

pub fn write_setting(unlocked: &Unlocked, plan: &WritePlan) -> Option<[Frame; 2]> {
    (matches!(plan.target, Target::Setting(_)) && unlocked.grant == Grant::Write(plan.target))
        .then(|| plan.frames())
}

pub fn write_ram_var(unlocked: &Unlocked, plan: &WritePlan) -> Option<[Frame; 2]> {
    (matches!(plan.target, Target::RamVar(_)) && unlocked.grant == Grant::Write(plan.target))
        .then(|| plan.frames())
}

pub const RAM_ONLY_MIN_FIRMWARE: u32 = 412;

pub mod via_id_flags {
    pub const SETTING: u8 = 1 << 0;
    pub const RAM_ONLY: u8 = 1 << 1;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViaIdPlan {
    plan: WritePlan,
    id: u8,
    ram_only: bool,
}

impl ViaIdPlan {
    pub fn new(
        plan: WritePlan,
        mode: WinmonMode,
        firmware: u32,
        ram_only: bool,
    ) -> Result<ViaIdPlan, Refusal> {
        if mode != WinmonMode::Long {
            return Err(Refusal::NeedsLongWinmon);
        }
        let wide = match plan.target {
            Target::Setting(id) => id,
            Target::RamVar(id) => u16::from(id),
        };
        let id = u8::try_from(wide).map_err(|_| Refusal::IdNotAddressable(wide))?;
        if ram_only && firmware % 1000 < RAM_ONLY_MIN_FIRMWARE {
            return Err(Refusal::RamOnlyNeedsFirmware(firmware));
        }
        Ok(ViaIdPlan { plan, id, ram_only })
    }

    pub fn plan(&self) -> &WritePlan {
        &self.plan
    }

    pub fn flags(&self) -> u8 {
        let mut flags = 0;
        if matches!(self.plan.target, Target::Setting(_)) {
            flags |= via_id_flags::SETTING;
        }
        if self.ram_only {
            flags |= via_id_flags::RAM_ONLY;
        }
        flags
    }

    fn frame(&self, tag: Tag) -> Frame {
        let [lo, hi] = self.plan.value.to_le_bytes();
        Frame::mk2(tag.upper(), &[WCommand::WriteViaId as u8, self.flags(), self.id, lo, hi])
    }
}

pub fn write_via_id(unlocked: &Unlocked, plan: &ViaIdPlan, tag: Tag) -> Option<Frame> {
    (unlocked.grant == Grant::Write(plan.plan.target)).then(|| plan.frame(tag))
}

pub fn reset_devices(unlocked: &Unlocked, long_address: u32) -> Option<Frame> {
    (unlocked.grant == Grant::Reset(long_address)).then(|| reset_request(long_address))
}

pub fn send_bol(unlocked: &Unlocked, limits: &BolLimits) -> Option<Frame> {
    if unlocked.grant != Grant::Bol {
        return None;
    }
    bol_request(limits)
}

pub fn send_panel_state(unlocked: &Unlocked, state: &PanelState) -> Option<Frame> {
    if unlocked.grant != Grant::PanelState {
        return None;
    }
    panel_state_request(state)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotReceipt {
    pub path: std::path::PathBuf,
    pub settings: std::collections::BTreeMap<(u8, u16), u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    pub target: Target,
    pub previous: u16,
    pub read_back: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailureCause {
    NoAcknowledge(String),
    Rejected(u8),
    Mismatch,
    ReadBackFailed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Restore {
    NotNeeded,
    Restored,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteFailure {
    pub target: Target,
    pub wanted: u16,
    pub previous: u16,
    pub found: Option<u16>,
    pub cause: FailureCause,
    pub restore: Restore,
}

#[derive(Debug)]
pub enum WriteError {
    Refused(Refusal),
    NotIdentified,
    UnknownFirmware(u32),
    NotRead(Target),
    NoSnapshot,
    SnapshotUnusable(String),
    DeviceNotReady(crate::command::DeviceState),
    WrongTarget,
    Link(crate::client::Error),
    Failed(Box<WriteFailure>),
}

impl From<Refusal> for WriteError {
    fn from(r: Refusal) -> Self {
        WriteError::Refused(r)
    }
}

impl From<crate::client::Error> for WriteError {
    fn from(e: crate::client::Error) -> Self {
        WriteError::Link(e)
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Target::Setting(id) => write!(f, "setting {id}"),
            Target::RamVar(id) => write!(f, "RAM variable {id}"),
        }
    }
}

impl std::fmt::Display for FailureCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FailureCause::NoAcknowledge(e) => write!(f, "the device did not acknowledge ({e})"),
            FailureCause::Rejected(code) => {
                write!(f, "the device rejected the write (0x{code:02X})")
            }
            FailureCause::Mismatch => write!(f, "the value read back differs"),
            FailureCause::ReadBackFailed(e) => write!(f, "the value could not be read back ({e})"),
        }
    }
}

impl std::fmt::Display for WriteFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let found = match self.found {
            Some(found) => format!(", read back {found} after writing {}", self.wanted),
            None => String::new(),
        };
        let restore = match &self.restore {
            Restore::NotNeeded => format!("the device still holds {}", self.previous),
            Restore::Restored => {
                format!("the previous value {} was written back and verified", self.previous)
            }
            Restore::Failed(e) => {
                format!(
                    "restoring the previous value {} failed ({e}), check the device",
                    self.previous
                )
            }
        };
        write!(f, "{} write failed: {}{found}; {restore}", self.target, self.cause)
    }
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::Refused(r) => write!(f, "refused: {r}"),
            WriteError::NotIdentified => write!(f, "refused: the device has not been identified"),
            WriteError::UnknownFirmware(v) => {
                write!(f, "refused: device firmware {v} is not a known VE.Bus family")
            }
            WriteError::NotRead(t) => write!(f, "refused: {t} has not been read in this session"),
            WriteError::NoSnapshot => {
                write!(f, "refused: no snapshot of the current settings has been saved")
            }
            WriteError::SnapshotUnusable(why) => write!(f, "refused: snapshot unusable, {why}"),
            WriteError::DeviceNotReady(s) => {
                write!(f, "refused: the device is in state {}", s.describe())
            }
            WriteError::WrongTarget => write!(f, "refused: plan and command do not match"),
            WriteError::Link(e) => write!(f, "{e}"),
            WriteError::Failed(failure) => write!(f, "{failure}"),
        }
    }
}

impl std::error::Error for WriteError {}

pub const KNOWN_FIRMWARE_FAMILIES: [u32; 4] = [19, 20, 26, 27];

pub fn firmware_known(version: u32) -> bool {
    KNOWN_FIRMWARE_FAMILIES.contains(&(version / 100_000))
}

pub fn state_allows_write(state: crate::command::DeviceState) -> bool {
    matches!(state.state, 2 | 4..=9)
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
    fn a_token_for_one_command_encodes_no_other() {
        use crate::special::{BolLimits, CurrentLimit, PanelState, SwitchState};
        let info = SettingInfo {
            sc: -100,
            offset: 0,
            default: 2880,
            minimum: 1900,
            maximum: 3200,
            access_level: None,
        };
        let plan = WritePlan::setting(table(), 2, 2840, 2880, Some(&info)).unwrap();
        let via = ViaIdPlan::new(plan.clone(), WinmonMode::Long, 2_629_459, false).unwrap();
        let limits = BolLimits { charge_voltage: Some(5600), ..Default::default() };
        let panel = PanelState {
            switch: SwitchState::On,
            limit: CurrentLimit::Pot { value: 0xC0, scale: 0x10 },
            flags: 1,
        };
        let grants = [
            Grant::Write(Target::Setting(2)),
            Grant::Write(Target::Setting(3)),
            Grant::Reset(0),
            Grant::Reset(7),
            Grant::Bol,
            Grant::PanelState,
        ];
        for grant in grants {
            let token = Unlocked::for_session(&SessionProof::issue(0, grant));
            let write = grant == Grant::Write(Target::Setting(2));
            assert_eq!(write_setting(&token, &plan).is_some(), write, "{grant:?}");
            assert_eq!(write_via_id(&token, &via, Tag::X).is_some(), write, "{grant:?}");
            assert_eq!(reset_devices(&token, 0).is_some(), grant == Grant::Reset(0), "{grant:?}");
            assert_eq!(send_bol(&token, &limits).is_some(), grant == Grant::Bol, "{grant:?}");
            assert_eq!(
                send_panel_state(&token, &panel).is_some(),
                grant == Grant::PanelState,
                "{grant:?}"
            );
        }
    }

    #[test]
    fn via_id_bytes_follow_7_3_11() {
        let info = SettingInfo {
            sc: -100,
            offset: 0,
            default: 2880,
            minimum: 1900,
            maximum: 3200,
            access_level: None,
        };
        let plan = WritePlan::setting(table(), 2, 2840, 2880, Some(&info)).unwrap();
        let via = ViaIdPlan::new(plan, WinmonMode::Long, 2_629_459, true).unwrap();
        assert_eq!(
            via.frame(Tag::X).encode().unwrap(),
            vec![0x07, 0xFF, b'X', 0x37, 0x03, 0x02, 0x18, 0x0B, 0x43]
        );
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
