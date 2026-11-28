use device::{Catalog, Device, Family, Link};
use std::time::{Duration, Instant};
use vedirect::hex::{HexFrame, RegisterFlags, Reply, request};
use vedirect::sim::{MPPT_ASYNC_EXAMPLE, SimVeDirect};
use vedirect::text::{Item, TextDecoder};
use vedirect::{CATALOG, VeDirect};

const FAST: Duration = Duration::from_millis(40);

fn fast(sim: SimVeDirect) -> SimVeDirect {
    let mut sim = sim.with_period(FAST);
    sim.set_timeout(Duration::from_millis(200)).unwrap();
    sim
}

fn read_all(sim: &mut SimVeDirect, for_: Duration) -> Vec<u8> {
    let deadline = Instant::now() + for_;
    let mut out = Vec::new();
    let mut buf = [0u8; 256];
    loop {
        let n = sim.read(&mut buf).unwrap();
        out.extend_from_slice(&buf[..n]);
        if Instant::now() >= deadline && n == 0 {
            return out;
        }
        if n == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn hex_replies(bytes: &[u8]) -> Vec<String> {
    let mut d = TextDecoder::new();
    d.push(bytes);
    d.drain()
        .into_iter()
        .filter_map(|i| match i {
            Item::Hex(h) => Some(h),
            _ => None,
        })
        .collect()
}

#[test]
fn the_simulator_sends_a_text_block_every_period() {
    let mut sim = SimVeDirect::mppt().with_period(Duration::from_millis(50));
    let bytes = read_all(&mut sim, Duration::from_millis(275));
    let mut d = TextDecoder::new();
    d.push(&bytes);
    let blocks = d.drain().into_iter().filter(|i| matches!(i, Item::Block(_))).count();
    assert!((5..=7).contains(&blocks), "{blocks} blocks in 275 ms at 50 ms");
    assert_eq!(vedirect::sim::TEXT_PERIOD, Duration::from_secs(1));
}

#[test]
fn the_simulators_answer_the_document_examples_byte_for_byte() {
    let cases: [(SimVeDirect, &[(&str, &str)]); 2] = [
        (
            SimVeDirect::mppt(),
            &[(":154", ":51641F9"), (":352", ":11641FD"), (":7F0ED0071", ":7F0ED009600DB")],
        ),
        (
            SimVeDirect::bmv(),
            &[
                (":154", ":501440B"),
                (":352", ":101440F"),
                (":451", ":181A330"),
                (":70010003E", ":7001000C80076"),
                (":8001000F40148", ":8001000F40148"),
                (":800100000003D", ":8001004010038"),
                (":70010003E", ":7001000F40149"),
            ],
        ),
    ];
    for (sim, exchanges) in cases {
        let mut sim = sim.without_text();
        for (ask, want) in exchanges {
            sim.write(format!("{ask}\n").as_bytes()).unwrap();
            let got: Vec<String> = hex_replies(&read_all(&mut sim, Duration::ZERO))
                .into_iter()
                .filter(|h| h != MPPT_ASYNC_EXAMPLE)
                .collect();
            assert_eq!(got, vec![want.to_string()], "reply to {ask}");
        }
    }
}

#[test]
fn the_mppt_sends_the_document_async_message_after_the_first_hex() {
    let mut sim = SimVeDirect::mppt().without_text();
    sim.write(b":154\n").unwrap();
    let got = hex_replies(&read_all(&mut sim, Duration::ZERO));
    assert_eq!(got, vec![":51641F9".to_string(), MPPT_ASYNC_EXAMPLE.to_string()]);
}

#[test]
fn a_bad_checksum_gets_the_documented_error() {
    let mut sim = SimVeDirect::mppt().without_text();
    sim.write(b":452\n").unwrap();
    let got = hex_replies(&read_all(&mut sim, Duration::ZERO));
    assert_eq!(got[0], ":4AAAAFD");
}

#[test]
fn an_unsupported_command_gets_the_documented_unknown() {
    let mut sim = SimVeDirect::mppt().without_text();
    sim.write(b":253\n").unwrap();
    let got = hex_replies(&read_all(&mut sim, Duration::ZERO));
    assert_eq!(got[0], ":3020050");
}

#[test]
fn setting_a_read_only_register_is_refused() {
    let mut sim = SimVeDirect::mppt().without_text();
    sim.write(request::set(0xEDBB, &1u16.to_le_bytes()).encode().as_bytes()).unwrap();
    let got = hex_replies(&read_all(&mut sim, Duration::ZERO));
    let Reply::Set(r) = Reply::parse(&HexFrame::parse(&got[0]).unwrap()) else { panic!() };
    assert_eq!(r.flags, RegisterFlags(RegisterFlags::NOT_SUPPORTED));
    assert_eq!(sim.device.registers[&0xEDBB], vedirect::table::RegisterValue::Int(1824));
}

#[test]
fn identify_finds_the_mppt_over_hex_and_text() {
    let mut d = VeDirect::new(fast(SimVeDirect::mppt()));
    let id = d.identify().unwrap();
    assert_eq!(id.family, Family::VeDirect);
    let unit = &id.units[0];
    assert_eq!(unit.product_id, Some(0xA053));
    assert_eq!(unit.product, "SmartSolar MPPT 75/15");
    assert_eq!(unit.version, "1.16");
    assert_eq!(unit.serial.as_deref(), Some("HQ1328Y6TF6"));
    assert_eq!(unit.state.as_deref(), Some("float"));
    assert_eq!(d.asyncs().len(), 1);
    assert_eq!(d.asyncs()[0].id, 0x0201);
}

#[test]
fn identify_finds_the_bmv() {
    let mut d = VeDirect::new(fast(SimVeDirect::bmv()));
    let unit = d.identify().unwrap().units.remove(0);
    assert_eq!(unit.product, "BMV-712 Smart");
    assert_eq!(unit.version, "4.01");
}

#[test]
fn mppt_live_values_come_from_the_text_frame() {
    let mut d = VeDirect::new(fast(SimVeDirect::mppt()));
    d.identify().unwrap();
    let live = d.live(0).unwrap();
    assert_eq!(live.state.as_deref(), Some("float"));
    assert_eq!(live.reading("panel voltage"), Some("18.24 V"));
    assert_eq!(live.reading("panel power"), Some("36 W"));
    assert_eq!(live.reading("yield today"), Some("0.23 kWh"));
    assert_eq!(live.reading("battery"), Some("13.80 V"));
    let primary: Vec<&str> =
        live.readings.iter().filter(|r| r.primary).map(|r| r.label.as_str()).collect();
    assert_eq!(primary, vec!["panel voltage", "panel power", "charge state", "yield today"]);
    assert!(live.indicators.iter().any(|i| i.name == "load" && i.on));
}

#[test]
fn bmv_live_values_show_state_of_charge() {
    let mut d = VeDirect::new(fast(SimVeDirect::bmv()));
    d.identify().unwrap();
    let live = d.live(0).unwrap();
    assert_eq!(live.reading("state of charge"), Some("100.0 %"));
    assert_eq!(live.reading("battery"), Some("26.20 V"));
    assert_eq!(live.reading("time to go"), Some("infinite"));
    assert_eq!(live.readings[0].label, "state of charge");
    assert!(live.indicators.iter().any(|i| i.name == "alarm" && !i.on && i.alarm));
}

#[test]
fn live_values_fall_back_to_hex_when_text_is_off() {
    let mut d = VeDirect::new(fast(SimVeDirect::mppt().without_text()));
    let unit = d.identify().unwrap().units.remove(0);
    assert_eq!(unit.product, "SmartSolar MPPT 75/15");
    let live = d.live(0).unwrap();
    assert_eq!(live.reading("panel voltage"), Some("18.24 V"));
    assert_eq!(live.reading("panel power"), Some("36.00 W"));
    assert_eq!(live.state.as_deref(), Some("float"));
}

#[test]
fn settings_are_read_with_units_scale_and_access() {
    let mut d = VeDirect::new(fast(SimVeDirect::mppt()));
    d.identify().unwrap();
    let settings = d.settings(0).unwrap();
    let max = settings.iter().find(|s| s.id == 0xEDF0).unwrap();
    assert_eq!(max.display(), "15.0 A");
    assert_eq!((max.scale, max.unit.as_str(), max.writable), (-10, "A", true));
    assert_eq!(max.group.title, "battery settings");
    let absorption = settings.iter().find(|s| s.id == 0xEDF7).unwrap();
    assert_eq!(absorption.display(), "14.40 V");
    let comp = settings.iter().find(|s| s.id == 0xEDF2).unwrap();
    assert_eq!(comp.display(), "-16.20 mV/K");
    let kind = settings.iter().find(|s| s.id == 0xEDF1).unwrap();
    assert_eq!(kind.display(), "user defined");
    let caps = settings.iter().find(|s| s.id == 0x0140).unwrap();
    assert!(!caps.writable);
    assert_eq!(caps.display(), "0x000010E5");
    assert!(!settings.iter().any(|s| s.id == 0xEDBB), "panel voltage is live data");
    assert!(!settings.iter().any(|s| s.id == 0xEDF4 + 0x100), "only registers the device has");
}

#[test]
fn bmv_settings_carry_the_documented_limits() {
    let mut d = VeDirect::new(fast(SimVeDirect::bmv()));
    d.identify().unwrap();
    let settings = d.settings(0).unwrap();
    let cap = settings.iter().find(|s| s.id == 0x1000).unwrap();
    assert_eq!(cap.display(), "200 Ah");
    assert_eq!((cap.minimum, cap.maximum, cap.default), (Some(1), Some(9999), Some(200)));
    let peukert = settings.iter().find(|s| s.id == 0x1005).unwrap();
    assert_eq!(peukert.display(), "1.25");
    assert_eq!((peukert.minimum, peukert.maximum), (Some(100), Some(150)));
    let buzzer = settings.iter().find(|s| s.id == 0xEEFC).unwrap();
    assert_eq!(buzzer.display(), "on");
}

#[test]
fn reading_settings_sends_only_get_ping_and_product_id() {
    let mut d = VeDirect::new(fast(SimVeDirect::mppt()));
    d.snapshot("simulator").unwrap();
    d.live(0).unwrap();
    let sim = d.link();
    assert!(sim.sets().is_empty(), "a read sent a set: {:?}", sim.sets());
    for r in sim.requests() {
        let frame = HexFrame::parse(r).unwrap();
        assert!([0x1, 0x4, 0x7].contains(&frame.command), "unexpected request {r}");
    }
}

#[test]
fn a_snapshot_round_trips_through_the_catalog() {
    for sim in [SimVeDirect::mppt(), SimVeDirect::bmv()] {
        let mut d = VeDirect::new(fast(sim));
        let snapshot = d.snapshot("simulator").unwrap();
        assert_eq!(snapshot.family, Family::VeDirect);
        let text = snapshot.to_toml().unwrap();
        assert!(text.contains("family = \"vedirect\""), "{text}");
        let back = device::Snapshot::parse(&text, |_| &CATALOG as &dyn Catalog).unwrap();
        assert_eq!(back.devices[0].settings, snapshot.devices[0].settings);
        assert_eq!(back.devices[0].product_id, snapshot.devices[0].product_id);
    }
}

#[test]
fn a_tampered_snapshot_is_refused() {
    let mut d = VeDirect::new(fast(SimVeDirect::mppt()));
    let text = d.snapshot("simulator").unwrap().to_toml().unwrap();
    let parse = |t: &str| device::Snapshot::parse(t, |_| &CATALOG as &dyn Catalog);
    let bad_value = text.replacen("value = 15.0", "value = 16.0", 1);
    assert!(parse(&bad_value).unwrap_err().contains("does not match raw"));
    let bad_id = text.replacen("id = 60912\n", "id = 1\n", 1);
    assert!(parse(&bad_id).unwrap_err().contains("not in the VE.Direct table"));
    let bad_pid = text.replacen("product_id = 41043", "product_id = 4660", 1);
    assert!(parse(&bad_pid).unwrap_err().contains("not in the VE.Direct table"));
}

#[test]
fn split_reads_and_interleaved_text_do_not_break_hex() {
    let whole = VeDirect::new(fast(SimVeDirect::mppt())).settings(0).unwrap();
    let mut d = VeDirect::new(fast(SimVeDirect::mppt().with_chunk(3)));
    let unit = d.identify().unwrap().units.remove(0);
    assert_eq!(unit.product_id, Some(0xA053));
    let settings = d.settings(0).unwrap();
    assert_eq!(settings, whole);
    assert!(settings.len() > 20, "{}", settings.len());
    assert_eq!(d.bad_blocks(), 0);
}

#[test]
fn a_silent_link_says_no_device() {
    struct Silent;
    impl Link for Silent {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Ok(0)
        }
        fn write(&mut self, _: &[u8]) -> std::io::Result<()> {
            Ok(())
        }
        fn timeout(&self) -> Duration {
            Duration::from_millis(20)
        }
        fn set_timeout(&mut self, _: Duration) -> std::io::Result<()> {
            Ok(())
        }
    }
    let e = VeDirect::new(Silent).identify().unwrap_err();
    assert!(e.to_string().contains("no VE.Direct device answered"), "{e}");
}
