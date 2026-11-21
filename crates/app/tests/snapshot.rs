use inverter_config::snapshot::{FORMAT, Snapshot, VERSION};

const DOC: &str = include_str!("../../../docs/snapshot.md");

fn example() -> &'static str {
    let start = DOC.find("```toml\n").expect("docs/snapshot.md has a toml example") + 8;
    let len = DOC[start..].find("```").expect("example is closed");
    &DOC[start..start + len]
}

#[test]
fn the_documented_example_opens() {
    let s = Snapshot::parse(example()).unwrap();
    assert_eq!((s.format.as_str(), s.version), (FORMAT, VERSION));
    assert_eq!(s.devices[0].firmware, 2_629_459);
    let ubat = s.devices[0].settings.iter().find(|x| x.id == 2).unwrap();
    assert_eq!(ubat.reading().value(), 28.8);
}

#[test]
fn another_version_is_refused() {
    let text = example().replace("version = 1", "version = 2");
    let e = Snapshot::parse(&text).unwrap_err();
    assert!(e.contains("version 2 is not known"), "{e}");
}

#[test]
fn a_value_that_disagrees_with_raw_is_refused() {
    let text = example().replace("value = 28.8", "value = 29.8");
    assert!(Snapshot::parse(&text).unwrap_err().contains("does not match raw"));
}

#[test]
fn a_flag_that_disagrees_with_raw_is_refused() {
    let text = example().replacen("on = true", "on = false", 1);
    assert!(Snapshot::parse(&text).unwrap_err().contains("flag 5 does not match raw"));
}

#[test]
fn an_unknown_setting_is_refused() {
    let text = example().replace("id = 2\n", "id = 99\n");
    assert!(Snapshot::parse(&text).unwrap_err().contains("setting 99 is not in the VE.Bus table"));
}
