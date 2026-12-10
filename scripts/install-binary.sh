#!/usr/bin/env sh
# Fetch the trs80 binary for this platform into bin/.
#
# Deliberately POSIX sh and only curl or wget: this is the script that runs *before*
# anything else is installed, so it cannot assume bash, jq, or a Rust toolchain.
set -eu

REPO="${TRS80_REPO:-RetroStack/TRS-80-Model-I-Emulator}"
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
DEST="$ROOT/bin"

case "$(uname -s)" in
    Darwin) OS="apple-darwin" ;;
    Linux)  OS="unknown-linux-gnu" ;;
    *)
        echo "install-binary.sh: unsupported system $(uname -s)." >&2
        echo "On Windows use scripts/install-binary.ps1." >&2
        exit 1
        ;;
esac

case "$(uname -m)" in
    arm64 | aarch64) ARCH="aarch64" ;;
    x86_64 | amd64)  ARCH="x86_64" ;;
    *)
        echo "install-binary.sh: unsupported architecture $(uname -m)." >&2
        echo "Build from source instead: cargo build --release" >&2
        exit 1
        ;;
esac

TARGET="$ARCH-$OS"
# A headless Linux build has no ALSA, X11 or GL to find at run time, which is what a
# server or container wants. Ask for it with TRS80_HEADLESS=1.
if [ "$OS" = "unknown-linux-gnu" ] && [ "${TRS80_HEADLESS:-0}" != "0" ]; then
    TARGET="$TARGET-headless"
fi

VERSION="${TRS80_VERSION:-latest}"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM

# A missing asset used to surface as a bare HTTP error from curl, which says nothing
# about which combination is unavailable. Only an HTTP error is a missing asset: a DNS,
# proxy or TLS failure was reported as one too, and sent people looking for a release.
no_such_asset() {
    echo "install-binary.sh: no release asset for $TARGET." >&2
    echo "  Tried: $URL" >&2
    echo "  Either that platform is not published, or the release does not exist yet." >&2
    echo "  See https://github.com/$REPO/releases, or build from source:" >&2
    echo "      cargo build --release" >&2
    exit 1
}

network_failure() {
    echo "install-binary.sh: could not reach $1" >&2
    echo "  ($FETCH exit $2: the network, a proxy or TLS, not a missing release)." >&2
    echo "  Check the connection and any https_proxy setting, then try again." >&2
    exit 1
}

if command -v curl >/dev/null 2>&1; then
    FETCH="curl"
elif command -v wget >/dev/null 2>&1; then
    FETCH="wget"
else
    echo "install-binary.sh: neither curl nor wget is available." >&2
    exit 1
fi

# $1 url, $2 destination. Answers 0, 1 for an HTTP error (curl 22, wget 8: the server said
# no), or 2 for anything else (DNS, proxy, TLS, a dropped connection). HTTPS only, redirects
# included.
fetch() {
    if [ "$FETCH" = "curl" ]; then
        curl -fSL --proto =https --proto-redir =https --progress-bar "$1" -o "$2" && return 0
        code=$?
        [ "$code" -eq 22 ] && return 1
    else
        wget -q --show-progress --https-only -O "$2" "$1" && return 0
        code=$?
        [ "$code" -eq 8 ] && return 1
    fi
    FETCHED=$code
    return 2
}

# "latest" resolved once, to a tag, so the archive and its checksums come from the same
# release: asking for latest twice could straddle a release landing in between.
if [ "$VERSION" = "latest" ]; then
    LATEST="https://github.com/$REPO/releases/latest"
    if [ "$FETCH" = "curl" ]; then
        HEAD=$(curl -fsSI --proto =https "$LATEST") || network_failure "$LATEST" $?
    else
        HEAD=$(wget -q -S --https-only --max-redirect=0 -O /dev/null "$LATEST" 2>&1) || true
    fi
    VERSION=$(printf '%s\n' "$HEAD" | tr -d '\r' \
        | awk 'tolower($1) == "location:" { print $2 }' | sed -n 's#.*/tag/##p' | tail -1)
    if [ -z "$VERSION" ]; then
        echo "install-binary.sh: could not tell which release is the latest." >&2
        echo "  Name one with TRS80_VERSION, e.g. TRS80_VERSION=v0.2.0." >&2
        exit 1
    fi
fi
URL="https://github.com/$REPO/releases/download/$VERSION/trs80-$TARGET.tar.gz"

echo "Fetching $URL"
FETCHED=0
if ! fetch "$URL" "$TMP/trs80.tar.gz"; then
    [ "$FETCHED" -ne 0 ] && network_failure "$URL" "$FETCHED"
    no_such_asset
fi

# Check the archive against the release's own SHA256SUMS before unpacking it. HTTPS
# already authenticates the transfer, so this is not about the network: it catches an
# archive that is not the one the release lists, damaged or swapped on its own. It cannot
# catch both swapped together, since they sit in the same release; the attestation the
# release workflow makes can, with `gh attestation verify` (see the release notes).
#
# Unverified is refused unless TRS80_ALLOW_UNVERIFIED=1 says otherwise: a release with no
# SHA256SUMS (one published before the file existed), and a system with no sha256sum or
# shasum. Both used to warn and install anyway, and any failure to fetch the file counted
# as "none published". A file that could not be fetched for another reason is fatal, and
# so is one that disagrees or does not mention this archive, since that is what a
# swapped-in name looks like.
unverified() {
    if [ "${TRS80_ALLOW_UNVERIFIED:-0}" != "0" ]; then
        echo "Warning: $1; installing unverified, as TRS80_ALLOW_UNVERIFIED asked." >&2
        return 0
    fi
    echo "install-binary.sh: $1, so the download cannot be verified." >&2
    echo "  Set TRS80_ALLOW_UNVERIFIED=1 to install it anyway." >&2
    exit 1
}
if command -v sha256sum >/dev/null 2>&1; then
    sha256_of() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
    sha256_of() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    sha256_of() { echo ""; }
fi

SUMS_URL="${URL%/*}/SHA256SUMS"
FETCHED=0
if ! fetch "$SUMS_URL" "$TMP/SHA256SUMS" 2>/dev/null; then
    [ "$FETCHED" -ne 0 ] && network_failure "$SUMS_URL" "$FETCHED"
    unverified "release $VERSION publishes no SHA256SUMS"
elif [ -z "$(sha256_of "$TMP/trs80.tar.gz")" ]; then
    unverified "there is no sha256sum or shasum on this system"
else
    WANT=$(grep " trs80-$TARGET\.tar\.gz\$" "$TMP/SHA256SUMS" | cut -d' ' -f1)
    GOT=$(sha256_of "$TMP/trs80.tar.gz")
    if [ -z "$WANT" ]; then
        echo "install-binary.sh: SHA256SUMS does not list trs80-$TARGET.tar.gz." >&2
        exit 1
    fi
    if [ "$WANT" != "$GOT" ]; then
        echo "install-binary.sh: checksum mismatch — refusing to install." >&2
        echo "  expected $WANT" >&2
        echo "  got      $GOT" >&2
        exit 1
    fi
    echo "Checksum OK"
fi

# --no-same-owner: run as root, tar kept the archive's owner on the binary.
tar --no-same-owner -xzf "$TMP/trs80.tar.gz" -C "$TMP"
BIN=$(find "$TMP" -type f -name trs80 -perm -u+x | head -1)
if [ -z "$BIN" ]; then
    echo "install-binary.sh: no trs80 binary in the archive." >&2
    exit 1
fi

mkdir -p "$DEST"
mv "$BIN" "$DEST/trs80"
chmod 0755 "$DEST/trs80"

echo "Installed $DEST/trs80"
# It can be in place and still not run: a desktop build on a system with no display or
# sound libraries fails to load.
if ! "$DEST/trs80" --version; then
    echo "install-binary.sh: $DEST/trs80 is installed but does not run on this system." >&2
    echo "  On a server or in a container, ask for the headless build: TRS80_HEADLESS=1." >&2
    echo "  Or build from source: cargo build --release" >&2
    exit 1
fi
