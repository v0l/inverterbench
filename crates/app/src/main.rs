use inverter_config::app::{App, Tab, run};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str =
    "usage: inverter-config [--sim] [--tab connection|device|settings] [--open <snapshot.toml>]
  --sim     connect to the built-in simulator on start (never a real port)
  --tab     the tab to show first
  --open    open a settings snapshot for viewing";

fn main() -> ExitCode {
    let mut app = App::new();
    let mut open: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--sim" => app.connect_on_start(),
            "--tab" => match args.next().as_deref().and_then(Tab::parse) {
                Some(tab) => app.tab = tab,
                None => return usage(),
            },
            "--open" => match args.next() {
                Some(p) => open = Some(PathBuf::from(p)),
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
