#!/bin/sh
#
# Everything in this folder that can be tested, tested. Run it from anywhere.
#
#   ./ios/test.sh              the Rust crate, then the app's unit tests in a simulator
#   ./ios/test.sh --rust-only  just the Rust crate, for a quick loop
#   ./ios/test.sh --strict     fail, not pass with a note, if the app's tests cannot run
#
# ## What CI covers, and what only this covers
#
# This crate is not in the root workspace — `ios/rust/Cargo.toml` declares its own empty
# `[workspace]` table on purpose, so that Cargo stops walking up and this folder stays
# self-contained. For a long time the consequence was that nothing outside this folder had
# ever compiled, let alone tested, a line of it.
#
# CI has a job for the crate now, `bridges` in .github/workflows/ci.yml: it lints it and
# runs the first half of this script. The second half, the app's tests in a simulator, runs nowhere
# but here.
#
# Most of what the app decides is not in this crate at all but in `crates/trs80-mobile`, a
# member of the root workspace that both bridges depend on by path. CI tests it with the
# rest of the workspace, and this script tests it too, so that a change to it is checked
# against this app in one run. The script knows nothing about the Android folder.
#
# ## The crate is tested on the host, not on a device
#
# `cargo test` builds for the machine it runs on. That is exactly right here: the parts
# with tests — the key layout, the frame builder, the lamps and the sandbox rule in the
# shared crate, and the C-ABI contract in this one — are portable Rust with no iOS
# dependency. The part that *is*
# iOS-specific is the Swift half, and that is what the simulator pass below covers.

set -eu

here=$(cd "$(dirname "$0")" && pwd)

rust_only=false
# Where nobody reads the output, a note is not enough. `CI` is what every hosted runner sets.
strict=false
[ -n "${CI:-}" ] && strict=true
for arg in "$@"; do
    case "$arg" in
        --rust-only) rust_only=true ;;
        --strict) strict=true ;;
        -h|--help) sed -n '2,13p' "$0" | sed 's/^#\{1,2\} \{0,1\}//'; exit 0 ;;
        *) echo "error: unknown option $arg (try --help)" >&2; exit 2 ;;
    esac
done

# What every "could not run the app's tests" branch below ends with.
#
# By default that is a pass: the note above it has said what is missing, and a machine with
# Rust and no Xcode should not be told its tests are broken. But a script that is being used
# as a gate must not pass without testing, and it did, silently to anything that reads only
# the exit status. So with --strict the same branch is a failure.
skip() {
    if [ "$strict" = true ]; then
        echo "error: the app's tests could not be run, and --strict (or CI) asks for them." >&2
        exit 1
    fi
    exit 0
}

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

echo "==> the shared half, crates/trs80-mobile"
# --locked, as CI runs it: a stale lockfile is something to fix and commit.
cargo test --locked --manifest-path "$here/../crates/trs80-mobile/Cargo.toml"

echo "==> the bridge crate"
(cd "$here/rust" && cargo test --locked)

if [ "$rust_only" = true ]; then
    echo
    echo "the Rust crate passed. The app's tests were skipped (--rust-only)."
    exit 0
fi

# `xcode-select` may point at the Command Line Tools while a perfectly good Xcode sits in
# /Applications — which is exactly what this machine looked like, and what made an earlier
# reading of this script's note conclude that Xcode was not installed at all. Pointing
# `xcode-select` at it needs a password, and a test script has no business asking for one.
# `DEVELOPER_DIR` overrides the selection for this process and every tool it starts, so hunt
# for an Xcode and use it, the same way the cargo hunt above works.
#
# Probed by *doing*, and probed first, so an inherited DEVELOPER_DIR — somebody testing a beta
# — wins. This has to happen before the `simctl` call below as well as before `xcodebuild`:
# `simctl` does not exist under the Command Line Tools at all, so with the order the other way
# round the device list comes back empty and the script reports "no simulator" and exits 0,
# which is a false pass rather than an honest skip.
if ! xcodebuild -version >/dev/null 2>&1; then
    # Read before anything is exported: `xcode-select -p` honours DEVELOPER_DIR too, so asking
    # afterwards would report the answer we just chose rather than the one that was wrong.
    selected=$(xcode-select -p 2>/dev/null || echo "nothing")
    for candidate in /Applications/Xcode.app /Applications/Xcode-*.app \
                     "$HOME/Applications/Xcode.app" "$HOME/Applications"/Xcode-*.app; do
        [ -x "$candidate/Contents/Developer/usr/bin/xcodebuild" ] || continue
        DEVELOPER_DIR="$candidate/Contents/Developer"
        export DEVELOPER_DIR
        if xcodebuild -version >/dev/null 2>&1; then
            echo
            echo "note: using the Xcode at $candidate"
            echo "      \`xcode-select -p\` points at $selected, which cannot build."
            echo "      To make that permanent: sudo xcode-select -s \"\$DEVELOPER_DIR\""
            break
        fi
        # Unset again rather than leaving a broken one in place: a half-installed
        # Xcode-beta.app would otherwise poison every `xcrun` below as well.
        unset DEVELOPER_DIR
    done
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
    if [ -d /Applications/Xcode.app ]; then
        echo "      An Xcode is installed but refused; the line above is the diagnostic."
    else
        echo "      Install Xcode from the App Store. The hunt above also looks in"
        echo "      ~/Applications and at Xcode-*.app, so a beta beside it is found too."
    fi
    echo "      The Rust tests above have already passed; they are the ones that cover"
    echo "      the emulator."
    skip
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
    skip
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
