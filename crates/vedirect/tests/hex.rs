use vedirect::hex::{
    self, Firmware, FirmwareKind, HexError, HexFrame, RegisterFlags, RegisterReply, Reply, request,
};

fn frame(text: &str) -> HexFrame {
    HexFrame::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

fn reply(text: &str) -> Reply {
    Reply::parse(&frame(text))
}

#[test]
fn mppt_requests_encode_as_in_the_document() {
    assert_eq!(request::ping().encode(), ":154\n");
    assert_eq!(request::app_version().encode(), ":352\n");
    assert_eq!(request::product_id().encode(), ":451\n");
    assert_eq!(request::restart().encode(), ":64F\n");
    assert_eq!(request::get(0xEDF0).encode(), ":7F0ED0071\n");
    assert_eq!(request::set(0xEDF0, &0x0064u16.to_le_bytes()).encode(), ":8F0ED0064000C\n");
}

#[test]
fn bmv_requests_encode_as_in_the_document() {
    assert_eq!(request::get(0x1000).encode(), ":70010003E\n");
    assert_eq!(request::set(0x1000, &0x01F4u16.to_le_bytes()).encode(), ":8001000F40148\n");
    assert_eq!(request::set(0x1000, &0u16.to_le_bytes()).encode(), ":800100000003D\n");
}

#[test]
fn every_document_example_sums_to_0x55() {
    for text in [
        ":154",
        ":51641F9",
        ":352",
        ":11641FD",
        ":451",
        ":1000351",
        ":64F",
        ":7F0ED0071",
        ":7F0ED009600DB",
        ":8F0ED0064000C",
        ":253",
        ":3020050",
        ":4AAAAFD",
        ":A0102000543",
        ":501440B",
        ":101440F",
        ":181A330",
        ":70010003E",
        ":7001000C80076",
        ":8001000F40148",
        ":800100000003D",
        ":8001004010038",
        ":7001000F40149",
    ] {
        let f = frame(text);
        assert_eq!(f.encode(), format!("{text}\n"), "{text} round trips");
    }
}

#[test]
fn the_invalid_frame_example_fails_its_checksum() {
    assert_eq!(HexFrame::parse(":452"), Err(HexError::Checksum { got: 0x52, want: 0x51 }));
}

#[test]
fn lowercase_and_odd_lengths_are_refused() {
    assert!(matches!(HexFrame::parse(":7f0ed0071"), Err(HexError::NotHex)));
    assert!(matches!(HexFrame::parse(":7F0ED007"), Err(HexError::OddLength)));
    assert!(matches!(HexFrame::parse("7F0ED0071"), Err(HexError::NoColon)));
    assert!(matches!(HexFrame::parse(":"), Err(HexError::Empty)));
}

#[test]
fn ping_replies_give_the_firmware_version() {
    let Reply::Ping(fw) = reply(":51641F9") else { panic!() };
    assert_eq!(fw, Firmware(0x4116));
    assert_eq!(fw.kind(), FirmwareKind::Application);
    assert_eq!(fw.version(), "1.16");
    let Reply::Ping(bmv) = reply(":501440B") else { panic!() };
    assert_eq!(bmv.version(), "4.01");
    assert_eq!(Firmware(0xD101).kind(), FirmwareKind::ReleaseCandidate);
    assert_eq!(Firmware(0xD101).version(), "1.01 rc D");
}

#[test]
fn done_replies_carry_version_and_product_id() {
    assert_eq!(reply(":11641FD"), Reply::Done(vec![0x16, 0x41]));
    assert_eq!(hex::product_id(&reply(":1000351")), Some(0x0300));
    assert_eq!(hex::product_id(&reply(":181A330")), Some(0xA381));
    assert_eq!(hex::firmware(&reply(":101440F")), Some(Firmware(0x4401)));
}

#[test]
fn get_and_set_replies_carry_the_register() {
    assert_eq!(
        reply(":7F0ED009600DB"),
        Reply::Get(RegisterReply { id: 0xEDF0, flags: RegisterFlags(0), value: vec![0x96, 0x00] })
    );
    assert_eq!(
        reply(":8F0ED0064000C"),
        Reply::Set(RegisterReply { id: 0xEDF0, flags: RegisterFlags(0), value: vec![0x64, 0x00] })
    );
    let Reply::Set(r) = reply(":8001004010038") else { panic!() };
    assert_eq!(r.id, 0x1000);
    assert!(r.flags.parameter_error());
    assert!(!r.flags.unknown_id() && !r.flags.not_supported());
    assert_eq!(r.value, vec![0x01, 0x00]);
}

#[test]
fn async_unknown_and_error_replies() {
    assert_eq!(
        reply(":A0102000543"),
        Reply::Async(RegisterReply { id: 0x0201, flags: RegisterFlags(0), value: vec![0x05] })
    );
    assert_eq!(reply(":3020050"), Reply::Unknown(0x02));
    assert_eq!(reply(":4AAAAFD"), Reply::Error(0xAAAA));
}
