pub const RAM_BIT_OFFSET: i16 = i16::MIN;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RamScales(pub std::collections::BTreeMap<u8, RamVarInfo>);

impl RamScales {
    pub fn insert(&mut self, id: u8, info: RamVarInfo) {
        self.0.insert(id, info);
    }

    pub fn get(&self, id: u8) -> Option<&RamVarInfo> {
        self.0.get(&id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RamFormat {
    Number { scale: f64, offset: i16, signed: bool },
    Bit(u8),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RamVarInfo {
    pub sc: i16,
    pub offset: i16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RamValue {
    Number(f64),
    Bit(bool),
}

impl RamVarInfo {
    pub fn new(sc: i16, offset: i16) -> Option<Self> {
        (sc != 0).then_some(RamVarInfo { sc, offset })
    }

    pub fn from_raw(sc: u16, offset: u16) -> Option<Self> {
        Self::new(sc as i16, offset as i16)
    }

    pub fn format(&self) -> RamFormat {
        if self.offset == RAM_BIT_OFFSET {
            return RamFormat::Bit((self.sc.unsigned_abs().saturating_sub(1)) as u8);
        }
        let magnitude = f64::from(self.sc.unsigned_abs());
        let scale = if magnitude >= f64::from(0x4000u16) {
            1.0 / (f64::from(0x8000u32) - magnitude)
        } else {
            magnitude
        };
        RamFormat::Number { scale, offset: self.offset, signed: self.sc < 0 }
    }

    pub fn is_signed(&self) -> bool {
        self.sc < 0
    }

    pub fn scale(&self) -> Option<f64> {
        match self.format() {
            RamFormat::Number { scale, .. } => Some(scale),
            RamFormat::Bit(_) => None,
        }
    }

    pub fn value(&self, raw: u16) -> RamValue {
        match self.format() {
            RamFormat::Bit(bit) => RamValue::Bit(bit < 16 && raw & (1 << bit) != 0),
            RamFormat::Number { scale, offset, signed } => {
                let x = if signed { f64::from(raw as i16) } else { f64::from(raw) };
                RamValue::Number(scale * (x + f64::from(offset)))
            }
        }
    }

    pub fn value_wide(&self, raw: u32) -> f64 {
        match self.format() {
            RamFormat::Number { scale, offset, .. } => scale * (f64::from(raw) + f64::from(offset)),
            RamFormat::Bit(bit) => f64::from(u8::from(bit < 32 && raw & (1 << bit) != 0)),
        }
    }

    pub fn number(&self, raw: u16) -> Option<f64> {
        match self.value(raw) {
            RamValue::Number(n) => Some(n),
            RamValue::Bit(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingInfo {
    pub sc: i16,
    pub offset: i16,
    pub default: u16,
    pub minimum: u16,
    pub maximum: u16,
    pub access_level: Option<u8>,
}

impl SettingInfo {
    pub fn scale(&self) -> f64 {
        if self.sc > 0 { f64::from(self.sc) } else { 1.0 / -f64::from(self.sc) }
    }

    pub fn display(&self, raw: u16) -> f64 {
        self.scale() * (f64::from(raw) + f64::from(self.offset))
    }

    pub fn contains(&self, raw: u16) -> bool {
        (self.minimum..=self.maximum).contains(&raw)
    }

    pub fn supported_flag_mask(&self) -> u16 {
        self.maximum
    }

    pub fn decimals(&self) -> usize {
        let scale = self.scale();
        if scale >= 1.0 { 0 } else { (-scale.log10()).ceil().max(0.0) as usize }
    }
}
