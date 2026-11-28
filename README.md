# inverter-config

Read and configure solar inverters and chargers locally, replacing vendor tools. The first target is
Victron VE.Bus (Multi, Quattro, MultiPlus) over an MK2 or MK3 interface, the job VE Configure does today.

## Scope

- `crates/vebus`: the MK2/MK3 protocol library. Framing, read commands, the setting and RAM variable
  tables from the Victron document, a serial link and a simulator link. See [docs/vebus.md](docs/vebus.md).
- `crates/app` (package `inverter-config`): the egui_bench app. Connect to the simulator or a serial
  MK2/MK3, see each device's firmware, state, LEDs and live values, and every setting and flag in a
  read-only table. "save settings" writes a snapshot ([docs/snapshot.md](docs/snapshot.md)) and
  "open snapshot" shows one without a device. This slice never writes to a device.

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
cargo run -p vebus --example probe -- --sim
cargo run -p vebus --example probe -- --port /dev/ttyUSB0
```

The probe only reads. The protocol reference is in `docs/victron/`.

## Compare

The compare tab takes two sides, each a snapshot, a VE Configure `.rvms` file or the live device, and
lists the settings and flags that differ with both values. It is read only.

## Releasing

A release is a pushed `v*` tag that equals the workspace version and has a section in `CHANGELOG.md`.
`.github/workflows/release.yml` builds tar.gz, zip, deb, dmg and msi, a source archive and
`SHA256SUMS`. A manual run with a `tag` input builds without publishing. The repository has no remote
yet, so the workflow has never run. Needs: a remote, then bump the version and the CHANGELOG, `cargo check
--workspace --locked`, tag, push the tag. No app icon exists yet, so the dmg and msi carry none.

## Licence

GPL-3.0-or-later.
