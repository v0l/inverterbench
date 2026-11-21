use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;
use vebus::client::Error;
use vebus::command::{DeviceState, InfoPhase, LedStatus};
use vebus::info::{AcReading, DcReading, MasterMultiLed};
use vebus::table::table;
use vebus::{Link, Mk2, SettingReading, SimMulti};

pub const POLL: Duration = Duration::from_secs(1);
pub const SIM_TIMEOUT: Duration = Duration::from_millis(50);
pub const RAM_SCALE_IDS: std::ops::RangeInclusive<u8> = 0..=13;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Simulator,
    Port(String),
}

impl Source {
    pub fn label(&self) -> String {
        match self {
            Source::Simulator => "simulator".to_string(),
            Source::Port(path) => path.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Reload,
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub address: u8,
    pub firmware: u32,
    pub state: DeviceState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    pub state: DeviceState,
    pub leds: LedStatus,
    pub dc: Option<DcReading>,
    pub ac: Option<AcReading>,
    pub limit: Option<MasterMultiLed>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Connected { mk2_firmware: u32, devices: Vec<Found> },
    Settings { address: u8, readings: Vec<SettingReading> },
    Live { address: u8, live: Live },
    Trouble(String),
    Failed(String),
}

pub struct Connection {
    pub source: Source,
    commands: Sender<Command>,
    events: Receiver<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Connection {
    pub fn open(source: Source, repaint: impl Fn() + Send + 'static) -> Connection {
        let (commands, command_rx) = channel();
        let (event_tx, events) = channel();
        let opened = source.clone();
        let thread = std::thread::Builder::new()
            .name("vebus".into())
            .spawn(move || run(opened, command_rx, event_tx, repaint))
            .ok();
        Connection { source, commands, events, thread }
    }

    pub fn reload(&self) {
        let _ = self.commands.send(Command::Reload);
    }

    pub fn events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

fn open_link(source: &Source) -> Result<Box<dyn Link + Send>, String> {
    match source {
        Source::Simulator => {
            let mut sim = SimMulti::appendix2();
            sim.set_timeout(SIM_TIMEOUT).map_err(|e| e.to_string())?;
            Ok(Box::new(sim))
        }
        #[cfg(feature = "serial")]
        Source::Port(path) => vebus::link::serial::SerialLink::open(path)
            .map(|l| Box::new(l) as Box<dyn Link + Send>)
            .map_err(|e| format!("could not open {path}: {e}")),
        #[cfg(not(feature = "serial"))]
        Source::Port(path) => Err(format!("could not open {path}: built without serial support")),
    }
}

pub fn ports() -> Vec<String> {
    #[cfg(feature = "serial")]
    return vebus::link::serial::SerialLink::available_ports();
    #[cfg(not(feature = "serial"))]
    Vec::new()
}

struct Outbox {
    tx: Sender<Event>,
    repaint: Box<dyn Fn() + Send>,
}

impl Outbox {
    fn send(&self, event: Event) {
        let _ = self.tx.send(event);
        (self.repaint)();
    }
}

fn run(
    source: Source,
    commands: Receiver<Command>,
    tx: Sender<Event>,
    repaint: impl Fn() + Send + 'static,
) {
    let out = Outbox { tx, repaint: Box::new(repaint) };
    let link = match open_link(&source) {
        Ok(link) => link,
        Err(e) => return out.send(Event::Failed(e)),
    };
    let mut mk2 = Mk2::new(link);
    if let Err(e) = session(&mut mk2, &commands, &out) {
        out.send(Event::Failed(e.to_string()));
    }
}

fn session<L: Link>(
    mk2: &mut Mk2<L>,
    commands: &Receiver<Command>,
    out: &Outbox,
) -> Result<(), Error> {
    let version = mk2.mk2_version()?;
    let addresses = mk2.discover()?;
    let mut devices = Vec::new();
    for &address in &addresses {
        mk2.select_address(address)?;
        devices.push(Found {
            address,
            firmware: mk2.device_version()?,
            state: mk2.device_state()?,
        });
    }
    out.send(Event::Connected { mk2_firmware: version.version, devices });
    if let Some(&first) = addresses.first() {
        mk2.select_address(first)?;
        mk2.load_ram_scales(RAM_SCALE_IDS)?;
    }
    read_all_settings(mk2, &addresses, out)?;
    poll_all(mk2, &addresses, out)?;
    loop {
        match commands.recv_timeout(POLL) {
            Ok(Command::Reload) => read_all_settings(mk2, &addresses, out)?,
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => poll_all(mk2, &addresses, out)?,
        }
    }
}

fn read_all_settings<L: Link>(
    mk2: &mut Mk2<L>,
    addresses: &[u8],
    out: &Outbox,
) -> Result<(), Error> {
    for &address in addresses {
        mk2.select_address(address)?;
        let readings = read_settings(mk2)?;
        out.send(Event::Settings { address, readings });
    }
    Ok(())
}

pub fn read_settings<L: Link>(mk2: &mut Mk2<L>) -> Result<Vec<SettingReading>, Error> {
    let mut readings = Vec::new();
    for def in &table().settings {
        match mk2.read_setting(def.id) {
            Ok(reading) => readings.push(reading),
            Err(Error::NotSupported(..)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(readings)
}

fn poll_all<L: Link>(mk2: &mut Mk2<L>, addresses: &[u8], out: &Outbox) -> Result<(), Error> {
    for &address in addresses {
        match live(mk2, address) {
            Ok(live) => out.send(Event::Live { address, live }),
            Err(Error::Io(e)) => return Err(Error::Io(e)),
            Err(e) => out.send(Event::Trouble(format!("device {address}: {e}"))),
        }
    }
    Ok(())
}

fn soft<T>(r: Result<T, Error>) -> Result<Option<T>, Error> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(Error::Io(e)) => Err(Error::Io(e)),
        Err(_) => Ok(None),
    }
}

pub fn live<L: Link>(mk2: &mut Mk2<L>, address: u8) -> Result<Live, Error> {
    mk2.select_address(address)?;
    let state = mk2.device_state()?;
    let leds = mk2.led_status()?;
    let dc = soft(mk2.dc_info())?.and_then(|d| d.reading(mk2.ram_scales()));
    let ac = soft(mk2.ac_info(InfoPhase::L1))?.and_then(|a| a.reading(mk2.ram_scales()));
    let limit = soft(mk2.master_multi_led())?;
    Ok(Live { state, leds, dc, ac, limit })
}
