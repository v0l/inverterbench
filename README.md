# inverter-config

Read and configure solar inverters and chargers locally, replacing vendor tools. The first target is
Victron VE.Bus (Multi, Quattro, MultiPlus) over an MK2 or MK3 interface, the job VE Configure does today.
The second is Victron VE.Direct (SmartSolar and BlueSolar MPPT, BMV, SmartShunt), read only so far.

## Scope

- `crates/device`: the `Device` trait every family implements (identify, settings, live values,
  snapshot), the shared `Setting` and `Live` types, the serial link and the snapshot file format.
- `crates/vebus`: the MK2/MK3 protocol library. Framing, read commands, the setting and RAM variable
  tables from the Victron document, a serial link and a simulator link. See [docs/vebus.md](docs/vebus.md).
- `crates/vedirect`: the VE.Direct text frames and HEX protocol, the product, field and register
  tables as data, and an MPPT and BMV simulator. See [docs/vedirect.md](docs/vedirect.md).
- `crates/app` (package `inverter-config`): the egui_bench app. Pick VE.Bus or VE.Direct, connect to
  a simulator or a serial port, see each device's firmware, state and live values, and every setting
  in a read-only table. The app reaches both families only through the `Device` trait. "save
  settings" writes a snapshot ([docs/snapshot.md](docs/snapshot.md)) and "open snapshot" shows one
  without a device. The default build never writes to a device.

Not a monitoring dashboard or a cloud service. No firmware flashing.

## Safety rule

Nothing in this repository writes to a device it cannot identify. In the current slice no code path
writes to a device at all: the write encoders exist and are tested against the document, but calling
them needs an `Unlocked` token that nothing creates yet. Writes are refused for any setting ID that is
not in the table, for unused flags and for the flags Victron marks "Not promoted option", which the
document says can damage the device.

## Build

```
cargo test --workspace
cargo run -p inverter-config
cargo run -p inverter-config -- --sim --tab device
cargo run -p inverter-config -- --sim-mppt --tab device
cargo run -p inverter-config -- --sim-bmv --tab device
cargo run -p vebus --example probe -- --sim
cargo run -p vebus --example probe -- --port /dev/ttyUSB0
```

The probe only reads. The protocol reference is in `docs/victron/`.

## Licence

GPL-3.0-or-later.
