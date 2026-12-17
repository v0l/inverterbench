#![cfg(feature = "writes")]

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use inverterbench::app::{App, Tab};
use inverterbench::worker::Source;
use std::time::{Duration, Instant};
use vebus::Misbehaviour;

fn harness(app: App) -> Harness<'static, App> {
    let mut h = Harness::builder().with_size([1280.0, 2400.0]).with_max_steps(16).build_ui_state(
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

fn app_in(dir: &std::path::Path, pick: Source) -> App {
    let mut app = App::new();
    app.snapshot_dir = dir.to_path_buf();
    app.pick = pick;
    app.edit.allow_real = false;
    app
}

fn connected(app: App) -> Harness<'static, App> {
    let mut h = harness(app);
    h.get_by_label("connect").click();
    h.run_steps(2);
    wait_for(&mut h, "settings", |a| {
        a.devices.first().is_some_and(|d| d.live.is_some() && !d.settings.is_empty())
    });
    h.state_mut().tab = Tab::Settings;
    h.run_steps(3);
    h
}

fn click(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn text(h: &Harness<'_, App>) -> String {
    fn walk(s: &egui::Shape, out: &mut Vec<String>) {
        match s {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &h.output().shapes {
        walk(&c.shape, &mut out);
    }
    out.join("\n")
}

fn raw(h: &Harness<'_, App>, id: u16) -> i64 {
    h.state().settings().iter().find(|r| r.id == id).unwrap().raw
}

fn enter_edit(h: &mut Harness<'static, App>, id: u16, value: &str) {
    click(h, "edit mode");
    h.state_mut().edit.select(Some(id));
    h.run_steps(3);
    h.get_by_label("new value").click();
    h.get_by_label("new value").type_text(value);
    h.run_steps(3);
}

#[test]
fn edit_is_offered_for_the_simulator_with_a_banner() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = connected(app_in(dir.path(), Source::Simulator));
    assert!(h.state().edit_offered());
    assert!(text(&h).to_uppercase().contains("SIMULATOR ONLY"));
    click(&mut h, "edit mode");
    assert!(text(&h).to_uppercase().contains("RANGE"));
}

#[test]
fn a_real_port_is_not_offered_edit_without_the_env_var() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path(), Source::Port("/dev/inverterbench-no-such-port".into()));
    assert!(!app.edit_offered());
    app.edit.allow_real = true;
    assert!(!app.edit_offered());
}

#[test]
fn nothing_is_sent_before_the_confirm_modal_is_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = connected(app_in(dir.path(), Source::Simulator));
    enter_edit(&mut h, 2, "28.4");
    assert!(text(&h).contains("will write"));
    assert_eq!(h.state().edit.sent, 0);
    click(&mut h, "review change");
    assert!(h.state().edit.confirm.is_some());
    let shown = text(&h);
    assert!(shown.contains("28.80 V") && shown.contains("28.40 V"), "{shown}");
    assert!(shown.contains("device 0"), "{shown}");
    assert_eq!(h.state().edit.sent, 0);
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    click(&mut h, "cancel");
    assert!(h.state().edit.confirm.is_none());
    assert_eq!(h.state().edit.sent, 0);
    assert_eq!(raw(&h, 2), 2880);
}

#[test]
fn the_confirmation_fits_a_phone_with_old_new_range_and_target_whole() {
    for width in [390.0, 412.0] {
        let dir = tempfile::tempdir().unwrap();
        let mut h = connected(app_in(dir.path(), Source::Simulator));
        enter_edit(&mut h, 2, "28.4");
        click(&mut h, "review change");
        h.set_size(egui::vec2(width, 844.0));
        h.run_steps(3);
        let mut lines = Vec::new();
        for c in &h.output().shapes {
            collect(&c.shape, c.clip_rect, &mut lines);
        }
        let find = |what: &str| {
            lines
                .iter()
                .find(|(t, ..)| t.contains(what))
                .unwrap_or_else(|| panic!("{width}: {what:?} not painted"))
        };
        for what in ["28.80 V", "28.40 V", "to", "device 0 firmware"] {
            let (t, rows, full, clip) = find(what);
            assert_eq!(*rows, 1, "{width}: {t:?} wraps");
            assert!(
                full.left() >= -0.5
                    && full.right() <= width + 0.5
                    && full.right() <= clip.right() + 0.5,
                "{width}: {t:?} is cut at {full:?} clip {clip:?}"
            );
        }
        let (range, ..) = find(" to ");
        assert!(range.contains("V"), "{range}");
        click(&mut h, "cancel");
    }
}

fn collect(
    s: &egui::Shape,
    clip: egui::Rect,
    out: &mut Vec<(String, usize, egui::Rect, egui::Rect)>,
) {
    match s {
        egui::Shape::Text(t) => out.push((
            t.galley.text().to_string(),
            t.galley.rows.len(),
            s.visual_bounding_rect(),
            clip,
        )),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, clip, out)),
        _ => {}
    }
}

#[test]
fn an_out_of_range_value_cannot_be_reviewed() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = connected(app_in(dir.path(), Source::Simulator));
    enter_edit(&mut h, 2, "40");
    assert!(text(&h).contains("outside"), "{}", text(&h));
    h.get_by_label("review change").click();
    h.run_steps(3);
    assert!(h.state().edit.confirm.is_none());
}

#[test]
fn a_confirmed_write_saves_a_snapshot_then_reads_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = connected(app_in(dir.path(), Source::Simulator));
    enter_edit(&mut h, 2, "28.4");
    click(&mut h, "review change");
    click(&mut h, "write");
    wait_for(&mut h, "the write", |a| a.edit.log.iter().any(|(ok, _)| *ok) && a.edit.waiting == 0);
    assert_eq!(raw(&h, 2), 2840);
    let path = h.state().edit.snapshot.clone().expect("snapshot path");
    assert!(path.starts_with(dir.path()) && path.exists());
    let saved = inverterbench::snapshot::open(&path).unwrap();
    let ubat = saved.devices[0].settings.iter().find(|s| s.id == 2).unwrap();
    assert_eq!(ubat.raw, 2880);
    assert!(text(&h).contains("read back 28.40 V"), "{}", text(&h));
}

#[test]
fn restore_from_snapshot_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = connected(app_in(dir.path(), Source::Simulator));
    enter_edit(&mut h, 2, "28.4");
    click(&mut h, "review change");
    click(&mut h, "write");
    wait_for(&mut h, "the write", |a| a.edit.waiting == 0 && !a.edit.log.is_empty());
    click(&mut h, "restore from snapshot");
    let shown = text(&h);
    assert!(shown.contains("28.40 V") && shown.contains("28.80 V"), "{shown}");
    let sent = h.state().edit.sent;
    click(&mut h, "restore");
    wait_for(&mut h, "the restore", |a| a.edit.log.len() == 2 && a.edit.waiting == 0);
    assert!(h.state().edit.sent > sent);
    assert_eq!(raw(&h, 2), 2880);
}

#[test]
fn a_dropped_write_shows_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = connected(app_in(dir.path(), Source::SimulatorFaulty(Misbehaviour::DropWrite)));
    enter_edit(&mut h, 2, "28.4");
    click(&mut h, "review change");
    click(&mut h, "write");
    wait_for(&mut h, "the failure", |a| a.edit.log.iter().any(|(ok, _)| !*ok));
    assert_eq!(raw(&h, 2), 2880);
    let (_, line) = h.state().edit.log.last().unwrap().clone();
    assert!(line.contains("read back"), "{line}");
}

#[test]
fn after_a_write_the_selection_stays_and_shows_the_new_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = connected(app_in(dir.path(), Source::Simulator));
    enter_edit(&mut h, 2, "28.4");
    click(&mut h, "review change");
    click(&mut h, "write");
    wait_for(&mut h, "the write", |a| a.edit.log.iter().any(|(ok, _)| *ok) && a.edit.waiting == 0);
    h.run_steps(5);
    assert_eq!(h.state().edit.setting, Some(2));
    let shown = text(&h);
    assert!(shown.contains("2 UBatAbsorption"), "{shown}");
    assert!(shown.contains("28.40 V"), "{shown}");
    assert!(!shown.contains("already has this value"), "{shown}");
    assert!(!shown.contains("outside"), "{shown}");
    assert!(h.state().edit.log.iter().all(|(ok, _)| *ok));
}

#[test]
fn not_promoted_and_unused_bits_are_disabled_with_the_reason() {
    use inverterbench::edit::{FlagControl, flag_control};
    let dir = tempfile::tempdir().unwrap();
    let h = connected(app_in(dir.path(), Source::Simulator));
    let flags0 = h.state().readings().into_iter().find(|r| r.id == 0).unwrap();
    for bit in [9, 10, 12] {
        assert!(
            matches!(flag_control(&flags0, bit), FlagControl::Disabled(w) if w.contains("not promoted"))
        );
    }
    assert_eq!(flag_control(&flags0, 5), FlagControl::Editable);
    let flags2 = h.state().readings().into_iter().find(|r| r.id == 60).unwrap();
    assert!(matches!(flag_control(&flags2, 3), FlagControl::Disabled(w) if w.contains("unused")));
}
