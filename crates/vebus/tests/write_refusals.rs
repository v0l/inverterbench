use vebus::scale::{RamVarInfo, SettingInfo};
use vebus::table::{Table, table};
use vebus::write::{Refusal, Target, WritePlan};

fn info(sc: i16, minimum: u16, maximum: u16) -> SettingInfo {
    SettingInfo { sc, offset: 0, default: minimum, minimum, maximum, access_level: None }
}

fn flags_info(mask: u16) -> SettingInfo {
    info(1, 0, mask)
}

const FLAGS0_NOW: u16 = 0x00A0;

fn plan_flags0(value: u16) -> Result<WritePlan, Refusal> {
    WritePlan::setting(table(), 0, value, FLAGS0_NOW, Some(&flags_info(0xFFFF)))
}

#[test]
fn not_promoted_flag_9_is_refused() {
    assert_eq!(plan_flags0(FLAGS0_NOW | 1 << 9), Err(Refusal::NotPromotedFlag(9)));
}

#[test]
fn not_promoted_flag_10_is_refused() {
    assert_eq!(plan_flags0(FLAGS0_NOW | 1 << 10), Err(Refusal::NotPromotedFlag(10)));
}

#[test]
fn not_promoted_flag_12_is_refused() {
    assert_eq!(plan_flags0(FLAGS0_NOW | 1 << 12), Err(Refusal::NotPromotedFlag(12)));
}

#[test]
fn clearing_a_not_promoted_flag_is_refused_too() {
    let now = FLAGS0_NOW | 1 << 12;
    let refused = WritePlan::setting(table(), 0, FLAGS0_NOW, now, Some(&flags_info(0xFFFF)));
    assert_eq!(refused, Err(Refusal::NotPromotedFlag(12)));
}

#[test]
fn a_not_promoted_flag_left_as_it_is_does_not_block_other_changes() {
    let now = FLAGS0_NOW | 1 << 9;
    let plan =
        WritePlan::setting(table(), 0, now | 1 << 8, now, Some(&flags_info(0xFFFF))).unwrap();
    assert_eq!(plan.value(), now | 1 << 8);
}

#[test]
fn not_promoted_refusal_does_not_depend_on_the_device_mask() {
    for mask in [0x0000u16, 0xFFFF] {
        let refused = WritePlan::setting(
            table(),
            0,
            FLAGS0_NOW | 1 << 10,
            FLAGS0_NOW,
            Some(&flags_info(mask)),
        );
        assert_eq!(refused, Err(Refusal::NotPromotedFlag(10)), "mask {mask:04X}");
    }
}

#[test]
fn every_unused_flag_is_refused() {
    let t = table();
    for bit in 35u8..=63 {
        let setting = t.flag_setting(bit).unwrap();
        let in_word = bit - setting.flags_base.unwrap();
        let refused = WritePlan::setting(t, setting.id, 1 << in_word, 0, Some(&flags_info(0xFFFF)));
        assert_eq!(refused, Err(Refusal::UnusedFlag(bit)), "bit {bit}");
    }
}

#[test]
fn promoted_flags_in_flags2_are_allowed() {
    let plan = WritePlan::setting(table(), 60, 0b011, 0b001, Some(&flags_info(0x0007))).unwrap();
    assert_eq!(plan.target(), Target::Setting(60));
}

#[test]
fn flag_the_device_does_not_support_is_refused() {
    let refused =
        WritePlan::setting(table(), 0, FLAGS0_NOW | 1 << 13, FLAGS0_NOW, Some(&flags_info(0x00FF)));
    assert_eq!(refused, Err(Refusal::UnsupportedFlag(13)));
}

#[test]
fn wave_check_without_its_inverse_is_refused() {
    let refused = plan_flags0(FLAGS0_NOW | 1 << 3);
    assert_eq!(refused, Err(Refusal::InconsistentInverseFlags { flag: 3, inverse: 7 }));
}

#[test]
fn wave_check_with_its_inverse_flipped_is_allowed() {
    let value = (FLAGS0_NOW | 1 << 3) & !(1 << 7);
    assert_eq!(plan_flags0(value).unwrap().value(), value);
}

#[test]
fn every_setting_id_outside_the_table_is_refused() {
    let t = table();
    for id in (66u16..=300).chain([0x00FF, 0x7FFF, 0xFFFF]) {
        let refused = WritePlan::setting(t, id, 1, 0, Some(&info(1, 0, 0xFFFF)));
        assert_eq!(refused, Err(Refusal::UnknownSetting(id)));
    }
}

#[test]
fn every_ram_var_outside_the_table_is_refused() {
    let t = table();
    let ram = RamVarInfo::new(1, 0).unwrap();
    for id in 20u8..=255 {
        assert_eq!(WritePlan::ram_var(t, id, 0, Some(&ram)), Err(Refusal::UnknownRamVar(id)));
    }
}

#[test]
fn write_without_device_info_is_refused() {
    assert_eq!(
        WritePlan::setting(table(), 2, 2880, 2840, None),
        Err(Refusal::SettingInfoMissing(2))
    );
    assert_eq!(WritePlan::ram_var(table(), 4, 1, None), Err(Refusal::RamVarInfoMissing(4)));
}

#[test]
fn setting_the_device_does_not_support_is_refused() {
    let refused = WritePlan::setting(table(), 2, 2880, 2840, Some(&info(0, 0, 0)));
    assert_eq!(refused, Err(Refusal::NotSupportedByDevice(2)));
}

#[test]
fn value_outside_the_device_range_is_refused() {
    let range = info(-100, 1900, 3200);
    for value in [0, 1899, 3201, u16::MAX] {
        let refused = WritePlan::setting(table(), 2, value, 2880, Some(&range));
        assert!(matches!(refused, Err(Refusal::OutOfRange { id: 2, .. })), "{value}");
    }
    assert!(WritePlan::setting(table(), 2, 3200, 2880, Some(&range)).is_ok());
}

#[test]
fn unchanged_value_is_refused() {
    assert_eq!(plan_flags0(FLAGS0_NOW), Err(Refusal::UnchangedValue(0)));
}

#[test]
fn a_table_without_the_flag_entries_treats_every_bit_as_unused() {
    let mut stripped = Table::parse(include_str!("../data/vebus.toml")).unwrap();
    stripped.flags.clear();
    let refused = WritePlan::setting(
        &stripped,
        0,
        FLAGS0_NOW | 1 << 8,
        FLAGS0_NOW,
        Some(&flags_info(0xFFFF)),
    );
    assert_eq!(refused, Err(Refusal::UnusedFlag(8)));
}

#[test]
fn nothing_in_the_crate_creates_an_unlocked_token() {
    let write = include_str!("../src/write.rs");
    assert_eq!(write.matches("#[cfg(test)]").count(), 1, "one test module, at the end");
    let (write_production, write_tests) = write.split_once("#[cfg(test)]").unwrap();
    assert!(write_tests.trim_start().starts_with("mod tests {"));
    assert!(write_tests.trim_end().ends_with('}'));
    let src = [
        include_str!("../src/client.rs"),
        include_str!("../src/client/token.rs").split("#[cfg(test)]").next().unwrap(),
        include_str!("../src/command.rs"),
        include_str!("../src/frame.rs"),
        include_str!("../src/info.rs"),
        include_str!("../src/link.rs"),
        include_str!("../src/rvms.rs"),
        include_str!("../src/scale.rs"),
        include_str!("../src/session.rs"),
        include_str!("../src/sim.rs"),
        include_str!("../src/special.rs"),
        include_str!("../src/table.rs"),
        include_str!("../src/transcript.rs"),
        write_production,
        include_str!("../src/lib.rs"),
        include_str!("../examples/probe.rs"),
    ]
    .concat();
    for file in [
        include_str!("../src/client.rs"),
        include_str!("../src/session.rs"),
        include_str!("../src/sim.rs"),
        include_str!("../src/special.rs"),
    ] {
        assert!(!file.contains("#[cfg(test)]"), "keep the guarded files free of test modules");
    }
    assert_eq!(
        src.matches("_sealed").count(),
        2,
        "only the struct definition and Unlocked::for_session may name the sealed field"
    );
    assert_eq!(
        src.matches("Unlocked { _sealed").count(),
        1,
        "only the struct definition and Unlocked::for_session may build an Unlocked"
    );
    assert_eq!(
        src.matches("for_session(").count(),
        2,
        "a definition and one caller of for_session"
    );
    assert_eq!(src.matches("issue(").count(), 2, "a definition and one place issuing a proof");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = std::fs::read_dir(dir).unwrap().count();
    assert_eq!(files, 15, "a new source file must be added to this check");
}
