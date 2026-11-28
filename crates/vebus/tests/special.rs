use std::collections::BTreeMap;
use std::time::Duration;
use vebus::client::Mk2;
use vebus::command::{Reply, WinmonMode, request, wreply};
use vebus::frame::{Frame, decode_all};
use vebus::link::Link;
use vebus::sim::SimMulti;
use vebus::special::{
    BolLimits, CurrentLimit, PanelExt, PanelFrame, PanelLimit, PanelState, SwitchState,
    bol_supported, panel_ext_flags, panel_flags, reset_long_address,
};
use vebus::write::{Refusal, SnapshotReceipt, WriteError};

const MK3_VERSION: u32 = 1_170_212;

fn sim() -> SimMulti {
    let mut sim = SimMulti::appendix2();
    sim.set_timeout(Duration::from_millis(20)).unwrap();
    sim
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b))
}

fn receipt(name: &str) -> SnapshotReceipt {
    let path = std::env::temp_dir().join(format!("vebus-special-test-{name}.toml"));
    std::fs::write(&path, "snapshot").unwrap();
    SnapshotReceipt { path, settings: BTreeMap::from([((0u8, 2u16), 2880u16)]) }
}

fn identified(sim: SimMulti) -> Mk2<SimMulti> {
    let mut mk2 = Mk2::new(sim);
    mk2.mk2_version().unwrap();
    mk2.select_address(0).unwrap();
    mk2.device_version().unwrap();
    mk2
}

fn unlocked(sim: SimMulti, name: &str) -> Mk2<SimMulti> {
    let mut mk2 = identified(sim);
    mk2.provide_snapshot(receipt(name)).unwrap();
    mk2
}

fn switch_on_12a() -> PanelState {
    PanelState {
        switch: SwitchState::On,
        limit: CurrentLimit::Pot { value: 0xC0, scale: 0x10 },
        flags: panel_flags::AUTO_SEND,
    }
}

fn switch_on_31_5a() -> PanelState {
    PanelState {
        switch: SwitchState::On,
        limit: CurrentLimit::DeciAmps { limit: 315, ext: None },
        flags: 0,
    }
}

#[test]
fn appendix1_panel_state_variant_1_bytes() {
    let state = switch_on_12a();
    let frame = Frame::mk2(b'S', &state.data().unwrap());
    assert_eq!(frame.encode().unwrap(), vec![0x07, 0xFF, b'S', 0x03, 0xC0, 0x10, 0x01, 0x01, 0xD2]);
    assert_eq!(state.limit.amps(), Some(12.0));
    assert_eq!(PanelState::parse(frame.data()), Some(state));
}

#[test]
fn appendix1_panel_state_variant_2_bytes() {
    let state = switch_on_31_5a();
    let frame = Frame::mk2(b'S', &state.data().unwrap());
    assert_eq!(frame.encode().unwrap(), vec![0x07, 0xFF, b'S', 0x03, 0x3B, 0x01, 0x01, 0x80, 0xE7]);
    assert_eq!(state.limit.amps(), Some(31.5));
    assert_eq!(PanelState::parse(frame.data()), Some(state));
}

#[test]
fn appendix1_panel_state_reply_bytes() {
    let reply = decode_all(&[0x02, 0xFF, b'S', 0xAC]);
    assert_eq!(Reply::parse(&reply[0]), Reply::State);
    let with_led = decode_all(&[0x84, 0xFF, b'S', 0x09, 0x00, 0x21]);
    assert_eq!(with_led[0].led, Some([0x09, 0x00]));
    assert_eq!(Reply::parse(&with_led[0]), Reply::State);
}

#[test]
fn panel_state_variant_2_optional_bytes() {
    let state = PanelState {
        switch: SwitchState::ChargerOnly,
        limit: CurrentLimit::DeciAmps {
            limit: 0x8000,
            ext: Some(PanelExt { flags_ext0: 0, eeprom_flags: 0 }),
        },
        flags: panel_flags::NO_PANEL_STATE,
    };
    assert_eq!(state.data().unwrap(), vec![0x01, 0x00, 0x80, 0x01, 0x90, 0x00, 0x00, 0x00]);
    assert_eq!(state.limit.amps(), None);
    assert_eq!(PanelState::parse(&state.data().unwrap()), Some(state));
}

#[test]
fn panel_scale_exceptions_have_no_set_point() {
    for scale in [0u8, 1, 255] {
        assert_eq!(CurrentLimit::Pot { value: 0x80, scale }.amps(), None);
    }
}

#[test]
fn reserved_panel_flags_do_not_encode() {
    for bit in [2u8, 3, 5] {
        let state = PanelState { flags: 1 << bit, ..switch_on_12a() };
        assert!(state.data().is_none(), "flag {bit}");
    }
    let state = PanelState {
        limit: CurrentLimit::DeciAmps {
            limit: 100,
            ext: Some(PanelExt { flags_ext0: panel_ext_flags::RESERVED, eeprom_flags: 0 }),
        },
        ..switch_on_31_5a()
    };
    assert!(state.data().is_none());
}

#[test]
fn standard_panel_frame_decodes_per_section_5_1() {
    let frame = Frame::vebus(0x40, &[0x53, 0xC0, 0x10]);
    let Reply::Panel(panel) = Reply::parse(&frame) else { panic!() };
    assert_eq!(
        panel,
        PanelFrame {
            panel_id: 5,
            generator_selected: false,
            switch_position: 3,
            limit: PanelLimit::Pot { value: 0xC0, scale: 0x10 },
        }
    );
    assert_eq!(panel.switch(), Some(SwitchState::On));
    assert_eq!(panel.amps(), Some(12.0));
    assert!(!panel.is_extended());
}

#[test]
fn extended_panel_frame_adds_one_to_the_switch() {
    let frame = Frame::vebus(0x40, &[0x2E, 0x3B, 0x01]);
    let Reply::Panel(panel) = Reply::parse(&frame) else { panic!() };
    assert_eq!(panel.panel_id, 2);
    assert!(panel.generator_selected);
    assert_eq!(panel.switch(), Some(SwitchState::On));
    assert_eq!(panel.amps(), Some(31.5));
    assert!(panel.is_extended());
    let bytes = frame.encode().unwrap();
    assert_eq!(decode_all(&bytes), vec![frame]);
}

#[test]
fn snapshot_request_follows_section_6() {
    let frame = request::take_snapshot(&[14, 15, 16]).unwrap();
    let bytes = frame.encode().unwrap();
    assert_eq!(&bytes[..7], &[0x06, 0xFF, b'F', 0x06, 14, 15, 16]);
    assert_eq!(sum(&bytes), 0);
    assert!(request::take_snapshot(&[]).is_none());
    assert!(request::take_snapshot(&[0, 1, 2, 3, 4, 5, 6]).is_none());
    assert_eq!(
        request::read_snapshot().encode().unwrap(),
        vec![0x05, 0xFF, b'W', 0x38, 0x00, 0x00, 0x6D]
    );
}

#[test]
fn snapshot_reply_decodes_per_7_3_12() {
    let frames = decode_all(&Frame::mk2(b'W', &[0x99, 0x51, 0x0A, 0x53, 0x00]).encode().unwrap());
    let Reply::Winmon { frames: w, .. } = Reply::parse(&frames[0]) else { panic!() };
    assert_eq!(w[0].code, wreply::SNAPSHOT);
}

#[test]
fn snapshot_is_taken_then_read_once_in_both_modes() {
    for mode in [WinmonMode::Short, WinmonMode::Long] {
        let mut mk2 = Mk2::new(sim().with_mode(mode));
        mk2.select_address(0).unwrap();
        mk2.detect_winmon_mode().unwrap();
        mk2.take_ram_snapshot(&[4, 13, 16]).unwrap();
        assert_eq!(mk2.link().snapshot_of(0), Some(&[2641u16, 170, 83][..]));
        let snap = mk2.read_ram_snapshot().unwrap();
        assert_eq!(snap.values, vec![(4, 2641), (13, 170), (16, 83)], "{mode:?}");
        assert_eq!(snap.get(13), Some(170));
        assert!(mk2.read_ram_snapshot().unwrap().is_empty(), "{mode:?}");
        assert!(mk2.link().write_attempts().is_empty());
    }
}

#[test]
fn snapshot_of_too_many_ids_is_refused() {
    let mut mk2 = Mk2::new(sim());
    assert!(mk2.take_ram_snapshot(&[0, 1, 2, 3, 4, 5, 6]).is_err());
    assert!(mk2.link().requests().is_empty());
}

#[test]
fn reset_bytes_follow_section_6_3() {
    let mut mk2 = unlocked(sim(), "reset-bytes");
    mk2.reset_devices(0x1122_3344).unwrap();
    let frame = mk2.link().write_attempts().last().unwrap().clone();
    let bytes = frame.encode().unwrap();
    assert_eq!(&bytes[..8], &[0x07, 0xFF, b'F', 0x08, 0x22, 0x11, 0x44, 0x33]);
    assert_eq!(sum(&bytes), 0);
    assert_eq!(reset_long_address(frame.data()), Some(0x1122_3344));
    assert_eq!(mk2.link().resets(), &[0x1122_3344]);
}

#[test]
fn reset_of_all_devices_uses_address_zero() {
    let mut mk2 = unlocked(sim(), "reset-all");
    mk2.reset_devices(vebus::special::RESET_ALL).unwrap();
    let frame = mk2.link().write_attempts().last().unwrap();
    assert_eq!(frame.data(), &[0x08, 0, 0, 0, 0]);
}

#[test]
fn bol_frame_follows_section_6_4() {
    let limits = BolLimits {
        charge_voltage: Some(5600),
        charge_current: Some(500),
        discharge_voltage: Some(4400),
        discharge_current: Some(1000),
        timed_out: false,
    };
    assert_eq!(limits.flags(), 0x0F);
    assert_eq!(
        limits.data(),
        vec![0x0F, 0xE0, 0x15, 0xF4, 0x01, 0x00, 0x30, 0x11, 0xE8, 0x03, 0x00]
    );
    assert_eq!(BolLimits::parse(&limits.data()), Some(limits));
    let partial = BolLimits { charge_current: Some(0x01_0203), ..Default::default() };
    assert_eq!(partial.data(), vec![0x02, 0x03, 0x02, 0x01]);
    assert_eq!(BolLimits::parse(&partial.data()), Some(partial));
    let timeout = BolLimits::parse(&[0x80]).unwrap();
    assert!(timeout.timed_out && timeout.charge_voltage.is_none());
    assert!(BolLimits::parse(&[0x01, 0xE0]).is_none());
    assert!(BolLimits { discharge_current: Some(0), ..Default::default() }.stops_discharge());
    let reply = Frame::vebus(0x3C, &limits.data());
    assert_eq!(Reply::parse(&reply), Reply::Bol(limits));
}

#[test]
fn bol_needs_an_mk3_and_multi_firmware_415() {
    assert!(!bol_supported(1_130_131, 2_629_459));
    assert!(bol_supported(MK3_VERSION, 2_629_459));
    assert!(!bol_supported(1_170_202, 2_629_459));
    assert!(!bol_supported(MK3_VERSION, 2_629_414));
}

#[test]
fn bol_round_trips_through_the_simulator() {
    let mut s = sim();
    s.system.mk2_version = MK3_VERSION;
    let mut mk2 = unlocked(s, "bol");
    let limits =
        BolLimits { charge_voltage: Some(5600), charge_current: Some(500), ..Default::default() };
    assert_eq!(mk2.send_bol(&limits).unwrap(), limits);
    assert_eq!(mk2.link().bol(), Some(&limits));
}

#[test]
fn bol_through_an_mk2_is_refused_before_any_frame() {
    let mut mk2 = unlocked(sim(), "bol-mk2");
    let e = mk2.send_bol(&BolLimits { charge_voltage: Some(5600), ..Default::default() });
    assert!(matches!(e, Err(WriteError::Refused(Refusal::BolNotSupported { .. }))), "{e:?}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn bol_current_wider_than_24_bits_is_refused() {
    let mut s = sim();
    s.system.mk2_version = MK3_VERSION;
    let mut mk2 = unlocked(s, "bol-wide");
    let e = mk2.send_bol(&BolLimits { charge_current: Some(1 << 24), ..Default::default() });
    assert!(matches!(e, Err(WriteError::Refused(Refusal::BolValueTooWide))), "{e:?}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn panel_state_through_the_gate_reaches_the_simulator() {
    let mut mk2 = unlocked(sim(), "panel");
    mk2.send_panel_state(&switch_on_31_5a()).unwrap();
    assert_eq!(mk2.link().panel_states(), &[switch_on_31_5a()]);
}

#[test]
fn panel_state_can_select_long_winmon_frames() {
    let mut mk2 = unlocked(sim(), "panel-mode");
    let long = PanelState {
        limit: CurrentLimit::DeciAmps {
            limit: 315,
            ext: Some(PanelExt { flags_ext0: 0, eeprom_flags: 0 }),
        },
        ..switch_on_31_5a()
    };
    mk2.send_panel_state(&long).unwrap();
    assert_eq!(mk2.link().mode(), WinmonMode::Long);
    assert_eq!(mk2.winmon_mode(), WinmonMode::Long);
    assert_eq!(mk2.read_setting(2).unwrap().display(), "28.80 V");
    let short = PanelState {
        limit: CurrentLimit::DeciAmps {
            limit: 315,
            ext: Some(PanelExt { flags_ext0: panel_ext_flags::SHORT_WINMON, eeprom_flags: 0 }),
        },
        ..switch_on_31_5a()
    };
    mk2.send_panel_state(&short).unwrap();
    assert_eq!(mk2.link().mode(), WinmonMode::Short);
    assert_eq!(mk2.read_setting(2).unwrap().raw, 2880);
}

#[test]
fn panel_state_can_ask_for_leds_on_every_frame() {
    let mut mk2 = unlocked(sim(), "panel-led");
    let state = PanelState { flags: panel_flags::APPEND_LED, ..switch_on_31_5a() };
    mk2.send_panel_state(&state).unwrap();
    assert!(mk2.link().appends_led());
    assert_eq!(mk2.device_state().unwrap().describe(), "Charge Float");
    assert_eq!(mk2.read_setting(2).unwrap().raw, 2880);
}

#[test]
fn forwarded_panel_frames_are_kept() {
    let mut s = sim();
    s.panel_frame = Some(vec![0x53, 0xC0, 0x10]);
    let mut mk2 = unlocked(s, "panel-forward");
    let state = PanelState { flags: panel_flags::FORWARD_PANEL_FRAMES, ..switch_on_31_5a() };
    mk2.send_panel_state(&state).unwrap();
    mk2.led_status().unwrap();
    let panels = mk2.panel_frames();
    assert_eq!(panels.len(), 1);
    assert_eq!(panels[0].amps(), Some(12.0));
}

#[test]
fn reserved_panel_flag_is_refused_before_any_frame() {
    let mut mk2 = unlocked(sim(), "panel-reserved");
    let e = mk2.send_panel_state(&PanelState { flags: 1 << 2, ..switch_on_12a() });
    assert!(matches!(e, Err(WriteError::Refused(Refusal::ReservedPanelFlag))), "{e:?}");
    assert!(mk2.link().write_attempts().is_empty());
}

fn every_state_change(mk2: &mut Mk2<SimMulti>) -> Vec<WriteError> {
    vec![
        mk2.reset_devices(0).unwrap_err(),
        mk2.send_bol(&BolLimits { charge_voltage: Some(5600), ..Default::default() }).unwrap_err(),
        mk2.send_panel_state(&switch_on_12a()).unwrap_err(),
        mk2.write_setting_via_id(2, 2840, false).unwrap_err(),
        mk2.write_ram_var_via_id(13, 100).unwrap_err(),
        mk2.write_setting(2, 2840).unwrap_err(),
        mk2.write_ram_var(13, 100).unwrap_err(),
    ]
}

#[test]
fn every_state_change_is_refused_without_an_identified_device() {
    let mut s = sim();
    s.system.mk2_version = MK3_VERSION;
    let mut mk2 = Mk2::new(s);
    mk2.select_address(0).unwrap();
    for e in every_state_change(&mut mk2) {
        assert!(matches!(e, WriteError::NotIdentified), "{e}");
    }
    assert!(mk2.link().write_attempts().is_empty());
    assert!(mk2.link().resets().is_empty() && mk2.link().panel_states().is_empty());
}

#[test]
fn every_state_change_is_refused_without_a_snapshot() {
    let mut s = sim().with_mode(WinmonMode::Long);
    s.system.mk2_version = MK3_VERSION;
    let mut mk2 = identified(s);
    mk2.detect_winmon_mode().unwrap();
    for e in every_state_change(&mut mk2) {
        assert!(matches!(e, WriteError::NoSnapshot), "{e}");
    }
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn every_state_change_is_refused_for_unknown_firmware() {
    let mut s = sim();
    s.devices.get_mut(&0).unwrap().firmware = 9_999_459;
    let mut mk2 = unlocked(s, "unknown-fw");
    for e in every_state_change(&mut mk2) {
        assert!(matches!(e, WriteError::UnknownFirmware(9_999_459)), "{e}");
    }
    assert!(mk2.link().write_attempts().is_empty());
}
