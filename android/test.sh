#!/bin/sh
#
# Everything in this folder that can be tested, tested. Run it from anywhere.
#
#   ./android/test.sh              the Rust crate, then the app's JVM tests
#   ./android/test.sh --rust-only  just the Rust crate, for a quick loop
#
# ## Why this exists rather than a CI job
#
# The repository's workflow runs `cargo test --workspace` from the root. This crate is not
# in that workspace — `android/rust/Cargo.toml` declares its own empty `[workspace]` table
# on purpose, so that Cargo stops walking up and this folder stays self-contained. The
# consequence is that nothing outside this folder has ever compiled, let alone tested, a
# line of it. `no_key_appears_on_two_caps` guards the whole drawn keyboard and had never
# once run.
#
# So this script is the only thing that makes the tests in here real. It is deliberately
# self-contained: it knows nothing about the iOS folder and nothing about the root
# workspace, and running it must not require either of them.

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
    echo "the Rust crate passed. The app's JVM tests were skipped (--rust-only)."
    exit 0
fi

# The JVM tests need an Android SDK, which a machine that only builds the Rust half may
# not have. That is a reason to say so plainly and stop, not to fail: the Rust tests above
# are the ones that cover the emulator, and a missing SDK is a setup fact rather than a
# broken test.
if [ ! -f "$here/local.properties" ] && [ -z "${ANDROID_HOME:-}" ] && [ -z "${ANDROID_SDK_ROOT:-}" ]; then
    echo
    echo "note: no Android SDK found, so the app's JVM tests were not run."
    echo "      Point \$ANDROID_HOME at an SDK, or write android/local.properties."
    exit 0
fi

# Gradle needs a JDK, and macOS ships a `java` stub that exists on the PATH and then reports
# that there is no runtime — so `command -v java` is not the check. Ask it to do something.
if ! java -version >/dev/null 2>&1; then
    echo
    echo "note: no Java runtime, so the app's JVM tests were not run."
    echo "      Gradle needs a JDK 17 or newer. The Rust tests above have already passed;"
    echo "      they are the ones that cover the emulator."
    exit 0
fi

# The JVM tests do not load the native library — they read the Rust *source* and compare it
# against the Kotlin — but the Gradle task graph still builds it, and building it needs a Rust
# Android target for every ABI. A machine set up to test rather than to ship usually has one.
# So ask rustup which are installed and build only those, instead of failing on the three that
# are not.
abis=""
if command -v rustup >/dev/null 2>&1; then
    installed=$(rustup target list --installed 2>/dev/null || true)
    for pair in arm64-v8a:aarch64-linux-android armeabi-v7a:armv7-linux-androideabi \
                x86_64:x86_64-linux-android x86:i686-linux-android; do
        if printf '%s\n' "$installed" | grep -qx "${pair#*:}"; then
            abis="${abis:+$abis,}${pair%%:*}"
        fi
    done
    if [ -z "$abis" ]; then
        echo
        echo "note: no Android Rust target is installed, so the app's JVM tests were not run."
        echo "      rustup target add x86_64-linux-android  (or the ABI your device uses)."
        echo "      The Rust tests above have already passed; they are the ones that cover"
        echo "      the emulator."
        exit 0
    fi
fi

echo
echo "==> the app's JVM tests"
# `testDebugUnitTest` and not `test`: the release variant's tests are the same tests
# against a minified build, which is a packaging question and not one these tests ask.
(cd "$here" && ./gradlew --console=plain testDebugUnitTest ${abis:+-Ptrs80.abis=$abis})

echo
echo "the crate and the app both passed."
