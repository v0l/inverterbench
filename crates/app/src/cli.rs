use crate::logging;
use crate::store::{Paths, Store};
use crate::worker::{Connection, Event, Source};
use clap::{Parser, Subcommand};
use device::{Identity, Live, Setting};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

pub const WAIT: Duration = Duration::from_secs(30);
pub const SUBCOMMANDS: [&str; 4] = ["log", "check", "config", "help"];

#[derive(Parser, Debug)]
#[command(name = "inverterbench", about = "inverterbench headless commands")]
pub struct Cli {
    #[arg(
        long,
        global = true,
        value_name = "DIR",
        help = "state directory, default the platform state dir"
    )]
    pub state_dir: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    #[command(subcommand, about = "the persistent log")]
    Log(LogCmd),
    #[command(about = "connect to a source, read identity, settings and live values, print them")]
    Check(Check),
    #[command(subcommand, about = "the app settings store")]
    Config(ConfigCmd),
}

#[derive(Subcommand, Debug)]
pub enum LogCmd {
    #[command(about = "print the log file path")]
    Path,
    #[command(about = "print the last lines of the log")]
    Tail {
        #[arg(short, long, default_value_t = 20)]
        lines: usize,
    },
    #[command(about = "write the whole log to a file")]
    Export { file: PathBuf },
    #[command(about = "show the level, or set it in the store")]
    Level { level: Option<String> },
}

#[derive(Subcommand, Debug)]
pub enum ConfigCmd {
    #[command(about = "print one setting")]
    Get { key: String },
    #[command(about = "change one setting in the store")]
    Set { key: String, value: String },
    #[command(about = "print the store, or write it to a file")]
    Export { file: Option<PathBuf> },
    #[command(about = "merge a settings file into the store")]
    Import { file: PathBuf },
}

#[derive(clap::Args, Debug)]
pub struct Check {
    #[arg(long, default_value = "sim", help = "sim, sim-mppt, sim-bmv, or a serial port path")]
    pub source: String,
    #[arg(long, help = "print one JSON document")]
    pub json: bool,
    #[cfg(feature = "writes")]
    #[arg(long, value_name = "ID=RAW", help = "simulator only: snapshot, then confirm one write")]
    pub write: Option<String>,
}

#[derive(Serialize, Default)]
struct Report {
    source: String,
    devices: Vec<DeviceReport>,
    write: Option<WriteReport>,
    log: String,
}

#[derive(Serialize)]
struct DeviceReport {
    address: u8,
    title: String,
    firmware: u32,
    settings: usize,
    live_readings: usize,
}

#[derive(Serialize)]
struct WriteReport {
    address: u8,
    id: u16,
    new_raw: u16,
    snapshot: String,
    outcome: String,
}

pub fn wants_cli(first: Option<&str>) -> bool {
    first.is_some_and(|a| SUBCOMMANDS.contains(&a) || a == "--state-dir")
}

pub fn main(args: impl Iterator<Item = String>) -> ExitCode {
    let cli = match Cli::try_parse_from(std::iter::once("inverterbench".to_string()).chain(args)) {
        Ok(c) => c,
        Err(e) => {
            let code = e.exit_code();
            let _ = e.print();
            return ExitCode::from(code as u8);
        }
    };
    let paths = cli.state_dir.map(Paths::new).unwrap_or_else(Paths::resolve);
    match execute(cli.command, &paths) {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            log::error!("{e}");
            eprintln!("inverterbench: {e}");
            ExitCode::FAILURE
        }
    }
}

pub fn execute(command: Command, paths: &Paths) -> Result<String, String> {
    match command {
        Command::Log(cmd) => log_command(cmd, paths),
        Command::Config(cmd) => config_command(cmd, paths),
        Command::Check(check) => {
            let store = Store::open(paths)?;
            let spec = logging::level_spec(&store);
            let _handle = logging::init(paths, &spec)?;
            logging::startup_block(paths, &spec, &store);
            check_command(check, paths)
        }
    }
}

fn log_command(cmd: LogCmd, paths: &Paths) -> Result<String, String> {
    match cmd {
        LogCmd::Path => Ok(logging::current_file(paths).display().to_string()),
        LogCmd::Tail { lines } => Ok(logging::tail(paths, lines).join("\n")),
        LogCmd::Export { file } => {
            let text = logging::read_all(paths);
            std::fs::write(&file, &text)
                .map_err(|e| format!("could not write {}: {e}", file.display()))?;
            Ok(format!("wrote {} bytes to {}", text.len(), file.display()))
        }
        LogCmd::Level { level: None } => Ok(logging::level_spec(&Store::open(paths)?)),
        LogCmd::Level { level: Some(level) } => {
            if !logging::LEVELS.contains(&level.as_str()) {
                return Err(format!(
                    "unknown level {level:?}, use one of {}",
                    logging::LEVELS.join(", ")
                ));
            }
            Store::open(paths)?.set("log.level", &level)?;
            Ok(format!("log.level = {level}"))
        }
    }
}

fn config_command(cmd: ConfigCmd, paths: &Paths) -> Result<String, String> {
    let mut store = Store::open(paths)?;
    match cmd {
        ConfigCmd::Get { key } => {
            store.get(&key).map(str::to_string).ok_or_else(|| format!("{key} is not set"))
        }
        ConfigCmd::Set { key, value } => {
            store.set(&key, &value)?;
            Ok(format!("{key} = {value}"))
        }
        ConfigCmd::Export { file: None } => store.export(),
        ConfigCmd::Export { file: Some(file) } => {
            std::fs::write(&file, store.export()?)
                .map_err(|e| format!("could not write {}: {e}", file.display()))?;
            Ok(format!("exported to {}", file.display()))
        }
        ConfigCmd::Import { file } => {
            let text = std::fs::read_to_string(&file)
                .map_err(|e| format!("could not read {}: {e}", file.display()))?;
            Ok(format!("imported {} settings", store.import(&text)?))
        }
    }
}

fn source_of(name: &str) -> Source {
    match name {
        "sim" => Source::Simulator,
        "sim-mppt" => Source::SimulatorMppt,
        "sim-bmv" => Source::SimulatorBmv,
        port if port.contains("vedirect:") => Source::VeDirectPort(port.replace("vedirect:", "")),
        port => Source::Port(port.to_string()),
    }
}

#[derive(Default)]
struct Gathered {
    identity: Option<Identity>,
    settings: BTreeMap<u8, Vec<Setting>>,
    live: BTreeMap<u8, Live>,
}

impl Gathered {
    fn complete(&self) -> bool {
        self.identity.as_ref().is_some_and(|i| {
            i.units.iter().all(|u| {
                self.settings.contains_key(&u.address) && self.live.contains_key(&u.address)
            })
        })
    }
}

fn pump(
    connection: &Connection,
    gathered: &mut Gathered,
    done: impl Fn(&Gathered, &Event) -> bool,
) -> Result<Event, String> {
    let deadline = Instant::now() + WAIT;
    let mut last = None;
    loop {
        for event in connection.events() {
            match &event {
                Event::Connected(i) => gathered.identity = Some(i.clone()),
                Event::Settings { address, settings } => {
                    gathered.settings.insert(*address, settings.clone());
                }
                Event::Live { address, live } => {
                    gathered.live.insert(*address, live.clone());
                }
                Event::Failed(e) => return Err(e.clone()),
                _ => {}
            }
            if done(gathered, &event) {
                return Ok(event);
            }
            last = Some(event);
        }
        if Instant::now() > deadline {
            return Err(format!("timed out after {} s, last event {last:?}", WAIT.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn check_command(check: Check, paths: &Paths) -> Result<String, String> {
    let source = source_of(&check.source);
    let started = Instant::now();
    log::info!("check: {} start", source.label());
    #[cfg(feature = "writes")]
    let connection = Connection::open_writable(source.clone(), false, || {});
    #[cfg(not(feature = "writes"))]
    let connection = Connection::open(source.clone(), || {});
    let mut gathered = Gathered::default();
    pump(&connection, &mut gathered, |g, _| g.complete())?;
    let identity = gathered.identity.clone().ok_or("no identity")?;
    let mut report = Report {
        source: source.label(),
        log: logging::current_file(paths).display().to_string(),
        ..Report::default()
    };
    for unit in &identity.units {
        report.devices.push(DeviceReport {
            address: unit.address,
            title: unit.title(),
            firmware: unit.firmware,
            settings: gathered.settings.get(&unit.address).map_or(0, Vec::len),
            live_readings: gathered.live.get(&unit.address).map_or(0, |l| l.readings.len()),
        });
    }
    #[cfg(feature = "writes")]
    if let Some(spec) = &check.write {
        if !source.is_simulated() {
            return Err("--write only runs against a simulator".into());
        }
        report.write = Some(write_one(&connection, &mut gathered, &identity, spec, paths)?);
    }
    log::info!("check: {} done in {} ms", source.label(), started.elapsed().as_millis());
    drop(connection);
    if check.json {
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
    } else {
        Ok(text_of(&report))
    }
}

#[cfg(feature = "writes")]
fn write_one(
    connection: &Connection,
    gathered: &mut Gathered,
    identity: &Identity,
    spec: &str,
    paths: &Paths,
) -> Result<WriteReport, String> {
    use device::snapshot::{DeviceRecord, Snapshot};
    let (id, raw) = spec
        .split_once('=')
        .and_then(|(i, r)| Some((i.parse::<u16>().ok()?, r.parse::<u16>().ok()?)))
        .ok_or_else(|| format!("--write wants ID=RAW, got {spec:?}"))?;
    let address = identity.units.first().ok_or("no device to write to")?.address;
    let records: Vec<DeviceRecord> = identity
        .units
        .iter()
        .map(|u| {
            DeviceRecord::of(u, gathered.settings.get(&u.address).map_or(&[][..], Vec::as_slice))
        })
        .collect();
    let snapshot = Snapshot::new("check simulator", identity, records);
    let dir = paths.state.join("snapshots");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let path = snapshot.save_in(&dir)?;
    connection
        .command(crate::worker::Command::Snapshot(crate::edit::receipt(path.clone(), &snapshot)));
    connection.command(crate::worker::Command::Write { address, id, raw });
    let event = pump(connection, gathered, |_, e| matches!(e, Event::WriteDone { .. }))?;
    let outcome = match event {
        Event::WriteDone { result: Ok(w), .. } => {
            format!("confirmed, previous {} read back {}", w.previous, w.read_back)
        }
        Event::WriteDone { result: Err(e), .. } => return Err(format!("write failed: {e}")),
        other => return Err(format!("unexpected event {other:?}")),
    };
    Ok(WriteReport { address, id, new_raw: raw, snapshot: path.display().to_string(), outcome })
}

fn text_of(report: &Report) -> String {
    let mut lines = vec![format!("source: {}", report.source)];
    for d in &report.devices {
        lines.push(format!(
            "device {}: {}, firmware {}, {} settings, {} live readings",
            d.address, d.title, d.firmware, d.settings, d.live_readings
        ));
    }
    if let Some(w) = &report.write {
        lines.push(format!(
            "write device {} setting {} to raw {}: {} (snapshot {})",
            w.address, w.id, w.new_raw, w.outcome, w.snapshot
        ));
    }
    lines.push(format!("log: {}", report.log));
    lines.join("\n")
}
