pub mod client;
pub mod hex;
pub mod sim;
pub mod table;
pub mod text;

pub use client::{CATALOG, VeDirect};
pub use sim::SimVeDirect;
pub use text::BAUD_RATE;

#[cfg(feature = "serial")]
pub fn open(path: &str) -> std::io::Result<device::serial::SerialLink> {
    device::serial::SerialLink::open(path, BAUD_RATE, true)
}

#[cfg(feature = "serial")]
pub fn available_ports() -> Vec<String> {
    device::serial::SerialLink::available_ports()
}
