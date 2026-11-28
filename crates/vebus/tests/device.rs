use device::{Catalog, Device, Family, FlagStatus};
use std::time::Duration;
use vebus::link::Link;
use vebus::{CATALOG, SimMulti, VeBus};

fn vebus() -> VeBus<SimMulti> {
    let mut sim = SimMulti::appendix2();
    sim.set_timeout(Duration::from_millis(30)).unwrap();
    VeBus::new(sim)
}

#[test]
fn identify_reports_the_mk2_and_the_multi() {
    let identity = vebus().identify().unwrap();
    assert_eq!(identity.family, Family::VeBus);
    let interface = identity.interface.unwrap();
    assert_eq!((interface.name.as_str(), interface.firmware), ("mk2", 1_130_131));
    assert_eq!(identity.units.len(), 1);
    assert_eq!(identity.units[0].firmware, 2_629_459);
    assert_eq!(identity.units[0].state.as_deref(), Some("Charge Float"));
}

#[test]
fn settings_come_through_the_trait_with_flags() {
    let mut d = vebus();
    d.identify().unwrap();
    let settings = d.settings(0).unwrap();
    let ubat = settings.iter().find(|s| s.id == 2).unwrap();
    assert_eq!(ubat.display(), "28.80 V");
    assert_eq!((ubat.minimum, ubat.maximum), (Some(1900), Some(3200)));
    let flags0 = settings.iter().find(|s| s.id == 0).unwrap();
    assert_eq!(flags0.display(), "0x00A0");
    let not_promoted: Vec<u8> = flags0
        .flags
        .iter()
        .filter(|f| f.status == FlagStatus::NotPromoted)
        .map(|f| f.bit)
        .collect();
    assert_eq!(not_promoted, vec![9, 10, 12]);
}

#[test]
fn live_values_come_through_the_trait() {
    let mut d = vebus();
    d.identify().unwrap();
    let live = d.live(0).unwrap();
    assert_eq!(live.state.as_deref(), Some("Charge Float"));
    assert_eq!(live.reading("battery"), Some("26.4 V"));
    assert_eq!(live.reading("ac in"), Some("213.0 V"));
    assert!(live.indicators.iter().any(|i| i.name == "Mains" && i.on));
}

#[test]
fn a_snapshot_restores_through_the_catalog() {
    let mut d = vebus();
    let snapshot = d.snapshot("simulator").unwrap();
    assert_eq!(snapshot.version, device::snapshot::VERSION);
    let text = snapshot.to_toml().unwrap();
    let back = device::Snapshot::parse(&text, |_| &CATALOG as &dyn Catalog).unwrap();
    assert_eq!(back.devices[0].settings, snapshot.devices[0].settings);
}
