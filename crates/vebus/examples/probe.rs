use std::process::ExitCode;
use vebus::client::{Error, Mk2};
use vebus::command::InfoPhase;
use vebus::link::Link;
use vebus::scale::RamValue;
use vebus::sim::SimMulti;
use vebus::table::table;

const SETTINGS: [u16; 9] = [2, 3, 4, 5, 6, 9, 11, 44, 64];
const RAM_VARS: [u8; 6] = [4, 5, 0, 2, 13, 16];

enum Source {
    Sim,
    #[cfg(feature = "serial")]
    Port(String),
}

fn usage() -> ExitCode {
    eprintln!("usage: probe --sim | --port <path>");
    eprintln!("reads version, state, live values and settings; never writes settings");
    ExitCode::from(2)
}

fn parse_args() -> Option<Source> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--sim" => Some(Source::Sim),
        #[cfg(feature = "serial")]
        [flag, path] if flag == "--port" => Some(Source::Port(path.clone())),
        _ => None,
    }
}

fn main() -> ExitCode {
    let Some(source) = parse_args() else {
        return usage();
    };
    let result = match source {
        Source::Sim => {
            println!("link: simulator (appendix 2 Multi)");
            probe(SimMulti::appendix2())
        }
        #[cfg(feature = "serial")]
        Source::Port(path) => {
            println!("link: {path} at {} baud, read-only", vebus::BAUD_RATE);
            match vebus::link::serial::SerialLink::open(&path) {
                Ok(link) => probe(link),
                Err(e) => Err(Error::Io(e)),
            }
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("probe failed: {e}");
            ExitCode::FAILURE
        }
    }
}

fn probe<L: Link>(link: L) -> Result<(), Error> {
    let mut mk2 = Mk2::new(link);
    let version = mk2.mk2_version()?;
    println!(
        "mk2 firmware: {} ({})",
        version.version,
        if version.is_vebus() { "VE.Bus" } else { "VE 9-bit" }
    );

    let devices = mk2.discover()?;
    println!("devices: {devices:?}");
    let Some(&address) = devices.first() else {
        println!("no VE.Bus device answered");
        return Ok(());
    };
    mk2.select_address(address)?;
    println!("winmon mode: {:?}", mk2.detect_winmon_mode()?);
    println!("device {address} firmware: {}", mk2.device_version()?);
    println!("state: {}", mk2.device_state()?.describe());

    let led = mk2.led_status()?;
    let lit: Vec<String> =
        led.lit().iter().map(|(name, state)| format!("{name} {state:?}")).collect();
    println!("leds: {}", if lit.is_empty() { "none".to_string() } else { lit.join(", ") });

    mk2.load_ram_scales(0..=13)?;
    println!();
    println!("live values");
    for id in RAM_VARS {
        let def = table().ram_var(id).expect("probe ids are in the table");
        match mk2.read_ram_var(id) {
            Ok(RamValue::Number(v)) => println!(
                "  {:<24} {}",
                def.name,
                format!("{v:>9.2} {}", def.unit().symbol).trim_end()
            ),
            Ok(RamValue::Bit(b)) => println!("  {:<24} {b:>9}", def.name),
            Err(Error::NotSupported(..)) => println!("  {:<24} not supported", def.name),
            Err(e) => return Err(e),
        }
    }
    if let Some(dc) = mk2.dc_info()?.reading(mk2.ram_scales()) {
        println!("  {:<24} {:>9.2} V  {:.2} A", "DC info", dc.voltage, dc.current);
    }
    if let Some(ac) = mk2.ac_info(InfoPhase::L1)?.reading(mk2.ram_scales()) {
        println!("  {:<24} {:>9.1} V  {:.1} A", "AC input L1", ac.mains_voltage, ac.mains_current);
    }
    let limits = mk2.master_multi_led()?;
    println!(
        "  {:<24} {:>9.1} A  [{:.1} .. {:.1}]",
        "input current limit",
        f64::from(limits.actual_input_current) / 10.0,
        f64::from(limits.minimum_input_current) / 10.0,
        f64::from(limits.maximum_input_current) / 10.0
    );

    println!();
    println!("settings");
    for id in SETTINGS {
        let name = table().setting(id).map(|s| s.name.as_str()).unwrap_or("?");
        match mk2.read_setting(id) {
            Ok(reading) => {
                let range = format!(
                    "[{:.*} .. {:.*}]",
                    reading.info.decimals(),
                    reading.info.display(reading.info.minimum),
                    reading.info.decimals(),
                    reading.info.display(reading.info.maximum)
                );
                println!("  {id:>3} {name:<34} {:>12}  {range}", reading.display());
            }
            Err(Error::NotSupported(..)) => println!("  {id:>3} {name:<34} not supported"),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
