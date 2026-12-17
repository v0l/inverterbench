use device::{Device, Family, Identity, Live, Setting};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
#[cfg(feature = "writes")]
use vebus::Misbehaviour;
#[cfg(feature = "writes")]
use vebus::write::{SnapshotReceipt, Written};
use vebus::{Link, SimMulti, VeBus};
use vedirect::{SimVeDirect, VeDirect};

pub const POLL: Duration = Duration::from_secs(1);
pub const SIM_TIMEOUT: Duration = Duration::from_millis(50);

pub use vebus::session::read_settings;

pub type BoxedLink = Box<dyn Link + Send>;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Simulator,
    #[cfg(feature = "writes")]
    SimulatorFaulty(Misbehaviour),
    Port(String),
    SimulatorMppt,
    SimulatorBmv,
    VeDirectPort(String),
}

impl Source {
    pub fn label(&self) -> String {
        match self {
            Source::Simulator => "simulator".to_string(),
            #[cfg(feature = "writes")]
            Source::SimulatorFaulty(how) => format!("simulator, {}", faulty_label(*how)),
            Source::SimulatorMppt => "MPPT simulator".to_string(),
            Source::SimulatorBmv => "BMV simulator".to_string(),
            Source::Port(path) | Source::VeDirectPort(path) => path.clone(),
        }
    }

    pub fn family(&self) -> Family {
        match self {
            Source::SimulatorMppt | Source::SimulatorBmv | Source::VeDirectPort(_) => {
                Family::VeDirect
            }
            _ => Family::VeBus,
        }
    }

    pub fn is_simulated(&self) -> bool {
        !matches!(self, Source::Port(_) | Source::VeDirectPort(_))
    }

    pub fn simulator(family: Family) -> Source {
        match family {
            Family::VeBus => Source::Simulator,
            Family::VeDirect => Source::SimulatorMppt,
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

pub fn sources(family: Family, ports: &[String]) -> Vec<(Source, String)> {
    let mut options = match family {
        Family::VeBus => vec![(Source::Simulator, "simulator, appendix 2 Multi".to_string())],
        Family::VeDirect => vec![
            (Source::SimulatorMppt, "simulator, SmartSolar MPPT 75/15".to_string()),
            (Source::SimulatorBmv, "simulator, BMV-712 Smart".to_string()),
        ],
    };
    #[cfg(feature = "writes")]
    if family == Family::VeBus {
        for how in
            [Misbehaviour::DropWrite, Misbehaviour::WrongReadBack, Misbehaviour::SilentMidWrite]
        {
            options.push((
                Source::SimulatorFaulty(how),
                format!("simulator that {}", faulty_label(how)),
            ));
        }
    }
    options.extend(ports.iter().map(|p| {
        let source = match family {
            Family::VeBus => Source::Port(p.clone()),
            Family::VeDirect => Source::VeDirectPort(p.clone()),
        };
        (source, p.clone())
    }));
    options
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
pub enum Event {
    Connected(Identity),
    Settings {
        address: u8,
        settings: Vec<Setting>,
    },
    Live {
        address: u8,
        live: Live,
    },
    #[cfg(feature = "writes")]
    SettingRead {
        address: u8,
        setting: Setting,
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

pub trait Target: Device + Send {
    #[cfg(feature = "writes")]
    fn mk2(&mut self) -> Option<&mut vebus::Mk2<BoxedLink>> {
        None
    }
}

impl Target for VeBus<BoxedLink> {
    #[cfg(feature = "writes")]
    fn mk2(&mut self) -> Option<&mut vebus::Mk2<BoxedLink>> {
        Some(VeBus::mk2(self))
    }
}

impl Target for VeDirect<BoxedLink> {}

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
            .name("device".into())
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

fn simulated(mut link: impl Link + Send + 'static) -> Result<BoxedLink, String> {
    link.set_timeout(SIM_TIMEOUT).map_err(|e| e.to_string())?;
    Ok(Box::new(link))
}

fn port(family: Family, path: &str) -> Result<BoxedLink, String> {
    #[cfg(feature = "serial")]
    {
        let opened = match family {
            Family::VeBus => vebus::link::serial::open(path),
            Family::VeDirect => vedirect::open(path),
        };
        opened.map(|l| Box::new(l) as BoxedLink).map_err(|e| format!("could not open {path}: {e}"))
    }
    #[cfg(not(feature = "serial"))]
    {
        let _ = family;
        Err(format!("could not open {path}: built without serial support"))
    }
}

pub fn open_target(source: &Source) -> Result<Box<dyn Target>, String> {
    let vebus = |link: BoxedLink| Box::new(VeBus::new(link)) as Box<dyn Target>;
    let vedirect = |link: BoxedLink| Box::new(VeDirect::new(link)) as Box<dyn Target>;
    match source {
        Source::Simulator => simulated(SimMulti::appendix2()).map(vebus),
        #[cfg(feature = "writes")]
        Source::SimulatorFaulty(how) => {
            simulated(SimMulti::appendix2().misbehaving(*how)).map(vebus)
        }
        Source::Port(path) => port(Family::VeBus, path).map(vebus),
        Source::SimulatorMppt => simulated(SimVeDirect::mppt()).map(vedirect),
        Source::SimulatorBmv => simulated(SimVeDirect::bmv()).map(vedirect),
        Source::VeDirectPort(path) => port(Family::VeDirect, path).map(vedirect),
    }
}

pub fn ports() -> Vec<String> {
    #[cfg(feature = "serial")]
    return device::serial::SerialLink::available_ports();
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
    let mut target = match open_target(&source) {
        Ok(t) => t,
        Err(e) => return out.send(Event::Failed(e)),
    };
    let policy = Policy { writes: source.is_simulated() || allow_real };
    if let Err(e) = session(target.as_mut(), &commands, &out, policy) {
        out.send(Event::Failed(e.to_string()));
    }
}

fn session(
    target: &mut dyn Target,
    commands: &Receiver<Command>,
    out: &Outbox,
    #[cfg_attr(not(feature = "writes"), allow(unused_variables))] policy: Policy,
) -> device::Result<()> {
    let started = Instant::now();
    let identity = target.identify()?;
    log::info!(
        "identified {} {:?} unit(s) in {} ms",
        identity.units.len(),
        identity.family,
        started.elapsed().as_millis()
    );
    for unit in &identity.units {
        log::info!(
            "device {}: {} firmware {} version {}",
            unit.address,
            unit.title(),
            unit.firmware,
            unit.version
        );
    }
    let addresses: Vec<u8> = identity.units.iter().map(|u| u.address).collect();
    out.send(Event::Connected(identity));
    read_all_settings(target, &addresses, out)?;
    poll_all(target, &addresses, out)?;
    loop {
        match commands.recv_timeout(POLL) {
            Ok(Command::Reload) => read_all_settings(target, &addresses, out)?,
            #[cfg(feature = "writes")]
            Ok(Command::Snapshot(receipt)) => accept_snapshot(target, receipt, policy, out),
            #[cfg(feature = "writes")]
            Ok(Command::Write { address, id, raw }) => {
                perform_write(target, address, id, raw, policy, out)?
            }
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => poll_all(target, &addresses, out)?,
        }
    }
}

fn read_all_settings(
    target: &mut dyn Target,
    addresses: &[u8],
    out: &Outbox,
) -> device::Result<()> {
    for &address in addresses {
        let started = Instant::now();
        let settings = target.settings(address).inspect_err(|e| {
            log::error!("read settings from device {address} failed: {e}");
        })?;
        for s in &settings {
            log::debug!("read device {address} setting {} {} raw {}", s.id, s.name, s.raw);
        }
        log::info!(
            "read {} settings from device {address} in {} ms",
            settings.len(),
            started.elapsed().as_millis()
        );
        out.send(Event::Settings { address, settings });
    }
    Ok(())
}

fn poll_all(target: &mut dyn Target, addresses: &[u8], out: &Outbox) -> device::Result<()> {
    for &address in addresses {
        match target.live(address) {
            Ok(live) => out.send(Event::Live { address, live }),
            Err(e) if e.is_link() => return Err(e),
            Err(e) => {
                log::warn!("live reading of device {address} failed: {e}");
                out.send(Event::Trouble(format!("device {address}: {e}")))
            }
        }
    }
    Ok(())
}

#[cfg(feature = "writes")]
fn accept_snapshot(
    target: &mut dyn Target,
    receipt: SnapshotReceipt,
    policy: Policy,
    out: &Outbox,
) {
    if !policy.writes {
        log::warn!("snapshot refused: writes are not allowed on this link");
        return out.send(Event::SnapshotRefused("writes are not allowed on this link".into()));
    }
    let Some(mk2) = target.mk2() else {
        log::warn!("snapshot refused: this device family has no write path");
        return out.send(Event::SnapshotRefused("this device family has no write path".into()));
    };
    let path = receipt.path.display().to_string();
    if let Err(e) = mk2.provide_snapshot(receipt) {
        log::warn!("snapshot {path} refused: {e}");
        out.send(Event::SnapshotRefused(e.to_string()));
    }
}

#[cfg(feature = "writes")]
fn perform_write(
    target: &mut dyn Target,
    address: u8,
    id: u16,
    raw: u16,
    policy: Policy,
    out: &Outbox,
) -> device::Result<()> {
    log::info!("write confirmed by the user: device {address} setting {id} to raw {raw}");
    let refuse = |why: &str| {
        log::warn!("write refused: device {address} setting {id}: {why}");
        Event::WriteDone { address, id, result: Err(format!("refused: {why}")) }
    };
    if !policy.writes {
        out.send(refuse("writes are not allowed on this link"));
        return Ok(());
    }
    let Some(mk2) = target.mk2() else {
        out.send(refuse("this device family has no write path"));
        return Ok(());
    };
    mk2.select_address(address)?;
    let name = mk2.read_setting(id).map(|r| vebus::session::setting(&r).name).unwrap_or_default();
    let result = mk2.write_setting(id, raw);
    match &result {
        Ok(w) => log::info!(
            "write confirmed: device {address} {name} {id} {} -> {raw} read back {}",
            w.previous,
            w.read_back
        ),
        Err(e) => log::error!("write failed: device {address} {name} {id} to {raw}: {e}"),
    }
    if let Err(vebus::write::WriteError::Link(vebus::Error::Io(e))) = result {
        return Err(device::Error::Link(e));
    }
    out.send(Event::WriteDone { address, id, result: result.map_err(|e| e.to_string()) });
    match mk2.read_setting(id) {
        Ok(reading) => {
            out.send(Event::SettingRead { address, setting: vebus::session::setting(&reading) })
        }
        Err(vebus::Error::Io(e)) => return Err(device::Error::Link(e)),
        Err(_) => {}
    }
    Ok(())
}
