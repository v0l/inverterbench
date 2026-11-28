use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

const TABLE_TOML: &str = include_str!("../data/vedirect.toml");
const PRODUCTS_TOML: &str = include_str!("../data/products.toml");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductKind {
    Mppt,
    Bmv,
    Inverter,
    Charger,
    Dcdc,
}

impl ProductKind {
    pub fn name(self) -> &'static str {
        match self {
            ProductKind::Mppt => "solar charger",
            ProductKind::Bmv => "battery monitor",
            ProductKind::Inverter => "inverter",
            ProductKind::Charger => "charger",
            ProductKind::Dcdc => "DC/DC converter",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Product {
    pub id: u16,
    pub name: String,
    pub kind: ProductKind,
    #[serde(default)]
    pub phased_out: bool,
}

#[derive(Deserialize)]
struct Products {
    product: Vec<Product>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    #[default]
    Number,
    Identity,
    OnOff,
    Bits,
    Choice,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct FieldDef {
    pub label: String,
    pub name: String,
    #[serde(default)]
    pub kind: FieldKind,
    #[serde(default)]
    pub unit: String,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub decimals: Option<usize>,
    pub products: Vec<ProductKind>,
    #[serde(default)]
    pub primary: Vec<ProductKind>,
    #[serde(default)]
    pub state: bool,
    #[serde(default)]
    pub alarm: bool,
    #[serde(default)]
    pub choices: BTreeMap<String, String>,
}

fn one() -> f64 {
    1.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegisterType {
    Un8,
    Sn8,
    Un16,
    Sn16,
    Un24,
    Un32,
    Sn32,
    String,
}

impl RegisterType {
    pub fn width(self) -> Option<usize> {
        match self {
            RegisterType::Un8 | RegisterType::Sn8 => Some(1),
            RegisterType::Un16 | RegisterType::Sn16 => Some(2),
            RegisterType::Un24 => Some(3),
            RegisterType::Un32 | RegisterType::Sn32 => Some(4),
            RegisterType::String => None,
        }
    }

    pub fn signed(self) -> bool {
        matches!(self, RegisterType::Sn8 | RegisterType::Sn16 | RegisterType::Sn32)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    Setting,
    Data,
    Info,
    Identity,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegisterFormat {
    #[default]
    Number,
    Hex,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RegisterDef {
    pub id: u16,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: RegisterType,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub unit: String,
    pub group: String,
    #[serde(default)]
    pub role: Role,
    #[serde(default)]
    pub writable: bool,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub state: bool,
    #[serde(default)]
    pub format: RegisterFormat,
    #[serde(default)]
    pub minimum: Option<f64>,
    #[serde(default)]
    pub maximum: Option<f64>,
    #[serde(default)]
    pub default: Option<f64>,
    #[serde(default)]
    pub choices: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GroupDef {
    pub key: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RegisterSet {
    #[serde(rename = "group")]
    pub groups: Vec<GroupDef>,
    #[serde(rename = "register")]
    pub registers: Vec<RegisterDef>,
}

impl RegisterSet {
    pub fn register(&self, id: u16) -> Option<&RegisterDef> {
        self.registers.iter().find(|r| r.id == id)
    }

    pub fn group(&self, key: &str) -> Option<(usize, &GroupDef)> {
        self.groups.iter().enumerate().find(|(_, g)| g.key == key)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Table {
    pub source_text: String,
    pub source_mppt: String,
    pub source_bmv: String,
    #[serde(rename = "field")]
    pub fields: Vec<FieldDef>,
    pub mppt: RegisterSet,
    pub bmv: RegisterSet,
    #[serde(skip)]
    pub products: Vec<Product>,
}

pub fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| Table::parse(TABLE_TOML, PRODUCTS_TOML).expect("bundled data is valid"))
}

impl Table {
    pub fn parse(table: &str, products: &str) -> Result<Table, toml::de::Error> {
        let mut t: Table = toml::from_str(table)?;
        t.products = toml::from_str::<Products>(products)?.product;
        Ok(t)
    }

    pub fn product(&self, id: u16) -> Option<&Product> {
        self.products.iter().find(|p| p.id == id)
    }

    pub fn field(&self, label: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|f| f.label == label)
    }

    pub fn fields_for(&self, kind: ProductKind) -> impl Iterator<Item = &FieldDef> {
        self.fields.iter().filter(move |f| f.products.contains(&kind))
    }

    pub fn registers(&self, kind: ProductKind) -> Option<&RegisterSet> {
        match kind {
            ProductKind::Mppt => Some(&self.mppt),
            ProductKind::Bmv => Some(&self.bmv),
            _ => None,
        }
    }
}

pub fn parse_pid(text: &str) -> Option<u16> {
    let t = text.trim();
    let hex = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u16::from_str_radix(hex, 16).ok()
}

impl FieldDef {
    pub fn decimals(&self) -> usize {
        self.decimals
            .unwrap_or_else(|| device::setting::decimals(device::setting::scale_of(self.scale)))
    }

    pub fn is_primary(&self, kind: ProductKind) -> bool {
        self.primary.contains(&kind)
    }

    pub fn show(&self, value: &str) -> String {
        let value = value.trim();
        match self.kind {
            FieldKind::Identity => value.to_string(),
            FieldKind::OnOff => value.to_lowercase(),
            FieldKind::Choice => match self.choices.get(value) {
                Some(c) => c.clone(),
                None => format!("unknown ({value})"),
            },
            FieldKind::Bits => {
                let Ok(bits) = parse_number(value).map(|n| n as u64) else {
                    return value.to_string();
                };
                if bits == 0 {
                    return "none".to_string();
                }
                let mut names: Vec<String> = Vec::new();
                for i in 0..32 {
                    let bit = 1u64 << i;
                    if bits & bit != 0 {
                        names.push(
                            self.choices
                                .get(&bit.to_string())
                                .cloned()
                                .unwrap_or(format!("bit {i}")),
                        );
                    }
                }
                names.join(", ")
            }
            FieldKind::Number => {
                if let Some(c) = self.choices.get(value) {
                    return c.clone();
                }
                match parse_number(value) {
                    Ok(n) => {
                        let text = format!("{:.*}", self.decimals(), n * self.scale);
                        if self.unit.is_empty() { text } else { format!("{text} {}", self.unit) }
                    }
                    Err(_) if value.starts_with("---") => "not available".to_string(),
                    Err(_) => value.to_string(),
                }
            }
        }
    }
}

fn parse_number(text: &str) -> Result<f64, std::num::ParseFloatError> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))
        && let Ok(n) = u64::from_str_radix(hex, 16)
    {
        return Ok(n as f64);
    }
    text.parse::<f64>()
}

#[derive(Clone, Debug, PartialEq)]
pub enum RegisterValue {
    Int(i64),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    TooShort { want: usize, got: usize },
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::TooShort { want, got } => {
                write!(f, "the register needs {want} bytes, the reply has {got}")
            }
        }
    }
}

impl RegisterDef {
    pub fn decode(&self, bytes: &[u8]) -> Result<RegisterValue, DecodeError> {
        let Some(width) = self.kind.width() else {
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            return Ok(RegisterValue::Text(String::from_utf8_lossy(&bytes[..end]).into_owned()));
        };
        if bytes.len() < width {
            return Err(DecodeError::TooShort { want: width, got: bytes.len() });
        }
        let mut buf = [0u8; 8];
        buf[..width].copy_from_slice(&bytes[..width]);
        let unsigned = u64::from_le_bytes(buf);
        let value = if self.kind.signed() {
            let shift = 64 - 8 * width as u32;
            ((unsigned << shift) as i64) >> shift
        } else {
            unsigned as i64
        };
        Ok(RegisterValue::Int(value))
    }

    pub fn encode(&self, raw: i64) -> Option<Vec<u8>> {
        let width = self.kind.width()?;
        Some(raw.to_le_bytes()[..width].to_vec())
    }

    pub fn raw_of(&self, value: f64) -> i64 {
        (value / self.scale).round() as i64
    }

    pub fn value(&self, raw: i64) -> f64 {
        raw as f64 * self.scale
    }

    pub fn choice(&self, raw: i64) -> Option<&str> {
        self.choices.get(&raw.to_string()).map(String::as_str)
    }

    pub fn show(&self, raw: i64) -> String {
        if let Some(c) = self.choice(raw) {
            return c.to_string();
        }
        if self.format == RegisterFormat::Hex {
            let width = self.kind.width().unwrap_or(2) * 2;
            return format!("0x{raw:0width$X}");
        }
        let scale = device::setting::scale_of(self.scale);
        let text = format!("{:.*}", device::setting::decimals(scale), self.value(raw));
        if self.unit.is_empty() { text } else { format!("{text} {}", self.unit) }
    }
}
