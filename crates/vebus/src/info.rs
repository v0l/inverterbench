use crate::scale::RamScales;

pub const PHASE_L4: u8 = 0x05;
pub const PHASE_L3: u8 = 0x06;
pub const PHASE_L2: u8 = 0x07;
pub const PHASE_L1_FIRST: u8 = 0x08;
pub const PHASE_L1_LAST: u8 = 0x0B;
pub const PHASE_DC: u8 = 0x0C;

pub const RAM_UMAINS_RMS: u8 = 0;
pub const RAM_IMAINS_RMS: u8 = 1;
pub const RAM_UINVERTER_RMS: u8 = 2;
pub const RAM_IINVERTER_RMS: u8 = 3;
pub const RAM_UBAT: u8 = 4;
pub const RAM_IBAT: u8 = 5;
pub const RAM_INVERTER_PERIOD: u8 = 7;
pub const RAM_MAINS_PERIOD: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DcInfo {
    pub voltage: u16,
    pub inverter_current: u32,
    pub charger_current: u32,
    pub inverter_period: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcInfo {
    pub backfeed_factor: u8,
    pub inverter_factor: u8,
    pub state: u8,
    pub phase_info: u8,
    pub mains_voltage: u16,
    pub mains_current: u16,
    pub inverter_voltage: u16,
    pub inverter_current: u16,
    pub mains_period: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InfoFrame {
    Dc(DcInfo),
    Ac(AcInfo),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    L1 { phases: u8 },
    L2,
    L3,
    L4,
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn u24_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], 0])
}

pub const INFO_DATA_LEN: usize = 14;

impl InfoFrame {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < INFO_DATA_LEN {
            return None;
        }
        match data[4] {
            PHASE_DC => Some(InfoFrame::Dc(DcInfo {
                voltage: u16_at(data, 5),
                inverter_current: u24_at(data, 7),
                charger_current: u24_at(data, 10),
                inverter_period: data[13],
            })),
            PHASE_L4..=PHASE_L1_LAST => Some(InfoFrame::Ac(AcInfo {
                backfeed_factor: data[0],
                inverter_factor: data[1],
                state: data[3],
                phase_info: data[4],
                mains_voltage: u16_at(data, 5),
                mains_current: u16_at(data, 7),
                inverter_voltage: u16_at(data, 9),
                inverter_current: u16_at(data, 11),
                mains_period: data[13],
            })),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DcReading {
    pub voltage: f64,
    pub current: f64,
    pub inverter_frequency: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AcReading {
    pub phase: Phase,
    pub mains_voltage: f64,
    pub mains_current: f64,
    pub inverter_voltage: f64,
    pub inverter_current: f64,
    pub mains_frequency: Option<f64>,
}

fn frequency(period: f64) -> Option<f64> {
    (period > 0.0).then(|| 10.0 / period)
}

impl DcInfo {
    pub fn reading(&self, scales: &RamScales) -> Option<DcReading> {
        let ubat = scales.get(RAM_UBAT)?;
        let ibat = scales.get(RAM_IBAT)?;
        let period = scales.get(RAM_INVERTER_PERIOD)?;
        Some(DcReading {
            voltage: ubat.number(self.voltage)?,
            current: ibat.value_wide(self.charger_current) - ibat.value_wide(self.inverter_current),
            inverter_frequency: frequency(period.number(u16::from(self.inverter_period))?),
        })
    }
}

impl AcInfo {
    pub fn phase(&self) -> Phase {
        match self.phase_info {
            PHASE_L4 => Phase::L4,
            PHASE_L3 => Phase::L3,
            PHASE_L2 => Phase::L2,
            n => Phase::L1 { phases: n - PHASE_L1_FIRST + 1 },
        }
    }

    pub fn reading(&self, scales: &RamScales) -> Option<AcReading> {
        let num = |id: u8, raw: u16| scales.get(id).and_then(|s| s.number(raw));
        Some(AcReading {
            phase: self.phase(),
            mains_voltage: num(RAM_UMAINS_RMS, self.mains_voltage)?,
            mains_current: num(RAM_IMAINS_RMS, self.mains_current)?
                * f64::from(self.backfeed_factor),
            inverter_voltage: num(RAM_UINVERTER_RMS, self.inverter_voltage)?,
            inverter_current: num(RAM_IINVERTER_RMS, self.inverter_current)?
                * f64::from(self.inverter_factor),
            mains_frequency: frequency(num(RAM_MAINS_PERIOD, u16::from(self.mains_period))?),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MasterMultiLed {
    pub ac_input_config: u8,
    pub minimum_input_current: u16,
    pub maximum_input_current: u16,
    pub actual_input_current: u16,
    pub switch_register: Option<u8>,
}

pub const MASTER_MULTI_LED_MIN_LEN: usize = 11;

impl MasterMultiLed {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < MASTER_MULTI_LED_MIN_LEN {
            return None;
        }
        Some(MasterMultiLed {
            ac_input_config: data[4],
            minimum_input_current: u16_at(data, 5),
            maximum_input_current: u16_at(data, 7),
            actual_input_current: u16_at(data, 9),
            switch_register: data.get(11).copied(),
        })
    }

    pub fn last_active_input(&self) -> u8 {
        self.ac_input_config & 0x03
    }

    pub fn panel_overrides_input_current(&self) -> bool {
        self.ac_input_config & 0x04 != 0
    }

    pub fn dmc_dedicated(&self) -> bool {
        self.ac_input_config & 0x08 != 0
    }

    pub fn ac_inputs(&self) -> u8 {
        (self.ac_input_config >> 4) & 0x07
    }

    pub fn remote_panel_detected(&self) -> bool {
        self.ac_input_config & 0x80 != 0
    }

    pub fn amps(deci_amps: u16) -> f64 {
        f64::from(deci_amps) / 10.0
    }
}
