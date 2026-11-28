use device::{Catalog, Family};
use std::path::Path;

pub use device::snapshot::{DeviceRecord, FORMAT, READABLE_VERSIONS, SUFFIX, Snapshot, VERSION};

pub fn catalog(family: Family) -> &'static dyn Catalog {
    match family {
        Family::VeBus => &vebus::CATALOG,
        Family::VeDirect => &vedirect::CATALOG,
    }
}

pub fn parse(text: &str) -> Result<Snapshot, String> {
    Snapshot::parse(text, catalog)
}

pub fn open(path: &Path) -> Result<Snapshot, String> {
    Snapshot::open(path, catalog)
}
