use vebus::client::Mk2;
use vebus::command::{InfoPhase, Reply, request};
use vebus::frame::decode_all;
use vebus::info::{InfoFrame, MasterMultiLed, Phase};
use vebus::link::Link;
use vebus::scale::{RamFormat, RamValue, RamVarInfo};
use vebus::sim::ReplayLink;
use vebus::transcript::{Direction, appendix2, exchanges};

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn appendix2_dump_parses_into_38_lines() {
    let lines = appendix2();
    assert_eq!(lines.len(), 38);
    assert_eq!(lines.iter().filter(|l| l.direction == Direction::ToMk2).count(), 19);
}

#[test]
fn appendix2_requests_match_our_encoders() {
    let ex = exchanges(&appendix2());
    let ours: Vec<Vec<u8>> = [request::version(), request::select_address(0)]
        .into_iter()
        .chain((0..=13).map(request::ram_var_info))
        .chain([
            request::master_multi_led(),
            request::info(InfoPhase::Dc),
            request::info(InfoPhase::L1),
        ])
        .map(|f| f.encode().unwrap())
        .collect();
    let theirs: Vec<Vec<u8>> = ex.iter().map(|e| e.request.clone()).collect();
    assert_eq!(ours, theirs);
}

#[test]
fn appendix2_replies_decode_through_the_streaming_decoder() {
    let stream: Vec<u8> = appendix2()
        .iter()
        .filter(|l| l.direction == Direction::FromMk2)
        .flat_map(|l| l.with_checksum())
        .collect();
    let replies: Vec<Reply> = decode_all(&stream).iter().map(Reply::parse).collect();
    assert_eq!(replies.len(), 19);
    match &replies[0] {
        Reply::Version(v) => {
            assert_eq!(v.version, 1_130_131);
            assert!(v.is_vebus());
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(&replies[1], Reply::Address(a) if a.address == 0));
    assert!(matches!(&replies[16], Reply::MasterMultiLed(_)));
    assert!(matches!(&replies[17], Reply::Info(InfoFrame::Dc(_))));
    assert!(matches!(&replies[18], Reply::Info(InfoFrame::Ac(_))));
}

#[test]
fn appendix2_ram_scales_match_the_annotations() {
    let expected: [(u8, f64); 11] = [
        (0, 0.01),
        (1, 0.01),
        (2, 0.01),
        (3, 0.01),
        (4, 0.01),
        (5, 0.01),
        (6, 0.01),
        (7, 0.000510),
        (8, 0.001024),
        (9, 0.01),
        (13, 0.005),
    ];
    let mut mk2 = Mk2::new(ReplayLink::appendix2());
    mk2.mk2_version().unwrap();
    assert_eq!(mk2.select_address(0).unwrap(), 0);
    let mut infos = Vec::new();
    for id in 0..=13u8 {
        infos.push(mk2.ram_var_info(id).unwrap().unwrap());
    }
    for (id, scale) in expected {
        let got = infos[usize::from(id)].scale().unwrap();
        assert!(close(got, scale, 0.0000005), "ram {id}: {got} vs {scale}");
    }
    assert_eq!(infos[7].offset, 256);
    assert!(infos[5].is_signed() && infos[9].is_signed());
    assert!(!infos[4].is_signed());
    assert_eq!(infos[10].format(), RamFormat::Bit(3));
    assert_eq!(infos[11].format(), RamFormat::Bit(0));
    assert_eq!(infos[12].format(), RamFormat::Bit(5));
}

#[test]
fn appendix2_replay_gives_the_documented_values() {
    let mut mk2 = Mk2::new(ReplayLink::appendix2());
    mk2.mk2_version().unwrap();
    mk2.select_address(0).unwrap();
    mk2.load_ram_scales(0..=13).unwrap();

    let led = mk2.master_multi_led().unwrap();
    assert_eq!(led.last_active_input(), 0);
    assert_eq!(
        (led.actual_input_current, led.minimum_input_current, led.maximum_input_current),
        (500, 62, 1000)
    );
    assert_eq!(format!("{:.1}", MasterMultiLed::amps(led.actual_input_current)), "50.0");
    assert_eq!(format!("{:.1}", MasterMultiLed::amps(led.minimum_input_current)), "6.2");
    assert_eq!(format!("{:.1}", MasterMultiLed::amps(led.maximum_input_current)), "100.0");

    let dc = mk2.dc_info().unwrap().reading(mk2.ram_scales()).unwrap();
    assert_eq!(format!("{:.1}", dc.voltage), "26.4");
    assert_eq!(format!("{:.1}", dc.current), "0.0");
    assert_eq!(format!("{:.1}", dc.inverter_frequency.unwrap()), "50.0");

    let ac_frame = mk2.ac_info(InfoPhase::L1).unwrap();
    let ac = ac_frame.reading(mk2.ram_scales()).unwrap();
    assert_eq!(ac.phase, Phase::L1 { phases: 1 });
    assert_eq!(ac_frame.state, 0x79);
    assert_eq!(format!("{:.1}", ac.mains_voltage), "213.0");
    assert_eq!(format!("{:.1}", ac.mains_current), "0.7");
    assert_eq!(format!("{:.1}", ac.inverter_voltage), "213.0");
    assert_eq!(format!("{:.1}", ac.inverter_current), "0.4");
    assert_eq!(format!("{:.1}", ac.mains_frequency.unwrap()), "50.1");

    assert_eq!(mk2.into_link().remaining(), 0);
}

#[test]
fn replay_refuses_a_request_that_is_not_in_the_dump() {
    let mut link = ReplayLink::appendix2();
    let err = link.write(&request::led_status().encode().unwrap()).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn ram_bit_variable_reads_its_bit() {
    let info = RamVarInfo::new(4, i16::MIN).unwrap();
    assert_eq!(info.value(0b1000), RamValue::Bit(true));
    assert_eq!(info.value(0b0111), RamValue::Bit(false));
}

#[test]
fn ram_signed_variable_reads_negative() {
    let info = RamVarInfo::from_raw(0x8064, 0).unwrap();
    let RamValue::Number(n) = info.value((-150i16) as u16) else { panic!() };
    assert!(close(n, -1.5, 1e-9));
}

#[test]
fn ram_scale_below_0x4000_is_a_multiplier() {
    let info = RamVarInfo::new(10, 5).unwrap();
    assert_eq!(info.number(7), Some(120.0));
    assert!(RamVarInfo::new(0, 0).is_none());
}
