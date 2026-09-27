#!/bin/sh
#
# Everything in this folder that can be tested, tested. Run it from anywhere.
#
#   ./ios/test.sh              the Rust crate, then the app's unit tests in a simulator
#   ./ios/test.sh --rust-only  just the Rust crate, for a quick loop
#
# ## Why this exists rather than a CI job
#
# The repository's workflow runs `cargo test --workspace` from the root. This crate is not
# in that workspace — `ios/rust/Cargo.toml` declares its own empty `[workspace]` table on
# purpose, so that Cargo stops walking up and this folder stays self-contained. The
# consequence is that nothing outside this folder has ever compiled, let alone tested, a
# line of it.
#
# So this script is the only thing that makes the tests in here real. It is deliberately
# self-contained: it knows nothing about the Android folder and nothing about the root
# workspace, and running it must not require either of them.
#
# ## The crate is tested on the host, not on a device
#
# `cargo test` builds for the machine it runs on. That is exactly right here: the parts of
# this crate with tests — the key layout, the frame builder, the lamps, the sandbox rule
# and the C-ABI contract — are portable Rust with no iOS dependency. The part that *is*
# iOS-specific is the Swift half, and that is what the simulator pass below covers.

set -eu

here=$(cd "$(dirname "$0")" && pwd)

rust_only=false
for arg in "$@"; do
    case "$arg" in
        --rust-only) rust_only=true ;;
        -h|--help) sed -n '2,12p' "$0" | sed 's/^#\{1,2\} \{0,1\}//'; exit 0 ;;
        *) echo "error: unknown option $arg (try --help)" >&2; exit 2 ;;
    esac
done

# Cargo is usually not on the PATH a launcher or a build phase inherits, and this is the
# single most common reason a script like this fails. Look where it actually lives first.
if ! command -v cargo >/dev/null 2>&1; then
    for candidate in "$HOME/.cargo/bin" "/opt/homebrew/bin" "/usr/local/bin"; do
        if [ -x "$candidate/cargo" ]; then
            PATH="$candidate:$PATH"
            export PATH
            break
        fi
    done
fi
if ! command -v cargo >/dev/null 2>&1; then
    echo "error: cargo is not on the PATH. Install Rust from https://rustup.rs" >&2
    exit 1
fi

echo "==> the emulator crate"
(cd "$here/rust" && cargo test)

if [ "$rust_only" = true ]; then
    echo
    echo "the Rust crate passed. The app's tests were skipped (--rust-only)."
    exit 0
fi

# Xcode may simply not be here — this crate builds and tests on any machine with Rust.
# Saying so and stopping is the honest answer; failing would claim a broken test where
# there is only a missing toolchain.
# `xcodebuild` is on the PATH even with only the Command Line Tools installed, where it
# refuses with "requires Xcode, but active developer directory is a command line tools
# instance". So ask it to do something rather than asking whether it exists.
if ! xcodebuild -version >/dev/null 2>&1; then
    echo
    echo "note: no usable Xcode, so the app's tests were not run."
    echo "      \`xcodebuild -version\` says:"
    xcodebuild -version 2>&1 | sed 's/^/        /'
    echo "      Install Xcode and point xcode-select at it. The Rust tests above have"
    echo "      already passed; they are the ones that cover the emulator."
    exit 0
fi

# Pick whatever iPhone simulator this machine actually has rather than naming one: the
# available runtimes change with every Xcode release, and a hard-coded device name is a
# script that breaks on somebody else's laptop.
device=$(xcrun simctl list devices available 2>/dev/null \
    | grep -o 'iPhone [0-9][^(]*' | head -1 | sed 's/ *$//')
if [ -z "$device" ]; then
    echo
    echo "note: no iPhone simulator is available, so the app's tests were not run."
    echo "      Install a simulator runtime from Xcode > Settings > Components."
    exit 0
fi

echo
echo "==> the app's tests, on $device"
(cd "$here" && xcodebuild test \
    -project TRS80.xcodeproj \
    -scheme TRS80 \
    -destination "platform=iOS Simulator,name=$device" \
    -quiet)

echo
echo "the crate and the app both passed."
