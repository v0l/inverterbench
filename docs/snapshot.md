# Settings snapshot format

A snapshot is the settings read from every device on the link, written by the app's
"save settings" key. It is the backup a VE.Bus write restores from, so it keeps the raw values
exactly as the device reported them, with the scale, offset and limits needed to read them.

Files are TOML, named `<family>-<device firmware>-<unix time>.toml` (`vebus-2629459-1763725000.toml`,
`vedirect-16662-1763725000.toml`), and opened with "open snapshot" for viewing without a device.

The same format serves every device family behind the `device::Device` trait. The writer is
`device::Snapshot`; each family checks its own settings on open through a `device::Catalog`
(`vebus::CATALOG`, `vedirect::CATALOG`).

## Version 2

Version 2 adds the device family, so a VE.Direct snapshot can sit beside a VE.Bus one. The app
writes version 2 and still opens version 1 files, which are VE.Bus.

Top level:

| key | type | meaning |
|---|---|---|
| `format` | string | `"inverterbench settings snapshot"`. Older files say `"inverter-config settings snapshot"` and still open. |
| `version` | integer | `2`. Versions 1 and 2 are read; any other is refused. |
| `saved_unix` | integer | seconds since 1970-01-01 UTC when it was written |
| `source` | string | the link it was read from: `simulator`, a serial port path, or the snapshot it was saved from |
| `family` | string | `vebus` or `vedirect`. Missing means `vebus`. |
| `interface` | string, optional | the interface between the app and the device, `mk2` for VE.Bus. VE.Direct has none. |
| `interface_firmware` | integer, optional | the interface firmware, the MK2/MK3 version for VE.Bus |
| `[[device]]` | table array | one per device found |

Each `[[device]]`:

| key | type | meaning |
|---|---|---|
| `address` | integer | VE.Bus address 0 to 31; always 0 for VE.Direct, which is one device per cable |
| `firmware` | integer | the firmware word: CommandSendSoftwareVersion for VE.Bus, the HEX ping reply for VE.Direct |
| `version` | string, optional | the firmware as shown, `2629459` or `1.16` |
| `product_id` | integer, optional | the VE.Direct product id (PID), required for VE.Direct |
| `product` | string, optional | the product name from the product id table |
| `serial` | string, optional | the serial number |
| `[[device.setting]]` | table array | every setting the device reports, in read order |

Each `[[device.setting]]`:

| key | type | meaning |
|---|---|---|
| `id` | integer | the setting ID (VE.Bus, section 7.3.13.2 of the MK2 protocol) or the register ID (VE.Direct) |
| `name` | string | the name from the table, for people reading the file |
| `raw` | integer | the value the device returned. Signed for the VE.Direct sn16 and sn32 registers. This is the value a restore writes. |
| `value` | float | `scale * (raw + offset)`, the value shown in the app |
| `unit` | string | the unit symbol, empty when there is none |
| `scale` | integer | positive multiplies, negative divides: `-100` is 0.01 |
| `offset` | integer | added to raw before scaling; always 0 for VE.Direct |
| `default` | integer, optional | the raw default |
| `minimum` | integer, optional | the raw minimum |
| `maximum` | integer, optional | the raw maximum; for a VE.Bus flags setting, the mask of supported flags |
| `writable` | boolean, optional | `false` for a register the device documents as read only. Missing means `true`. |
| `[[device.setting.flag]]` | table array | only on the four VE.Bus flags settings (0, 1, 60, 61): one per bit |

Each `[[device.setting.flag]]`:

| key | type | meaning |
|---|---|---|
| `bit` | integer | the flag number 0 to 63 (7.3.13.3, 7.3.13.5) |
| `name` | string | the flag name, or `unused` |
| `on` | boolean | the bit in `raw` |
| `status` | string | `promoted`, `not_promoted` or `unused`. The last two must never be changed. |

On open, every setting is checked against its family's table. A setting ID or register that is not
in the table, a VE.Direct product id that is not known, a `scale` of zero or one that differs from
the table, a `value` that disagrees with `raw`, or a flag that disagrees with its bit in `raw` is
refused with the reason. The names, units, groups and choices shown come from the table, not from
the file.

## Version 1

Version 1 files have no `family`, `interface` or per device `version`, and carry the MK2 version as
`mk2_firmware`. They are read as VE.Bus with `interface = "mk2"`. Every version 1 setting has
`default`, `minimum` and `maximum`. `crates/app/tests/data/vebus-v1.toml` is a version 1 one and keeps the older format string,
"inverter-config settings snapshot". The app writes the format above and opens both.

## VE.Bus example

Cut down to one plain setting and one flags setting with two of its sixteen flags:

```toml
format = "inverterbench settings snapshot"
version = 2
saved_unix = 1763725000
source = "simulator"
family = "vebus"
interface = "mk2"
interface_firmware = 1130131

[[device]]
address = 0
firmware = 2629459
version = "2629459"

[[device.setting]]
id = 0
name = "Flags0"
raw = 160
value = 160.0
unit = ""
scale = 1
offset = 0
default = 160
minimum = 0
maximum = 65535

[[device.setting.flag]]
bit = 5
name = "AssistEnabled"
on = true
status = "promoted"

[[device.setting.flag]]
bit = 9
name = "Not promoted option"
on = false
status = "not_promoted"

[[device.setting]]
id = 2
name = "UBatAbsorption"
raw = 2880
value = 28.8
unit = "V"
scale = -100
offset = 0
default = 2880
minimum = 1900
maximum = 3200
```

## VE.Direct example

A SmartSolar MPPT 75/15 with one writable register and one read only register:

```toml
format = "inverterbench settings snapshot"
version = 2
saved_unix = 1763725000
source = "MPPT simulator"
family = "vedirect"

[[device]]
address = 0
firmware = 16662
version = "1.16"
product_id = 41043
product = "SmartSolar MPPT 75/15"
serial = "HQ1328Y6TF6"

[[device.setting]]
id = 60912
name = "Battery maximum current"
raw = 150
value = 15.0
unit = "A"
scale = -10
offset = 0

[[device.setting]]
id = 60895
name = "Charger maximum current"
raw = 150
value = 15.0
unit = "A"
scale = -10
offset = 0
writable = false
```
