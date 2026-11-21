use crate::frame::{Frame, checksum};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    ToMk2,
    FromMk2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub direction: Direction,
    pub bytes: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub token: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: cannot read token {:?}", self.line, self.token)
    }
}

impl std::error::Error for ParseError {}

pub fn parse_log(text: &str) -> Result<Vec<Line>, ParseError> {
    let mut lines = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let (direction, rest) = if let Some(at) = raw.find(": > ") {
            (Direction::ToMk2, &raw[at + 4..])
        } else if let Some(at) = raw.find(": < ") {
            (Direction::FromMk2, &raw[at + 4..])
        } else {
            continue;
        };
        let bytes = rest
            .split_whitespace()
            .map(|token| {
                parse_token(token)
                    .ok_or_else(|| ParseError { line: index + 1, token: token.to_string() })
            })
            .collect::<Result<Vec<u8>, _>>()?;
        lines.push(Line { direction, bytes });
    }
    Ok(lines)
}

fn parse_token(token: &str) -> Option<u8> {
    match token.len() {
        1 => token.bytes().next().filter(u8::is_ascii_graphic),
        2 => u8::from_str_radix(token, 16).ok(),
        _ => None,
    }
}

impl Line {
    pub fn with_checksum(&self) -> Vec<u8> {
        let mut bytes = self.bytes.clone();
        bytes.push(checksum(&bytes));
        bytes
    }

    pub fn frame(&self) -> Option<Frame> {
        crate::frame::decode_all(&self.with_checksum()).into_iter().next()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exchange {
    pub request: Vec<u8>,
    pub replies: Vec<Vec<u8>>,
}

pub fn exchanges(lines: &[Line]) -> Vec<Exchange> {
    let mut out: Vec<Exchange> = Vec::new();
    for line in lines {
        match line.direction {
            Direction::ToMk2 => {
                out.push(Exchange { request: line.with_checksum(), replies: Vec::new() })
            }
            Direction::FromMk2 => {
                if let Some(last) = out.last_mut() {
                    last.replies.push(line.with_checksum());
                }
            }
        }
    }
    out
}

pub const APPENDIX2_LOG: &str = include_str!("../data/appendix2.log");

pub fn appendix2() -> Vec<Line> {
    parse_log(APPENDIX2_LOG).expect("bundled appendix 2 log parses")
}
