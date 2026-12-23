# Changelog

## [Unreleased]

## [0.1.1] - 2026-12-23

- Fix: the AUR package panicked at start on a clean Arch. The window libraries it loads at run time are now listed, and the desktop file ships in the Linux archive.
- Fix: a release dry run no longer fails at checkout before the tag exists.
- Settings rows stack at phone width instead of being clipped.
- Logging: every device read and confirmed write goes to a rotating log, a `check` command reads and snapshots without a window, and the app keeps its settings in a store.
- Releases publish debs to apt.v0l.io and packages to the AUR.

## [0.1.0] - 2026-12-02

- Read only app for Victron VE.Bus over an MK2 or MK3 or the built in simulator: devices, live values and every setting and flag.
- VE.Direct, read only: SmartSolar and BlueSolar MPPT, BMV and SmartShunt over a VE.Direct to USB cable, with an MPPT and a BMV simulator (`--sim-mppt`, `--sim-bmv`).
- One device trait behind the app for VE.Bus and VE.Direct.
- Save settings to a snapshot file and open one without a device. Snapshot format version 2 carries the device family. Version 1 files and files from before the rename still open.
- Open a VE Configure `.rvms` file.
- Compare tab: a diff table of changed settings and flags between two snapshots, a VE Configure file or the live device. It refuses a VE.Bus side against a VE.Direct side.
- Nothing writes to a device in this release.
- Release packaging: tar.gz, zip, deb, dmg and msi, source archive and `SHA256SUMS`.
