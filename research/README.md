# research/

Primary hardware reference the emulator was built against: RetroStack's reconstructions of
the Model I schematics, read sheet by sheet. Where the emulator does something the period
documentation gets wrong — the port-`FF` width readback, the mode-select inversion, the
cassette DAC's rest voltage, the two Japanese character generators — the reasoning is
carried in the code at the point of use, and traced back to the sheet here.

| file | what it is |
|---|---|
| [`schematics-model-1-rev-g.md`](schematics-model-1-rev-g.md) | The Rev G main board, sheet by sheet. |
| [`schematics-japanese-model-1.md`](schematics-japanese-model-1.md) | The Japanese board: two character generators and a PAL selecting between them from port `FF` bit 7, and how it differs from Rev G. |
