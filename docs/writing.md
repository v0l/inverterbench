# Writing settings

Writing is built and tested against the simulator only. No Victron inverter and no MK3-USB was available while it was written, so the write path has never run on hardware. It is off by default.

## Switches

- The cargo feature `writes` of `inverter-config` compiles the write widgets. The default build has none, and a test checks that the settings view has no input, checkbox or combo box besides the filter.
- Edit mode is offered only for the simulator links. A real serial port needs `INVERTER_CONFIG_ALLOW_REAL_WRITES=1` in the environment as well. A banner says which case is active.

```
cargo run -p inverter-config --features writes -- --sim
INVERTER_CONFIG_ALLOW_REAL_WRITES=1 cargo run -p inverter-config --features writes
```

## Safety rules

The rules come from the MK2 protocol document, section 7.3.13.

- Never change a flag marked unused (bits 35 to 63). The result is unpredictable.
- Never change a "not promoted option" (bits 9, 10 and 12). It can damage the device.
- Never set a flag bit the device does not report in its mask. It can change other flags.
- Flag 3 (Disable Wave Check) and flag 7 must hold inverted values.
- A value outside the minimum and maximum the device reports is refused.
- A device or setting the app cannot identify is never written.

`vebus::write::WritePlan` enforces these. The app disables the matching bit controls and shows the reason next to each.

## Unlock conditions

`Unlocked` has one constructor, `Unlocked::for_session(&SessionProof)`, and `SessionProof` can only be issued inside `Mk2` when a write is sent. `Mk2::write_setting` and `Mk2::write_ram_var` refuse unless all of these hold:

1. The device address is selected and its firmware version was read, and the firmware is in a known VE.Bus family (19, 20, 26 or 27 as the first digits, from section 7.3.2).
2. The setting was read from the device just before the write, so the write compares against a live value.
3. A snapshot of every setting has been saved to disk in this session and handed to `Mk2::provide_snapshot`, and it contains the setting being changed.
4. The device state is not Down, Startup or in slave mode (section 7.3.2).
5. The plan passes the refusals above.

A test fails if any other source file builds an `Unlocked` or issues a proof.

The same token guards the other commands that change the device: CommandWriteViaID (7.3.11), reset
`F 8` (6.3), Battery Operational Limits `F 9` (6.4) and panel state `S` (5). Each token is issued for
one of them only, and `Mk2::reset_devices`, `Mk2::send_bol` and `Mk2::send_panel_state` need conditions
1 and 3 as well. The app calls none of them.

## Write, read back, restore

The app sends CommandWriteSetting then CommandWriteData (7.3.6, 7.3.7), waits for the 0x88 acknowledge, then reads the setting back. If the value differs, or the acknowledge or the read back is missing, the error says so and the previous value is written back and read again. The error states whether the restore worked. Nothing fails silently.

## The app

1. Connect, open the settings tab, press edit mode.
2. Pick a setting. The range and unit from the device are shown. The review key stays disabled until the value is valid.
3. Review shows a modal naming the device and its firmware, with old and new values (flags per bit). Nothing is sent until write is pressed.
4. Before the first write the app saves a snapshot (docs/snapshot.md format) to the snapshot folder and shows its path.
5. After the write the value is read again and shown. A mismatch is shown as an error.
6. Restore from snapshot lists every setting that differs, in a modal, and writes them back after confirmation. Settings that now refuse (for example unused flags) are listed as skipped.

The simulator link list also has simulators that drop a write, return a wrong read back, or go silent, to see the failure messages.

## Verifying on hardware

Do this only with a Multi or Quattro you can afford to reconfigure, connected through an MK3-USB, with the DC and AC sides in a safe state.

1. Read only first. Run `cargo run -p vebus --example probe -- --port /dev/ttyUSB0`. Check the firmware, the state and a few settings against VictronConnect or VE Configure.
2. Open the app without the feature, connect, and save settings from the settings tab. Keep that file somewhere safe.
3. Run with `--features writes` and `INVERTER_CONFIG_ALLOW_REAL_WRITES=1`. Connect and confirm the red banner.
4. Pick one harmless setting, for example UBatAbsorption moved by 0.1 V, or Repeated Absorption Time by one minute. Review the diff, confirm, and check the read back.
5. Check the same value in VE Configure.
6. Restore from snapshot, confirm, and check the value is back in both tools.
7. Report the result, including the firmware version, on the tracking issue before any other setting is tried.
