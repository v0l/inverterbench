use std::time::Duration;
use vebus::client::{Error, Mk2};
use vebus::command::{InfoPhase, LedState, request};
use vebus::frame::Frame;
use vebus::link::Link;
use vebus::scale::{RamValue, SettingInfo};
use vebus::sim::SimMulti;

fn sim() -> SimMulti {
    let mut sim = SimMulti::appendix2();
    sim.set_timeout(Duration::from_millis(30)).unwrap();
    sim
}

fn appendix1_request_bytes() -> Vec<(Frame, Vec<u8>)> {
    vec![
        (request::select_address(0), vec![0x04, 0xFF, b'A', 0x01, 0x00, 0xBB]),
        (request::software_version_part0(), vec![0x05, 0xFF, b'W', 0x05, 0x00, 0x00, 0xA0]),
        (request::software_version_part1(), vec![0x05, 0xFF, b'W', 0x06, 0x00, 0x00, 0x9F]),
        (request::ram_var_info(4), vec![0x05, 0xFF, b'W', 0x36, 0x04, 0x00, 0x6B]),
        (request::read_ram_var(13), vec![0x05, 0xFF, b'W', 0x30, 0x0D, 0x00, 0x68]),
        (request::info(InfoPhase::Dc), vec![0x03, 0xFF, b'F', 0x00, 0xB8]),
        (request::led_status(), vec![0x02, 0xFF, b'L', 0xB3]),
    ]
}

#[test]
fn appendix1_requests_encode_byte_for_byte() {
    for (frame, bytes) in appendix1_request_bytes() {
        assert_eq!(frame.encode().unwrap(), bytes);
    }
}

#[test]
fn read_requests_carry_the_documented_command_codes() {
    assert_eq!(request::device_state_inquiry().data(), &[0x0E, 0x00, 0x00]);
    assert_eq!(request::read_setting(0x0102).data(), &[0x31, 0x02, 0x01]);
    assert_eq!(request::setting_info(64).data(), &[0x35, 64, 0]);
    assert_eq!(request::master_multi_led().data(), &[0x05]);
    assert_eq!(request::reset_mk2().encode().unwrap(), vec![0x02, 0xFF, b'R', 0xAD]);
}

#[test]
fn sim_answers_version_state_and_settings() {
    let mut mk2 = Mk2::new(sim());
    let version = mk2.mk2_version().unwrap();
    assert_eq!(version.version, 1_130_131);
    assert_eq!(version.mode, b'B');
    assert_eq!(mk2.select_address(0).unwrap(), 0);
    assert_eq!(mk2.mk2_version().unwrap().address(), Some(0));
    assert_eq!(mk2.device_version().unwrap(), 2_629_459);
    let state = mk2.device_state().unwrap();
    assert_eq!(state.describe(), "Charge Float");
    let absorption = mk2.read_setting(2).unwrap();
    assert_eq!(absorption.display(), "28.80 V");
    assert_eq!(mk2.read_setting(6).unwrap().display(), "50.0 A");
    assert_eq!(mk2.read_setting(9).unwrap().display(), "480 min");
    assert_eq!(mk2.read_setting(0).unwrap().display(), "0x00A0");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn sim_setting_info_is_complete() {
    let mut mk2 = Mk2::new(sim());
    mk2.select_address(0).unwrap();
    let info = mk2.setting_info(2).unwrap().unwrap();
    assert_eq!(
        info,
        SettingInfo {
            sc: -100,
            offset: 0,
            default: 2880,
            minimum: 1900,
            maximum: 3200,
            access_level: None
        }
    );
    assert!(mk2.setting_info(10).unwrap().is_none());
}

#[test]
fn unsupported_setting_and_ram_var_are_reported() {
    let mut mk2 = Mk2::new(sim());
    mk2.select_address(0).unwrap();
    assert!(matches!(mk2.read_setting_raw(10), Err(Error::NotSupported("setting", 10))));
    assert!(matches!(mk2.read_ram_var_raw(19), Err(Error::NotSupported(_, 19))));
    assert!(mk2.ram_var_info(19).unwrap().is_none());
}

#[test]
fn sim_ram_vars_scale_like_the_document() {
    let mut mk2 = Mk2::new(sim());
    mk2.select_address(0).unwrap();
    let RamValue::Number(ubat) = mk2.read_ram_var(4).unwrap() else { panic!() };
    assert_eq!(format!("{ubat:.2}"), "26.41");
    let RamValue::Number(soc) = mk2.read_ram_var(13).unwrap() else { panic!() };
    assert_eq!(format!("{soc:.2}"), "0.85");
    assert_eq!(mk2.read_ram_var(10).unwrap(), RamValue::Bit(true));
    assert_eq!(mk2.read_ram_var(11).unwrap(), RamValue::Bit(false));
    let RamValue::Number(out) = mk2.read_ram_var(16).unwrap() else { panic!() };
    assert_eq!(out, 83.0);
}

#[test]
fn winmon_without_address_times_out() {
    let mut mk2 = Mk2::new(sim());
    assert!(matches!(mk2.device_state(), Err(Error::Timeout(_))));
}

#[test]
fn discovery_finds_one_multi_and_stops_after_three_misses() {
    let mut mk2 = Mk2::new(sim());
    assert_eq!(mk2.discover().unwrap(), vec![0]);
    let addresses: Vec<u8> = mk2
        .link()
        .requests()
        .iter()
        .filter(|f| f.command() == Some(b'A'))
        .map(|f| f.data()[1])
        .collect();
    assert_eq!(addresses, vec![0, 1, 2, 3, 0]);
}

#[test]
fn discovery_skips_a_gap_shorter_than_three() {
    let mut s = sim();
    let device = s.devices[&0].clone();
    s.devices.insert(2, device);
    let mut mk2 = Mk2::new(s);
    assert_eq!(mk2.discover().unwrap(), vec![0, 2]);
}

#[test]
fn led_and_info_frames_from_sim() {
    let mut mk2 = Mk2::new(sim());
    let led = mk2.led_status().unwrap();
    assert_eq!(led.lit(), vec![("Mains", LedState::On), ("Float", LedState::On)]);
    mk2.select_address(0).unwrap();
    mk2.load_ram_scales(0..=13).unwrap();
    let dc = mk2.dc_info().unwrap().reading(mk2.ram_scales()).unwrap();
    assert_eq!(format!("{:.1}", dc.voltage), "26.4");
    let ac = mk2.ac_info(InfoPhase::L1).unwrap().reading(mk2.ram_scales()).unwrap();
    assert_eq!(format!("{:.1}", ac.mains_voltage), "213.0");
    assert_eq!(mk2.master_multi_led().unwrap().actual_input_current, 500);
}

#[test]
fn client_survives_byte_at_a_time_and_noise() {
    let mut s = sim().with_chunk(1);
    s.inject(&[0x00, 0x13, 0x37, 0xFF, 0x42]);
    s.inject(&Frame::mk2(b'V', &[1, 2, 3, 4, b'B']).encode().unwrap());
    let mut mk2 = Mk2::new(s);
    mk2.select_address(0).unwrap();
    assert_eq!(mk2.device_state().unwrap().describe(), "Charge Float");
    assert_eq!(mk2.read_setting(2).unwrap().raw, 2880);
}

#[test]
fn unsolicited_version_frames_are_skipped() {
    let mut s = sim();
    s.inject(&Frame::mk2(b'V', &[0x93, 0x3E, 0x11, 0x00, b'B']).encode().unwrap());
    let mut mk2 = Mk2::new(s);
    assert_eq!(mk2.select_address(0).unwrap(), 0);
    assert_eq!(mk2.unsolicited().len(), 1);
}

#[test]
fn sim_records_any_write_attempt() {
    let mut s = sim();
    s.write(&Frame::mk2(b'W', &[0x33, 0x02, 0x00]).encode().unwrap()).unwrap();
    s.write(&request::select_address(0).encode().unwrap()).unwrap();
    s.write(&Frame::mk2(b'W', &[0x33, 0x02, 0x00]).encode().unwrap()).unwrap();
    s.write(&Frame::mk2(b'S', &[3, 0xC0, 0x10, 1, 1]).encode().unwrap()).unwrap();
    assert_eq!(s.write_attempts().len(), 2);
    assert_eq!(s.devices[&0].settings[&2], 2880);
}
