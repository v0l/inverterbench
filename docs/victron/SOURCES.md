# Victron protocol documents

These are Victron Energy's own public protocol documents, kept here so the code can be checked
against a fixed copy. The `.txt` files are `pdftotext -layout` output of the PDF beside them.

| file | title | source |
|---|---|---|
| `mk2-protocol-3.14.pdf` | Interfacing with VE.Bus products, MK2 Protocol 3.14 | victronenergy.com, technical information |
| `vedirect-protocol-3.34.pdf` | VE.Direct Protocol, version 3.34 (14 April 2025): the text frames | https://www.victronenergy.com/upload/documents/VE.Direct-Protocol-3.34.pdf |
| `vedirect-hex-mppt-rev18.pdf` | VE.Direct Protocol, BlueSolar and SmartSolar MPPT chargers, Rev 18: the HEX protocol and MPPT registers | https://www.victronenergy.com/upload/documents/BlueSolar-HEX-protocol.pdf |
| `vedirect-hex-bmv-rev7.pdf` | BMV700 Series Hex protocol, Rev 7 (01-07-2021): BMV and SmartShunt registers | https://www.victronenergy.com/upload/documents/BMV-7xx-HEX-Protocol.pdf |

Fetched in November 2026. SHA-256 of the PDFs:

```
07e2878acda139a3b6c5f7d9f99e450b1d374da5f04073c15a4c17096d3f7e0c  vedirect-protocol-3.34.pdf
66db9edd2fcf939bda4d2a82e31cb16da9185b13e10ad36de95f3dcf199d60c5  vedirect-hex-mppt-rev18.pdf
54e4d7bd45fc1d07a66703782ff1860d1ea5495416ea94590ec1fe03f83ba7b1  vedirect-hex-bmv-rev7.pdf
```

## Licence

The documents carry no licence statement. They are copyright Victron Energy B.V. and published
freely on victronenergy.com for anyone building on the VE.Bus and VE.Direct interfaces. They are
not covered by this repository's GPL licence, and they are copied here unchanged for reference
only. The VE.Direct documents are also linked from Victron's "Data communication with Victron
Energy products" white paper.
