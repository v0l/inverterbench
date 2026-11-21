use std::time::Duration;
use vebus::client::Mk2;
use vebus::link::Link;
use vebus::rvms::{Rvms, RvmsError};
use vebus::table::table;

const FIXTURE: &[u8] = include_bytes!("data/reference.rvms");

fn reference() -> Rvms {
    Rvms::parse(FIXTURE).unwrap()
}

#[test]
fn reads_the_header_and_both_units() {
    let r = reference();
    assert_eq!(r.ve_configure_version, "1.33");
    assert_eq!(r.units.len(), 2);
    assert_eq!(r.units[0].firmware, 0x0028_0846);
    assert_eq!(r.units[1].firmware, 0x0028_0846);
    assert_eq!(r.info.len(), 63);
    assert!([13, 14, 49].iter().all(|id| !r.info.contains_key(id)));
}

#[test]
fn setting_info_matches_the_table_scales() {
    let r = reference();
    let ubat_abs = r.info[&2];
    assert_eq!(
        (ubat_abs.sc, ubat_abs.offset, ubat_abs.minimum, ubat_abs.maximum),
        (-100, 0, 4800, 6400)
    );
    let low_pre_alarm = r.info[&63];
    assert_eq!(low_pre_alarm.offset, i16::MIN);
    assert_eq!(table().setting(63).unwrap().raw_bias, 32768);
    assert_eq!(r.info[&44].default, 180);
}

#[test]
fn values_read_as_the_user_knows_them() {
    let r = reference();
    let unit = &r.units[0];
    assert!((r.info[&2].display(unit.settings[&2]) - 56.8).abs() < 1e-9);
    assert_eq!(r.info[&3].display(unit.settings[&3]), 54.0);
    assert_eq!(r.info[&5].display(unit.settings[&5]), 230.0);
    assert_eq!(r.info[&64].display(unit.settings[&64]), 560.0);
}

#[test]
fn the_two_units_differ_only_where_a_unit_can() {
    let r = reference();
    let differing: Vec<u16> = r.units[0]
        .settings
        .iter()
        .filter(|(id, raw)| r.units[1].settings[id] != **raw)
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(differing, vec![6]);
}

#[test]
fn every_value_is_inside_the_limits_the_file_reports() {
    let r = reference();
    let flags_ok: Vec<_> = r.deviations().into_iter().filter(|d| d.id != 0).collect();
    assert_eq!(flags_ok, vec![]);
}

#[test]
fn a_flags_value_outside_its_supported_mask_is_reported() {
    let r = reference();
    let d = r.deviations();
    assert_eq!(d.iter().filter(|d| d.id == 0).count(), 2);
}

#[test]
fn units_feed_a_simulator_that_answers_reads() {
    let r = reference();
    let mut sim = r.sim();
    sim.set_timeout(Duration::from_millis(30)).unwrap();
    let mut mk2 = Mk2::new(sim);
    mk2.select_address(1).unwrap();
    let reading = mk2.read_setting(2).unwrap();
    assert_eq!(reading.raw, 5680);
    assert_eq!(reading.info.minimum, 4800);
    assert!((reading.value() - 56.8).abs() < 1e-9);
}

#[test]
fn the_simulator_from_a_file_refuses_writes() {
    let r = reference();
    let sim = r.sim();
    assert!(sim.write_attempts().is_empty());
}

#[test]
fn other_files_are_refused() {
    assert_eq!(Rvms::parse(b"").unwrap_err(), RvmsError::NotRvms);
    assert_eq!(
        Rvms::parse(b"\x1d\x00not the right header at all..").unwrap_err(),
        RvmsError::NotRvms
    );
    assert!(matches!(Rvms::parse(&FIXTURE[..300]), Err(RvmsError::Truncated(_))));
}
