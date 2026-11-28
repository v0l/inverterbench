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

## Compare

The compare tab takes two sides, each a snapshot, a VE Configure `.rvms` file or the live device, and
lists the settings and flags that differ with both values. It is read only.

## Releasing

A release is a pushed `v*` tag that equals the workspace version and has a section in `CHANGELOG.md`.
`.github/workflows/release.yml` builds tar.gz, zip, deb, dmg and msi, a source archive and
`SHA256SUMS`. A manual run with a `tag` input builds without publishing. The repository has no remote
yet, so the workflow has never run. Needs: a remote, then bump the version and the CHANGELOG, `cargo check
--workspace --locked`, tag, push the tag. The app has no icon yet: the macOS bundle has no `icon.icns`, the msi has no
`icon.ico` and the deb installs no icon under `usr/share/icons`. Add `packaging/macos/icon.icns` and
`packaging/windows/icon.ico`, then reference them in `Info.plist` (`CFBundleIconFile`) and
`inverter-config.wxs` (`Icon`, `ARPPRODUCTICON`), and an icon asset in the deb metadata.

Checked locally: `actionlint` passes on the workflow, `cargo deb -p inverter-config` builds a deb with the
binary, desktop file and docs, the wxs and plist parse as XML, and the source archive and release notes
steps run. Not run, because they need the CI runners: the macOS dmg, the Windows msi (no `wix` here) and a
workflow dispatch.

## Licence

GPL-3.0-or-later.
