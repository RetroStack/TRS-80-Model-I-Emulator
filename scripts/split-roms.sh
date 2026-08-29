#!/usr/bin/env bash
#
# Split the two 64K eight-option ROM bundles into one file per variant.
#
# `roms/rom_a_8.bin` and `roms/rom_b_8.bin` are dumps of RetroStack's replacement ROM: a
# pair of 64K devices carrying eight 8K images each, selected by three address lines.
# Everything in them is reachable only by arithmetic (`slot * 8192`), which is how four
# of the eight variants ended up with no test coverage at all — and why a comment in
# `crates/trs80-tape/src/pulse.rs` claimed for months that this project had no Level I
# ROM to check against. It has one: slot 0.
#
# The bundles stay the build-time source of truth; `RomSet::BUNDLE_A`/`BUNDLE_B`
# `include_bytes!` them, and `the_split_files_match_the_bundles` in
# `crates/trs80-core/src/roms.rs` fails if these outputs ever drift from them.
#
# Re-run after changing a bundle. Output is deterministic.

set -euo pipefail

cd "$(dirname "$0")/.."

readonly SLOT_LEN=8192
readonly OUT=roms/slots

# Slot order is `RomSet::ALL`, and the names are `RomSet::name()`. Both live in
# crates/trs80-core/src/roms.rs; keep the three in step.
readonly NAMES=(
    level1
    level2-v1.0
    level2-v1.1a
    level2-v1.1b
    level2-v1.2
    level2-v1.3
    level2-v1.3-patched
    diagnostic
)

mkdir -p "$OUT"

for part in a b; do
    src="roms/rom_${part}_8.bin"
    if [[ ! -f $src ]]; then
        echo "split-roms: $src is missing" >&2
        exit 1
    fi
    actual=$(wc -c <"$src" | tr -d ' ')
    want=$((SLOT_LEN * ${#NAMES[@]}))
    if [[ $actual -ne $want ]]; then
        echo "split-roms: $src is $actual bytes, expected $want" >&2
        exit 1
    fi

    for slot in "${!NAMES[@]}"; do
        dst="$OUT/rom_${part}_${slot}_${NAMES[$slot]}.bin"
        dd if="$src" of="$dst" bs=$SLOT_LEN skip="$slot" count=1 status=none
        echo "wrote $dst"
    done
done
