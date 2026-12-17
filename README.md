# inverterbench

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
- `crates/app` (package `inverterbench`): the egui_bench app. Pick VE.Bus or VE.Direct, connect to
  a simulator or a serial port, see each device's firmware, state and live values, and every setting
  in a read-only table. The app reaches both families only through the `Device` trait. "save
  settings" writes a snapshot ([docs/snapshot.md](docs/snapshot.md)) and "open snapshot" shows one
  without a device. The compare tab lists the settings and flags that differ between two sides, each a
  snapshot, a VE Configure `.rvms` file or the live device.

Not a monitoring dashboard or a cloud service. No firmware flashing.

## What works and what is unverified

Works and tested against the Victron documents and the simulators: MK2 and MK3 framing, VE.Bus device
discovery, reading every setting, flag and live value, VE.Direct text and HEX reads for MPPT and BMV,
snapshot save and open, VE Configure `.rvms` import, the compare tab.

Unverified: nothing has run against real hardware yet, on any family. The serial links, timing and the
MK3 path have only met the simulators. The macOS dmg, the Windows msi and the release workflow have not
run on CI. Writing to a device is not available.

## Safe writing rules

Nothing in this repository writes to a device it cannot identify. Today no code path writes at all: the
write encoders exist and are tested against the document, but calling them needs an `Unlocked` token
that nothing creates yet. When writing arrives it follows these rules.

- No write to a device or firmware the app does not know.
- Every write needs a token for that one command, issued only after the user confirms.
- The user sees a diff of old and new values first, and a snapshot backup is saved before the first write.
- A backup can be restored through the same path.
- Setting IDs outside the table, unused flags and the flags Victron marks "Not promoted option" are
  refused, because the document says those can damage the device.

## Run

```
cargo run -p inverterbench
cargo run -p inverterbench -- --sim --tab device
cargo run -p inverterbench -- --sim-mppt --tab device
cargo run -p inverterbench -- --sim-bmv --tab device
cargo run -p vebus --example probe -- --sim
cargo run -p vebus --example probe -- --port /dev/ttyUSB0
cargo test --workspace
```

The probe only reads. The protocol reference is in `docs/victron/`.

## Logging, headless commands and settings

Logging uses the `log` facade with `flexi_logger` for the file: one persistent log in the state
directory (`~/.local/state/inverterbench/logs`, override with `--state-dir` or
`INVERTERBENCH_STATE_DIR`), rotated at 1 MiB keeping 5 files, plus a console stream. The level comes
from `RUST_LOG`, else the `log.level` setting, else `info`. Every device read, every confirmed write
(setting, old raw, new raw, the read back) and every refusal or failure is logged, and a panic is
logged with a backtrace. Serials and file contents are not logged.

```
inverterbench check --write 2=2840        read the simulator, snapshot, confirm one write
inverterbench check --source /dev/ttyUSB0 --json
inverterbench log path|tail|export <file>|level [error|warn|info|debug|trace]
inverterbench config get|set|export|import
```

The window app keeps its settings in `settings.toml` in the state directory. A `config.toml` next to
it seeds an empty store once. Saved settings snapshots are user data and stay separate.

## Releasing

A release is a pushed `v*` tag that equals the workspace version and has a `## [x.y.z]` section in
`CHANGELOG.md`. `.github/workflows/release.yml` builds `inverterbench-<tag>-<target>` as tar.gz, zip,
deb, dmg and msi, plus `inverterbench-<tag>-source.tar.gz` with its `.sha256`, and `SHA256SUMS`. A manual
run with a `tag` input builds without publishing. The app has no icon yet, so the dmg, msi and deb carry
none.

## Licence

GPL-3.0-or-later.
