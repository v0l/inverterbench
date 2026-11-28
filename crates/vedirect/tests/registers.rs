use vedirect::hex::{HexFrame, Reply};
use vedirect::table::{ProductKind, RegisterValue, Role, parse_pid, table};

fn get_value(text: &str) -> Vec<u8> {
    match Reply::parse(&HexFrame::parse(text).unwrap()) {
        Reply::Get(r) | Reply::Set(r) | Reply::Async(r) => r.value,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_bundled_tables_parse_and_name_their_sources() {
    let t = table();
    assert!(t.source_text.contains("3.34"));
    assert!(t.source_mppt.contains("Rev 18"));
    assert!(t.source_bmv.contains("Rev 7"));
    assert!(t.mppt.registers.len() > 60, "{}", t.mppt.registers.len());
    assert!(t.bmv.registers.len() > 80, "{}", t.bmv.registers.len());
}

#[test]
fn register_ids_are_unique_and_groups_exist() {
    for set in [&table().mppt, &table().bmv] {
        let mut ids: Vec<u16> = set.registers.iter().map(|r| r.id).collect();
        ids.sort();
        let len = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), len, "duplicate register id");
        for r in &set.registers {
            assert!(set.group(&r.group).is_some(), "0x{:04X} names group {}", r.id, r.group);
            assert!(r.scale > 0.0, "0x{:04X}", r.id);
            if r.writable {
                assert_eq!(r.role, Role::Setting, "0x{:04X} is writable but not a setting", r.id);
            }
        }
    }
}

#[test]
fn product_ids_from_the_document() {
    let t = table();
    assert_eq!(t.product(0x0300).unwrap().name, "BlueSolar MPPT 70/15");
    assert!(t.product(0x0300).unwrap().phased_out);
    assert_eq!(t.product(0xA053).unwrap().kind, ProductKind::Mppt);
    assert_eq!(t.product(0x0203).unwrap().name, "BMV-700");
    assert_eq!(t.product(0xA381).unwrap().kind, ProductKind::Bmv);
    assert_eq!(t.product(0xA389).unwrap().name, "SmartShunt 500A/50mV");
    assert_eq!(t.product(0xA2A4).unwrap().kind, ProductKind::Inverter);
    assert_eq!(t.product(0xA110).unwrap().name, "SmartSolar MPPT RS 450/100");
    assert!(t.product(0x1234).is_none());
    assert_eq!(parse_pid("0xA053"), Some(0xA053));
    assert_eq!(parse_pid("0x203"), Some(0x0203));
}

#[test]
fn the_document_get_example_decodes_to_15_amps() {
    let r = table().mppt.register(0xEDF0).unwrap();
    let value = r.decode(&get_value(":7F0ED009600DB")).unwrap();
    assert_eq!(value, RegisterValue::Int(0x0096));
    assert_eq!(r.show(0x0096), "15.0 A");
    assert!(r.writable);
}

#[test]
fn the_bmv_capacity_examples_decode() {
    let r = table().bmv.register(0x1000).unwrap();
    assert_eq!(r.decode(&get_value(":7001000C80076")).unwrap(), RegisterValue::Int(200));
    assert_eq!(r.show(200), "200 Ah");
    assert_eq!(r.decode(&get_value(":7001000F40149")).unwrap(), RegisterValue::Int(500));
    assert_eq!((r.minimum, r.maximum, r.default), (Some(1.0), Some(9999.0), Some(200.0)));
}

#[test]
fn the_async_device_state_example_is_float() {
    let r = table().mppt.register(0x0201).unwrap();
    let RegisterValue::Int(raw) = r.decode(&get_value(":A0102000543")).unwrap() else { panic!() };
    assert_eq!(r.show(raw), "float");
}

#[test]
fn signed_registers_sign_extend() {
    let r = table().bmv.register(0xED8F).unwrap();
    assert_eq!(r.decode(&(-125i16).to_le_bytes()).unwrap(), RegisterValue::Int(-125));
    assert_eq!(r.show(-125), "-12.5 A");
    let c = table().bmv.register(0xED8C).unwrap();
    assert_eq!(c.decode(&(-12_345i32).to_le_bytes()).unwrap(), RegisterValue::Int(-12_345));
    assert_eq!(c.show(-12_345), "-12.345 A");
    let m = table().bmv.register(0xEEB8).unwrap();
    assert_eq!(m.decode(&(-9i16).to_le_bytes()).unwrap(), RegisterValue::Int(-9));
    assert_eq!(m.show(-9), "solar charger");
}

#[test]
fn wide_and_string_registers_decode() {
    let yield_ = table().mppt.register(0xEDDD).unwrap();
    assert_eq!(yield_.decode(&123_456u32.to_le_bytes()).unwrap(), RegisterValue::Int(123_456));
    assert_eq!(yield_.show(123_456), "1234.56 kWh");
    let serial = table().mppt.register(0x010A).unwrap();
    assert_eq!(
        serial.decode(b"HQ1328Y6TF6\0\0\0").unwrap(),
        RegisterValue::Text("HQ1328Y6TF6".into())
    );
}

#[test]
fn a_short_reply_is_an_error_not_a_value() {
    let r = table().mppt.register(0xEDDD).unwrap();
    assert!(r.decode(&[1, 2]).is_err());
}

#[test]
fn text_fields_carry_the_documented_units() {
    let t = table();
    let v = t.field("V").unwrap();
    assert_eq!(v.show("26201"), "26.20 V");
    assert_eq!(t.field("SOC").unwrap().show("1000"), "100.0 %");
    assert_eq!(t.field("TTG").unwrap().show("-1"), "infinite");
    assert_eq!(t.field("CS").unwrap().show("5"), "float");
    assert_eq!(t.field("CS").unwrap().show("42"), "unknown (42)");
    assert_eq!(t.field("AR").unwrap().show("5"), "low voltage, low SOC");
    assert_eq!(t.field("H20").unwrap().show("123"), "1.23 kWh");
    assert_eq!(t.field("T").unwrap().show("---"), "not available");
    assert_eq!(t.field("Alarm").unwrap().show("OFF"), "off");
    let mppt: Vec<&str> = t.fields_for(ProductKind::Mppt).map(|f| f.label.as_str()).collect();
    for want in ["V", "VPV", "PPV", "I", "CS", "H20", "ERR", "SER#"] {
        assert!(mppt.contains(&want), "{want} missing for the MPPT");
    }
    assert!(!mppt.contains(&"SOC"));
    let bmv: Vec<&str> = t.fields_for(ProductKind::Bmv).map(|f| f.label.as_str()).collect();
    for want in ["V", "I", "P", "CE", "SOC", "TTG", "H1", "H17"] {
        assert!(bmv.contains(&want), "{want} missing for the BMV");
    }
    assert!(!bmv.contains(&"VPV"));
}
