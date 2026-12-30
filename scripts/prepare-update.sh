#!/bin/bash
# Prepare one macOS release asset and advance a local, signed channel. No upload.
set -euo pipefail
cd "$(dirname "$0")/.."
. ./env.sh
if [[ $# != 4 || "$1" != stable && "$1" != beta ]]; then
    echo "usage: $0 stable|beta toolbox|proxygo|frameport|codex|health|cache|keyshare min-host-version 'release notes'" >&2
    exit 2
fi
: "${TOOLBOX_SIGNING_KEY_PATH:?Specify the private signing key outside the checkout}"
channel=$1
id=$2
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
folder="$CARGO_TARGET_DIR/update-assets"
mkdir -p "$folder"
case "$id" in
    toolbox) manifest=apps/desktop/Cargo.toml ;;
    health|cache|keyshare|proxygo|codex|frameport) manifest="plugins/$id/Cargo.toml" ;;
    *) echo 'Unknown component' >&2; exit 2 ;;
esac
unset TOOLBOX_RELEASE_TARGET
arch=$(uname -m)
if [[ $arch == arm64 ]]; then arch=aarch64; fi
version=$(awk -F '"' '/^version = / {print $2;exit}' "$manifest")
name="$id-$version-macos-$arch"
cargo build --release --locked -p toolbox-updater
if [[ "$id" == toolbox ]]; then
    root="$PWD/target/release/bundle/macos"
    app="$root/Toolbox.app"
    codesign --verify --deep --strict "$app"
    test "$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")" = "$version"
    file="$folder/$name.app.tar.gz"
    COPYFILE_DISABLE=1 tar -czf "$file" -C "$root" Toolbox.app
else
    cargo build --release --locked -p "plugin-$id" --bin "plugin-$id"
    file="$folder/$name"
    cp "$CARGO_TARGET_DIR/release/plugin-$id" "$file"
    if [[ -n "${TOOLBOX_MACOS_IDENTITY:-}" ]]; then
        codesign --force --timestamp --options runtime --sign "$TOOLBOX_MACOS_IDENTITY" "$file"
    else
        codesign --force --sign - "$file"
    fi
    codesign --verify --strict "$file"
fi
"$CARGO_TARGET_DIR/release/toolbox-updater" "$channel" "${TOOLBOX_CHANNEL_DIR:-updates/v1}" "$id" "$version" "$3" "$file" "$4"
echo "$file"
