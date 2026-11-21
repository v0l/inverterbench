use vebus::table::{FlagStatus, SettingSection, table};

#[test]
fn every_setting_id_from_the_document_is_present() {
    let t = table();
    let ids: Vec<u16> = t.settings.iter().map(|s| s.id).collect();
    assert_eq!(ids, (0..=65).collect::<Vec<_>>());
}

#[test]
fn every_ram_var_id_from_the_document_is_present() {
    let ids: Vec<u8> = table().ram_vars.iter().map(|v| v.id).collect();
    assert_eq!(ids, (0..=19).collect::<Vec<_>>());
}

#[test]
fn every_unit_reference_resolves() {
    let t = table();
    for s in &t.settings {
        assert!(t.unit(&s.unit).is_some(), "setting {} unit {}", s.id, s.unit);
    }
    for v in &t.ram_vars {
        assert!(t.unit(&v.unit).is_some(), "ram var {} unit {}", v.id, v.unit);
    }
}

#[test]
fn units_section_7_3_10_matches_the_document() {
    let t = table();
    assert_eq!(t.unit("voltage").unwrap().name, "Volt");
    assert_eq!(t.unit("current").unwrap().name, "Ampere");
    assert_eq!(t.unit("time").unwrap().name, "Minute");
    for key in ["voltage", "current", "time"] {
        assert_eq!(t.unit(key).unwrap().section, "7.3.10");
    }
}

#[test]
fn not_promoted_flags_are_exactly_9_10_and_12() {
    let t = table();
    let not_promoted: Vec<u8> =
        (0..=63).filter(|b| t.flag_status(*b) == FlagStatus::NotPromoted).collect();
    assert_eq!(not_promoted, vec![9, 10, 12]);
}

#[test]
fn flags_35_to_63_are_unused() {
    let t = table();
    assert_eq!((t.unused_flags.first, t.unused_flags.last), (35, 63));
    for bit in 35..=63 {
        assert_eq!(t.flag_status(bit), FlagStatus::Unused, "bit {bit}");
        assert!(t.flag(bit).is_none());
    }
    for bit in 0..35 {
        assert_ne!(t.flag_status(bit), FlagStatus::Unused, "bit {bit}");
    }
}

#[test]
fn wave_check_flags_are_linked_inverses() {
    let t = table();
    assert_eq!(t.flag(3).unwrap().inverse_of, Some(7));
    assert_eq!(t.flag(7).unwrap().inverse_of, Some(3));
}

#[test]
fn flag_bits_map_to_their_flag_settings() {
    let t = table();
    assert_eq!(t.flag_setting(0).unwrap().name, "Flags0");
    assert_eq!(t.flag_setting(15).unwrap().name, "Flags0");
    assert_eq!(t.flag_setting(31).unwrap().id, 1);
    assert_eq!(t.flag_setting(34).unwrap().id, 60);
    assert_eq!(t.flag_setting(63).unwrap().id, 61);
    assert_eq!(t.setting(1).unwrap().flag_bit(15), Some(31));
    assert_eq!(t.setting(2).unwrap().flag_bit(0), None);
}

#[test]
fn settings_fall_in_the_sections_of_7_3_13() {
    let t = table();
    let ids = |section: SettingSection| -> Vec<u16> {
        t.settings.iter().filter(|s| s.section() == section).map(|s| s.id).collect()
    };
    assert_eq!(ids(SettingSection::Flags), vec![0, 1, 60, 61]);
    let mut vs: Vec<u16> = (15..=43).chain(52..=59).collect();
    vs.push(62);
    assert_eq!(ids(SettingSection::VirtualSwitch), vs);
    let mut plain: Vec<u16> = (2..=14).chain(44..=51).collect();
    plain.extend([63, 64, 65]);
    assert_eq!(ids(SettingSection::Settings), plain);
}

#[test]
fn choices_and_special_settings_are_recorded() {
    let t = table();
    assert_eq!(t.setting(14).unwrap().choice(1), Some("Split phase 180"));
    assert_eq!(t.setting(15).unwrap().choice(2), Some("Use VS to ignore AC input"));
    assert_eq!(t.setting(63).unwrap().raw_bias, 0x8000);
    assert!(t.setting(50).unwrap().active_after_reset);
    assert_eq!(t.setting(2).unwrap().unit().symbol, "V");
    assert_eq!(t.ram_var(14).unwrap().unit().symbol, "W");
    assert!(t.ram_var(14).unwrap().signed);
}
