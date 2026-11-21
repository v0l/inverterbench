use std::io;
use std::time::Duration;

pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(500);
pub const MASTER_MULTI_LED_TIMEOUT: Duration = Duration::from_millis(1000);

pub trait Link {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn timeout(&self) -> Duration;
    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()>;
}

impl<L: Link + ?Sized> Link for &mut L {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (**self).read(buf)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        (**self).write(bytes)
    }

    fn timeout(&self) -> Duration {
        (**self).timeout()
    }

    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        (**self).set_timeout(timeout)
    }
}

impl<L: Link + ?Sized> Link for Box<L> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (**self).read(buf)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        (**self).write(bytes)
    }

    fn timeout(&self) -> Duration {
        (**self).timeout()
    }

    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        (**self).set_timeout(timeout)
    }
}

#[cfg(feature = "serial")]
pub mod serial {
    use super::{DEFAULT_TIMEOUT, Link};
    use crate::frame::BAUD_RATE;
    use std::io::{self, Read, Write};
    use std::time::Duration;

    pub struct SerialLink {
        port: Box<dyn serialport::SerialPort>,
    }

    impl SerialLink {
        pub fn open(path: &str) -> io::Result<Self> {
            let mut port = serialport::new(path, BAUD_RATE)
                .data_bits(serialport::DataBits::Eight)
                .parity(serialport::Parity::None)
                .stop_bits(serialport::StopBits::One)
                .flow_control(serialport::FlowControl::None)
                .timeout(DEFAULT_TIMEOUT)
                .open()
                .map_err(io::Error::other)?;
            port.write_data_terminal_ready(true).map_err(io::Error::other)?;
            Ok(SerialLink { port })
        }

        pub fn available_ports() -> Vec<String> {
            serialport::available_ports()
                .map(|ports| ports.into_iter().map(|p| p.port_name).collect())
                .unwrap_or_default()
        }
    }

    impl Link for SerialLink {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.port.read(buf) {
                Err(e) if e.kind() == io::ErrorKind::TimedOut => Ok(0),
                other => other,
            }
        }

        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.port.write_all(bytes)?;
            self.port.flush()
        }

        fn timeout(&self) -> Duration {
            self.port.timeout()
        }

        fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
            self.port.set_timeout(timeout).map_err(io::Error::other)
        }
    }
}
