pub const BAUD_RATE: u32 = 19_200;
pub const CHECKSUM_LABEL: &str = "Checksum";
pub const MAX_LABEL: usize = 32;
pub const MAX_VALUE: usize = 64;
pub const MAX_FIELDS: usize = 64;
pub const MAX_HEX: usize = 512;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Block {
    pub fields: Vec<(String, String)>,
}

impl Block {
    pub fn get(&self, label: &str) -> Option<&str> {
        self.fields.iter().find(|(l, _)| l == label).map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Block(Block),
    BadChecksum,
    Hex(String),
}

pub fn block_checksum(bytes: &[u8]) -> u8 {
    0u8.wrapping_sub(bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b)))
}

pub fn encode_block(fields: &[(String, String)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (label, value) in fields {
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(label.as_bytes());
        out.push(b'\t');
        out.extend_from_slice(value.as_bytes());
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(CHECKSUM_LABEL.as_bytes());
    out.push(b'\t');
    out.push(block_checksum(&out));
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Label,
    Value,
    ChecksumByte,
}

#[derive(Debug)]
pub struct TextDecoder {
    state: State,
    sum: u8,
    label: Vec<u8>,
    value: Vec<u8>,
    fields: Vec<(String, String)>,
    broken: bool,
    synced: bool,
    hex: Option<Vec<u8>>,
    out: Vec<Item>,
}

impl Default for TextDecoder {
    fn default() -> Self {
        TextDecoder::new()
    }
}

impl TextDecoder {
    pub fn new() -> TextDecoder {
        TextDecoder {
            state: State::Label,
            sum: 0,
            label: Vec::new(),
            value: Vec::new(),
            fields: Vec::new(),
            broken: false,
            synced: false,
            hex: None,
            out: Vec::new(),
        }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.byte(b);
        }
    }

    pub fn drain(&mut self) -> Vec<Item> {
        std::mem::take(&mut self.out)
    }

    fn byte(&mut self, b: u8) {
        if let Some(hex) = &mut self.hex {
            match b {
                b'\n' => {
                    let text = String::from_utf8_lossy(hex).into_owned();
                    self.hex = None;
                    self.out.push(Item::Hex(text.trim_end_matches('\r').to_string()));
                }
                _ if hex.len() >= MAX_HEX => self.hex = None,
                _ => hex.push(b),
            }
            return;
        }
        if b == b':' && self.state != State::ChecksumByte {
            self.hex = Some(vec![b]);
            return;
        }
        self.sum = self.sum.wrapping_add(b);
        match self.state {
            State::ChecksumByte => self.finish_block(),
            State::Label => match b {
                b'\r' => {}
                b'\n' => self.label.clear(),
                b'\t' if self.label == CHECKSUM_LABEL.as_bytes() => {
                    self.state = State::ChecksumByte
                }
                b'\t' => {
                    self.state = State::Value;
                    self.value.clear();
                }
                _ if self.label.len() >= MAX_LABEL => self.broken = true,
                _ => self.label.push(b),
            },
            State::Value => match b {
                b'\r' => {}
                b'\n' => {
                    self.end_field();
                    self.state = State::Label;
                }
                _ if self.value.len() >= MAX_VALUE => self.broken = true,
                _ => self.value.push(b),
            },
        }
    }

    fn end_field(&mut self) {
        if self.fields.len() >= MAX_FIELDS {
            self.broken = true;
        } else {
            self.fields.push((
                String::from_utf8_lossy(&self.label).into_owned(),
                String::from_utf8_lossy(&self.value).into_owned(),
            ));
        }
        self.label.clear();
        self.value.clear();
    }

    fn finish_block(&mut self) {
        let fields = std::mem::take(&mut self.fields);
        let good = self.sum == 0 && !self.broken;
        if good {
            self.out.push(Item::Block(Block { fields }));
        } else if self.synced {
            self.out.push(Item::BadChecksum);
        }
        self.synced = true;
        self.sum = 0;
        self.broken = false;
        self.label.clear();
        self.value.clear();
        self.state = State::Label;
    }
}
