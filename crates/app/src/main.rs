use inverter_config::app::{App, Slot, Tab, run};
use inverter_config::worker::Source;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: inverter-config [--sim | --sim-mppt | --sim-bmv] [--tab connection|device|settings|compare] [--open <snapshot.toml>]
  --sim       connect to the built-in VE.Bus simulator on start (never a real port)
  --sim-mppt  connect to the built-in VE.Direct MPPT simulator on start
  --sim-bmv   connect to the built-in VE.Direct BMV simulator on start
  --tab       the tab to show first
  --open      open a settings snapshot for viewing
  --first, --second  a snapshot or .rvms file, or `live`, for the compare tab
  --unit      the unit the compare tab shows";

fn main() -> ExitCode {
    let mut app = App::new();
    let mut open: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--sim" => app.connect_on_start(Source::Simulator),
            "--sim-mppt" => app.connect_on_start(Source::SimulatorMppt),
            "--sim-bmv" => app.connect_on_start(Source::SimulatorBmv),
            "--tab" => match args.next().as_deref().and_then(Tab::parse) {
                Some(tab) => app.tab = tab,
                None => return usage(),
            },
            "--open" => match args.next() {
                Some(p) => open = Some(PathBuf::from(p)),
                None => return usage(),
            },
            #[cfg(feature = "writes")]
            "--demo" => match args.next().as_deref() {
                Some("edit") => app.demo(0),
                Some("confirm") => app.demo(1),
                Some("written") => app.demo(2),
                Some("restore") => app.demo(3),
                Some("restored") => app.demo(4),
                _ => return usage(),
            },
            #[cfg(feature = "writes")]
            "--snapshot-dir" => match args.next() {
                Some(p) => app.snapshot_dir = PathBuf::from(p),
                None => return usage(),
            },
            "--first" | "--second" => {
                let slot = if arg == "--first" { Slot::First } else { Slot::Second };
                match args.next() {
                    Some(p) if p == "live" => app.live_when_ready(slot),
                    Some(p) => {
                        if let Err(e) = app.load_side(slot, std::path::Path::new(&p)) {
                            eprintln!("inverter-config: {e}");
                            return ExitCode::FAILURE;
                        }
                    }
                    None => return usage(),
                }
            }
            "--unit" => match args.next().and_then(|n| n.parse().ok()) {
                Some(n) => app.unit = n,
                None => return usage(),
            },
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => return usage(),
        }
    }
    if let Some(path) = open
        && let Err(e) = app.open_snapshot(&path)
    {
        eprintln!("inverter-config: {e}");
        return ExitCode::FAILURE;
    }
    match run(app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("inverter-config: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}
