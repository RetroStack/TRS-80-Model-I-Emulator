# bin/

A convenient place for a prebuilt `trs80` binary — this is where
`scripts/install-binary.sh` puts one.

Nothing here is checked in — a binary is per-platform and would be six binaries.

## Getting one

**Download a release** (no Rust toolchain needed):

```sh
scripts/install-binary.sh              # macOS and Linux
powershell -ExecutionPolicy Bypass -File scripts/install-binary.ps1   # Windows
```

Both detect the platform, fetch the matching asset from the GitHub releases page, and
put it here.

**Or build from source**, if you have Rust:

```sh
cargo build --release
cp target/release/trs80 bin/           # trs80.exe on Windows
```

A headless build — no sound card, no display, no development headers — is
`cargo build --release --no-default-features`. That is the right one for a server or a
container, and it still runs the whole agent surface.

## Checking it works

```sh
bin/trs80 run --type 'PRINT 2+2\n'
```

should print a screen with `4` on it.
