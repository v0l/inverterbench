use std::collections::BTreeMap;
use std::time::Duration;
use vebus::client::Mk2;
use vebus::command::{LongWinmon, Tag, WinmonMode};
use vebus::link::Link;
use vebus::sim::{Misbehaviour, SimMulti};
use vebus::table::table;
use vebus::write::{
    FailureCause, RAM_ONLY_MIN_FIRMWARE, Refusal, Restore, SnapshotReceipt, ViaIdPlan, WriteError,
    WritePlan, via_id_flags,
};

fn sim() -> SimMulti {
    let mut sim = SimMulti::appendix2().with_mode(WinmonMode::Long);
    sim.set_timeout(Duration::from_millis(20)).unwrap();
    sim
}

fn ready(sim: SimMulti, name: &str) -> Mk2<SimMulti> {
    let mut mk2 = Mk2::new(sim);
    mk2.select_address(0).unwrap();
    mk2.detect_winmon_mode().unwrap();
    mk2.device_version().unwrap();
    let path = std::env::temp_dir().join(format!("vebus-via-id-{name}.toml"));
    std::fs::write(&path, "snapshot").unwrap();
    let settings = BTreeMap::from([((0u8, 2u16), 2880u16), ((0, 6), 500)]);
    mk2.provide_snapshot(SnapshotReceipt { path, settings }).unwrap();
    mk2
}

fn absorption_plan(value: u16) -> WritePlan {
    let info = vebus::scale::SettingInfo {
        sc: -100,
        offset: 0,
        default: 2880,
        minimum: 1900,
        maximum: 3200,
        access_level: None,
    };
    WritePlan::setting(table(), 2, value, 2880, Some(&info)).unwrap()
}

#[test]
fn via_id_flags_follow_7_3_11() {
    let setting =
        ViaIdPlan::new(absorption_plan(2840), WinmonMode::Long, 2_629_459, false).unwrap();
    assert_eq!(setting.flags(), via_id_flags::SETTING);
    let ram_only =
        ViaIdPlan::new(absorption_plan(2840), WinmonMode::Long, 2_629_459, true).unwrap();
    assert_eq!(ram_only.flags(), via_id_flags::SETTING | via_id_flags::RAM_ONLY);
    let ram =
        WritePlan::ram_var(table(), 13, 100, vebus::scale::RamVarInfo::new(1, 0).as_ref()).unwrap();
    assert_eq!(ViaIdPlan::new(ram, WinmonMode::Long, 2_629_459, false).unwrap().flags(), 0);
}

#[test]
fn via_id_needs_long_winmon_frames() {
    let refused = ViaIdPlan::new(absorption_plan(2840), WinmonMode::Short, 2_629_459, false);
    assert_eq!(refused, Err(Refusal::NeedsLongWinmon));
}

#[test]
fn ram_only_needs_firmware_412() {
    let firmware = 2_629_000 + RAM_ONLY_MIN_FIRMWARE - 1;
    let refused = ViaIdPlan::new(absorption_plan(2840), WinmonMode::Long, firmware, true);
    assert_eq!(refused, Err(Refusal::RamOnlyNeedsFirmware(firmware)));
    assert!(ViaIdPlan::new(absorption_plan(2840), WinmonMode::Long, firmware, false).is_ok());
}

#[test]
fn via_id_write_sends_the_documented_bytes_and_reads_back() {
    let mut mk2 = ready(sim(), "ok");
    let done = mk2.write_setting_via_id(2, 2840, false).unwrap();
    assert_eq!((done.previous, done.read_back), (2880, 2840));
    assert_eq!(mk2.link().devices[&0].settings[&2], 2840);
    let sent = mk2.link().write_attempts().last().unwrap().clone();
    let bytes = sent.encode().unwrap();
    let tag = sent.command().unwrap();
    assert!(Tag::from_byte(tag).is_some() && tag.is_ascii_uppercase());
    assert_eq!(&bytes[..2], &[0x07, 0xFF]);
    assert_eq!(&bytes[3..8], &[0x37, 0x01, 0x02, 0x18, 0x0B]);
    assert_eq!(bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b)), 0);
}

#[test]
fn via_id_ram_write_reaches_the_simulator() {
    let mut mk2 = ready(sim(), "ram");
    mk2.load_ram_scales([13]).unwrap();
    let done = mk2.write_ram_var_via_id(13, 100).unwrap();
    assert_eq!((done.previous, done.read_back), (170, 100));
    assert_eq!(&mk2.link().write_attempts()[0].data()[..3], &[0x37, 0x00, 0x0D]);
}

#[test]
fn via_id_acknowledge_codes_decode() {
    let ok = vebus::frame::Frame::mk2(b'Y', &[0x88]);
    assert_eq!(LongWinmon::parse(&ok).unwrap().code, 0x88);
    let access = vebus::frame::Frame::mk2(b'Z', &[0x9B]);
    assert_eq!(LongWinmon::parse(&access).unwrap().code, 0x9B);
}

#[test]
fn via_id_out_of_range_is_refused_before_any_frame() {
    let mut mk2 = ready(sim(), "range");
    let e = mk2.write_setting_via_id(2, 4000, false).unwrap_err();
    assert!(matches!(e, WriteError::Refused(Refusal::OutOfRange { .. })), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn via_id_in_short_mode_is_refused_before_any_frame() {
    let mut s = sim().with_mode(WinmonMode::Short);
    s.set_timeout(Duration::from_millis(20)).unwrap();
    let mut mk2 = ready(s, "short");
    let e = mk2.write_setting_via_id(2, 2840, false).unwrap_err();
    assert!(matches!(e, WriteError::Refused(Refusal::NeedsLongWinmon)), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn via_id_ram_only_on_old_firmware_is_refused_before_any_frame() {
    let mut s = sim();
    s.devices.get_mut(&0).unwrap().firmware = 2_629_411;
    let mut mk2 = ready(s, "old");
    let e = mk2.write_setting_via_id(2, 2840, true).unwrap_err();
    assert!(matches!(e, WriteError::Refused(Refusal::RamOnlyNeedsFirmware(2_629_411))), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn via_id_dropped_write_is_reported_and_left_as_it_was() {
    let mut mk2 = ready(sim().misbehaving(Misbehaviour::DropWrite), "dropped");
    let WriteError::Failed(failure) = mk2.write_setting_via_id(2, 2840, false).unwrap_err() else {
        panic!()
    };
    assert_eq!(failure.cause, FailureCause::Mismatch);
    assert_eq!(failure.restore, Restore::NotNeeded);
    assert_eq!(mk2.link().devices[&0].settings[&2], 2880);
}

#[test]
fn via_id_wrong_read_back_is_restored_with_via_id() {
    let mut mk2 = ready(sim().misbehaving(Misbehaviour::WrongReadBack), "wrong");
    let WriteError::Failed(failure) = mk2.write_setting_via_id(2, 2840, false).unwrap_err() else {
        panic!()
    };
    assert_eq!(failure.found, Some(2841));
    assert_eq!(failure.restore, Restore::Restored);
    assert_eq!(mk2.link().devices[&0].settings[&2], 2880);
    assert!(mk2.link().write_attempts().iter().all(|f| f.data()[0] == 0x37));
}
