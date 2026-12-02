# Changelog

## [Unreleased]

## [0.1.0] - 2026-12-02

- Read only app for Victron VE.Bus over an MK2 or MK3 or the built in simulator: devices, live values and every setting and flag.
- VE.Direct, read only: SmartSolar and BlueSolar MPPT, BMV and SmartShunt over a VE.Direct to USB cable, with an MPPT and a BMV simulator (`--sim-mppt`, `--sim-bmv`).
- One device trait behind the app for VE.Bus and VE.Direct.
- Save settings to a snapshot file and open one without a device. Snapshot format version 2 carries the device family. Version 1 files and files from before the rename still open.
- Open a VE Configure `.rvms` file.
- Compare tab: a diff table of changed settings and flags between two snapshots, a VE Configure file or the live device. It refuses a VE.Bus side against a VE.Direct side.
- Nothing writes to a device in this release.
- Release packaging: tar.gz, zip, deb, dmg and msi, source archive and `SHA256SUMS`.
