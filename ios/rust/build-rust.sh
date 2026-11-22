#!/bin/sh
#
# Build the emulator for whatever Xcode is currently building, and nothing else.
#
# Run from an Xcode "Run Script" build phase, before "Compile Sources". Xcode sets
# PLATFORM_NAME, ARCHS and CONFIGURATION; this turns those into the one Rust target that
# is actually needed, which is what keeps an incremental build from rebuilding four
# architectures every time a Swift file changes.
#
# The output is a single static library at a path the Xcode target links against:
#   ${BUILT_PRODUCTS_DIR}/libtrs80_ios.a
#
# Deliberately *not* an XCFramework. One would be the right answer if this library were
# shipped to other people; here it is built from source in the same repository, and an
# XCFramework would mean building every slice on every machine and a lipo step to keep in
# step with whatever Xcode decided to build.

set -eu

here=$(cd "$(dirname "$0")" && pwd)
cd "$here"

# Cargo is usually not on the PATH a build phase inherits: Xcode does not read a login
# shell's profile. This is the single most common reason this script fails, so look in the
# two places it actually lives before giving up.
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
    echo "error: cargo is not on the PATH." >&2
    echo "note: Xcode does not read a login shell's profile, so \$HOME/.cargo/bin is" >&2
    echo "      usually missing from a build phase. Install Rust from https://rustup.rs" >&2
    echo "      or add it to the PATH in this target's build settings." >&2
    exit 1
fi

# Debug builds of an *interpreter* are unusably slow — a Z80 at a few tens of kilohertz —
# so even Xcode's Debug configuration gets an optimised emulator. The Swift half is still
# built the way Xcode asked; only this library is forced.
profile="release"
flags="--release"
outdir="release"

platform="${PLATFORM_NAME:-iphoneos}"
archs="${ARCHS:-arm64}"

targets=""
for arch in $archs; do
    case "$platform:$arch" in
        iphoneos:arm64)          targets="$targets aarch64-apple-ios" ;;
        iphonesimulator:arm64)   targets="$targets aarch64-apple-ios-sim" ;;
        iphonesimulator:x86_64)  targets="$targets x86_64-apple-ios" ;;
        macosx:arm64)            targets="$targets aarch64-apple-darwin" ;;
        macosx:x86_64)           targets="$targets x86_64-apple-darwin" ;;
        *)
            echo "error: no Rust target for $platform/$arch" >&2
            exit 1
            ;;
    esac
done

missing=""
for target in $targets; do
    if ! rustup target list --installed 2>/dev/null | grep -qx "$target"; then
        missing="$missing $target"
    fi
done
if [ -n "$missing" ]; then
    echo "error: these Rust targets are not installed:$missing" >&2
    echo "note: run  rustup target add$missing" >&2
    exit 1
fi

built=""
for target in $targets; do
    echo "building the emulator for $target ($profile)"
    # --locked: a lockfile that has fallen behind is an error to fix and commit, not
    # something for an Xcode build phase to rewrite on the way past.
    cargo build --locked $flags --target "$target"
    built="$built target/$target/$outdir/libtrs80_ios.a"
done

products="${BUILT_PRODUCTS_DIR:-target}"
mkdir -p "$products"

# One architecture is the normal case — Xcode builds the active one. More than one only
# happens for a build that asked for a fat binary, and `lipo` is what it wants then.
count=$(echo $built | wc -w | tr -d ' ')
if [ "$count" = "1" ]; then
    cp $built "$products/libtrs80_ios.a"
else
    lipo -create $built -output "$products/libtrs80_ios.a"
fi

echo "the emulator is at $products/libtrs80_ios.a"
