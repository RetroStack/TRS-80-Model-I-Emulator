#!/bin/sh
#
# The three lockfiles agree on every package they share.
#
#   sh scripts/check-lockfiles.sh
#
# The root workspace and the two phone bridges (`android/rust`, `ios/rust`) are three Cargo
# workspaces with three lockfiles, because each bridge declares its own empty `[workspace]`.
# Nothing makes them resolve a shared dependency to the same version, and they drift: the phones
# shipped a deflate backend the root tests never ran. CI tests the root workspace far more
# thoroughly than either bridge, so a bridge should build with exactly the versions CI tested.
#
# The rule: a package on the same semver-compatible line in two of the files (the same major
# version, or the same minor for a 0.x) is locked to the same version in both. Different lines
# of one package (two majors of `thiserror`, the `windows-*` family) come from different
# dependents and are compared line by line; a bridge having fewer of them is expected.
#
# To fix a difference, pin the bridge to the root's version:
#   cargo update --manifest-path android/rust/Cargo.toml -p <name>@<bridge version> --precise <root version>

set -eu
root=$(cd "$(dirname "$0")/.." && pwd)

awk '
    FNR == 1 { file = FILENAME; sub(".*/TRS80[^/]*/", "", file); files[file] = 1; name = "" }
    /^\[\[package\]\]/ { name = "" }
    /^name = / { name = $3; gsub(/"/, "", name) }
    /^version = / && name != "" {
        v = $3; gsub(/"/, "", v)
        split(v, part, ".")
        line = (part[1] == "0") ? name "@0." part[2] : name "@" part[1]
        key = file SUBSEP line
        names[line] = 1
        count[key]++
        version[key] = v
    }
    END {
        bad = 0
        for (n in names) {
            first = ""; firstv = ""
            for (f in files) {
                k = f SUBSEP n
                if (count[k] != 1) continue
                if (first == "") { first = f; firstv = version[k]; continue }
                if (version[k] != firstv) {
                    printf "%s: %s in %s, %s in %s\n", n, firstv, first, version[k], f
                    bad = 1
                }
            }
        }
        exit bad
    }
' "$root/Cargo.lock" "$root/android/rust/Cargo.lock" "$root/ios/rust/Cargo.lock"
