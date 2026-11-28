use device::{Family, Setting, Unit};
use egui_kittest::Harness;
use inverter_config::app::{App, Device, Side, Slot, Tab, family_mismatch};
use inverter_config::diff::{Change, diff};
use inverter_config::rows::Kind;
use inverter_config::worker::Source;
use std::time::{Duration, Instant};

type SettingReading = Setting;

fn harness(size: [f32; 2], app: App) -> Harness<'static, App> {
    let mut h = Harness::builder().with_size(size).with_max_steps(16).build_ui_state(
        |ui, app: &mut App| {
            egui_bench::install(ui.ctx());
            app.show(ui);
        },
        app,
    );
    h.run_steps(3);
    h
}

fn simulated() -> Vec<SettingReading> {
    simulated_from(Source::Simulator)
}

fn simulated_from(source: Source) -> Vec<SettingReading> {
    let mut app = App::new();
    app.choose_family(source.family());
    app.pick = source;
    let ctx = egui::Context::default();
    app.connect(&ctx);
    let deadline = Instant::now() + Duration::from_secs(20);
    while app.devices.first().is_none_or(|d| d.settings.is_empty()) {
        assert!(Instant::now() < deadline, "no settings from the simulator");
        std::thread::sleep(Duration::from_millis(10));
        app.poll();
    }
    app.settings().to_vec()
}

fn side(label: &str, settings: Vec<SettingReading>) -> Side {
    family_side(label, Family::VeBus, settings)
}

fn family_side(label: &str, family: Family, settings: Vec<SettingReading>) -> Side {
    Side {
        label: label.into(),
        family,
        devices: vec![Device {
            unit: Unit { firmware: 2_629_459, ..Unit::default() },
            live: None,
            settings,
            trouble: None,
        }],
    }
}

fn altered(base: &[SettingReading]) -> Vec<SettingReading> {
    let mut b = base.to_vec();
    b.iter_mut().find(|s| s.id == 2).unwrap().raw += 10;
    b.iter_mut().find(|s| s.id == 0).unwrap().raw ^= 1 << 3;
    for s in b.iter_mut() {
        s.value = s.scaled(s.raw);
        let raw = s.raw;
        for (i, f) in s.flags.iter_mut().enumerate() {
            f.on = raw & (1 << i) != 0;
        }
    }
    b.retain(|s| s.id != 64);
    b
}

fn shown(h: &Harness<'_, App>) -> String {
    let mut out = Vec::new();
    fn walk(s: &egui::Shape, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    for c in &h.output().shapes {
        walk(&c.shape, &mut out);
    }
    out.join("\n")
}

#[test]
fn a_changed_value_a_changed_flag_and_a_one_sided_setting_are_listed() {
    let base = simulated();
    let found = diff(&base, &altered(&base));
    let value = found.iter().find(|d| d.kind == Kind::Setting(2)).unwrap();
    assert_eq!((value.first.as_str(), value.second.as_str()), ("28.80 V", "28.90 V"));
    assert_eq!(value.change, Change::Changed);
    let flag = found.iter().find(|d| d.kind == Kind::Flag(3)).unwrap();
    assert_eq!((flag.first.as_str(), flag.second.as_str()), ("off", "on"));
    let lone = found.iter().find(|d| d.kind == Kind::Setting(64)).unwrap();
    assert_eq!(lone.change, Change::OnlyFirst);
    assert_eq!(lone.second, "");
    assert!(diff(&base, &base).is_empty());
}

#[test]
fn the_compare_tab_paints_the_diff_table() {
    let base = simulated();
    let mut app = App::new();
    app.tab = Tab::Compare;
    app.set_side(Slot::First, Some(side("backup.toml", base.clone())));
    app.set_side(Slot::Second, Some(side("other.toml", altered(&base))));
    let h = harness([1280.0, 800.0], app);
    let text = shown(&h);
    for want in [
        "UBatAbsorption",
        "28.80 V",
        "28.90 V",
        "Disable Wave Check",
        "on",
        "off",
        "Battery capacity",
        "ONLY IN FIRST",
        "CHANGED",
    ] {
        assert!(text.to_uppercase().contains(&want.to_uppercase()), "missing {want:?} in:\n{text}");
    }
}

#[test]
fn identical_sides_say_so() {
    let base = simulated();
    let mut app = App::new();
    app.tab = Tab::Compare;
    app.set_side(Slot::First, Some(side("a.toml", base.clone())));
    app.set_side(Slot::Second, Some(side("b.toml", base)));
    let h = harness([1280.0, 800.0], app);
    assert!(shown(&h).contains("the two sides hold the same settings"));
}

#[test]
fn a_ve_configure_file_compares_with_a_snapshot_of_itself_changed() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../vebus/tests/data/reference.rvms");
    let mut app = App::new();
    app.load_side(Slot::First, &path).unwrap();
    assert_eq!(app.first.as_ref().unwrap().devices.len(), 2);
    let second = app.first.clone().unwrap();
    app.set_side(Slot::Second, Some(second));
    assert_eq!(app.differences().unwrap(), vec![]);
    app.unit = 1;
    app.second.as_mut().unwrap().devices[1].settings[0].raw ^= 1;
    assert_eq!(app.differences().unwrap().len().min(1), 1);
}

#[test]
fn a_saved_snapshot_compares_with_a_modified_copy() {
    use inverter_config::snapshot::{DeviceRecord, Snapshot};
    let base = simulated();
    let device = |settings: &[SettingReading]| DeviceRecord {
        address: 0,
        firmware: 2_629_459,
        settings: settings.to_vec(),
        ..DeviceRecord::default()
    };
    let dir = std::env::var_os("COMPARE_FIXTURES").map(std::path::PathBuf::from);
    let temp = tempfile::tempdir().unwrap();
    let dir = dir.unwrap_or_else(|| temp.path().to_path_buf());
    let save = |name: &str, settings: &[SettingReading]| {
        let identity = device::Identity {
            family: Family::VeBus,
            interface: Some(device::Interface { name: "mk2".into(), firmware: 1_130_131 }),
            units: Vec::new(),
        };
        let s = Snapshot::new("simulator", &identity, vec![device(settings)]);
        let path = dir.join(name);
        std::fs::write(&path, s.to_toml().unwrap()).unwrap();
        path
    };
    let (a, b) = (save("backup.toml", &base), save("unit-b.toml", &altered(&base)));
    let mut app = App::new();
    app.load_side(Slot::First, &a).unwrap();
    app.load_side(Slot::Second, &b).unwrap();
    let found = app.differences().unwrap();
    assert!(found.iter().any(|d| d.kind == Kind::Setting(2) && d.second == "28.90 V"));
    assert!(found.iter().any(|d| d.kind == Kind::Flag(3)));
    assert!(found.iter().any(|d| d.change == Change::OnlyFirst));
}

#[test]
fn a_unit_missing_on_one_side_is_named() {
    let base = simulated();
    let mut app = App::new();
    app.tab = Tab::Compare;
    app.unit = 1;
    let two = Side {
        label: "pair.rvms".into(),
        family: Family::VeBus,
        devices: side("x", base.clone()).devices.into_iter().cycle().take(2).collect(),
    };
    app.set_side(Slot::First, Some(two));
    app.unit = 1;
    app.set_side(Slot::Second, Some(side("live.toml", base)));
    app.unit = 1;
    let h = harness([1280.0, 800.0], app);
    assert!(shown(&h).contains("live.toml has no unit 1"));
}

#[test]
fn a_bad_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.rvms");
    std::fs::write(&path, b"nope").unwrap();
    let mut app = App::new();
    assert!(app.load_side(Slot::First, &path).is_err());
    assert!(app.first.is_none());
}

#[test]
fn the_compare_tab_fits_a_phone() {
    let base = simulated();
    let mut app = App::new();
    app.tab = Tab::Compare;
    app.set_side(Slot::First, Some(side("a-long-backup-name-of-a-unit.toml", base.clone())));
    app.set_side(Slot::Second, Some(side("other.toml", altered(&base))));
    let h = harness([390.0, 844.0], app);
    let mut over = Vec::new();
    fn walk(s: &egui::Shape, clip: egui::Rect, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => {
                let r = s.visual_bounding_rect().intersect(clip);
                if r.is_positive() && (r.right() > 390.5 || r.left() < -0.5) {
                    out.push(format!("{:?} {r:?}", t.galley.text()));
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    for c in &h.output().shapes {
        walk(&c.shape, c.clip_rect, &mut over);
    }
    assert!(over.is_empty(), "{}", over.join("\n"));
}

fn save_vedirect(dir: &std::path::Path, name: &str, settings: &[Setting]) -> std::path::PathBuf {
    use inverter_config::snapshot::{DeviceRecord, Snapshot};
    let unit = Unit {
        version: "1.16".into(),
        firmware: 0x4116,
        product_id: Some(0xA053),
        product: "SmartSolar MPPT 75/15".into(),
        ..Unit::default()
    };
    let identity =
        device::Identity { family: Family::VeDirect, interface: None, units: Vec::new() };
    let s = Snapshot::new("MPPT simulator", &identity, vec![DeviceRecord::of(&unit, settings)]);
    let path = dir.join(name);
    std::fs::write(&path, s.to_toml().unwrap()).unwrap();
    path
}

#[test]
fn two_vedirect_snapshots_compare() {
    let base = simulated_from(Source::SimulatorMppt);
    let mut changed = base.clone();
    changed.iter_mut().find(|s| s.id == 0xEDF0).unwrap().raw = 100;
    let slot = changed.iter_mut().find(|s| s.id == 0xEDF0).unwrap();
    slot.value = slot.scaled(100);
    changed.retain(|s| s.id != 0xEDAB);
    let dir = tempfile::tempdir().unwrap();
    let a = save_vedirect(dir.path(), "mppt-a.toml", &base);
    let b = save_vedirect(dir.path(), "mppt-b.toml", &changed);
    let mut app = App::new();
    app.load_side(Slot::First, &a).unwrap();
    app.load_side(Slot::Second, &b).unwrap();
    assert_eq!(app.first.as_ref().unwrap().family, Family::VeDirect);
    let found = app.differences().unwrap();
    let max = found.iter().find(|d| d.kind == Kind::Setting(0xEDF0)).unwrap();
    assert_eq!((max.id.as_str(), max.name.as_str()), ("0xEDF0", "Battery maximum current"));
    assert_eq!((max.first.as_str(), max.second.as_str()), ("15.0 A", "10.0 A"));
    let load = found.iter().find(|d| d.kind == Kind::Setting(0xEDAB)).unwrap();
    assert_eq!(load.change, Change::OnlyFirst);
    assert_eq!(found.len(), 2, "{found:?}");
    app.tab = Tab::Compare;
    let h = harness([1280.0, 800.0], app);
    let text = shown(&h);
    assert!(text.contains("Battery maximum current") && text.contains("10.0 A"), "{text}");
}

#[test]
fn a_vebus_side_against_a_vedirect_side_is_refused_in_plain_words() {
    let vebus = simulated();
    let vedirect = simulated_from(Source::SimulatorMppt);
    let dir = tempfile::tempdir().unwrap();
    let b = save_vedirect(dir.path(), "mppt.toml", &vedirect);
    let mut app = App::new();
    app.tab = Tab::Compare;
    app.set_side(Slot::First, Some(side("multi.toml", vebus)));
    app.load_side(Slot::Second, &b).unwrap();
    let why = app.comparison().unwrap().unwrap_err();
    assert_eq!(why, family_mismatch(Family::VeBus, Family::VeDirect));
    assert!(why.contains("the first side is VE.Bus and the second is VE.Direct"), "{why}");
    assert!(app.differences().is_none());
    let h = harness([390.0, 844.0], app);
    let text = shown(&h);
    assert!(text.contains("CANNOT COMPARE"), "{text}");
    assert!(text.contains("These cannot be compared"), "{text}");
    assert!(!text.contains("Battery maximum current"), "no table for mixed families");
}
