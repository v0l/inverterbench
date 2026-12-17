#[cfg(not(feature = "writes"))]
use egui::accesskit::Role;
use egui_kittest::Harness;
#[cfg(not(feature = "writes"))]
use egui_kittest::kittest::NodeT;
use egui_kittest::kittest::Queryable;
use inverterbench::app::{App, State, Tab};
use inverterbench::rows::{self, Badge, Kind};
use inverterbench::worker::Source;
use std::time::{Duration, Instant};

const SIM_SETTINGS: [u16; 17] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 44, 46, 60, 64];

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

fn wait_for(h: &mut Harness<'static, App>, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(h.state()) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
        h.step();
    }
    h.run_steps(3);
}

fn connected(size: [f32; 2]) -> Harness<'static, App> {
    let mut h = harness(size, App::new());
    h.get_by_label("connect").click();
    h.run_steps(2);
    wait_for(&mut h, "settings from the simulator", |a| {
        a.devices.first().is_some_and(|d| d.live.is_some() && !d.settings.is_empty())
    });
    h
}

fn painted(h: &Harness<'_, App>) -> Vec<(String, egui::Rect)> {
    painted_with_clip(h).into_iter().map(|(t, r, _)| (t, r)).collect()
}

fn painted_with_clip(h: &Harness<'_, App>) -> Vec<(String, egui::Rect, egui::Rect)> {
    fn walk(s: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect, egui::Rect)>) {
        match s {
            egui::Shape::Text(t) => {
                let full = s.visual_bounding_rect();
                if full.intersect(clip).is_positive() {
                    out.push((t.galley.text().to_string(), full.intersect(clip), full));
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        let clip = c.clip_rect;
        let mut shapes = Vec::new();
        walk(&c.shape, clip, &mut shapes);
        out.extend(shapes.into_iter().map(|(t, shown, full)| {
            let window_clip = clip.right() >= h.ctx.content_rect().right() - 1.0;
            (t, shown, if window_clip { full } else { shown })
        }));
    }
    out
}

fn text(h: &Harness<'_, App>) -> String {
    painted(h).into_iter().map(|(t, _)| t).collect::<Vec<_>>().join("\n")
}

fn show_tab(h: &mut Harness<'static, App>, tab: Tab) {
    h.state_mut().tab = tab;
    h.run_steps(3);
}

#[test]
fn the_app_never_connects_by_itself() {
    let mut h = harness([1280.0, 800.0], App::new());
    h.run_steps(5);
    assert!(!h.state().connected());
    assert_eq!(h.state().state, State::Idle);
    assert_eq!(h.state().pick, Source::Simulator);
    assert!(text(&h).contains("not connected"));
}

#[test]
fn the_device_view_shows_the_simulated_multi() {
    let mut h = connected([1280.0, 800.0]);
    let (ok, status) = h.state().status_line();
    assert!(ok, "{status}");
    assert!(status.contains("mk2 1130131"), "{status}");
    assert!(status.contains("device 2629459"), "{status}");
    assert!(status.contains("1 device"), "{status}");
    assert!(status.contains("Charge Float"), "{status}");
    show_tab(&mut h, Tab::Device);
    let shown = text(&h);
    for want in
        ["Charge Float", "26.4 V", "50.0 Hz", "213.0 V", "50.0 A", "2629459", "MAINS", "FLOAT"]
    {
        assert!(shown.contains(want), "missing {want:?} in:\n{shown}");
    }
}

#[test]
fn live_values_keep_arriving_on_the_timer() {
    let mut h = connected([1280.0, 800.0]);
    let first = h.state().devices[0].live.clone();
    h.state_mut().devices[0].live = None;
    wait_for(&mut h, "a second live poll", |a| a.devices[0].live.is_some());
    assert_eq!(h.state().devices[0].live, first);
}

#[test]
fn the_settings_table_has_the_rows_the_device_reports() {
    let mut h = connected([1280.0, 4000.0]);
    let ids: Vec<u16> = h.state().settings().iter().map(|s| s.id).collect();
    assert_eq!(ids, SIM_SETTINGS);
    show_tab(&mut h, Tab::Settings);
    let shown = text(&h);
    for want in [
        "UBatAbsorption",
        "28.80 V",
        "19.00 V",
        "32.00 V",
        "IMainsLimit (AC1)",
        "50.0 A",
        "Lowest acceptable UMains",
        "Battery capacity",
        "200 Ah",
        "Flags0",
        "0x00A0",
        "Disable Wave Check",
        "SETTINGS",
        "FLAGS",
    ] {
        assert!(
            shown.to_uppercase().contains(&want.to_uppercase()),
            "missing {want:?} in:\n{shown}"
        );
    }
    #[cfg(not(feature = "writes"))]
    assert!(shown.to_uppercase().contains("READ ONLY"));
    #[cfg(feature = "writes")]
    assert!(shown.to_uppercase().contains("SIMULATOR ONLY"));
}

#[test]
fn flags_9_10_and_12_carry_the_not_promoted_badge() {
    let mut h = connected([1280.0, 4000.0]);
    let group =
        rows::groups(h.state().settings()).into_iter().find(|g| g.title == "flags").unwrap();
    let flags = rows::rows(h.state().settings(), &group, "");
    let not_promoted: Vec<u8> = flags
        .iter()
        .filter_map(|r| match (r.kind, r.badge) {
            (Kind::Flag(bit), Some(Badge::NotPromoted)) => Some(bit),
            _ => None,
        })
        .collect();
    assert_eq!(not_promoted, vec![9, 10, 12]);
    let unused: Vec<u8> = flags
        .iter()
        .filter_map(|r| match (r.kind, r.badge) {
            (Kind::Flag(bit), Some(Badge::Unused)) => Some(bit),
            _ => None,
        })
        .collect();
    assert_eq!(unused, (35..48).collect::<Vec<u8>>());
    show_tab(&mut h, Tab::Settings);
    let shown = painted(&h);
    let badge_rows: Vec<f32> = shown
        .iter()
        .filter(|(t, _)| t == "NOT PROMOTED, DO NOT CHANGE")
        .map(|(_, r)| r.center().y)
        .collect();
    assert_eq!(badge_rows.len(), 3, "badges painted: {badge_rows:?}");
    for bit in [9, 10, 12] {
        let id = format!("bit {bit}");
        let (_, at) = shown.iter().find(|(t, _)| *t == id).unwrap_or_else(|| panic!("no {id}"));
        assert!(
            badge_rows.iter().any(|y| (y - at.center().y).abs() < 2.0),
            "{id} row has no badge"
        );
    }
    assert_eq!(shown.iter().filter(|(t, _)| t == "UNUSED, DO NOT CHANGE").count(), 13);
}

#[test]
#[cfg(not(feature = "writes"))]
fn nothing_in_the_settings_view_can_edit_a_setting() {
    let mut h = connected([1280.0, 4000.0]);
    show_tab(&mut h, Tab::Settings);
    let root = h.root();
    let mut inputs = Vec::new();
    let mut buttons = Vec::new();
    for node in root.children_recursive() {
        let n = node.accesskit_node();
        let label = n.label().unwrap_or_default();
        match n.role() {
            Role::TextInput | Role::MultilineTextInput => inputs.push(label),
            Role::Button => buttons.push(label),
            Role::SpinButton
            | Role::Slider
            | Role::CheckBox
            | Role::Switch
            | Role::ComboBox
            | Role::RadioButton => panic!("editable widget {:?} {label:?}", n.role()),
            _ => {}
        }
    }
    assert_eq!(inputs, vec!["filter settings".to_string()]);
    buttons.sort();
    assert_eq!(buttons, vec!["reload".to_string(), "save settings".to_string()]);
}

#[test]
fn the_filter_narrows_the_table() {
    let mut h = connected([1280.0, 4000.0]);
    h.state_mut().filter = "wave check".into();
    let groups = rows::all(h.state().settings(), "wave check");
    let names: Vec<String> =
        groups.iter().flat_map(|(_, r)| r.iter().map(|s| s.name.clone())).collect();
    assert_eq!(names, vec!["Flags0", "Disable Wave Check", "Inverse of Disable Wave Check"]);
    show_tab(&mut h, Tab::Settings);
    let shown = text(&h);
    assert!(!shown.contains("UBatAbsorption"));
    assert!(shown.contains("Disable Wave Check"));
}

#[test]
fn a_snapshot_round_trips() {
    let mut h = connected([1280.0, 800.0]);
    let dir = tempfile::tempdir().unwrap();
    let saved = h.state_mut().save_in(dir.path()).unwrap();
    let read = h.state().devices.clone();
    let text = std::fs::read_to_string(&saved).unwrap();
    assert!(text.contains("version = 2"), "{text}");
    assert!(text.contains("family = \"vebus\""), "{text}");
    assert!(text.contains("firmware = 2629459"), "{text}");
    assert!(text.contains("name = \"UBatAbsorption\""), "{text}");

    let mut offline = harness([1280.0, 800.0], App::new());
    offline.state_mut().open_snapshot(&saved).unwrap();
    offline.run_steps(3);
    let opened = &offline.state().devices;
    assert_eq!(opened.len(), read.len());
    assert_eq!(opened[0].firmware(), read[0].firmware());
    assert_eq!(opened[0].settings, read[0].settings);
    let values = |d: &inverterbench::app::Device| -> Vec<f64> {
        d.settings.iter().map(|s| s.value).collect()
    };
    assert_eq!(values(&opened[0]), values(&read[0]));
    assert!(matches!(offline.state().state, State::File(_)));
    assert!(!offline.state().connected());
    show_tab(&mut offline, Tab::Settings);
    assert!(self::text(&offline).contains("28.80 V"));
    let (_, status) = offline.state().status_line();
    assert!(status.contains("no device"), "{status}");
}

#[test]
fn a_ve_configure_file_opens_read_only() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../vebus/tests/data/reference.rvms");
    let mut h = harness([1280.0, 800.0], App::new());
    h.state_mut().open_snapshot(&path).unwrap();
    h.run_steps(3);
    assert_eq!(h.state().devices.len(), 2);
    assert!(matches!(h.state().state, State::File(_)));
    assert!(!h.state().connected());
    show_tab(&mut h, Tab::Settings);
    assert!(text(&h).contains("56.80 V"));
}

#[test]
fn save_settings_opens_the_folder_browser() {
    let mut h = connected([1280.0, 800.0]);
    show_tab(&mut h, Tab::Settings);
    h.get_by_label("save settings").click();
    h.run_steps(3);
    assert!(h.state().browsing());
    assert!(text(&h).contains("SAVE SETTINGS TO A FOLDER"));
}

#[test]
fn a_port_that_will_not_open_says_why() {
    let mut app = App::new();
    app.pick = Source::Port("/dev/inverterbench-no-such-port".into());
    let mut h = harness([1280.0, 800.0], app);
    h.get_by_label("connect").click();
    h.run_steps(2);
    wait_for(&mut h, "the port to fail", |a| matches!(a.state, State::Failed(_)));
    let (ok, status) = h.state().status_line();
    assert!(!ok);
    assert!(status.contains("could not open /dev/inverterbench-no-such-port"), "{status}");
    assert!(text(&h).contains("could not open /dev/inverterbench-no-such-port"));
    assert!(!h.state().connected());
}

#[test]
fn the_worker_reads_the_same_settings_over_long_frames() {
    use vebus::command::WinmonMode;
    use vebus::{Link, Mk2, SimMulti};
    let read = |mode: WinmonMode| {
        let mut sim = SimMulti::appendix2().with_mode(mode);
        sim.set_timeout(Duration::from_millis(30)).unwrap();
        let mut mk2 = Mk2::new(sim);
        mk2.select_address(0).unwrap();
        assert_eq!(mk2.detect_winmon_mode().unwrap(), mode);
        mk2.link_mut().reset_counters();
        let readings = inverterbench::worker::read_settings(&mut mk2).unwrap();
        let shown: Vec<(u16, String)> = readings.iter().map(|r| (r.id, r.display())).collect();
        (shown, mk2.link().round_trips())
    };
    let (short, short_trips) = read(WinmonMode::Short);
    let (long, long_trips) = read(WinmonMode::Long);
    assert_eq!(short, long);
    assert_eq!(short.iter().map(|(id, _)| *id).collect::<Vec<_>>(), SIM_SETTINGS);
    assert!(long_trips * 2 < short_trips, "{long_trips} vs {short_trips}");
}

#[test]
fn the_app_never_resets_sends_bol_or_panel_state() {
    let src = concat!(
        include_str!("../src/app.rs"),
        include_str!("../src/cli.rs"),
        include_str!("../src/diff.rs"),
        include_str!("../src/edit.rs"),
        include_str!("../src/edit_ui.rs"),
        include_str!("../src/lib.rs"),
        include_str!("../src/logging.rs"),
        include_str!("../src/main.rs"),
        include_str!("../src/rows.rs"),
        include_str!("../src/snapshot.rs"),
        include_str!("../src/store.rs"),
        include_str!("../src/worker.rs"),
    );
    for call in ["reset_devices", "send_bol", "send_panel_state", "via_id", "take_ram_snapshot"] {
        assert!(!src.contains(call), "the app must not call {call}");
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 12, "add a new source file to this check");
}

#[test]
fn disconnect_stops_the_link() {
    let mut h = connected([1280.0, 800.0]);
    show_tab(&mut h, Tab::Connection);
    h.get_by_label("disconnect").click();
    h.run_steps(3);
    assert!(!h.state().connected());
    assert!(h.state().devices.is_empty());
    assert_eq!(h.state().state, State::Idle);
}

fn overflow(h: &Harness<'_, App>, width: f32) -> Vec<String> {
    painted_with_clip(h)
        .into_iter()
        .filter(|(_, _, r)| r.right() > width + 0.5 || r.left() < -0.5)
        .map(|(t, _, r)| format!("{t:?} at {r:?}"))
        .collect()
}

#[test]
fn every_tab_fits_a_phone() {
    let (w, height) = (390.0, 844.0);
    let mut h = connected([w, height]);
    for tab in [Tab::Connection, Tab::Device, Tab::Settings, Tab::Compare] {
        show_tab(&mut h, tab);
        let over = overflow(&h, w);
        assert!(over.is_empty(), "{tab:?} reaches past {w}:\n{}", over.join("\n"));
    }
    let shown = painted(&h);
    let tab_at = |label: &str| {
        shown.iter().find(|(t, _)| t == label).map(|(_, r)| *r).unwrap_or_else(|| panic!("{label}"))
    };
    let (a, b, c) = (tab_at("CONNECTION"), tab_at("DEVICE 1"), tab_at("SETTINGS 17"));
    assert!(a.bottom() <= b.top() && b.bottom() <= c.top(), "tabs not stacked: {a:?} {b:?} {c:?}");
    assert!((a.left() - b.left()).abs() < 1.0 && (b.left() - c.left()).abs() < 1.0);
}

fn clipped_text(h: &Harness<'_, App>) -> Vec<String> {
    fn walk(s: &egui::Shape, clip: egui::Rect, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => {
                let full = s.visual_bounding_rect();
                if full.right() > clip.right() + 0.5 && clip.intersects(full) {
                    out.push(format!("{:?} {full:?} clip {clip:?}", t.galley.text()));
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        walk(&c.shape, c.clip_rect, &mut out);
    }
    out
}

#[test]
fn the_settings_rows_show_value_min_and_max_whole_on_a_phone() {
    for width in [390.0, 412.0] {
        let mut h = connected([width, 4000.0]);
        show_tab(&mut h, Tab::Settings);
        let all = text(&h);
        for t in ["UBatAbsorption", "28.80 V", "MIN", "MAX"] {
            assert!(all.contains(t), "{width}: {t:?} is not painted");
        }
        let clipped = clipped_text(&h);
        assert!(clipped.is_empty(), "{width}: clipped text:\n{}", clipped.join("\n"));
        let over = overflow(&h, width);
        assert!(over.is_empty(), "{}", over.join("\n"));
    }
}

#[test]
fn the_app_opens_at_phone_size_without_overflow() {
    let h = harness([390.0, 844.0], App::new());
    let over = overflow(&h, 390.0);
    assert!(over.is_empty(), "{}", over.join("\n"));
    assert!(text(&h).contains("not connected"));
}
