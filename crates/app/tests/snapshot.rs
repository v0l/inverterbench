use device::Family;
use inverterbench::snapshot::{FORMAT, VERSION, parse};

const DOC: &str = include_str!("../../../docs/snapshot.md");
const V1: &str = include_str!("data/vebus-v1.toml");

fn examples_in(doc: &str) -> Vec<String> {
    let doc = doc.replace("\r\n", "\n");
    doc.match_indices("```toml\n")
        .map(|(at, _)| {
            let start = at + 8;
            let len = doc[start..].find("```").expect("example is closed");
            doc[start..start + len].to_string()
        })
        .collect()
}

fn examples() -> Vec<String> {
    examples_in(DOC)
}

#[test]
fn examples_are_found_in_a_crlf_checkout() {
    let crlf = DOC.replace("\r\n", "\n").replace('\n', "\r\n");
    assert_eq!(examples_in(&crlf), examples());
    assert!(examples().len() >= 2);
}

fn vebus_example() -> String {
    examples().remove(0)
}

fn vedirect_example() -> String {
    examples().remove(1)
}

#[test]
fn the_documented_vebus_example_opens() {
    let s = parse(&vebus_example()).unwrap();
    assert_eq!((s.format.as_str(), s.version, s.family), (FORMAT, VERSION, Family::VeBus));
    assert_eq!(s.interface_firmware, Some(1_130_131));
    assert_eq!(s.devices[0].firmware, 2_629_459);
    let ubat = s.devices[0].settings.iter().find(|x| x.id == 2).unwrap();
    assert_eq!(ubat.display(), "28.80 V");
}

#[test]
fn the_documented_vedirect_example_opens() {
    let s = parse(&vedirect_example()).unwrap();
    assert_eq!(s.family, Family::VeDirect);
    assert_eq!(s.devices[0].product_id, Some(0xA053));
    let max = s.devices[0].settings.iter().find(|x| x.id == 0xEDF0).unwrap();
    assert_eq!(max.display(), "15.0 A");
    assert_eq!(max.group.title, "battery settings");
    assert!(max.writable);
    let charger = s.devices[0].settings.iter().find(|x| x.id == 0xEDDF).unwrap();
    assert!(!charger.writable);
}

#[test]
fn version_1_files_still_open_as_vebus() {
    let s = parse(V1).unwrap();
    assert_eq!((s.version, s.family), (VERSION, Family::VeBus));
    assert_eq!(s.interface.as_deref(), Some("mk2"));
    assert_eq!(s.interface_firmware, Some(1_130_131));
    let flags = s.devices[0].settings.iter().find(|x| x.id == 0).unwrap();
    assert_eq!(flags.flags.len(), 16);
}

#[test]
fn another_version_is_refused() {
    let text = vebus_example().replace("version = 2\n", "version = 3\n");
    let e = parse(&text).unwrap_err();
    assert!(e.contains("version 3 is not known"), "{e}");
}

#[test]
fn a_value_that_disagrees_with_raw_is_refused() {
    let text = vebus_example().replace("value = 28.8", "value = 29.8");
    assert!(parse(&text).unwrap_err().contains("does not match raw"));
    let text = vedirect_example().replacen("value = 15.0", "value = 16.0", 1);
    assert!(parse(&text).unwrap_err().contains("does not match raw"));
}

#[test]
fn a_flag_that_disagrees_with_raw_is_refused() {
    let text = vebus_example().replacen("on = true", "on = false", 1);
    assert!(parse(&text).unwrap_err().contains("flag 5 does not match raw"));
}

#[test]
fn an_unknown_setting_is_refused() {
    let text = vebus_example().replace("id = 2\n", "id = 99\n");
    assert!(parse(&text).unwrap_err().contains("setting 99 is not in the VE.Bus table"));
    let text = vedirect_example().replace("id = 60912\n", "id = 1\n");
    assert!(parse(&text).unwrap_err().contains("register 0x0001 is not in the VE.Direct table"));
}

#[test]
fn a_vedirect_scale_that_differs_from_the_table_is_refused() {
    let text = vedirect_example().replacen("scale = -10", "scale = -100", 1).replacen(
        "value = 15.0",
        "value = 1.5",
        1,
    );
    assert!(parse(&text).unwrap_err().contains("differ from the table"));
}

#[test]
fn an_unknown_product_is_refused() {
    let text = vedirect_example().replace("product_id = 41043", "product_id = 4660");
    assert!(parse(&text).unwrap_err().contains("product 0x1234 is not in the VE.Direct table"));
}
