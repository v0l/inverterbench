#![cfg(feature = "writes")]

use inverterbench::logging;
use inverterbench::store::{Paths, Store};
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(state: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_inverterbench"))
        .arg("--state-dir")
        .arg(state)
        .args(args)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

fn write_snapshot(dir: &Path) -> PathBuf {
    let state = tempfile::tempdir().unwrap();
    let (ok, text) = run(state.path(), &["check", "--write", "2=2840"]);
    assert!(ok, "{text}");
    let from =
        std::fs::read_dir(state.path().join("snapshots")).unwrap().next().unwrap().unwrap().path();
    let to = dir.join(from.file_name().unwrap());
    std::fs::copy(from, &to).unwrap();
    to
}

#[test]
fn the_snapshot_folder_is_remembered_in_the_store() {
    use inverterbench::app::App;
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let paths = Paths::new(state.path());
    let mut app = App::new().with_store(Store::open(&paths).unwrap());
    app.open_snapshot(&write_snapshot(folder.path())).unwrap();
    let again = App::new().with_store(Store::open(&paths).unwrap());
    assert_eq!(again.snapshot_dir, folder.path());
}

#[test]
fn the_open_tab_is_a_window_setting_kept_in_the_store() {
    use inverterbench::app::{App, Tab};
    let state = tempfile::tempdir().unwrap();
    let paths = Paths::new(state.path());
    let mut app = App::new().with_store(Store::open(&paths).unwrap());
    assert_eq!(app.tab, Tab::Connection);
    app.tab = Tab::Compare;
    app.remember_tab();
    let (_, got) = run(state.path(), &["config", "get", "ui.tab"]);
    assert_eq!(got.trim(), "compare");
    let again = App::new().with_store(Store::open(&paths).unwrap());
    assert_eq!(again.tab, Tab::Compare);
}

#[test]
fn a_read_a_confirmed_write_and_a_refused_write_are_in_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path());

    let (ok, report) = run(dir.path(), &["check", "--json", "--write", "2=2840"]);
    assert!(ok, "{report}");
    assert!(report.contains("confirmed, previous 2880 read back 2840"), "{report}");

    let (ok, _) = run(dir.path(), &["check", "--write", "2=60000"]);
    assert!(!ok, "an out of range value must be refused");

    let log = logging::read_all(&paths);
    assert!(log.contains("read 17 settings from device 0"), "{log}");
    assert!(log.contains("write confirmed by the user: device 0 setting 2 to raw 2840"), "{log}");
    assert!(log.contains("2880 -> 2840 read back 2840"), "{log}");
    assert!(log.contains("write failed: device 0") || log.contains("write refused"), "{log}");
    assert!(dir.path().join("snapshots").exists());

    let (_, tail) = run(dir.path(), &["log", "tail", "-l", "3"]);
    assert_eq!(tail.trim_end().lines().count(), 3, "{tail}");
    let (_, path) = run(dir.path(), &["log", "path"]);
    assert!(Path::new(path.trim()).exists(), "{path}");
}

#[test]
fn config_set_get_export_import_and_log_level_work_headless() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    assert!(run(a.path(), &["config", "set", "snapshot.dir", "/somewhere"]).0);
    assert_eq!(run(a.path(), &["config", "get", "snapshot.dir"]).1.trim(), "/somewhere");
    let exported = a.path().join("export.toml");
    assert!(run(a.path(), &["config", "export", exported.to_str().unwrap()]).0);
    assert!(run(b.path(), &["config", "import", exported.to_str().unwrap()]).0);
    assert_eq!(run(b.path(), &["config", "get", "snapshot.dir"]).1.trim(), "/somewhere");
    assert!(run(b.path(), &["log", "level", "debug"]).0);
    assert_eq!(run(b.path(), &["log", "level"]).1.trim(), "debug");
    let (ok, text) = run(b.path(), &["config", "set", "nonsense", "1"]);
    assert!(!ok && text.contains("nonsense"), "{text}");
}

#[test]
fn nothing_secret_reaches_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, _) = run(dir.path(), &["check", "--write", "2=2840"]);
    assert!(ok);
    let log = logging::read_all(&Paths::new(dir.path()));
    let snapshot =
        std::fs::read_dir(dir.path().join("snapshots")).unwrap().next().unwrap().unwrap();
    let text = std::fs::read_to_string(snapshot.path()).unwrap();
    let serials: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("serial"))
        .filter_map(|l| l.split('"').nth(1))
        .collect();
    for serial in serials {
        assert!(!log.contains(serial), "serial {serial} reached the log");
    }
    assert!(!log.to_lowercase().contains("password"));
}
