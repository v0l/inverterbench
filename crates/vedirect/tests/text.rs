use proptest::prelude::*;
use vedirect::text::{Item, TextDecoder, block_checksum, encode_block};

const FAQ_BLOCK: [u8; 112] = [
    0x0d, 0x0a, 0x50, 0x49, 0x44, 0x09, 0x30, 0x78, 0x32, 0x30, 0x33, 0x0d, 0x0a, 0x56, 0x09, 0x32,
    0x36, 0x32, 0x30, 0x31, 0x0d, 0x0a, 0x49, 0x09, 0x30, 0x0d, 0x0a, 0x50, 0x09, 0x30, 0x0d, 0x0a,
    0x43, 0x45, 0x09, 0x30, 0x0d, 0x0a, 0x53, 0x4f, 0x43, 0x09, 0x31, 0x30, 0x30, 0x30, 0x0d, 0x0a,
    0x54, 0x54, 0x47, 0x09, 0x2d, 0x31, 0x0d, 0x0a, 0x41, 0x6c, 0x61, 0x72, 0x6d, 0x09, 0x4f, 0x46,
    0x46, 0x0d, 0x0a, 0x52, 0x65, 0x6c, 0x61, 0x79, 0x09, 0x4f, 0x46, 0x46, 0x0d, 0x0a, 0x41, 0x52,
    0x09, 0x30, 0x0d, 0x0a, 0x42, 0x4d, 0x56, 0x09, 0x37, 0x30, 0x30, 0x0d, 0x0a, 0x46, 0x57, 0x09,
    0x30, 0x33, 0x30, 0x37, 0x0d, 0x0a, 0x43, 0x68, 0x65, 0x63, 0x6b, 0x73, 0x75, 0x6d, 0x09, 0xd8,
];

const FAQ_FIELDS: [(&str, &str); 12] = [
    ("PID", "0x203"),
    ("V", "26201"),
    ("I", "0"),
    ("P", "0"),
    ("CE", "0"),
    ("SOC", "1000"),
    ("TTG", "-1"),
    ("Alarm", "OFF"),
    ("Relay", "OFF"),
    ("AR", "0"),
    ("BMV", "700"),
    ("FW", "0307"),
];

fn decode(bytes: &[u8]) -> Vec<Item> {
    let mut d = TextDecoder::new();
    d.push(bytes);
    d.drain()
}

fn blocks(items: &[Item]) -> Vec<Vec<(String, String)>> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Block(b) => Some(b.fields.clone()),
            _ => None,
        })
        .collect()
}

fn faq_fields() -> Vec<(String, String)> {
    FAQ_FIELDS.iter().map(|(l, v)| (l.to_string(), v.to_string())).collect()
}

#[test]
fn the_faq_block_sums_to_zero() {
    let sum = FAQ_BLOCK.iter().fold(0u8, |s, b| s.wrapping_add(*b));
    assert_eq!(sum, 0);
    assert_eq!(block_checksum(&FAQ_BLOCK[..FAQ_BLOCK.len() - 1]), 0xD8);
}

#[test]
fn the_faq_block_decodes_to_its_fields() {
    let items = decode(&FAQ_BLOCK);
    assert_eq!(blocks(&items), vec![faq_fields()]);
}

#[test]
fn encoding_the_faq_fields_gives_the_faq_bytes() {
    assert_eq!(encode_block(&faq_fields()), FAQ_BLOCK.to_vec());
}

#[test]
fn a_corrupted_block_is_refused() {
    let mut bad = FAQ_BLOCK;
    bad[18] = b'9';
    let items = decode(&[&FAQ_BLOCK[..], &bad[..], &FAQ_BLOCK[..]].concat());
    assert_eq!(blocks(&items), vec![faq_fields(), faq_fields()]);
    assert_eq!(items.iter().filter(|i| matches!(i, Item::BadChecksum)).count(), 1);
}

#[test]
fn a_dropped_byte_loses_only_its_block() {
    let mut short = FAQ_BLOCK.to_vec();
    short.remove(40);
    let items = decode(&[&FAQ_BLOCK[..], &short[..], &FAQ_BLOCK[..]].concat());
    assert_eq!(blocks(&items).len(), 2);
    assert!(items.iter().any(|i| matches!(i, Item::BadChecksum)));
}

#[test]
fn an_async_hex_message_inside_a_block_is_split_out() {
    let mut stream = FAQ_BLOCK[..30].to_vec();
    stream.extend_from_slice(b":A0102000543\n");
    stream.extend_from_slice(&FAQ_BLOCK[30..]);
    let items = decode(&stream);
    assert_eq!(blocks(&items), vec![faq_fields()]);
    assert!(items.contains(&Item::Hex(":A0102000543".into())));
}

#[test]
fn a_checksum_byte_that_looks_like_a_colon_is_not_hex() {
    let fields = vec![("V".to_string(), "12800".to_string()), ("X".to_string(), String::new())];
    for pad in 0..=255u8 {
        let mut f = fields.clone();
        f[1].1 = char::from(b'A' + pad % 26).to_string().repeat(usize::from(pad / 26));
        let bytes = encode_block(&f);
        if *bytes.last().unwrap() == b':' {
            let items = decode(&[&bytes[..], &FAQ_BLOCK[..]].concat());
            assert_eq!(blocks(&items), vec![f, faq_fields()]);
            return;
        }
    }
    panic!("no padding gave a ':' checksum");
}

#[test]
fn a_stream_joined_mid_block_skips_the_partial_block_quietly() {
    let items = decode(&[&FAQ_BLOCK[50..], &FAQ_BLOCK[..]].concat());
    assert_eq!(blocks(&items), vec![faq_fields()]);
    assert!(!items.iter().any(|i| matches!(i, Item::BadChecksum)));
}

proptest! {
    #[test]
    fn any_split_of_the_stream_gives_the_same_blocks(cuts in proptest::collection::vec(0usize..336, 0..8)) {
        let stream = [&FAQ_BLOCK[..], &FAQ_BLOCK[..], &FAQ_BLOCK[..]].concat();
        let mut cuts = cuts;
        cuts.sort();
        let mut d = TextDecoder::new();
        let mut at = 0;
        let mut items = Vec::new();
        for c in cuts.into_iter().chain([stream.len()]) {
            d.push(&stream[at..c.max(at)]);
            items.extend(d.drain());
            at = c.max(at);
        }
        prop_assert_eq!(blocks(&items).len(), 3);
    }
}
