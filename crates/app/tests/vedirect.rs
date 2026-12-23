use eframe::{egui_wgpu, wgpu};
#[cfg(not(feature = "writes"))]
use egui::accesskit::Role;
use egui_kittest::Harness;
#[cfg(not(feature = "writes"))]
use egui_kittest::kittest::NodeT;
use egui_kittest::kittest::Queryable;
use inverterbench::app::{App, State, Tab};
use inverterbench::worker::Source;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const DESKTOP: [f32; 2] = [1280.0, 800.0];
const PHONE: [f32; 2] = [390.0, 844.0];

fn renderer_without_vulkan_layers() -> egui_wgpu::WgpuSetup {
    let mut setup = egui_kittest::wgpu::default_wgpu_setup();
    if let egui_wgpu::WgpuSetup::CreateNew(new) = &mut setup {
        new.instance_descriptor.flags = wgpu::InstanceFlags::empty();
    }
    setup
}

fn harness(size: [f32; 2], app: App) -> Harness<'static, App> {
    let builder = Harness::builder().with_size(size).with_max_steps(16);
    let mut h = builder.wgpu_setup(renderer_without_vulkan_layers()).build_ui_state(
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

fn connected(size: [f32; 2], pick: Source) -> Harness<'static, App> {
    let mut h = harness(size, App::new());
    h.get_by_label("VE.Direct").click();
    h.run_steps(3);
    assert_eq!(h.state().pick, Source::SimulatorMppt, "VE.Direct picks its simulator");
    h.state_mut().pick = pick;
    h.get_by_label("connect").click();
    h.run_steps(2);
    wait_for(&mut h, "the VE.Direct simulator", |a| {
        a.devices.first().is_some_and(|d| d.live.is_some() && !d.settings.is_empty())
    });
    h
}

fn text(h: &Harness<'_, App>) -> String {
    fn walk(s: &egui::Shape, clip: egui::Rect, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) if s.visual_bounding_rect().intersects(clip) => {
                out.push(t.galley.text().to_string())
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        walk(&c.shape, c.clip_rect, &mut out);
    }
    out.join("\n")
}

fn overflow(h: &Harness<'_, App>, width: f32) -> Vec<String> {
    fn walk(s: &egui::Shape, clip: egui::Rect, width: f32, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => {
                let r = s.visual_bounding_rect();
                let window_clip = clip.right() >= width - 1.0;
                let shown = if window_clip { r } else { r.intersect(clip) };
                if shown.is_positive() && (shown.right() > width + 0.5 || shown.left() < -0.5) {
                    out.push(format!("{:?} at {shown:?}", t.galley.text()));
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, width, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        walk(&c.shape, c.clip_rect, width, &mut out);
    }
    out
}

fn shot(h: &mut Harness<'static, App>, name: &str) -> PathBuf {
    let dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"))
        .join("screens");
    std::fs::create_dir_all(&dir).unwrap();
    let image = h.render().expect("the wgpu renderer draws the frame");
    let path = dir.join(format!("{name}.png"));
    image.save(&path).unwrap();
    path
}

fn show_tab(h: &mut Harness<'static, App>, tab: Tab) {
    h.state_mut().tab = tab;
    h.run_steps(3);
}

#[test]
fn choosing_vedirect_offers_its_simulators_and_cable() {
    let mut h = harness(DESKTOP, App::new());
    h.get_by_label("VE.Direct").click();
    h.run_steps(3);
    assert_eq!(h.state().pick, Source::SimulatorMppt);
    let shown = text(&h);
    assert!(shown.contains("simulator, SmartSolar MPPT 75/15"), "{shown}");
    if h.state().ports.is_empty() {
        assert!(shown.contains("VE.Direct to USB cable"), "{shown}");
    }
    h.get_by_label("VE.Bus").click();
    h.run_steps(3);
    assert_eq!(h.state().pick, Source::Simulator);
}

#[test]
fn the_mppt_device_view_shows_panel_power_charge_state_and_yield() {
    for (size, name) in [(DESKTOP, "vedirect-mppt-1280x800"), (PHONE, "vedirect-mppt-390x844")] {
        let mut h = connected(size, Source::SimulatorMppt);
        let (ok, status) = h.state().status_line();
        assert!(ok, "{status}");
        assert!(status.contains("SmartSolar MPPT 75/15"), "{status}");
        assert!(status.contains("device 1.16"), "{status}");
        assert!(status.contains("float"), "{status}");
        show_tab(&mut h, Tab::Device);
        let shown = text(&h);
        for want in [
            "SMARTSOLAR MPPT 75/15",
            "PANEL VOLTAGE",
            "18.24 V",
            "PANEL POWER",
            "36 W",
            "CHARGE STATE",
            "float",
            "YIELD TODAY",
            "0.23 kWh",
            "13.80 V",
            "0xA053",
            "HQ1328Y6TF6",
        ] {
            assert!(shown.contains(want), "{name}: missing {want:?} in:\n{shown}");
        }
        let over = overflow(&h, size[0]);
        assert!(over.is_empty(), "{name} reaches past {}:\n{}", size[0], over.join("\n"));
        let path = shot(&mut h, name);
        eprintln!("rendered {}", path.display());
    }
}

#[test]
fn the_bmv_device_view_shows_state_of_charge() {
    for (size, name) in [(DESKTOP, "vedirect-bmv-1280x800"), (PHONE, "vedirect-bmv-390x844")] {
        let mut h = connected(size, Source::SimulatorBmv);
        show_tab(&mut h, Tab::Device);
        let shown = text(&h);
        for want in ["BMV-712 SMART", "STATE OF CHARGE", "100.0 %", "26.20 V", "infinite", "4.01"] {
            assert!(shown.contains(want), "{name}: missing {want:?} in:\n{shown}");
        }
        assert!(!shown.contains("PANEL POWER"));
        let over = overflow(&h, size[0]);
        assert!(over.is_empty(), "{name} reaches past {}:\n{}", size[0], over.join("\n"));
        let path = shot(&mut h, name);
        eprintln!("rendered {}", path.display());
    }
}

#[test]
fn the_vedirect_settings_table_is_read_only_and_grouped() {
    for (size, name) in
        [([1280.0, 2400.0], "vedirect-settings-1280"), ([390.0, 2400.0], "vedirect-settings-390")]
    {
        let mut h = connected(size, Source::SimulatorMppt);
        show_tab(&mut h, Tab::Settings);
        let shown = text(&h);
        for want in [
            "BATTERY SETTINGS",
            "Battery maximum current",
            "15.0 A",
            "Battery absorption voltage",
            "14.40 V",
            "0xEDF0",
            "PRODUCT INFORMATION",
        ] {
            assert!(shown.contains(want), "{name}: missing {want:?} in:\n{shown}");
        }
        assert!(shown.to_uppercase().contains("READ ONLY"), "{name}");
        assert!(!h.state().edit_offered_for_family(), "{name}: VE.Direct is never offered edit");
        let over = overflow(&h, size[0]);
        assert!(over.is_empty(), "{name}:\n{}", over.join("\n"));
        let path = shot(&mut h, name);
        eprintln!("rendered {}", path.display());
    }
}

#[test]
#[cfg(not(feature = "writes"))]
fn nothing_in_the_vedirect_settings_view_can_edit() {
    let mut h = connected([1280.0, 4000.0], Source::SimulatorMppt);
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
fn a_vedirect_snapshot_round_trips_through_the_app() {
    let mut h = connected(DESKTOP, Source::SimulatorBmv);
    let dir = tempfile::tempdir().unwrap();
    let saved = h.state_mut().save_in(dir.path()).unwrap();
    assert!(saved.file_name().unwrap().to_string_lossy().starts_with("vedirect-"));
    let text = std::fs::read_to_string(&saved).unwrap();
    assert!(text.contains("version = 2") && text.contains("family = \"vedirect\""), "{text}");
    assert!(text.contains("product_id = 41857"), "{text}");
    let read = h.state().devices[0].settings.clone();
    let mut offline = harness(DESKTOP, App::new());
    offline.state_mut().open_snapshot(&saved).unwrap();
    offline.run_steps(3);
    assert!(matches!(offline.state().state, State::File(_)));
    assert_eq!(offline.state().devices[0].settings, read);
    assert_eq!(offline.state().devices[0].unit.product, "BMV-712 Smart");
    show_tab(&mut offline, Tab::Settings);
    assert!(self::text(&offline).contains("200 Ah"));
}

#[test]
fn the_vedirect_live_values_keep_arriving() {
    let mut h = connected(DESKTOP, Source::SimulatorMppt);
    h.state_mut().devices[0].live = None;
    wait_for(&mut h, "a second live poll", |a| a.devices[0].live.is_some());
    assert_eq!(
        h.state().devices[0].live.as_ref().and_then(|l| l.reading("panel power")),
        Some("36 W")
    );
}

#[test]
fn a_vedirect_port_that_will_not_open_says_why() {
    let mut app = App::new();
    app.choose_family(device::Family::VeDirect);
    app.pick = Source::VeDirectPort("/dev/inverterbench-no-such-port".into());
    let mut h = harness(DESKTOP, app);
    h.get_by_label("connect").click();
    h.run_steps(2);
    wait_for(&mut h, "the port to fail", |a| matches!(a.state, State::Failed(_)));
    let (ok, status) = h.state().status_line();
    assert!(!ok);
    assert!(status.contains("could not open /dev/inverterbench-no-such-port"), "{status}");
}
