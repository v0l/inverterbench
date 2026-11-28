use crate::hex::{Firmware, HexError, HexFrame, RegisterFlags, RegisterReply, command, response};
use crate::table::{ProductKind, RegisterSet, RegisterValue, table};
use crate::text::encode_block;
use device::Link;
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::time::{Duration, Instant};

pub const TEXT_PERIOD: Duration = Duration::from_secs(1);
pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(500);
pub const MPPT_ASYNC_EXAMPLE: &str = ":A0102000543";

#[derive(Clone, Debug, PartialEq)]
pub struct SimDevice {
    pub kind: ProductKind,
    pub product_id: u16,
    pub firmware: Firmware,
    pub text: Vec<(String, String)>,
    pub registers: BTreeMap<u16, RegisterValue>,
    pub ranges: BTreeMap<u16, (i64, i64)>,
    pub async_once: Option<String>,
}

fn fields(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(l, v)| (l.to_string(), v.to_string())).collect()
}

fn ints(pairs: &[(u16, i64)]) -> BTreeMap<u16, RegisterValue> {
    pairs.iter().map(|(id, v)| (*id, RegisterValue::Int(*v))).collect()
}

impl SimDevice {
    pub fn mppt() -> SimDevice {
        let text = fields(&[
            ("PID", "0xA053"),
            ("FW", "116"),
            ("SER#", "HQ1328Y6TF6"),
            ("V", "13800"),
            ("I", "2500"),
            ("VPV", "18240"),
            ("PPV", "36"),
            ("CS", "5"),
            ("MPPT", "2"),
            ("OR", "0x00000000"),
            ("ERR", "0"),
            ("LOAD", "ON"),
            ("IL", "300"),
            ("H19", "1234"),
            ("H20", "23"),
            ("H21", "41"),
            ("H22", "45"),
            ("H23", "52"),
            ("HSDS", "17"),
        ]);
        let mut registers = ints(&[
            (0x0104, 0),
            (0x0140, 0b0000_0000_0000_0000_0001_0000_1110_0101),
            (0x0200, 1),
            (0x0201, 5),
            (0x0202, 0x0000_0002),
            (0xEDFE, 1),
            (0xEDFD, 0),
            (0xEDFC, 1000),
            (0xEDFB, 600),
            (0xEDF7, 1440),
            (0xEDF6, 1380),
            (0xEDF4, 1620),
            (0xEDF2, -1620),
            (0xEDF1, 255),
            (0xEDF0, 0x0096),
            (0xEDEF, 12),
            (0xEDEA, 0),
            (0xEDEC, 0xFFFF),
            (0xEDDF, 150),
            (0xEDDD, 1234),
            (0xEDDC, 1234),
            (0xEDDB, 2850),
            (0xEDDA, 0),
            (0xEDD7, 25),
            (0xEDD5, 1380),
            (0xEDD3, 23),
            (0xEDD2, 41),
            (0xEDD1, 45),
            (0xEDD0, 52),
            (0xEDCE, 0x1812),
            (0xEDBC, 3600),
            (0xEDBB, 1824),
            (0xEDB8, 7500),
            (0xEDAD, 3),
            (0xEDAC, 0),
            (0xEDAB, 1),
            (0xEDA8, 1),
            (0xED9D, 1310),
            (0xED9C, 1110),
            (0xED9E, 0),
            (0xED98, 1),
        ]);
        registers.insert(0x010A, RegisterValue::Text("HQ1328Y6TF6".into()));
        registers.insert(0x010B, RegisterValue::Text("SmartSolar MPPT 75/15".into()));
        let ranges = [(0xEDF0, (0, 150)), (0xEDF7, (800, 1740)), (0xEDF6, (800, 1740))]
            .into_iter()
            .collect();
        SimDevice {
            kind: ProductKind::Mppt,
            product_id: 0xA053,
            firmware: Firmware(0x4116),
            text,
            registers,
            ranges,
            async_once: Some(MPPT_ASYNC_EXAMPLE.into()),
        }
    }

    pub fn bmv() -> SimDevice {
        let text = fields(&[
            ("PID", "0xA381"),
            ("V", "26201"),
            ("I", "0"),
            ("P", "0"),
            ("CE", "0"),
            ("SOC", "1000"),
            ("TTG", "-1"),
            ("Alarm", "OFF"),
            ("Relay", "OFF"),
            ("AR", "0"),
            ("BMV", "712 Smart"),
            ("FW", "0401"),
            ("MON", "0"),
        ]);
        let mut registers = ints(&[
            (0x0101, 0x01),
            (0x0120, 86_400),
            (0xED8D, 2620),
            (0xED8F, 0),
            (0xED8C, 0),
            (0xED8E, 0),
            (0xEEFF, 0),
            (0x0FFF, 10000),
            (0x0FFE, 0xFFFF),
            (0xEEB6, 1),
            (0x0300, -1234),
            (0x0303, 12),
            (0x1000, 200),
            (0x1001, 132),
            (0x1002, 40),
            (0x1003, 3),
            (0x1004, 90),
            (0x1005, 125),
            (0x1006, 10),
            (0x1007, 3),
            (0x1008, 500),
            (0x1009, 900),
            (0x1034, 0),
            (0xEEFC, 1),
            (0x0320, 0),
            (0x0321, 0),
            (0x0322, 0),
            (0x0323, 0),
            (0x0328, 0),
            (0x0329, 0),
            (0x034F, 0),
            (0x034D, 0),
            (0x034E, 0),
            (0x100A, 0),
            (0x100B, 0),
            (0x0350, 0),
            (0x0351, 0),
            (0x0352, 0),
            (0x0353, 0),
            (0xEEFE, 5),
            (0x0400, 0),
            (0xEEF5, 3),
            (0xEEE0, 1),
            (0xEEE3, 1),
            (0xEEE4, 1),
            (0xEEE5, 1),
            (0xEEE6, 1),
            (0xEEE8, 1),
            (0xEEF9, 0x0401),
            (0xEEF6, 0),
            (0xEEFB, 500),
            (0xEEFA, 50),
            (0xEEF8, 0),
            (0x0FFD, 1),
            (0x0090, 1),
            (0xEEB8, 0),
        ]);
        registers.insert(0x010A, RegisterValue::Text("HQ2011ABCDE".into()));
        registers.insert(0x010B, RegisterValue::Text("BMV-712 Smart".into()));
        let ranges = table()
            .bmv
            .registers
            .iter()
            .filter(|r| r.writable)
            .filter_map(|r| Some((r.id, (r.raw_of(r.minimum?), r.raw_of(r.maximum?)))))
            .collect();
        SimDevice {
            kind: ProductKind::Bmv,
            product_id: 0xA381,
            firmware: Firmware(0x4401),
            text,
            registers,
            ranges,
            async_once: None,
        }
    }

    fn set(&self) -> Option<&'static RegisterSet> {
        table().registers(self.kind)
    }

    fn encode(&self, id: u16) -> Option<Vec<u8>> {
        let def = self.set()?.register(id)?;
        match self.registers.get(&id)? {
            RegisterValue::Int(v) => def.encode(*v),
            RegisterValue::Text(t) => Some(t.as_bytes().to_vec()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Clock {
    Real { next: Instant },
    Stopped,
}

pub struct SimVeDirect {
    pub device: SimDevice,
    period: Duration,
    clock: Clock,
    line: Vec<u8>,
    output: VecDeque<u8>,
    chunk: usize,
    timeout: Duration,
    requests: Vec<String>,
    sets: Vec<(u16, Vec<u8>)>,
    hex_seen: bool,
    blocks_sent: usize,
}

impl SimVeDirect {
    pub fn new(device: SimDevice) -> SimVeDirect {
        SimVeDirect {
            device,
            period: TEXT_PERIOD,
            clock: Clock::Real { next: Instant::now() },
            line: Vec::new(),
            output: VecDeque::new(),
            chunk: usize::MAX,
            timeout: DEFAULT_TIMEOUT,
            requests: Vec::new(),
            sets: Vec::new(),
            hex_seen: false,
            blocks_sent: 0,
        }
    }

    pub fn mppt() -> SimVeDirect {
        Self::new(SimDevice::mppt())
    }

    pub fn bmv() -> SimVeDirect {
        Self::new(SimDevice::bmv())
    }

    pub fn with_period(mut self, period: Duration) -> Self {
        self.period = period;
        self
    }

    pub fn without_text(mut self) -> Self {
        self.clock = Clock::Stopped;
        self
    }

    pub fn with_chunk(mut self, chunk: usize) -> Self {
        self.chunk = chunk.max(1);
        self
    }

    pub fn inject(&mut self, bytes: &[u8]) {
        self.output.extend(bytes);
    }

    pub fn send_text_now(&mut self) {
        let block = encode_block(&self.device.text);
        self.output.extend(block);
        self.blocks_sent += 1;
    }

    pub fn requests(&self) -> &[String] {
        &self.requests
    }

    pub fn sets(&self) -> &[(u16, Vec<u8>)] {
        &self.sets
    }

    pub fn blocks_sent(&self) -> usize {
        self.blocks_sent
    }

    fn tick(&mut self) {
        let Clock::Real { next } = self.clock else {
            return;
        };
        let now = Instant::now();
        if now < next {
            return;
        }
        self.send_text_now();
        let mut following = next + self.period;
        if following <= now {
            following = now + self.period;
        }
        self.clock = Clock::Real { next: following };
    }

    fn reply(&mut self, frame: HexFrame) {
        self.output.extend(frame.encode().into_bytes());
    }

    fn handle_line(&mut self, line: &str) {
        let line = line.trim_end_matches('\r');
        if !line.starts_with(':') {
            return;
        }
        self.requests.push(line.to_string());
        match HexFrame::parse(line) {
            Ok(frame) => self.handle(frame),
            Err(HexError::NoColon) => {}
            Err(_) => {
                self.reply(HexFrame::new(response::ERROR, &crate::hex::FRAME_ERROR.to_le_bytes()))
            }
        }
        if !self.hex_seen {
            self.hex_seen = true;
            if let Some(text) = self.device.async_once.take() {
                self.output.extend(format!("{text}\n").into_bytes());
            }
        }
    }

    fn register_reply(&self, id: u16) -> RegisterReply {
        match self.device.encode(id) {
            Some(value) => RegisterReply { id, flags: RegisterFlags(0), value },
            None => RegisterReply {
                id,
                flags: RegisterFlags(RegisterFlags::UNKNOWN_ID),
                value: Vec::new(),
            },
        }
    }

    fn handle_set(&mut self, id: u16, value: &[u8]) -> RegisterReply {
        self.sets.push((id, value.to_vec()));
        let Some(def) = self.device.set().and_then(|s| s.register(id)) else {
            return RegisterReply {
                id,
                flags: RegisterFlags(RegisterFlags::UNKNOWN_ID),
                value: Vec::new(),
            };
        };
        if !self.device.registers.contains_key(&id) {
            return RegisterReply {
                id,
                flags: RegisterFlags(RegisterFlags::UNKNOWN_ID),
                value: Vec::new(),
            };
        }
        let current = self.register_reply(id);
        if !def.writable {
            return RegisterReply { flags: RegisterFlags(RegisterFlags::NOT_SUPPORTED), ..current };
        }
        let Ok(RegisterValue::Int(raw)) = def.decode(value) else {
            return RegisterReply {
                flags: RegisterFlags(RegisterFlags::PARAMETER_ERROR),
                ..current
            };
        };
        if let Some((lo, hi)) = self.device.ranges.get(&id).copied()
            && !(lo..=hi).contains(&raw)
        {
            let nearest = raw.clamp(lo, hi);
            return RegisterReply {
                id,
                flags: RegisterFlags(RegisterFlags::PARAMETER_ERROR),
                value: def.encode(nearest).unwrap_or_default(),
            };
        }
        self.device.registers.insert(id, RegisterValue::Int(raw));
        self.register_reply(id)
    }

    fn handle(&mut self, frame: HexFrame) {
        let data = frame.data.clone();
        match frame.command {
            command::PING => {
                self.reply(HexFrame::new(response::PING, &self.device.firmware.0.to_le_bytes()))
            }
            command::APP_VERSION => {
                self.reply(HexFrame::new(response::DONE, &self.device.firmware.0.to_le_bytes()))
            }
            command::PRODUCT_ID => {
                self.reply(HexFrame::new(response::DONE, &self.device.product_id.to_le_bytes()))
            }
            command::RESTART => {}
            command::ENTER_BOOT => self.reply(HexFrame::new(response::ERROR, &[0, 0])),
            command::GET if data.len() >= 2 => {
                let id = u16::from_le_bytes([data[0], data[1]]);
                let r = self.register_reply(id);
                self.reply(r.frame(response::GET));
            }
            command::SET if data.len() >= 3 => {
                let id = u16::from_le_bytes([data[0], data[1]]);
                let r = self.handle_set(id, &data[3..]);
                self.reply(r.frame(response::SET));
            }
            other => self.reply(HexFrame::new(response::UNKNOWN, &[other, 0])),
        }
    }
}

impl Link for SimVeDirect {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.tick();
        let n = buf.len().min(self.output.len()).min(self.chunk);
        for (slot, byte) in buf.iter_mut().zip(self.output.drain(..n)) {
            *slot = byte;
        }
        Ok(n)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        for &b in bytes {
            if b == b'\n' {
                let line = String::from_utf8_lossy(&std::mem::take(&mut self.line)).into_owned();
                self.handle_line(&line);
            } else {
                self.line.push(b);
            }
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
