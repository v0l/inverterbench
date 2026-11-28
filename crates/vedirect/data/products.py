import re
import sys
from pathlib import Path

DOCS = Path(__file__).resolve().parents[3] / "docs" / "victron"


def kind(name):
    if name.startswith("BMV") or name.startswith("SmartShunt"):
        return "bmv"
    if "MPPT" in name:
        return "mppt"
    if name.startswith("Phoenix Inverter"):
        return "inverter"
    if name.startswith("Phoenix Smart") and "Charger" in name:
        return "charger"
    if name.startswith("Orion"):
        return "dcdc"
    sys.exit("unknown product family: " + name)


def main():
    out = []
    seen = {}
    text = (DOCS / "vedirect-protocol-3.34.txt").read_text()
    start = text.index("The product id:")
    end = text.index("These models are phased out")
    for line in text[start:end].splitlines():
        m = re.match(r"\s+(\S.*?\S)\s{2,}0x([0-9A-Fa-f]{3,4})(\*?)\s*$", line)
        if m:
            name = m.group(1).rstrip("*")
            seen[int(m.group(2), 16)] = (name, kind(name), bool(m.group(3)))
    hexdoc = (DOCS / "vedirect-hex-mppt-rev18.txt").read_text()
    for m in re.finditer(r"^\s*(0xA1[01][0-9A-F])\s+(SmartSolar MPPT RS \S+)", hexdoc, re.M):
        seen.setdefault(int(m.group(1), 16), (m.group(2), "mppt", False))
    for name, pid in [("BMV-600S", 0x200), ("BMV-602S", 0x201), ("BMV-600HS", 0x202)]:
        seen.setdefault(pid, (name, "bmv", True))
    for pid in sorted(seen):
        name, k, old = seen[pid]
        name = name.replace("|", "/")
        out.append("[[product]]")
        out.append(f"id = 0x{pid:04X}")
        out.append(f'name = "{name}"')
        out.append(f'kind = "{k}"')
        if old:
            out.append("phased_out = true")
        out.append("")
    Path(sys.argv[1]).write_text("\n".join(out))


if __name__ == "__main__":
    main()
