use crate::store::{Paths, Store};
use flexi_logger::{Cleanup, Criterion, Duplicate, FileSpec, Logger, LoggerHandle, Naming};
use std::backtrace::Backtrace;
use std::path::PathBuf;

pub const ROTATE_BYTES: u64 = 1024 * 1024;
pub const KEEP_FILES: usize = 5;
pub const LEVELS: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

pub fn level_spec(store: &Store) -> String {
    std::env::var("RUST_LOG")
        .ok()
        .or_else(|| store.get("log.level").map(str::to_string))
        .unwrap_or_else(|| "info".to_string())
}

pub fn init(paths: &Paths, spec: &str) -> Result<LoggerHandle, String> {
    let handle = Logger::try_with_str(spec)
        .map_err(|e| format!("bad log level {spec:?}: {e}"))?
        .log_to_file(
            FileSpec::default()
                .directory(paths.log_dir())
                .basename("inverterbench")
                .suffix("log")
                .suppress_timestamp(),
        )
        .append()
        .rotate(Criterion::Size(ROTATE_BYTES), Naming::Numbers, Cleanup::KeepLogFiles(KEEP_FILES))
        .duplicate_to_stderr(Duplicate::Info)
        .start()
        .map_err(|e| format!("could not start logging in {}: {e}", paths.log_dir().display()))?;
    install_panic_hook();
    Ok(handle)
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        log::error!("panic: {info}\n{}", Backtrace::force_capture());
    }));
}

pub fn startup_block(paths: &Paths, spec: &str, store: &Store) {
    log::info!(
        "inverterbench {} on {} {}, state {}, log level {spec}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        paths.state.display()
    );
    for (key, value) in store.list() {
        log::info!("setting {key} = {value}");
    }
}

pub fn log_files(paths: &Paths) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(paths.log_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "log"))
        .collect();
    files.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    files
}

pub fn current_file(paths: &Paths) -> PathBuf {
    log_files(paths).pop().unwrap_or_else(|| paths.log_dir())
}

pub fn read_all(paths: &Paths) -> String {
    log_files(paths).iter().filter_map(|p| std::fs::read_to_string(p).ok()).collect()
}

pub fn tail(paths: &Paths, lines: usize) -> Vec<String> {
    let all: Vec<String> = read_all(paths).lines().map(str::to_string).collect();
    all[all.len().saturating_sub(lines)..].to_vec()
}
