use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;
#[cfg(feature = "writes")]
use vebus::Misbehaviour;
use vebus::client::Error;
use vebus::command::{DeviceState, InfoPhase, LedStatus};
use vebus::info::{AcReading, DcReading, MasterMultiLed};
use vebus::table::table;
#[cfg(feature = "writes")]
use vebus::write::{SnapshotReceipt, Written};
use vebus::{Link, Mk2, SettingReading, SimMulti};

pub const POLL: Duration = Duration::from_secs(1);
pub const SIM_TIMEOUT: Duration = Duration::from_millis(50);
pub const RAM_SCALE_IDS: std::ops::RangeInclusive<u8> = 0..=13;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Simulator,
    #[cfg(feature = "writes")]
    SimulatorFaulty(Misbehaviour),
    Port(String),
}

impl Source {
    pub fn label(&self) -> String {
        match self {
            Source::Simulator => "simulator".to_string(),
            #[cfg(feature = "writes")]
            Source::SimulatorFaulty(how) => format!("simulator, {}", faulty_label(*how)),
            Source::Port(path) => path.clone(),
        }
    }
}

#[cfg(feature = "writes")]
pub fn faulty_label(how: Misbehaviour) -> &'static str {
    match how {
        Misbehaviour::DropWrite => "drops the first write",
        Misbehaviour::WrongReadBack => "reads back a wrong value once",
        Misbehaviour::SilentMidWrite => "goes silent in the first write",
    }
}

impl Source {
    pub fn is_simulated(&self) -> bool {
        !matches!(self, Source::Port(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Reload,
    Stop,
    #[cfg(feature = "writes")]
    Snapshot(SnapshotReceipt),
    #[cfg(feature = "writes")]
    Write {
        address: u8,
        id: u16,
        raw: u16,
    },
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
    Connected {
        mk2_firmware: u32,
        devices: Vec<Found>,
    },
    Settings {
        address: u8,
        readings: Vec<SettingReading>,
    },
    Live {
        address: u8,
        live: Live,
    },
    #[cfg(feature = "writes")]
    SettingRead {
        address: u8,
        reading: SettingReading,
    },
    #[cfg(feature = "writes")]
    WriteDone {
        address: u8,
        id: u16,
        result: Result<Written, String>,
    },
    #[cfg(feature = "writes")]
    SnapshotRefused(String),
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
        Self::spawn(source, false, repaint)
    }

    #[cfg(feature = "writes")]
    pub fn open_writable(
        source: Source,
        allow_real: bool,
        repaint: impl Fn() + Send + 'static,
    ) -> Connection {
        Self::spawn(source, allow_real, repaint)
    }

    #[cfg(feature = "writes")]
    pub fn command(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    fn spawn(source: Source, allow_real: bool, repaint: impl Fn() + Send + 'static) -> Connection {
        let (commands, command_rx) = channel();
        let (event_tx, events) = channel();
        let opened = source.clone();
        let thread = std::thread::Builder::new()
            .name("vebus".into())
            .spawn(move || run(opened, allow_real, command_rx, event_tx, repaint))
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
        #[cfg(feature = "writes")]
        Source::SimulatorFaulty(how) => {
            let mut sim = SimMulti::appendix2().misbehaving(*how);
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

#[derive(Clone, Copy)]
#[cfg_attr(not(feature = "writes"), allow(dead_code))]
struct Policy {
    writes: bool,
}

fn run(
    source: Source,
    allow_real: bool,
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
    let policy = Policy { writes: source.is_simulated() || allow_real };
    if let Err(e) = session(&mut mk2, &commands, &out, policy) {
        out.send(Event::Failed(e.to_string()));
    }
}

fn session<L: Link>(
    mk2: &mut Mk2<L>,
    commands: &Receiver<Command>,
    out: &Outbox,
    #[cfg_attr(not(feature = "writes"), allow(unused_variables))] policy: Policy,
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
            #[cfg(feature = "writes")]
            Ok(Command::Snapshot(receipt)) => accept_snapshot(mk2, receipt, policy, out),
            #[cfg(feature = "writes")]
            Ok(Command::Write { address, id, raw }) => {
                perform_write(mk2, address, id, raw, policy, out)?
            }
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

#[cfg(feature = "writes")]
fn accept_snapshot<L: Link>(
    mk2: &mut Mk2<L>,
    receipt: SnapshotReceipt,
    policy: Policy,
    out: &Outbox,
) {
    if !policy.writes {
        return out.send(Event::SnapshotRefused("writes are not allowed on this link".into()));
    }
    if let Err(e) = mk2.provide_snapshot(receipt) {
        out.send(Event::SnapshotRefused(e.to_string()));
    }
}

#[cfg(feature = "writes")]
fn perform_write<L: Link>(
    mk2: &mut Mk2<L>,
    address: u8,
    id: u16,
    raw: u16,
    policy: Policy,
    out: &Outbox,
) -> Result<(), Error> {
    if !policy.writes {
        out.send(Event::WriteDone {
            address,
            id,
            result: Err("refused: writes are not allowed on this link".into()),
        });
        return Ok(());
    }
    mk2.select_address(address)?;
    let result = mk2.write_setting(id, raw);
    if let Err(vebus::write::WriteError::Link(Error::Io(e))) = result {
        return Err(Error::Io(e));
    }
    out.send(Event::WriteDone { address, id, result: result.map_err(|e| e.to_string()) });
    if let Some(reading) = soft(mk2.read_setting(id))? {
        out.send(Event::SettingRead { address, reading });
    }
    Ok(())
}
