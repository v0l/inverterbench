use std::time::Duration;

pub use device::Link;

pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(500);
pub const MASTER_MULTI_LED_TIMEOUT: Duration = Duration::from_millis(1000);

#[cfg(feature = "serial")]
pub mod serial {
    use crate::frame::BAUD_RATE;
    use std::io;

    pub use device::serial::SerialLink;

    pub fn open(path: &str) -> io::Result<SerialLink> {
        SerialLink::open(path, BAUD_RATE, false)
    }
}
