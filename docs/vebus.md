# vebus: the MK2/MK3 protocol library

`crates/vebus` speaks the protocol in Victron's "Interfacing with VE.Bus products - MK2 Protocol 3.14"
(`docs/victron/mk2-protocol-3.14.txt`). Section numbers below refer to that document.

## Serial line

2400 baud, 8 data bits, no parity, 1 stop bit (3.1). The document gives one rate for the MK2.2, MK2-USB
and MK3-USB, so `BAUD_RATE` and `MK3_BAUD_RATE` are both 2400. A serial MK2.2 needs DTR driven to power
its RS232 side; `SerialLink::open` sets it. Replies are awaited for 500 ms, and 1000 ms for the
MasterMultiLED frame (`F 5`), which can take up to 750 ms (3.3).

## Frame layout

```
<Length> 0xFF <Command> <Data0> ... <Datan-1> <Checksum>
```

| Byte | Meaning |
|---|---|
| Length | Bytes between Length and Checksum. Bit 7 set means two LED status bytes are appended before the checksum (3.2, 5). |
| 0xFF | Marks an MK2 frame. Replies to `F` are VE.Bus frames that carry a frame type (0x20 info, 0x41 MasterMultiLED, 0x3C BOL, 0x40 panel) in this place instead. |
| Command | ASCII command letter: `V`, `A`, `L`, `F`, `W`, `X`, `Y`, `Z`, `x`, `y`, `z`, `S`, `R`. |
| Data | Little endian. Replies may grow in newer firmware, so extra bytes are ignored. |
| Checksum | Chosen so that every byte of the frame, Length and Checksum included, sums to 0 mod 256. |

The 0xFF rule: old MK2 firmware read a frame whose last byte before the checksum is 0xFF differently, and
the document then asked for a 0x00 pad byte with Length incremented. It now says to ignore that and use
current MK2 firmware, so `Frame::encode` never pads. `Frame::encode_zero_padded` adds the pad for an old
MK2 and only when the last byte is 0xFF, as the document requires. The decoder accepts either form.

The decoder (`Decoder`) is a byte stream parser. It keeps a partial frame until the rest arrives, skips
a byte at a time when the length, marker or checksum does not fit, and `resync()` drops a frame whose
length byte promised more than ever arrived, so a lost byte costs at most the frame it was in and the
one after it.

## Worked example

Appendix 1, "Request the scale and offset information of the DC voltage", is a `W` frame asking for
CommandGetRAMVarInfo (0x36) on RAM variable 4 (UBat):

| Byte | Value | Meaning |
|---|---|---|
| 0 | `05` | Length: five bytes follow before the checksum |
| 1 | `FF` | MK2 frame marker |
| 2 | `57` | `'W'`, a Winmon command for the selected address |
| 3 | `36` | CommandGetRAMVarInfo |
| 4 | `04` | RAM ID, low byte: UBat |
| 5 | `00` | RAM ID, high byte |
| 6 | `6B` | Checksum: 05 + FF + 57 + 36 + 04 + 00 = 0x195, and 0x195 + 0x6B = 0x200, which is 0 mod 256 |

Appendix 2 shows the reply as `08 FF W 8E 9C 7F 8F 00 00`: two W frames, 0x8E carrying Sc = 0x7F9C and
0x8F carrying Offset = 0. Sc is positive, so the value is unsigned; 0x7F9C = 32668 is at least 0x4000, so
Scale = 1 / (0x8000 - 32668) = 1/100 (7.3.9). A UBat reading of 2641 is therefore 26.41 V, which matches
the 26.4 V the appendix prints from the DC info frame.

## What is implemented

| Area | Section | State | Code |
|---|---|---|---|
| Frame encode, checksum, LED-appended frames, optional zero pad | 3.2 | Done | `frame.rs` |
| Streaming decoder: partial reads, garbage, lost bytes | 3.2 | Done, property tested | `frame.rs`, `tests/framing.rs` |
| MK2 version `V`, mode byte, address in use | 3.4 | Done | `command.rs` |
| Address `A`, read and select | 7.1 | Done | `command.rs`, `client.rs` |
| Device discovery, stop after 3 silent addresses | 7.2 | Done | `Mk2::discover` |
| LED status `L` | 4 | Done | `LedStatus` |
| Info frames `F 0..4`, DC and AC, scaled with the RAM info | 6.1 | Done | `info.rs` |
| MasterMultiLED `F 5` | 6.2 | Done | `MasterMultiLed` |
| CommandSendSoftwareVersion, short and long frames | 7.3.1 | Done | `Mk2::device_version` |
| CommandGetSetDeviceState, inquiry only | 7.3.2 | Done | `Mk2::device_state` |
| CommandReadRAMVar, one ID per short request, up to six per long request | 7.3.3 | Done | `Mk2::read_ram_var`, `Mk2::read_ram_vars` |
| CommandReadSetting | 7.3.4 | Done | `Mk2::read_setting`, `Mk2::read_settings` |
| CommandGetSettingInfo, short and long frames, access level | 7.3.8 | Done | `Mk2::setting_info`, `SettingInfo` |
| CommandGetRAMVarInfo, scale, offset, signed and bit variables | 7.3.9 | Done | `Mk2::ram_var_info`, `RamVarInfo` |
| Units table | 7.3.10 | Data | `data/vebus.toml` |
| RAM variable, setting, flag and virtual switch tables | 7.3.13 | Data | `data/vebus.toml`, `table.rs` |
| CommandWriteSetting, CommandWriteRAMVar, CommandWriteData | 7.3.5-7.3.7 | Done, locked, simulator only | `write.rs`, `Mk2::write_setting` |
| Long Winmon frames (mode 2), `X`/`Y`/`Z` and addressed `x`/`y`/`z` | 7.3 | Done | `command::WinmonRead`, `LongWinmon`, `Mk2::detect_winmon_mode` |
| CommandWriteViaID, setting or RAM, RAM only flag | 7.3.11 | Done, locked, long frames only, simulator only | `write::ViaIdPlan`, `Mk2::write_setting_via_id` |
| RAM snapshot `F 6` and CommandReadSnapShot 0x38 | 6, 7.3.12 | Done | `Mk2::take_ram_snapshot`, `Mk2::read_ram_snapshot` |
| Reset VE.Bus device `F 8` | 6.3 | Done, locked, not in the app | `Mk2::reset_devices` |
| Battery Operational Limits `F 9`, BOL response 0x3C | 6.4 | Done, locked, not in the app | `special::BolLimits`, `Mk2::send_bol` |
| Panel state `S`, both variants and the optional bytes | 5 | Done, locked, not in the app | `special::PanelState`, `Mk2::send_panel_state` |
| Panel frames 0x40, standard and extended | 5.1 | Done, decode only | `special::PanelFrame`, `Mk2::panel_frames` |
| Simulator Multi built from appendix 1 and 2 | Appendix 1, 2 | Done, short and long mode | `SimMulti` |
| Replay of the appendix 2 dump | Appendix 2 | Done | `ReplayLink`, `data/appendix2.log`, `tests/appendix2.rs` |
| Serial link | 3.1 | Done, behind the `serial` feature | `link.rs` |
| VE 9-bit RS485 mode | 3.4, 3.6 | Detected (`Mk2Version::is_vebus`), not spoken: the document does not describe it, see below | |

## Long Winmon frames

The MK2 starts in Winmon mode 1 and turns long frames sent to it into short ones (7.3). Mode 2 is chosen
with bit 0 of `<FlagsExt0>` in a variant 2 `S` command (5), which is a state change and so goes through
`Mk2::send_panel_state`. `Mk2::detect_winmon_mode` sends CommandSendSoftwareVersionPart0 as an `X`
frame: a reply of `X 82` with four or more data bytes is a mode 2 reply, anything else (including
silence) means mode 1. After that every read method uses the long form when the mode is 2.

Commands are tagged `X`, `Y`, `Z` in turn, and replies carry the same tag in upper case, so
`Mk2::read_settings` sends three requests in one write and matches replies by tag, whatever order they
come in. If a batch goes silent it retries one request at a time. A full settings read first asks for
the info of every setting in the table, then the value of each supported one.

Measured against `SimMulti::appendix2` (66 settings in the table, 17 supported), counting one round trip per write to the link:

| Read | Round trips | Bytes on the line |
|---|---|---|
| Mode 1, one `W` per info and per value | 83 | 1434 |
| Mode 2, `X`/`Y`/`Z` batches of three | 28 | 1217 |

`tests/long_winmon.rs` checks those counts and that both reads give the same table. The document says
the replies to `W` must be awaited before the next `W` or `A` (7.1); it does not say how many tagged
requests the MK2 queues, so the batch size of three, one per tag, is the most the tag scheme can tell
apart.

## VE 9-bit RS485

Section 3.4 only says that a mode byte of `W` in the version reply means the target speaks VE 9-bit
RS485, and 3.6 that the MK2 falls back to it when it hears no VE.Bus frames. For the protocol itself the
document points to "VE - Interfacing with the Phoenix Product Range", which is not in `docs/victron/`.
Missing, so not implemented:

- the frame layout and checksum of a 9-bit frame, and how the ninth bit is carried through the MK2;
- the baud rate the MK2 changes to (3.6 says it changes, not to what);
- the command set, addresses and replies of a Phoenix device;
- the setting and RAM IDs, scales and units on those devices.

`probe` and the app report a 9-bit target and send it nothing beyond `V`.

## Writing

Writing is documented in `docs/writing.md`. `write::WritePlan` checks a proposed
write and refuses it when:

- the setting or RAM variable ID is not in the table (`UnknownSetting`, `UnknownRamVar`);
- the device info has not been read, or the device reports the setting unsupported;
- the value is outside the device's minimum and maximum;
- a flag write changes an unused flag, bits 35-63 (`UnusedFlag`);
- a flag write changes a "Not promoted option", bits 9, 10 and 12 (`NotPromotedFlag`), which the document
  says can damage the device;
- a flag write changes a flag the device's mask does not report (`UnsupportedFlag`);
- flag 3 (Disable Wave Check) and flag 7 would not hold inverted values.

Turning a plan into bytes needs `write::write_setting`, `write::write_ram_var` or `write::write_via_id`,
which take an `&Unlocked`. The other state changes, `write::reset_devices` (`F 8`), `write::send_bol`
(`F 9`) and `write::send_panel_state` (`S`), take one too. An `Unlocked` carries one `Grant` (a write
to one target, a reset of one long address, BOL, or panel state) and encodes nothing else. The only
constructor is `Unlocked::for_session`, called once in `Mk2`, after the device is identified with a
known firmware and a snapshot was provided; writes also need the setting read and the device state
checked. `tests/write_refusals.rs` fails if any other source file builds one, and `tests/special.rs`
checks every state change is refused without an identified device, with unknown firmware, or without
a snapshot.

CommandWriteViaID is also refused when the MK2 is not in Winmon mode 2 (`NeedsLongWinmon`), when the ID
does not fit its one byte field, and for a RAM only write on device firmware below 412. BOL is refused
unless the interface is an MK3 at 203 or later and the device at 415 or later (6.4), and for a current
wider than 24 bits. Panel state with a reserved flag bit set is refused. The app calls none of
`reset_devices`, `send_bol`, `send_panel_state` or the via ID writes, and `crates/app/tests/app.rs`
checks that. `SimMulti` applies writes within the device's range and has misbehaving modes
(`Misbehaviour`) for the failure paths.

## Probe

```
cargo run -p vebus --example probe -- --sim
cargo run -p vebus --example probe -- --port /dev/ttyUSB0
```

It prints the MK2 firmware, the Winmon mode, the devices found, the device firmware and state, LEDs, a
few RAM variables, the DC and AC info frames, the input current limits and a set of settings with units
and ranges. It only sends read commands.

## VE Configure files (.rvms)

`vebus::rvms::Rvms` reads a VE Configure remote export, read only. Layout (little endian), worked out
against section 7.3.13.2 and a real two-unit export:

| part | layout |
|---|---|
| file | u16 length, `VEConfig setting section file`, then sections |
| section | u16 name length, name, u32 absolute end offset, payload |
| `Mk2vscInfo` | VE Configure version as u16 length plus text at payload offset 4 |
| `BareSettingInfo` | u32 firmware at 4, then from offset 11 one 10 byte entry per setting ID: scale, offset, default, minimum, maximum as u16. Scale 0 means not supported. |
| `BareSettingData` | one per unit: u32 firmware at 8, u16 length plus serial at 0x24, then u16 raw values per setting ID from 0x46 |

Every raw value in the reference file sits inside its own minimum and maximum, and setting 63 carries the
0x8000 bias the table describes. `Rvms::sim` builds a `SimMulti` from the units. The fixture
`crates/vebus/tests/data/reference.rvms` is cut down from a real export with the serial numbers blanked.
The app opens `.rvms` files from "open snapshot".
