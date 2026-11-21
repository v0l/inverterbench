use proptest::prelude::*;
use vebus::frame::{Decoder, Frame, LED_APPENDED, checksum, decode_all};

const APPENDIX1_REQUESTS: &[&[u8]] = &[
    &[0x04, 0xFF, b'A', 0x01, 0x00, 0xBB],
    &[0x05, 0xFF, b'W', 0x05, 0x00, 0x00, 0xA0],
    &[0x05, 0xFF, b'W', 0x06, 0x00, 0x00, 0x9F],
    &[0x05, 0xFF, b'W', 0x36, 0x04, 0x00, 0x6B],
    &[0x05, 0xFF, b'W', 0x30, 0x0D, 0x00, 0x68],
    &[0x03, 0xFF, b'F', 0x00, 0xB8],
    &[0x02, 0xFF, b'L', 0xB3],
    &[0x07, 0xFF, b'S', 0x03, 0xC0, 0x10, 0x01, 0x01, 0xD2],
    &[0x07, 0xFF, b'S', 0x03, 0x3B, 0x01, 0x01, 0x80, 0xE7],
];

const APPENDIX1_REPLIES: &[&[u8]] =
    &[&[0x05, 0xFF, b'A', 0x01, 0x00, 0x00, 0xBA], &[0x02, 0xFF, b'S', 0xAC]];

#[test]
fn appendix1_frames_encode_byte_for_byte() {
    for bytes in APPENDIX1_REQUESTS.iter().chain(APPENDIX1_REPLIES) {
        let body = &bytes[1..bytes.len() - 1];
        let frame = Frame::mk2(body[1], &body[2..]);
        assert_eq!(frame.encode().unwrap(), bytes.to_vec(), "{bytes:02X?}");
    }
}

#[test]
fn appendix1_frames_sum_to_zero() {
    for bytes in APPENDIX1_REQUESTS.iter().chain(APPENDIX1_REPLIES) {
        assert_eq!(bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b)), 0);
        assert_eq!(checksum(&bytes[..bytes.len() - 1]), *bytes.last().unwrap());
    }
}

#[test]
fn appendix1_stream_decodes_every_frame() {
    let stream: Vec<u8> =
        APPENDIX1_REQUESTS.iter().chain(APPENDIX1_REPLIES).flat_map(|f| f.to_vec()).collect();
    let frames = decode_all(&stream);
    assert_eq!(frames.len(), APPENDIX1_REQUESTS.len() + APPENDIX1_REPLIES.len());
    assert_eq!(frames[6].command(), Some(b'L'));
    assert_eq!(frames[3].data(), &[0x36, 0x04, 0x00]);
}

#[test]
fn led_appended_frame_sets_length_msb() {
    let frame = Frame::mk2(b'S', &[]).with_led(0x05, 0x01);
    let bytes = frame.encode().unwrap();
    assert_eq!(bytes[0], LED_APPENDED | 0x04);
    assert_eq!(decode_all(&bytes), vec![frame]);
}

#[test]
fn zero_padding_only_when_last_byte_is_ff() {
    let ends_ff = Frame::mk2(b'W', &[0x31, 0xFF]);
    assert_eq!(
        ends_ff.encode_zero_padded().unwrap(),
        vec![0x05, 0xFF, b'W', 0x31, 0xFF, 0x00, 0x75]
    );
    assert_eq!(ends_ff.encode().unwrap(), vec![0x04, 0xFF, b'W', 0x31, 0xFF, 0x76]);
    let plain = Frame::mk2(b'W', &[0x31, 0x02, 0x00]);
    assert_eq!(plain.encode_zero_padded().unwrap(), plain.encode().unwrap());
}

#[test]
fn oversized_frame_is_refused() {
    assert!(Frame::mk2(b'W', &[0u8; 126]).encode().is_err());
    assert!(Frame::mk2(b'W', &[0u8; 125]).encode().is_ok());
}

#[test]
fn vebus_info_frame_without_marker_decodes() {
    let mut bytes =
        vec![0x0F, 0x20, 0x7F, 0x9A, 0x81, 0x79, 0x0C, 0x51, 0x0A, 0, 0, 0, 0, 0, 0, 0x88];
    bytes.push(checksum(&bytes));
    let frames = decode_all(&bytes);
    assert_eq!(frames.len(), 1);
    assert!(!frames[0].is_mk2());
    assert_eq!(frames[0].command(), Some(0x20));
    assert_eq!(frames[0].data()[4], 0x0C);
}

#[test]
fn decoder_waits_for_partial_frame() {
    let bytes = APPENDIX1_REQUESTS[1];
    let mut decoder = Decoder::new();
    decoder.push(&bytes[..4]);
    assert_eq!(decoder.next_frame(), None);
    decoder.push(&bytes[4..]);
    assert_eq!(decoder.next_frame().unwrap().data(), &[0x05, 0x00, 0x00]);
}

#[test]
fn decoder_resync_drops_truncated_tail() {
    let mut decoder = Decoder::new();
    decoder.push(&[0x7E, 0xFF, 0x01]);
    decoder.push(APPENDIX1_REQUESTS[6]);
    assert_eq!(decoder.next_frame(), None);
    let frames = decoder.resync();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].command(), Some(b'L'));
    assert_eq!(decoder.pending(), 0);
}

fn arb_frame() -> impl Strategy<Value = Frame> {
    arb_frame_with(any::<u8>(), 40)
}

fn arb_quiet_frame() -> impl Strategy<Value = Frame> {
    arb_frame_with(0x00u8..0x20, 20)
}

fn arb_frame_with(
    byte: impl Strategy<Value = u8> + Clone + 'static,
    max: usize,
) -> impl Strategy<Value = Frame> {
    let mk2 = (byte.clone(), prop::collection::vec(byte.clone(), 0..=max))
        .prop_map(|(c, d)| Frame::mk2(c, &d));
    let vebus = (
        prop::sample::select(vec![0x20u8, 0x3C, 0x40, 0x41]),
        prop::collection::vec(byte.clone(), 0..=max),
    )
        .prop_map(|(t, d)| Frame::vebus(t, &d));
    let base = prop_oneof![mk2, vebus];
    (base, prop::option::of((byte.clone(), byte))).prop_map(|(f, led)| match led {
        Some((on, blink)) => f.with_led(on, blink),
        None => f,
    })
}

fn stream_of(frames: &[Frame]) -> Vec<u8> {
    frames.iter().flat_map(|f| f.encode().unwrap()).collect()
}

fn decode_split(bytes: &[u8], cuts: &[usize]) -> Vec<Frame> {
    let mut points: Vec<usize> = cuts.iter().map(|c| c % (bytes.len() + 1)).collect();
    points.sort_unstable();
    let mut decoder = Decoder::new();
    let mut out = Vec::new();
    let mut start = 0;
    for p in points.into_iter().chain([bytes.len()]) {
        decoder.push(&bytes[start..p]);
        out.extend(decoder.by_ref());
        start = p;
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig { rng_seed: prop::test_runner::RngSeed::Fixed(959), cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn any_frame_round_trips(frame in arb_frame()) {
        let bytes = frame.encode().unwrap();
        prop_assert_eq!(bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b)), 0);
        prop_assert_eq!(decode_all(&bytes), vec![frame]);
    }

    #[test]
    fn any_split_decodes_the_same(frames in prop::collection::vec(arb_frame(), 1..8), cuts in prop::collection::vec(any::<usize>(), 0..20)) {
        let bytes = stream_of(&frames);
        prop_assert_eq!(decode_split(&bytes, &cuts), frames);
    }

    #[test]
    fn garbage_before_frames_is_skipped(garbage in prop::collection::vec(0x00u8..0x20, 0..30), frames in prop::collection::vec(arb_quiet_frame(), 1..6)) {
        let mut bytes = garbage.clone();
        bytes.extend(stream_of(&frames));
        let mut decoder = Decoder::new();
        decoder.push(&bytes);
        let mut decoded: Vec<Frame> = decoder.by_ref().collect();
        decoded.extend(decoder.resync());
        prop_assert_eq!(decoded, frames);
        prop_assert_eq!(decoder.skipped(), garbage.len());
    }

    #[test]
    fn lost_byte_costs_at_most_its_frame_and_the_next(frames in prop::collection::vec(arb_frame(), 2..8), which in any::<usize>(), at in any::<usize>()) {
        let lost = which % frames.len();
        let mut bytes = Vec::new();
        for (i, frame) in frames.iter().enumerate() {
            let mut encoded = frame.encode().unwrap();
            if i == lost {
                encoded.remove(at % encoded.len());
            }
            bytes.extend(encoded);
        }
        let mut decoder = Decoder::new();
        decoder.push(&bytes);
        let mut decoded: Vec<Frame> = decoder.by_ref().collect();
        decoded.extend(decoder.resync());
        for (i, frame) in frames.iter().enumerate() {
            if i < lost || i > lost + 1 {
                prop_assert!(decoded.contains(frame), "frame {} lost after byte drop in frame {}", i, lost);
            }
        }
    }
}
