use std::collections::BTreeMap;
use std::time::Duration;
use vebus::client::Mk2;
use vebus::link::Link;
use vebus::sim::{Misbehaviour, SimMulti};
use vebus::write::{FailureCause, Refusal, Restore, SnapshotReceipt, WriteError};

fn sim() -> SimMulti {
    let mut sim = SimMulti::appendix2();
    sim.set_timeout(Duration::from_millis(20)).unwrap();
    sim
}

fn receipt_for(mk2: &mut Mk2<SimMulti>, name: &str) -> SnapshotReceipt {
    let mut settings = BTreeMap::new();
    for id in [0u16, 2, 5, 6, 60] {
        settings.insert((0u8, id), mk2.read_setting_raw(id).unwrap());
    }
    let path = std::env::temp_dir().join(format!("vebus-write-test-{name}.toml"));
    std::fs::write(&path, "snapshot").unwrap();
    SnapshotReceipt { path, settings }
}

fn ready(sim: SimMulti, name: &str) -> Mk2<SimMulti> {
    let mut mk2 = Mk2::new(sim);
    mk2.select_address(0).unwrap();
    mk2.device_version().unwrap();
    let receipt = receipt_for(&mut mk2, name);
    mk2.provide_snapshot(receipt).unwrap();
    mk2
}

#[test]
fn write_then_read_back_matches() {
    let mut mk2 = ready(sim(), "ok");
    let done = mk2.write_setting(2, 2840).unwrap();
    assert_eq!((done.previous, done.read_back), (2880, 2840));
    assert_eq!(mk2.read_setting_raw(2).unwrap(), 2840);
    assert_eq!(mk2.link().devices[&0].settings[&2], 2840);
}

#[test]
fn out_of_range_is_refused_before_any_frame() {
    let mut mk2 = ready(sim(), "range");
    let e = mk2.write_setting(2, 4000).unwrap_err();
    assert!(matches!(e, WriteError::Refused(Refusal::OutOfRange { .. })), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn unused_and_not_promoted_flags_are_refused() {
    let mut mk2 = ready(sim(), "flags");
    let e = mk2.write_setting(0, 0x00A0 | 1 << 9).unwrap_err();
    assert!(matches!(e, WriteError::Refused(Refusal::NotPromotedFlag(9))), "{e}");
    let e = mk2.write_setting(60, 1 << 3).unwrap_err();
    assert!(matches!(e, WriteError::Refused(Refusal::UnusedFlag(35))), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn no_snapshot_means_no_write() {
    let mut mk2 = Mk2::new(sim());
    mk2.select_address(0).unwrap();
    mk2.device_version().unwrap();
    let e = mk2.write_setting(2, 2840).unwrap_err();
    assert!(matches!(e, WriteError::NoSnapshot), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn an_unidentified_device_is_refused() {
    let mut mk2 = Mk2::new(sim());
    mk2.select_address(0).unwrap();
    let e = mk2.write_setting(2, 2840).unwrap_err();
    assert!(matches!(e, WriteError::NotIdentified), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn unknown_firmware_is_refused() {
    let mut s = sim();
    s.devices.get_mut(&0).unwrap().firmware = 99_000_001;
    let mut mk2 = Mk2::new(s);
    mk2.select_address(0).unwrap();
    mk2.device_version().unwrap();
    let e = mk2.write_setting(2, 2840).unwrap_err();
    assert!(matches!(e, WriteError::UnknownFirmware(_)), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn a_setting_missing_from_the_snapshot_is_refused() {
    let mut mk2 = ready(sim(), "missing");
    let e = mk2.write_setting(3, 2800).unwrap_err();
    assert!(matches!(e, WriteError::NotRead(_)), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn a_setting_can_be_written_twice() {
    let mut mk2 = ready(sim(), "twice");
    mk2.write_setting(2, 2840).unwrap();
    assert_eq!(mk2.write_setting(2, 2850).unwrap().previous, 2840);
}

#[test]
fn a_device_that_is_down_is_refused() {
    let mut s = sim();
    s.devices.get_mut(&0).unwrap().state = 0;
    let mut mk2 = ready(s, "down");
    let e = mk2.write_setting(2, 2840).unwrap_err();
    assert!(matches!(e, WriteError::DeviceNotReady(_)), "{e}");
    assert!(mk2.link().write_attempts().is_empty());
}

#[test]
fn a_dropped_write_is_reported() {
    let mut mk2 = ready(sim().misbehaving(Misbehaviour::DropWrite), "drop");
    let WriteError::Failed(f) = mk2.write_setting(2, 2840).unwrap_err() else {
        panic!("expected a failure");
    };
    assert_eq!(f.cause, FailureCause::Mismatch);
    assert_eq!(f.found, Some(2880));
    assert_eq!(f.restore, Restore::NotNeeded);
    assert_eq!(mk2.read_setting_raw(2).unwrap(), 2880);
}

#[test]
fn a_wrong_read_back_is_reported_and_restored() {
    let mut mk2 = ready(sim().misbehaving(Misbehaviour::WrongReadBack), "wrong");
    let WriteError::Failed(f) = mk2.write_setting(2, 2840).unwrap_err() else {
        panic!("expected a failure");
    };
    assert_eq!(f.cause, FailureCause::Mismatch);
    assert_eq!(f.found, Some(2841));
    assert_eq!(f.restore, Restore::Restored);
    assert_eq!(mk2.read_setting_raw(2).unwrap(), 2880);
    assert_eq!(mk2.link().applied_writes().len(), 2);
}

#[test]
fn a_restore_that_also_fails_is_reported() {
    let mut mk2 = ready(sim().always_misbehaving(Misbehaviour::WrongReadBack), "stuck");
    let WriteError::Failed(f) = mk2.write_setting(2, 2840).unwrap_err() else {
        panic!("expected a failure");
    };
    assert!(matches!(f.restore, Restore::Failed(_)), "{:?}", f.restore);
    assert!(f.to_string().contains("check the device"));
}

#[test]
fn a_device_that_goes_silent_mid_write_is_reported() {
    let mut mk2 = ready(sim().misbehaving(Misbehaviour::SilentMidWrite), "silent");
    let WriteError::Failed(f) = mk2.write_setting(2, 2840).unwrap_err() else {
        panic!("expected a failure");
    };
    assert!(matches!(f.cause, FailureCause::NoAcknowledge(_)), "{:?}", f.cause);
    assert_eq!(f.found, Some(2880));
    assert_eq!(f.restore, Restore::NotNeeded);
}

#[test]
fn a_ram_variable_write_reads_back() {
    let mut mk2 = ready(sim(), "ram");
    let done = mk2.write_ram_var(11, 1).unwrap();
    assert_eq!(done.read_back, 1);
}

#[test]
fn a_ram_write_to_an_unknown_variable_is_refused() {
    let mut mk2 = ready(sim(), "ramunknown");
    assert!(mk2.write_ram_var(200, 1).is_err());
    assert!(mk2.link().applied_writes().is_empty());
}
