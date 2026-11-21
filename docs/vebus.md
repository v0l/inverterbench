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
| Command | ASCII command letter: `V`, `A`, `L`, `F`, `W`, `S`, `R`. |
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
| CommandSendSoftwareVersion, short frames | 7.3.1 | Done | `Mk2::device_version` |
| CommandGetSetDeviceState, inquiry only | 7.3.2 | Done | `Mk2::device_state` |
| CommandReadRAMVar, one ID per request | 7.3.3 | Done | `Mk2::read_ram_var` |
| CommandReadSetting | 7.3.4 | Done | `Mk2::read_setting` |
| CommandGetSettingInfo, short frames | 7.3.8 | Done | `Mk2::setting_info`, `SettingInfo` |
| CommandGetRAMVarInfo, scale, offset, signed and bit variables | 7.3.9 | Done | `Mk2::ram_var_info`, `RamVarInfo` |
| Units table | 7.3.10 | Data | `data/vebus.toml` |
| RAM variable, setting, flag and virtual switch tables | 7.3.13 | Data | `data/vebus.toml`, `table.rs` |
| CommandWriteSetting, CommandWriteRAMVar, CommandWriteData | 7.3.5-7.3.7 | Done, locked, simulator only | `write.rs`, `Mk2::write_setting` |
| Simulator Multi built from appendix 1 and 2 | Appendix 1, 2 | Done | `SimMulti` |
| Replay of the appendix 2 dump | Appendix 2 | Done | `ReplayLink`, `data/appendix2.log`, `tests/appendix2.rs` |
| Serial link | 3.1 | Done, behind the `serial` feature | `link.rs` |
| Panel state `S`, panel frames 0x40 | 5 | Not implemented: `S` changes the device state | |
| Long Winmon frames (mode 2), `X`/`Y`/`Z`/`x`/`y`/`z` | 7.3 | Not implemented | |
| CommandWriteViaID, snapshots `F 6` and 0x38, reset `F 8`, BOL `F 9` | 6.3, 6.4, 7.3.11, 7.3.12 | Not implemented | |
| VE 9-bit RS485 mode | 3.4 | Detected (`Mk2Version::is_vebus`), not spoken | |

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

Turning a plan into bytes needs `write::write_setting` or `write::write_ram_var`, which take an
`&Unlocked`. The only constructor is `Unlocked::for_session`, called from `Mk2::write_setting` and
`Mk2::write_ram_var` after the device is identified, the setting was read and a snapshot was provided.
`tests/write_refusals.rs` fails if any other source file builds one. `SimMulti` applies writes within
the device's range and has misbehaving modes (`Misbehaviour`) for the failure paths.

## Probe

```
cargo run -p vebus --example probe -- --sim
cargo run -p vebus --example probe -- --port /dev/ttyUSB0
```

It prints the MK2 firmware, the devices found, the device firmware and state, LEDs, a few RAM variables,
the DC and AC info frames, the input current limits and a set of settings with units and ranges. It only
sends read commands.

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
