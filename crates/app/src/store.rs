use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const VERSION: u32 = 1;
pub const KEYS: [(&str, &str); 3] = [
    ("snapshot.dir", "folder where saved settings snapshots are written and opened"),
    ("ui.tab", "the tab the window opens on: connection, device, settings or compare"),
    ("log.level", "log level: error, warn, info, debug or trace, RUST_LOG overrides it"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub state: PathBuf,
}

impl Paths {
    pub fn new(state: impl Into<PathBuf>) -> Paths {
        Paths { state: state.into() }
    }

    pub fn resolve() -> Paths {
        match std::env::var_os("INVERTERBENCH_STATE_DIR") {
            Some(dir) => Paths::new(dir),
            None => Paths::new(
                dirs::state_dir()
                    .or_else(dirs::data_local_dir)
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join("inverterbench"),
            ),
        }
    }

    pub fn store_file(&self) -> PathBuf {
        self.state.join("settings.toml")
    }

    pub fn seed_file(&self) -> PathBuf {
        self.state.join("config.toml")
    }

    pub fn log_dir(&self) -> PathBuf {
        self.state.join("logs")
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    values: BTreeMap<String, String>,
}

fn check_key(key: &str) -> Result<(), String> {
    if KEYS.iter().any(|(k, _)| *k == key) {
        return Ok(());
    }
    let known: Vec<&str> = KEYS.iter().map(|(k, _)| *k).collect();
    Err(format!("unknown setting {key:?}, known settings: {}", known.join(", ")))
}

fn parse(text: &str, origin: &Path) -> Result<BTreeMap<String, String>, String> {
    let file: File = toml::from_str(text)
        .map_err(|e| format!("{} is not valid settings: {e}", origin.display()))?;
    if file.version > VERSION {
        return Err(format!(
            "{} has settings version {}, this build reads up to {VERSION}",
            origin.display(),
            file.version
        ));
    }
    for key in file.values.keys() {
        check_key(key).map_err(|e| format!("{}: {e}", origin.display()))?;
    }
    Ok(file.values)
}

impl Store {
    pub fn open(paths: &Paths) -> Result<Store, String> {
        let path = paths.store_file();
        let values = match std::fs::read_to_string(&path) {
            Ok(text) => parse(&text, &path)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(format!("could not read {}: {e}", path.display())),
        };
        let mut store = Store { path, values };
        if store.values.is_empty() {
            store.seed(&paths.seed_file())?;
        }
        Ok(store)
    }

    fn seed(&mut self, seed: &Path) -> Result<(), String> {
        let Ok(text) = std::fs::read_to_string(seed) else {
            return Ok(());
        };
        let flat: BTreeMap<String, String> = toml::from_str(&text)
            .map_err(|e| format!("{} is not valid settings: {e}", seed.display()))?;
        for key in flat.keys() {
            check_key(key).map_err(|e| format!("{}: {e}", seed.display()))?;
        }
        if flat.is_empty() {
            return Ok(());
        }
        log::info!("seeding {} settings from {}", flat.len(), seed.display());
        self.values = flat;
        self.save()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        check_key(key)?;
        self.values.insert(key.to_string(), value.to_string());
        self.save()
    }

    pub fn list(&self) -> &BTreeMap<String, String> {
        &self.values
    }

    pub fn export(&self) -> Result<String, String> {
        toml::to_string(&File { version: VERSION, values: self.values.clone() })
            .map_err(|e| e.to_string())
    }

    pub fn import(&mut self, text: &str) -> Result<usize, String> {
        let values = parse(text, Path::new("the import"))?;
        let count = values.len();
        self.values.extend(values);
        self.save()?;
        Ok(count)
    }

    fn save(&self) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        }
        std::fs::write(&self.path, self.export()?)
            .map_err(|e| format!("could not write {}: {e}", self.path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        (dir, paths)
    }

    #[test]
    fn a_value_set_is_kept_across_opens() {
        let (_dir, paths) = sandbox();
        Store::open(&paths).unwrap().set("snapshot.dir", "/tmp/x").unwrap();
        assert_eq!(Store::open(&paths).unwrap().get("snapshot.dir"), Some("/tmp/x"));
    }

    #[test]
    fn the_seed_file_fills_an_empty_store_once() {
        let (_dir, paths) = sandbox();
        std::fs::write(paths.seed_file(), "\"snapshot.dir\" = \"/seed\"\n").unwrap();
        let mut store = Store::open(&paths).unwrap();
        assert_eq!(store.get("snapshot.dir"), Some("/seed"));
        store.set("snapshot.dir", "/changed").unwrap();
        std::fs::write(paths.seed_file(), "\"snapshot.dir\" = \"/seed2\"\n").unwrap();
        assert_eq!(Store::open(&paths).unwrap().get("snapshot.dir"), Some("/changed"));
        assert!(paths.seed_file().exists());
    }

    #[test]
    fn an_unknown_key_is_refused_with_its_name() {
        let (_dir, paths) = sandbox();
        let err = Store::open(&paths).unwrap().set("colour", "red").unwrap_err();
        assert!(err.contains("colour"), "{err}");
    }

    #[test]
    fn export_then_import_round_trips() {
        let (_a, one) = sandbox();
        let (_b, two) = sandbox();
        let mut first = Store::open(&one).unwrap();
        first.set("log.level", "debug").unwrap();
        let text = first.export().unwrap();
        let mut second = Store::open(&two).unwrap();
        assert_eq!(second.import(&text).unwrap(), 1);
        assert_eq!(second.get("log.level"), Some("debug"));
    }

    #[test]
    fn a_broken_file_is_an_error_naming_the_file() {
        let (_dir, paths) = sandbox();
        std::fs::write(paths.store_file(), "values = [").unwrap();
        let err = Store::open(&paths).unwrap_err();
        assert!(err.contains("settings.toml"), "{err}");
    }

    #[test]
    fn a_secret_shaped_key_cannot_enter_the_store_or_the_log() {
        let (_dir, paths) = sandbox();
        let mut store = Store::open(&paths).unwrap();
        assert!(store.set("password", "canary-7731").is_err());
        assert!(store.set("serial", "canary-7731").is_err());
        assert!(!store.export().unwrap().contains("canary-7731"));
    }

    #[test]
    fn a_newer_version_is_refused() {
        let (_dir, paths) = sandbox();
        std::fs::write(paths.store_file(), "version = 99\n").unwrap();
        assert!(Store::open(&paths).unwrap_err().contains("99"));
    }
}
