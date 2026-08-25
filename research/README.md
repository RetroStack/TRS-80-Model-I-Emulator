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
| [`schematics-model-1-ei-rev-d.md`](schematics-model-1-ei-rev-d.md) | The Expansion Interface Rev D: the `37Ex` decode, the 40 Hz timer and how it is acknowledged, the interrupt buffers, the FD1771 and its drive-select latch, the printer, the cassette relay and the RAM banks. |
| [`schematics-percom-doubler.md`](schematics-percom-doubler.md) | The Percom Doubler: two controllers on one board and the `37EC` write that chooses between them. |
| [`schematics-model-1-rs232.md`](schematics-model-1-rs232.md) | The RS-232-C card: an HD6402 and a COM8116 on ports `E8`–`EB`, and why a status register that reads zero deadlocks a driver. |
