#!/bin/sh
#
# Everything in this folder that can be tested, tested. Run it from anywhere.
#
#   ./android/test.sh              the Rust crate, then the app's JVM tests
#   ./android/test.sh --rust-only  just the Rust crate, for a quick loop
#   ./android/test.sh --strict     fail, not pass with a note, if the JVM tests cannot run
#
# ## What CI covers, and what only this covers
#
# This crate is not in the root workspace — `android/rust/Cargo.toml` declares its own empty
# `[workspace]` table on purpose, so that Cargo stops walking up and this folder stays
# self-contained. For a long time the consequence was that nothing outside this folder had
# ever compiled, let alone tested, a line of it. `no_key_appears_on_two_caps` guards the
# whole drawn keyboard and had never once run.
#
# CI has a job for the crate now, `bridges` in .github/workflows/ci.yml: it lints it and
# runs the first half of this script. The second half, the app's JVM tests, runs nowhere
# but here.
#
# Most of what the app decides is not in this crate at all but in `crates/trs80-mobile`, a
# member of the root workspace that both bridges depend on by path. CI tests it with the
# rest of the workspace, and this script tests it too, so that a change to it is checked
# against this app in one run. The script knows nothing about the iOS folder.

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

# What every "could not run the JVM tests" branch below ends with.
#
# By default that is a pass: the note above it has said what is missing, and a machine set
# up for the Rust half only should not be told its tests are broken. But a script that is
# being used as a gate must not pass without testing, and it did, silently to anything that
# reads only the exit status. So with --strict the same branch is a failure.
skip() {
    if [ "$strict" = true ]; then
        echo "error: the app's JVM tests could not be run, and --strict (or CI) asks for them." >&2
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
    skip
fi

# Gradle needs a JDK, and macOS ships a `java` stub that exists on the PATH and then reports
# that there is no runtime — so `command -v java` is not the check. Ask it to do something.
#
# And when it says no, hunt before giving up, the same way the cargo hunt above does. On macOS
# the usual case is not "no JDK" but a Homebrew `openjdk@` keg, which is *keg-only*: installed,
# working, and deliberately not symlinked into /Library/Java/JavaVirtualMachines, so
# `/usr/libexec/java_home` cannot see it and neither can Gradle. Note the
# `libexec/openjdk.jdk/Contents/Home` suffix — a keg root is not a JDK home; it has no `lib`
# and no `release`, and pointing JAVA_HOME at it produces a confusing failure rather than a
# clear one.
if ! java -version >/dev/null 2>&1; then
    for candidate in \
        "$(/usr/libexec/java_home -v 17+ 2>/dev/null)" \
        /usr/local/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home \
        /usr/local/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home \
        /usr/local/opt/openjdk/libexec/openjdk.jdk/Contents/Home \
        /opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home \
        /opt/homebrew/opt/openjdk@17/libexec/openjdk.jdk/Contents/Home \
        /opt/homebrew/opt/openjdk/libexec/openjdk.jdk/Contents/Home \
        /Library/Java/JavaVirtualMachines/*/Contents/Home \
        "$HOME/Library/Java/JavaVirtualMachines"/*/Contents/Home \
        /Applications/Android\ Studio.app/Contents/jbr/Contents/Home
    do
        [ -x "$candidate/bin/java" ] || continue
        JAVA_HOME="$candidate"
        export JAVA_HOME
        PATH="$JAVA_HOME/bin:$PATH"
        export PATH
        break
    done
fi

if java -version >/dev/null 2>&1; then
    # Below 17 the build fails inside AGP with a message about Kotlin's jvmTarget, which sends
    # people looking at the wrong thing. Say it here instead.
    major=$(java -version 2>&1 | sed -n '1s/.*version "\([0-9]*\).*/\1/p')
    if [ -n "$major" ] && [ "$major" -lt 17 ]; then
        echo
        echo "note: the JDK found is version $major, and this build needs 17 or newer."
        echo "      ${JAVA_HOME:-the JDK on the PATH} is too old for AGP 8 and Kotlin 2.1."
        echo "      The Rust tests above have already passed; they are the ones that cover"
        echo "      the emulator."
        skip
    fi
    if [ -n "${JAVA_HOME:-}" ]; then
        echo
        echo "note: using the JDK at $JAVA_HOME"
    fi
else
    echo
    echo "note: no Java runtime, so the app's JVM tests were not run."
    echo "      Gradle needs a JDK 17 or newer. On macOS:  brew install openjdk@17"
    echo "      — and note a Homebrew JDK is keg-only, so \`java\` will still not find it"
    echo "      until it is symlinked; this script looks inside the keg regardless."
    echo "      The Rust tests above have already passed; they are the ones that cover"
    echo "      the emulator."
    skip
fi

# The JVM tests do not load the native library — they read the Rust *source* and compare it
# against the Kotlin — but the Gradle task graph still builds it, and building it needs a Rust
# Android target for every ABI. A machine set up to test rather than to ship usually has one.
# So ask rustup which are installed and build only those, instead of failing on the three that
# are not.
#
# The ABI-to-target pairs are the build script's `abiTargets`, read from it rather than copied.
pairs=$(sed -n '/^val abiTargets = mapOf(/,/^)/s/^ *"\([^"]*\)" to "\([^"]*\)",*$/\1:\2/p' \
    "$here/app/build.gradle.kts")
if [ -z "$pairs" ]; then
    echo "error: no ABIs found in abiTargets in app/build.gradle.kts; has it moved?" >&2
    exit 1
fi
abis=""
if command -v rustup >/dev/null 2>&1; then
    installed=$(rustup target list --installed 2>/dev/null || true)
    for pair in $pairs; do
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
        skip
    fi
fi

echo
echo "==> the app's JVM tests"
# `testDebugUnitTest` and not `test`: the release variant's tests are the same tests
# against a minified build, which is a packaging question and not one these tests ask.
(cd "$here" && ./gradlew --console=plain testDebugUnitTest ${abis:+-Ptrs80.abis=$abis})

echo
echo "the crate and the app both passed."
