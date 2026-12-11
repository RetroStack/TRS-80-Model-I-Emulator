# bin/

A convenient place for a prebuilt `trs80` binary — this is where
`scripts/install-binary.sh` puts one.

No binary is checked in: each is for one platform, and a release builds one per platform
plus the headless Linux builds.

## Getting one

**Download a release** (no Rust toolchain needed):

```sh
scripts/install-binary.sh              # macOS and Linux
powershell -ExecutionPolicy Bypass -File scripts/install-binary.ps1   # Windows
```

`.mcp.json` finds a binary here when there is no source build (`scripts/trs80`).

Both detect the platform, fetch the matching asset from the GitHub releases page, check
it against the release's `SHA256SUMS`, and put it here. They read:

| Variable | What it does |
|---|---|
| `TRS80_VERSION` | A release tag, with its `v` (`v0.2.0`). Default: the latest release. |
| `TRS80_HEADLESS` | `1` for the Linux build with no sound or display libraries, for a server or container. |
| `TRS80_REPO` | Another `owner/repo` to fetch from, such as a fork. |
| `TRS80_ALLOW_UNVERIFIED` | `1` to install a release that publishes no `SHA256SUMS`, or on a system with no `sha256sum` or `shasum`. Refused otherwise. |

A network failure (DNS, a proxy, TLS) is said as one, not as a missing release.

**Or build from source**, if you have Rust:

```sh
cargo build --release
cp target/release/trs80 bin/           # trs80.exe on Windows
```

A headless build — no sound card, no display, no development headers — is
`cargo build --release --no-default-features`. That is the right one for a server or a
container, and it still runs the whole agent surface.

**Cross-compiling for Windows**, from macOS or Linux, without a Windows machine. The
release workflow builds the official `trs80.exe` natively (MSVC); to make one locally,
use [zig](https://ziglang.org/download/) as a self-contained linker — no mingw needed:

```sh
rustup target add x86_64-pc-windows-gnu
cargo install cargo-zigbuild            # zig must be on PATH
cargo zigbuild --release --target x86_64-pc-windows-gnu -p trs80-cli
cp target/x86_64-pc-windows-gnu/release/trs80.exe bin/
```

That is the full window-and-sound build; add `--no-default-features` for the headless
one. The result is a GNU-ABI binary: it does what the MSVC build the release publishes does,
but it is not byte-identical to it, so smoke-test it on Windows before shipping it as one.

## Checking it works

```sh
bin/trs80 run --type 'PRINT 2+2\n'
```

should print a screen with `4` on it.
