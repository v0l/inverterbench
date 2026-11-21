pub const BAUD_RATE: u32 = 2400;
pub const MK3_BAUD_RATE: u32 = BAUD_RATE;
pub const MK2_MARKER: u8 = 0xFF;
pub const LED_APPENDED: u8 = 0x80;
pub const MAX_BODY_LEN: usize = 0x7F;

const VEBUS_FRAME_TYPES: [u8; 4] = [0x20, 0x3C, 0x40, 0x41];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub body: Vec<u8>,
    pub led: Option<[u8; 2]>,
}

pub fn checksum(bytes: &[u8]) -> u8 {
    0u8.wrapping_sub(bytes.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)))
}

pub fn is_frame_start(marker: u8) -> bool {
    marker == MK2_MARKER || VEBUS_FRAME_TYPES.contains(&marker)
}

impl Frame {
    pub fn mk2(command: u8, data: &[u8]) -> Self {
        let mut body = Vec::with_capacity(data.len() + 2);
        body.push(MK2_MARKER);
        body.push(command);
        body.extend_from_slice(data);
        Frame { body, led: None }
    }

    pub fn vebus(frame_type: u8, data: &[u8]) -> Self {
        let mut body = Vec::with_capacity(data.len() + 1);
        body.push(frame_type);
        body.extend_from_slice(data);
        Frame { body, led: None }
    }

    pub fn with_led(mut self, on: u8, blink: u8) -> Self {
        self.led = Some([on, blink]);
        self
    }

    pub fn is_mk2(&self) -> bool {
        self.body.first() == Some(&MK2_MARKER)
    }

    pub fn command(&self) -> Option<u8> {
        if self.is_mk2() { self.body.get(1).copied() } else { self.body.first().copied() }
    }

    pub fn data(&self) -> &[u8] {
        let start = if self.is_mk2() { 2 } else { 1 };
        self.body.get(start..).unwrap_or(&[])
    }

    pub fn needs_zero_padding(&self) -> bool {
        self.led.is_none() && self.body.last() == Some(&0xFF)
    }

    pub fn encoded_len(&self) -> usize {
        self.body.len() + if self.led.is_some() { 2 } else { 0 }
    }

    pub fn encode(&self) -> Result<Vec<u8>, FrameTooLong> {
        self.encode_with(false)
    }

    pub fn encode_zero_padded(&self) -> Result<Vec<u8>, FrameTooLong> {
        self.encode_with(self.needs_zero_padding())
    }

    fn encode_with(&self, pad: bool) -> Result<Vec<u8>, FrameTooLong> {
        let len = self.encoded_len() + usize::from(pad);
        if len > MAX_BODY_LEN {
            return Err(FrameTooLong(len));
        }
        let mut out = Vec::with_capacity(len + 2);
        let flag = if self.led.is_some() { LED_APPENDED } else { 0 };
        out.push(len as u8 | flag);
        out.extend_from_slice(&self.body);
        if pad {
            out.push(0x00);
        }
        if let Some(led) = self.led {
            out.extend_from_slice(&led);
        }
        out.push(checksum(&out));
        Ok(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameTooLong(pub usize);

impl std::fmt::Display for FrameTooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "frame of {} bytes exceeds the {MAX_BODY_LEN} byte limit", self.0)
    }
}

impl std::error::Error for FrameTooLong {}

#[derive(Default, Debug)]
pub struct Decoder {
    buf: Vec<u8>,
    skipped: usize,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn skipped(&self) -> usize {
        self.skipped
    }

    pub fn pending(&self) -> usize {
        self.buf.len()
    }

    pub fn next_frame(&mut self) -> Option<Frame> {
        self.scan(false)
    }

    pub fn resync(&mut self) -> Vec<Frame> {
        let mut frames = Vec::new();
        while let Some(frame) = self.scan(true) {
            frames.push(frame);
        }
        frames
    }

    fn scan(&mut self, stream_ended: bool) -> Option<Frame> {
        loop {
            let len_byte = *self.buf.first()?;
            let len = usize::from(len_byte & !LED_APPENDED);
            let led = len_byte & LED_APPENDED != 0;
            let total = len + 2;
            let marker = self.buf.get(1).copied();
            let too_short = match marker {
                Some(MK2_MARKER) => len < 2 + if led { 2 } else { 0 },
                _ => len < 1 + if led { 2 } else { 0 },
            };
            let bad_marker = marker.is_some_and(|m| !is_frame_start(m));
            if too_short || bad_marker {
                self.skip_one();
                continue;
            }
            if self.buf.len() < total {
                if stream_ended {
                    self.skip_one();
                    continue;
                }
                return None;
            }
            if checksum(&self.buf[..total]) != 0 {
                self.skip_one();
                continue;
            }
            let content = &self.buf[1..total - 1];
            let frame = if led {
                let split = content.len() - 2;
                Frame {
                    body: content[..split].to_vec(),
                    led: Some([content[split], content[split + 1]]),
                }
            } else {
                Frame { body: content.to_vec(), led: None }
            };
            self.buf.drain(..total);
            return Some(frame);
        }
    }

    fn skip_one(&mut self) {
        self.buf.remove(0);
        self.skipped += 1;
    }
}

impl Iterator for Decoder {
    type Item = Frame;

    fn next(&mut self) -> Option<Frame> {
        self.next_frame()
    }
}

pub fn decode_all(bytes: &[u8]) -> Vec<Frame> {
    let mut decoder = Decoder::new();
    decoder.push(bytes);
    decoder.collect()
}
