# Settings snapshot format

A snapshot is the settings read from every VE.Bus device on the link, written by the app's
"save settings" key. It is the backup a later write slice will restore from, so it keeps the raw
values exactly as the device reported them, with the scale, offset and limits needed to read them.

Files are TOML, named `vebus-<device firmware>-<unix time>.toml`, and opened with "open snapshot"
for viewing without a device.

## Version 1

Top level:

| key | type | meaning |
|---|---|---|
| `format` | string | always `"inverter-config settings snapshot"` |
| `version` | integer | `1`. A file with any other version is refused. |
| `saved_unix` | integer | seconds since 1970-01-01 UTC when it was written |
| `source` | string | the link it was read from: `simulator`, a serial port path, or the snapshot it was saved from |
| `mk2_firmware` | integer, optional | the MK2/MK3 firmware version, when read from a live link |
| `[[device]]` | table array | one per VE.Bus device found |

Each `[[device]]`:

| key | type | meaning |
|---|---|---|
| `address` | integer | VE.Bus address 0 to 31 |
| `firmware` | integer | the device firmware version (CommandSendSoftwareVersion) |
| `[[device.setting]]` | table array | every setting the device reports as supported, in ID order |

Each `[[device.setting]]`:

| key | type | meaning |
|---|---|---|
| `id` | integer | the setting ID (section 7.3.13.2 of the MK2 protocol document) |
| `name` | string | the name from the setting table, for people reading the file |
| `raw` | integer | the 16-bit value the device returned. This is the value a restore writes. |
| `value` | float | `scale * (raw + offset)`, the value shown in the app |
| `unit` | string | the unit symbol, empty when there is none |
| `scale` | integer | Sc from CommandGetSettingInfo: positive multiplies, negative divides |
| `offset` | integer | Offset from CommandGetSettingInfo |
| `default` | integer | the raw default |
| `minimum` | integer | the raw minimum |
| `maximum` | integer | the raw maximum; for a flags setting, the mask of supported flags |
| `[[device.setting.flag]]` | table array | only on the four flags settings (0, 1, 60, 61): one per bit |

Each `[[device.setting.flag]]`:

| key | type | meaning |
|---|---|---|
| `bit` | integer | the flag number 0 to 63 (7.3.13.3, 7.3.13.5) |
| `name` | string | the flag name, or `unused` |
| `on` | boolean | the bit in `raw` |
| `status` | string | `promoted`, `not_promoted` or `unused`. The last two must never be changed. |

On open, the app checks that every setting ID is in the table, that `scale` is not zero, that
`value` agrees with `raw`, and that every flag agrees with its bit in `raw`. A file that fails any
check is refused with the reason.

## Example

Cut down to one plain setting and one flags setting with two of its sixteen flags:

```toml
format = "inverter-config settings snapshot"
version = 1
saved_unix = 1763725000
source = "simulator"
mk2_firmware = 1130131

[[device]]
address = 0
firmware = 2629459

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
