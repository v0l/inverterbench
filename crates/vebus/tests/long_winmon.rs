use std::time::Duration;
use vebus::client::{Error, Mk2};
use vebus::command::{LongWinmon, Reply, Tag, WinmonMode, WinmonRead, request, wreply};
use vebus::frame::{Frame, decode_all};
use vebus::link::Link;
use vebus::scale::SettingInfo;
use vebus::sim::SimMulti;
use vebus::table::table;

fn sim(mode: WinmonMode) -> SimMulti {
    let mut sim = SimMulti::appendix2().with_mode(mode);
    sim.set_timeout(Duration::from_millis(30)).unwrap();
    sim
}

fn connected(mode: WinmonMode) -> Mk2<SimMulti> {
    let mut mk2 = Mk2::new(sim(mode));
    mk2.select_address(0).unwrap();
    assert_eq!(mk2.detect_winmon_mode().unwrap(), mode);
    mk2
}

fn all_ids() -> Vec<u16> {
    table().settings.iter().map(|d| d.id).collect()
}

#[test]
fn tagged_requests_follow_section_7_3() {
    let read = WinmonRead::RamVarInfo(4);
    assert_eq!(
        request::long(Tag::X, &read).encode().unwrap(),
        vec![0x05, 0xFF, b'X', 0x36, 0x04, 0x00, 0x6A]
    );
    assert_eq!(
        request::long(Tag::Y, &read).encode().unwrap(),
        vec![0x05, 0xFF, b'Y', 0x36, 0x04, 0x00, 0x69]
    );
    assert_eq!(
        request::long(Tag::Z, &read).encode().unwrap(),
        vec![0x05, 0xFF, b'Z', 0x36, 0x04, 0x00, 0x68]
    );
    assert_eq!(
        request::long_to(Tag::X, &read, 0x02).encode().unwrap(),
        vec![0x06, 0xFF, b'x', 0x36, 0x04, 0x00, 0x02, 0x47]
    );
    assert_eq!(request::long_to(Tag::Z, &read, 0x1F).data(), &[0x36, 0x04, 0x00, 0x1F]);
}

#[test]
fn tags_rotate_x_y_z() {
    assert_eq!(Tag::X.next(), Tag::Y);
    assert_eq!(Tag::Y.next(), Tag::Z);
    assert_eq!(Tag::Z.next(), Tag::X);
    assert_eq!(Tag::from_byte(b'y'), Some(Tag::Y));
    assert_eq!(Tag::from_byte(b'W'), None);
}

#[test]
fn read_ram_var_takes_up_to_six_ids() {
    let read = WinmonRead::RamVars(vec![0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(read.payload(), vec![0x30, 0, 1, 2, 3, 4, 5]);
    let one = request::long(Tag::X, &WinmonRead::RamVars(vec![13]));
    assert_eq!(one.data(), &[0x30, 0x0D]);
}

#[test]
fn long_replies_decode_per_section_7_3() {
    let version = Frame::mk2(b'X', &[0x82, 0x53, 0x1F, 0x28, 0x00, 0x00, 0x00]);
    let reply = LongWinmon::parse(&version).unwrap();
    assert_eq!((reply.tag, reply.code), (Tag::X, wreply::VERSION_PART0));
    assert_eq!(reply.u16_at(0), Some(0x1F53));
    assert_eq!(reply.u16_at(1), Some(0x0028));

    let info =
        Frame::mk2(b'Y', &[0x89, 0x9C, 0xFF, 0x00, 0x00, 0x40, 0x0B, 0x6C, 0x07, 0x80, 0x0C, 0x02]);
    let reply = LongWinmon::parse(&info).unwrap();
    assert_eq!(reply.values()[..5], [0xFF9C, 0, 2880, 1900, 3200]);
    assert_eq!(reply.data[10], 2);

    let ram = Frame::mk2(b'Z', &[0x8E, 0x9C, 0x7F, 0x00, 0x00]);
    assert_eq!(LongWinmon::parse(&ram).unwrap().values(), vec![0x7F9C, 0]);

    assert!(LongWinmon::parse(&Frame::mk2(b'x', &[0x82, 0, 0])).is_none());
    assert!(LongWinmon::parse(&Frame::mk2(b'W', &[0x82, 0, 0])).is_none());
    assert!(matches!(Reply::parse(&ram), Reply::Winmon { tag: b'Z', .. }));
}

#[test]
fn mode_is_detected_from_the_version_reply() {
    let short = connected(WinmonMode::Short);
    assert_eq!(short.winmon_mode(), WinmonMode::Short);
    let long = connected(WinmonMode::Long);
    assert_eq!(long.winmon_mode(), WinmonMode::Long);
}

#[test]
fn long_and_short_reads_agree() {
    let mut short = connected(WinmonMode::Short);
    let mut long = connected(WinmonMode::Long);
    assert_eq!(long.device_version().unwrap(), short.device_version().unwrap());
    assert_eq!(long.device_state().unwrap(), short.device_state().unwrap());
    for id in 0..=19u8 {
        let a = short.ram_var_info(id).unwrap();
        let b = long.ram_var_info(id).unwrap();
        assert_eq!(a, b, "ram info {id}");
    }
    for id in [0u16, 2, 6, 10, 64, 65] {
        let a = short.setting_info(id).unwrap();
        let b = long.setting_info(id).unwrap().map(|i| SettingInfo { access_level: None, ..i });
        assert_eq!(a, b, "setting info {id}");
    }
    assert_eq!(long.read_setting_raw(2).unwrap(), 2880);
    assert!(matches!(long.read_setting_raw(10), Err(Error::NotSupported("setting", 10))));
    assert_eq!(long.read_ram_var_raw(4).unwrap(), short.read_ram_var_raw(4).unwrap());
}

#[test]
fn a_long_frame_settings_read_gives_the_short_frame_table() {
    let mut short = connected(WinmonMode::Short);
    let mut long = connected(WinmonMode::Long);
    let ids = all_ids();
    let a = short.read_settings(&ids).unwrap();
    let b = long.read_settings(&ids).unwrap();
    assert_eq!(a.len(), 17);
    let strip = |r: &vebus::SettingReading| {
        (r.id, r.raw, SettingInfo { access_level: None, ..r.info }, r.display())
    };
    assert_eq!(a.iter().map(strip).collect::<Vec<_>>(), b.iter().map(strip).collect::<Vec<_>>());
    assert!(b.iter().all(|r| r.info.access_level.is_some()));
}

#[test]
fn a_long_frame_settings_read_takes_fewer_round_trips() {
    let ids = all_ids();
    let mut short = connected(WinmonMode::Short);
    short.link_mut().reset_counters();
    short.read_settings(&ids).unwrap();
    let mut long = connected(WinmonMode::Long);
    long.link_mut().reset_counters();
    long.read_settings(&ids).unwrap();
    let (old, new) = (short.link().round_trips(), long.link().round_trips());
    let (old_bytes, new_bytes) = (
        short.link().bytes_sent() + short.link().bytes_received(),
        long.link().bytes_sent() + long.link().bytes_received(),
    );
    println!(
        "settings read, {} ids: short {old} round trips {old_bytes} bytes, long {new} round trips {new_bytes} bytes",
        ids.len()
    );
    let supported = 17;
    assert_eq!(old, ids.len() + supported);
    assert_eq!(new, ids.len().div_ceil(3) + supported.div_ceil(3));
    assert!(new * 2 < old);
    assert!(new_bytes < old_bytes);
}

#[test]
fn long_ram_reads_take_six_ids_per_request() {
    let mut long = connected(WinmonMode::Long);
    long.link_mut().reset_counters();
    let values = long.read_ram_vars(&[0, 1, 2, 3, 4, 5, 13]).unwrap();
    assert_eq!(long.link().round_trips(), 2);
    assert_eq!(values[4], (4, 2641));
    assert_eq!(values[6], (13, 170));
    let mut short = connected(WinmonMode::Short);
    assert_eq!(short.read_ram_vars(&[0, 1, 2, 3, 4, 5, 13]).unwrap(), values);
    assert!(matches!(long.read_ram_vars(&[4, 19]), Err(Error::NotSupported(..))));
}

#[test]
fn long_ram_scales_load_in_batches() {
    let mut long = connected(WinmonMode::Long);
    long.link_mut().reset_counters();
    long.load_ram_scales(0..=13).unwrap();
    assert_eq!(long.link().round_trips(), 5);
    let mut short = connected(WinmonMode::Short);
    short.load_ram_scales(0..=13).unwrap();
    assert_eq!(long.ram_scales(), short.ram_scales());
}

#[test]
fn replies_out_of_order_are_matched_by_tag() {
    let mut mk2 = Mk2::new(sim(WinmonMode::Long).with_reordered_replies());
    mk2.select_address(0).unwrap();
    mk2.detect_winmon_mode().unwrap();
    let reordered = mk2.read_settings(&all_ids()).unwrap();
    let mut plain = connected(WinmonMode::Long);
    assert_eq!(reordered, plain.read_settings(&all_ids()).unwrap());
}

#[test]
fn addressed_lowercase_commands_reach_another_device() {
    let mut s = sim(WinmonMode::Long);
    let mut other = s.devices[&0].clone();
    other.firmware = 2_629_460;
    s.devices.insert(2, other);
    s.write(&request::select_address(0).encode().unwrap()).unwrap();
    let mut buf = [0u8; 64];
    s.read(&mut buf).unwrap();
    let ask = request::long_to(Tag::Y, &WinmonRead::SoftwareVersion, 2);
    s.write(&ask.encode().unwrap()).unwrap();
    let n = s.read(&mut buf).unwrap();
    let frames = decode_all(&buf[..n]);
    let reply = LongWinmon::parse(&frames[0]).unwrap();
    assert_eq!(reply.tag, Tag::Y);
    assert_eq!(
        reply.u16_at(0).unwrap() as u32 | (reply.u16_at(1).unwrap() as u32) << 16,
        2_629_460
    );
}

#[test]
fn short_mode_answers_tagged_commands_with_short_frames() {
    let mut s = sim(WinmonMode::Short);
    s.write(&request::select_address(0).encode().unwrap()).unwrap();
    let mut buf = [0u8; 64];
    s.read(&mut buf).unwrap();
    s.write(&request::long(Tag::Z, &WinmonRead::RamVarInfo(4)).encode().unwrap()).unwrap();
    let n = s.read(&mut buf).unwrap();
    assert_eq!(&buf[..n], &[0x08, 0xFF, b'Z', 0x8E, 0x9C, 0x7F, 0x8F, 0x00, 0x00, 0x67]);
}

#[test]
fn a_silent_batch_falls_back_to_one_request_at_a_time() {
    let mut mk2 = connected(WinmonMode::Long);
    mk2.select_address(5).unwrap();
    assert!(matches!(mk2.read_settings(&[2, 3]), Err(Error::Timeout(_))));
    mk2.select_address(0).unwrap();
    assert_eq!(mk2.read_settings(&[2, 3]).unwrap().len(), 2);
}
