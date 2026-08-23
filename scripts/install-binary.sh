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
if [ "$VERSION" = "latest" ]; then
    URL="https://github.com/$REPO/releases/latest/download/trs80-$TARGET.tar.gz"
else
    URL="https://github.com/$REPO/releases/download/$VERSION/trs80-$TARGET.tar.gz"
fi

echo "Fetching $URL"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM

# A missing asset is the likeliest failure and used to surface as a bare HTTP error
# from curl, which says nothing about which combination is unavailable.
no_such_asset() {
    echo "install-binary.sh: no release asset for $TARGET." >&2
    echo "  Tried: $URL" >&2
    echo "  Either that platform is not published, or the release does not exist yet." >&2
    echo "  See https://github.com/$REPO/releases, or build from source:" >&2
    echo "      cargo build --release" >&2
    exit 1
}

if command -v curl >/dev/null 2>&1; then
    curl -fSL --progress-bar "$URL" -o "$TMP/trs80.tar.gz" || no_such_asset
elif command -v wget >/dev/null 2>&1; then
    wget -q --show-progress -O "$TMP/trs80.tar.gz" "$URL" || no_such_asset
else
    echo "install-binary.sh: neither curl nor wget is available." >&2
    exit 1
fi

tar -xzf "$TMP/trs80.tar.gz" -C "$TMP"
BIN=$(find "$TMP" -type f -name trs80 -perm -u+x | head -1)
if [ -z "$BIN" ]; then
    echo "install-binary.sh: no trs80 binary in the archive." >&2
    exit 1
fi

mkdir -p "$DEST"
mv "$BIN" "$DEST/trs80"
chmod +x "$DEST/trs80"

echo "Installed $DEST/trs80"
"$DEST/trs80" --version
